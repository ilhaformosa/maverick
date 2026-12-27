//! The consumer receives private fixture input and a real CLI server.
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
    .chain(["timeout", "local_io", "profile_recovery"])
    .find(|&s| Some(s) == category)
    .unwrap_or("unknown");
    (stage, category)
}

#[test]
fn reports_only_known_consumer_failures() {
    for (stage, category) in [
        ("configuration", "config"),
        ("configuration", "local_io"),
        ("profile recovery", "profile_recovery"),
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
    assert_eq!(
        failure_labels("Stage configuration\nClient check failed (local_io private)"),
        ("configuration", "unknown")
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
    let (mut server, addr, _silent) = start_test_server(dir, ready, route == "fallback").await?;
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
        // A decoder error can include a snippet from the private test input.
        let mut client: serde_json::Value = serde_saphyr::from_str(&yaml)
            .map_err(|_| anyhow::anyhow!("invalid consumer profile fixture"))?;
        let rotation = &mut client["auth"]["rotation"];
        rotation["next_credential_id"] = serde_json::json!("retained");
        rotation["next"] = serde_json::json!({
            "id": "retained", "secret": next.expose_secret(),
            "not_before": "2100-01-01T00:00:00Z"
        });
        yaml = serde_json::to_string(&client)?;
    }
    let mut consumer = ChildCommand::new(app);
    consumer.current_dir(dir);
    // Older published sources have no file-backed checkpoints. The same
    // checks are required for current source and detached candidates.
    let legacy = std::env::var("MAVERICK_CONSUMER_SOURCE").as_deref() == Ok("legacy");
    let state = dir.join("recovery");
    let alternate = [SecretString::generate(), SecretString::generate()];
    let recovery = future.as_ref().filter(|_| !legacy);
    let input = if recovery.is_some() {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&state)?;
        consumer.arg("--checkpoints");
        serde_json::to_vec(&(&yaml, alternate.each_ref().map(SecretString::expose_secret)))?
    } else {
        yaml.into_bytes()
    };
    let output = run_host(consumer, &input).await?;
    if let Some(next) = recovery.filter(|_| output.status.success()) {
        resume_after_exit(app, &state, [&f.secret, next, &alternate[0], &alternate[1]]).await?;
    }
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
            alternate[0].expose_secret(),
            alternate[1].expose_secret(),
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

async fn run_host(mut command: ChildCommand, input: &[u8]) -> Result<std::process::Output> {
    let mut child = command
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .context("missing private input pipe")?
        .write_all(input)
        .await?;
    Ok(child.wait_with_output().await?)
}

// The host is gone. Rebuild its mock backend solely from actual store
// writes and the driver's original input. The selection and receipt are
// separate, untrusted observations checked inside each fresh process.
async fn resume_after_exit(
    app: &std::ffi::OsStr,
    root: &Path,
    slots: [&SecretString; 4],
) -> Result<()> {
    let cases: [(&str, &[usize]); 7] = [
        ("committed", &[2, 3, 0, 1]),
        ("before", &[0, 1]),
        ("partial", &[0, 1, 2]),
        ("shared", &[0, 1, 2, 3]),
        ("unselected", &[0, 1, 2, 3]),
        ("cleanup", &[0, 1, 2]),
        ("unconfirmed", &[0, 1, 2, 3]),
    ];
    ensure!(
        root.read_dir()?.count() == cases.len(),
        "missing recovery case"
    );
    for (case, expected) in cases {
        let dir = root.join(case);
        let files = [dir.join("selected"), dir.join("receipt"), dir.join("store")];
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [root, dir.as_path()]
                .into_iter()
                .chain(files.iter().map(|p| p.as_path()))
            {
                ensure!(
                    path.metadata()?.permissions().mode() & 0o077 == 0,
                    "nonprivate fixture"
                );
            }
        }
        let snapshot = files
            .iter()
            .map(std::fs::read)
            .collect::<std::io::Result<Vec<_>>>()?;
        let store: Vec<(serde_json::Value, usize)> = serde_json::from_slice(&snapshot[2])
            .map_err(|_| anyhow::anyhow!("invalid recovery store fixture"))?;
        ensure!(
            store.iter().map(|(_, i)| i).eq(expected),
            "unexpected credential writes"
        );
        let mut entries: Vec<_> = store
            .iter()
            .map(|(key, slot)| (key, slots[*slot].expose_secret()))
            .collect();
        let input = serde_json::to_vec(&(case, &entries))?;
        let mut command = ChildCommand::new(app);
        command.arg("--resume").current_dir(&dir);
        let result = timeout(Duration::from_secs(6), run_host(command, &input))
            .await
            .with_context(|| format!("recovery child deadline: {case}"))??;
        ensure!(
            result.status.success()
                && result.stdout == b"Recovered TCP h2 UDP h2_reliable OK\n"
                && result.stderr.is_empty(),
            "recovery after host exit failed: {case}"
        );
        if case == "committed" {
            // Swap the complete old and new pairs. Both references still
            // resolve to their original values, so a check that trusts only
            // the selected profile and receipt would falsely succeed.
            entries.rotate_left(2);
            let wrong = serde_json::to_vec(&(case, entries))?;
            let mut command = ChildCommand::new(app);
            command.arg("--resume").current_dir(&dir);
            let rejected = timeout(Duration::from_secs(6), run_host(command, &wrong)).await??;
            ensure!(
                rejected.status.code() == Some(1)
                    && rejected.stdout.is_empty()
                    && rejected.stderr == b"Recovery record mismatch\n",
                "accepted a mismatched selection"
            );
        }
        for (path, before) in files.iter().zip(snapshot) {
            ensure!(
                std::fs::read(path)? == before,
                "recovery changed saved evidence"
            );
        }
    }
    println!("Recovered all seven two-slot checkpoints after host exit");
    Ok(())
}
