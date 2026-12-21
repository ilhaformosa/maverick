use super::native_udp::{packet, socks_udp};
use super::udp_diagnostics::next_event;
use super::*;
use std::fs;
use tokio::net::UdpSocket;

async fn check_client(
    dir: &Path,
    client_file: &str,
    metrics: SocketAddr,
    client_slot: &str,
    server_slot: &str,
) -> Result<()> {
    let admitted = server_slot != "none";
    let at =
        time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339)?;
    let output = tokio::process::Command::new(tested_cli())
        .kill_on_drop(true)
        .current_dir(dir)
        .args([
            "check-pair",
            "--client",
            client_file,
            "--server",
            "server.yaml",
            "--at",
            &at,
        ])
        .output()
        .await?;
    ensure!(
        output.status.code() == Some(if admitted { 0 } else { 1 }),
        "offline rollover verdict"
    );
    let report = std::str::from_utf8(&output.stdout)?;
    let verdict = if admitted {
        "match"
    } else {
        "no enabled credential in its acceptance window"
    };
    ensure!(report
        .lines()
        .any(|s| s == format!("client credential at supplied time: {client_slot}")));
    ensure!(report
        .lines()
        .any(|s| s == format!("server credential at supplied time: {server_slot}")));
    ensure!(report
        .lines()
        .any(|s| s == format!("selected credential: {verdict}")));

    let (tx, mut events) = mpsc::unbounded_channel();
    let path = dir.join(client_file);
    let mut client = Cli::spawn(
        path.parent().context("client directory")?,
        "client",
        path.file_name()
            .and_then(|name| name.to_str())
            .context("client file")?,
        &["--diagnose-udp"],
        Some(tx),
    )?;
    let socks = client.ready(SOCKS_READY).await?;
    client.ready(HTTP_READY).await?;
    let rejections = async || -> Result<u64> {
        soak::metrics(metrics).await?["unauthenticated_rejections"]
            .as_u64()
            .context("missing auth rejection counter")
    };
    let before = rejections().await?;
    if admitted {
        let tcp = TcpListener::bind("127.0.0.1:0").await?;
        tokio::try_join!(
            async { echo(tcp.accept().await?.0).await },
            exchange(socks, tcp.local_addr()?, false, b"rollover")
        )?;
    } else {
        rejected_before_target(socks).await?;
    }

    let (control, app) = socks_udp(socks).await?;
    let target = UdpSocket::bind("127.0.0.1:0").await?;
    let address = target.local_addr()?;
    app.send(&packet(address, b"request")).await?;
    ensure!(
        next_event(&mut events).await?
            == "1 stage=opening allowed=h2_reliable carrier=unknown target_reply=not_observed"
    );
    let mut buf = [0; 256];
    if admitted {
        ensure!(next_event(&mut events).await? == "1 stage=admitted allowed=h2_reliable carrier=h2_reliable target_reply=not_observed");
        let (n, peer) = target.recv_from(&mut buf).await?;
        ensure!(&buf[..n] == b"request");
        for reply in [b"first".as_slice(), b"second"] {
            target.send_to(reply, peer).await?;
            let n = app.recv(&mut buf).await?;
            ensure!(buf[..n] == packet(address, reply));
        }
    } else {
        ensure!(next_event(&mut events).await? == "1 stage=open_failed allowed=h2_reliable carrier=unknown target_reply=not_observed");
        ensure!(
            matches!(target.try_recv(&mut buf), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock)
        );
        ensure!(
            rejections().await? >= before + 2,
            "both fresh opens must reach server authentication"
        );
    }
    drop(control);
    client.stop("-INT").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run with a verified native archive"]
