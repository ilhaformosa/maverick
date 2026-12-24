//! The consumer only receives a private YAML stream and a real CLI server.
//! Build its own workspace first. No shared process or in-memory SDK server.
use super::*;
use maverick_client::diagnostics::OpenFailure;
use tokio::process::Command as ChildCommand;

// Forward only complete, known labels. Raw application errors stay private.
fn failure_labels(reason: &str) -> (&'static str, &'static str) {
    let stage = reason.lines().find_map(|s| s.strip_prefix("Stage "));
    let category = reason
        .lines()
        .find_map(|s| s.strip_prefix("Client check failed (")?.strip_suffix(')'));
    let stage = [
        "configuration",
        "profile recovery",
        "TCP",
        "UDP",
        "cancellation",
        "lifecycle",
        "overlap",
    ]
    .into_iter()
    .find(|&s| Some(s) == stage)
    .unwrap_or("unknown");
    let category = [
        OpenFailure::Config,
        OpenFailure::LocalCapacity,
        OpenFailure::Closed,
        OpenFailure::Network,
        OpenFailure::Tls,
        OpenFailure::Handshake,
        OpenFailure::ProxyTimeout,
        OpenFailure::HandshakeTimeout,
        OpenFailure::TargetTimeout,
        OpenFailure::RemoteCapacity,
        OpenFailure::TargetConnect,
        OpenFailure::Protocol,
        OpenFailure::Unsupported,
        OpenFailure::Other,
    ]
    .into_iter()
    .map(OpenFailure::as_str)
    .chain(["timeout"])
    .find(|&s| Some(s) == category)
    .unwrap_or("unknown");
    (stage, category)
}

#[test]
fn reports_only_known_consumer_failures() {
    for (stage, category) in [
        ("configuration", "config"),
        ("lifecycle", "closed"),
        ("overlap", "remote_capacity"),
        ("TCP", "proxy_timeout"),
        ("cancellation", "handshake_timeout"),
        ("UDP", "target_timeout"),
        ("profile recovery", "timeout"),
    ] {
        let reason = format!("Stage {stage}\nClient check failed ({category})\n");
        assert_eq!(failure_labels(&reason), (stage, category));
    }
    assert_eq!(
        failure_labels("Stage TCP private\nClient check failed (tls) private"),
        ("unknown", "unknown")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the independently built Rust consumer"]
async fn external_client() -> Result<()> {
    let app = std::env::var_os("MAVERICK_CONSUMER_BIN").context("missing consumer")?;
    let variant = std::env::var("MAVERICK_CONSUMER_BUILD")?;
    let cases: &[(&str, &str, &str)] = match variant.as_str() {
        "minimal" | "browser" => &[("h2", "allow_reliable", "h2_reliable")],
        "h3" => &[
            ("h3", "native_required", "h3_native"),
            ("auto", "allow_reliable", "h3_native"),
            ("auto", "native_required", "h3_native"),
            ("fallback", "allow_reliable", "h2_reliable"),
        ],
        _ => bail!("unrecognized build"),
    };
    for &(route, policy, expected) in cases {
        timeout(
            Duration::from_secs(45),
            exercise(&app, &variant, route, policy, expected),
        )
        .await
        .context("consumer deadline")?
        .with_context(|| format!("consumer {variant} {route} {policy}"))?;
    }
    Ok(())
}

async fn exercise(
    app: &std::ffi::OsStr,
    variant: &str,
    route: &str,
    policy: &str,
    expected: &str,
) -> Result<()> {
    let fixed_h3 = route == "h3";
    let f = Fixture::for_transport(fixed_h3, 8)?;
    let dir = f.directory.path();
    f.server_config(true)?;
    let ready = match route {
        "h3" => SERVER_READY,
        "auto" => {
            let path = dir.join("server.yaml");
            let text =
                std::fs::read_to_string(&path)?.replace("quiche_h3: false", "dual_h2_h3: true");
            std::fs::write(path, text)?;
            DUAL_SERVER_READY
        }
        _ => H2_SERVER_READY,
    };
    let ((mut server, addr), _silent) = port_guard::with_port_guard(
        async || {
            let mut server = Cli::start(dir, "server", "server.yaml")?;
            let addr = server.ready(ready).await?;
            Ok(((server, addr), addr))
        },
        async |addr| {
            if route == "fallback" {
                tokio::net::UdpSocket::bind(addr).await.map(Some)
            } else {
                Ok(None)
            }
        },
        async |(mut server, _)| server.stop("-TERM").await,
    )
    .await?;
    f.client_config("client.yaml", addr, true, Fault::None)?;
    let file = dir.join("client.yaml");
    let source = std::fs::read_to_string(&file)?;
    let mut yaml = source.replace("advanced:", &format!("advanced:\n  udp_policy: {policy}"));
    if matches!(route, "auto" | "fallback") {
        yaml = yaml.replace("quiche_h3: false", "auto_h3: true");
    }
    if variant == "minimal" {
        yaml = yaml.replace("browser_mimic", "rustls_default");
    }
    // Keep an independently named future slot in the selected profile.
    // A proposed replacement must not reuse its reference or lose it on rollback.
    let future = (variant == "browser").then(SecretString::generate);
    if let Some(next) = &future {
        let mut client: serde_json::Value = serde_saphyr::from_str(&yaml)?;
        let rotation = &mut client["auth"]["rotation"];
        rotation["next_credential_id"] = serde_json::json!("retained");
        rotation["next"] = serde_json::json!({
            "id": "retained", "secret": next.expose_secret(),
            "not_before": "2100-01-01T00:00:00Z"
        });
        yaml = serde_json::to_string(&client)?;
    }
    let mut consumer = ChildCommand::new(app)
        .current_dir(dir)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    consumer
        .stdin
        .take()
        .unwrap()
        .write_all(yaml.as_bytes())
        .await?;
    let output = consumer.wait_with_output().await?;
    server.stop("-TERM").await?;
    ensure!(
        std::fs::read_to_string(file)? == source,
        "consumer changed the source configuration"
    );
    for raw in [&output.stdout, &output.stderr] {
        let text = std::str::from_utf8(raw)?;
        if let Some(next) = &future {
            ensure!(
                !text.contains(next.expose_secret()) && !text.contains("retained"),
                "consumer exposed scheduled input"
            );
        }
        for private in [
            f.secret.expose_secret(),
            &f.pin,
            "local-test-user",
            "localhost",
            "127.0.0.1",
        ] {
            ensure!(!text.contains(private), "consumer exposed private input");
        }
    }
    let reason = String::from_utf8_lossy(&output.stderr);
    let succeeded = output.status.success() && reason.is_empty();
    if !succeeded {
        let (stage, category) = failure_labels(&reason);
        bail!(
            "consumer {stage} failure ({category}) status {}",
            output.status
        );
    }
    let carrier = if expected == "h3_native" { "h3" } else { "h2" };
    let expected_output=format!("TCP {carrier} half-close OK\nUDP {expected} empty and maximum payload OK\nCancellation, flow reuse, observations and shutdown OK\n");
    ensure!(
        output.stdout == expected_output.as_bytes(),
        "unexpected application result"
    );
    println!("independent consumer {variant} {route} {policy} OK");
    Ok(())
}
