//! Each client has its own environment and synthetic issuer. The parent
//! process and platform certificate store are never changed.
use super::*;
use tokio::io::AsyncBufReadExt;

#[tokio::test]
async fn effective_roots_and_identity_on_loopback() -> Result<()> {
    timeout(Duration::from_secs(90), async {
        for route in ["h2", "rustls", "h3", "auto"] {
            for expired in [false, true] {
                let h3 = route == "h3";
                let f = Fixture::with_lifetime(h3, 16, &rcgen::PKCS_ECDSA_P256_SHA256, expired)?;
                let dir = f.directory.path();
                f.server_config(false)?;
                if route == "auto" {
                    let file = dir.join("server.yaml");
                    std::fs::write(&file, std::fs::read_to_string(&file)?
                        .replace("quiche_h3: false", "dual_h2_h3: true"))?;
                }
                let mut server = Cli::start(dir, "server", "server.yaml")?;
                let address = server.ready(match route {
                    "auto" => DUAL_SERVER_READY,
                    "h3" => SERVER_READY,
                    _ => H2_SERVER_READY,
                }).await?;
                for (case, inject, fault, expected) in [
                    ("explicit", false, Fault::None, !expired),
                    ("unrelated", false, Fault::Ca, false),
                    ("defaults", false, Fault::None, false),
                    ("defaults", true, Fault::None, route != "rustls"),
                    ("unrelated", true, Fault::Ca, route == "h2"),
                    ("explicit", true, Fault::Hostname, false),
                    ("explicit", true, Fault::Pin, false),
                ] {
                    let name = format!("{case}-{inject}-{fault:?}.yaml");
                    f.client_config(&name, address, false, fault)?;
                    let mut yaml = std::fs::read_to_string(dir.join(&name))?;
                    if case == "defaults" { yaml = yaml.replace("  ca_cert: ca.pem\n", ""); }
                    if route == "rustls" { yaml = yaml.replace("browser_mimic", "rustls_default"); }
                    if route == "auto" { yaml = yaml.replace("quiche_h3: false", "auto_h3: true"); }
                    std::fs::write(dir.join(&name),yaml)?;
                    check(dir,&name,route,inject,expected).await.with_context(||
                        format!("route={route} case={case} env={inject} fault={fault:?} expired={expired}"))?;
                    if expired { break; }
                }
                server.stop("-TERM").await?;
            }
        }
        Ok::<_, anyhow::Error>(())
    }).await.context("trust matrix timed out")?
}

async fn check(dir: &Path, name: &str, route: &str, inject: bool, expected: bool) -> Result<()> {
    let mut command = tokio::process::Command::new(tested_cli());
    command.env_clear().env("LC_ALL", "C").env("TMPDIR", dir);
    if inject {
        command
            .env("SSL_CERT_FILE", dir.join("ca.pem"))
            .env("SSL_CERT_DIR", dir);
    }
    let mut child = command
        .args(["client", "-c", name, "--control-stdio"])
        .kill_on_drop(true)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let first: serde_json::Value =
        serde_json::from_str(&lines.next_line().await?.context("missing start")?)?;
    let socks = serde_json::from_value(first["listeners"]["socks"].clone())?;
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let (mut app, status) = socks_connect(socks, target.local_addr()?).await?;
    ensure!(
        (status == 0) == expected,
        "unexpected TLS admission (expected success: {expected})"
    );
    if expected {
        target.accept().await?.0.write_all(b"ok").await?;
        let mut data = [0; 2];
        app.read_exact(&mut data).await?;
        ensure!(&data == b"ok");
    } else {
        ensure!(
            timeout(Duration::from_millis(25), target.accept())
                .await
                .is_err(),
            "target was reached"
        );
    }
    drop(app);
    drop(child.stdin.take());
    let last: serde_json::Value =
        serde_json::from_str(&lines.next_line().await?.context("missing final status")?)?;
    ensure!(last["state"] == "stopped" && child.wait().await?.success());
    let report = &last["report"];
    if expected {
        ensure!(
            report["tcp"]["last_admitted_carrier"]
                == if matches!(route, "auto" | "h3") {
                    "h3"
                } else {
                    "h2"
                }
        );
    } else {
        ensure!(
            report["tcp"]["last_failure"] == "tls",
            "unexpected rejection stage: {}",
            report["tcp"]["last_failure"]
        );
        ensure!(report["automatic_selection"]["h3_unavailable"] == 0);
    }
    Ok(())
}