async fn packaged_credential_rollover_and_restore() -> Result<()> {
    let drill = async {
        let fixture = Fixture::for_transport(false, 16)?;
        let dir = fixture.directory.path();
        fixture.server_config_with_metrics(false)?;
        let address = TcpListener::bind("127.0.0.1:0").await?.local_addr()?;
        let server_file = dir.join("server.yaml");
        let original_server = fs::read_to_string(&server_file)?.replacen(
            "listen: '127.0.0.1:0'",
            &format!("listen: '{address}'"),
            1,
        );
        fs::write(&server_file, &original_server)?;
        fixture.client_config("client.yaml", address, false, Fault::None)?;
        let client_file = dir.join("client.yaml");
        let original_client = fs::read_to_string(&client_file)?
            .replace("advanced:\n", "advanced:\n  udp_policy: allow_reliable\n");
        fs::write(&client_file, &original_client)?;
        for name in ["client.yaml", "server.yaml"] {
            fs::copy(dir.join(name), dir.join(format!("{name}.bak")))?;
        }

        let replacement = SecretString::generate();
        let rotation = format!(
            "  rotation:
    auto_switch: true
    next:
      id: replacement-user
      secret: '{}'
      not_before: '2000-01-01T00:00:00Z'",
            replacement.expose_secret()
        );
        let rotated = original_client.replace("  rotation:", &rotation);
        let active_user = format!(
            "  - id: local-test-user\n    secret: '{}'",
            fixture.secret.expose_secret()
        );
        let overlap_user = format!(
            "  - id: replacement-user
    secret: '{}'
    rotation:
      previous:
        - id: local-test-user
          secret: '{}'
          not_before: '2000-01-01T00:00:00Z'
          not_after: '2100-01-01T00:00:00Z'",
            replacement.expose_secret(),
            fixture.secret.expose_secret()
        );
        let overlap = original_server.replace(&active_user, &overlap_user);
        let expired = overlap.replace("2100-01-01", "2001-01-01");
        private_file(dir, "rotating.yaml", &rotated)?;
        for (phase, server_yaml, old_slot, new_slot) in [
            ("original", &original_server, "active", "none"),
            ("overlap", &overlap, "previous", "active"),
            ("retired", &expired, "none", "active"),
            ("restored", &original_server, "active", "none"),
        ] {
            let (old_client, switched_client) = match phase {
                "overlap" | "retired" => {
                    fs::write(&server_file, server_yaml)?;
                    fs::copy(dir.join("rotating.yaml"), &client_file)?;
                    ("client.yaml.bak", "client.yaml")
                }
                "restored" => {
                    for name in ["client.yaml", "server.yaml"] {
                        fs::copy(dir.join(format!("{name}.bak")), dir.join(name))?;
                    }
                    ensure!(
                        fs::read(&client_file)? == original_client.as_bytes()
                            && fs::read(&server_file)? == original_server.as_bytes()
                    );
                    ("client.yaml", "rotating.yaml")
                }
                _ => ("client.yaml", "rotating.yaml"),
            };
            let mut server = Cli::start(dir, "server", "server.yaml")?;
            ensure!(server.ready(H2_SERVER_READY).await? == address);
            let metrics = server.ready(METRICS_READY).await?;
            check_client(dir, old_client, metrics, "active", old_slot)
                .await
                .with_context(|| format!("{phase} old client"))?;
            check_client(dir, switched_client, metrics, "next", new_slot)
                .await
                .with_context(|| format!("{phase} switched client"))?;
            server.stop("-TERM").await?;
        }
        Ok::<_, anyhow::Error>(())
    };
    timeout(Duration::from_secs(60), drill)
        .await
        .context("packaged credential rollover timed out")?
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prepared_rotation_and_server_summary() -> Result<()> {
    use serde_json::{json, Value};
    use std::os::unix::fs::PermissionsExt;
    use time::format_description::well_known::Rfc3339;
    timeout(Duration::from_secs(60), async {
        let fixture = Fixture::for_transport(false, 16)?;
        let dir = fixture.directory.path();
        fs::create_dir(dir.join("public"))?;
        private_file(dir, "public/index.html", "Welcome")?;
        let addr = TcpListener::bind("127.0.0.1:0").await?.local_addr()?;
        let address = addr.to_string();
        let prepared = packaged_command(
            dir,
            &[
                "prepare-pair",
                "--address",
                &address,
                "--listen",
                &address,
                "--name",
                "localhost",
                "--cert",
                "cert.pem",
                "--key",
                "key.pem",
                "--ca-cert",
                "ca.pem",
                "--public-dir",
                "public",
                "--transport",
                "h2",
                "--output",
                "first",
            ],
        )
        .await?;
        ensure!(prepared.status.success(), "create operator handoff");
        let server_file = dir.join("server.yaml");
        let mut server: Value = serde_json::from_slice(&fs::read(dir.join("first/server.yaml"))?)?;
        server["advanced"]["egress"]["allow_loopback"] = true.into();
        server["metrics"] = json!({"enabled":true,"listen":"127.0.0.1:0"});
        let original = serde_json::to_vec_pretty(&server)?;
        private_file(dir, "server.yaml", &original)?;
        let old = "first/client/client.yaml";
        let new = "second/client/client.yaml";
        let mut client: Value = serde_json::from_slice(&fs::read(dir.join(old))?)?;
        client["local"]["http_connect"] = json!({"enabled":true,"listen":"127.0.0.1:0"});
        let before = serde_json::to_vec_pretty(&client)?;
        fs::write(dir.join(old), &before)?;
        let now = time::OffsetDateTime::now_utc().replace_nanosecond(0)?;
        let start = (now - time::Duration::seconds(120)).format(&Rfc3339)?;
        let end = (now + time::Duration::hours(1)).format(&Rfc3339)?;
        let prepared = packaged_command(
            dir,
            &[
                "rotate-credential",
                "--server",
                "server.yaml",
                "--client",
                old,
                "--prepare",
                "second",
                "--not-before",
                &start,
                "--not-after",
                &end,
            ],
        )
        .await?;
        ensure!(prepared.status.success(), "stage routine credential update");
        ensure!(fs::read(&server_file)? == original && fs::read(dir.join(old))? == before);
        let transition = fs::read(dir.join("second/overlap.yaml"))?;
        let retirement = fs::read(dir.join("second/retired.yaml"))?;
        for (stage, bytes, old_slot, new_slot) in [
            ("before", &original, "active", "none"),
            ("overlap", &transition, "previous", "active"),
            ("retired", &retirement, "none", "active"),
            ("restored", &original, "active", "none"),
        ] {
            fs::write(&server_file, bytes)?;
            let name = format!("{stage}.json");
            let mut server = Cli::spawn(dir, "server", "server.yaml", &["--report", &name], None)?;
            ensure!(server.ready(H2_SERVER_READY).await? == addr);
            let metrics = server.ready(METRICS_READY).await?;
            check_client(dir, old, metrics, "active", old_slot)
                .await
                .context("original handoff")?;
            check_client(dir, new, metrics, "active", new_slot)
                .await
                .context("replacement handoff")?;
            server.stop("-TERM").await?;
            let path = dir.join(&name);
            ensure!(path.metadata()?.permissions().mode() & 0o077 == 0);
            let data = fs::read(&path)?;
            let report: Value = serde_json::from_slice(&data)?;
            ensure!(
                report.as_object().is_some_and(|v| v.len() == 4)
                    && report["schema"] == 1
                    && report["version"] == env!("CARGO_PKG_VERSION")
                    && report["scope"] == "server_shutdown"
            );
            let counters = &report["counters"];
            ensure!(counters
                .as_object()
                .is_some_and(|m| m.values().all(Value::is_u64)));
            ensure!(counters["authenticated_sessions"].as_u64().unwrap_or(0) > 0);
            ensure!(
                (counters["unauthenticated_rejections"].as_u64().unwrap_or(0) > 0)
                    == (stage != "overlap")
            );
            ensure!(
                (counters["rejected_client_hellos"].as_u64().unwrap_or(0) > 0)
                    == (stage != "overlap")
            );
            let existing =
                packaged_command(dir, &["server", "-c", "server.yaml", "--report", &name]).await?;
            ensure!(!existing.status.success() && fs::read(path)? == data);
        }
        ensure!(fs::read(server_file)? == original && fs::read(dir.join(old))? == before);
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("prepared credential rotation timed out")?
}
