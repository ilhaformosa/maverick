use super::native_udp::{packet, socks_udp};
use super::udp_diagnostics::next_event;
use super::*;
use std::fs;
use tokio::net::UdpSocket;

#[cfg(unix)]
#[path = "shared_recovery.rs"]
mod shared_recovery;

async fn check_client(
    dir: &Path,
    client_file: &str,
    metrics: SocketAddr,
    client_slot: &str,
    server_slot: &str,
) -> Result<()> {
    check_with_program(
        &tested_cli(),
        dir,
        client_file,
        metrics,
        client_slot,
        server_slot,
        None,
    )
    .await
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    FixedH2,
    AutomaticH3,
    FallbackH2,
}

impl Access {
    fn direct(automatic: bool) -> Self {
        if automatic {
            Self::AutomaticH3
        } else {
            Self::FixedH2
        }
    }
}

struct Cutover<'a> {
    access: Access,
    pin_matches: bool,
    report: &'a str,
}

async fn check_with_program(
    program: &std::ffi::OsStr,
    dir: &Path,
    client_file: &str,
    metrics: SocketAddr,
    client_slot: &str,
    server_slot: &str,
    cutover: Option<Cutover<'_>>,
) -> Result<()> {
    // check-pair compares policy and credentials. A stale pin can still
    // block the real connection before authentication begins.
    let matches = server_slot != "none";
    let pin_matches = cutover.as_ref().is_none_or(|case| case.pin_matches);
    let admitted = matches && pin_matches;
    let at =
        time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339)?;
    let output = tokio::process::Command::new(program)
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
        output.status.code() == Some(if matches { 0 } else { 1 }),
        "offline rollover verdict"
    );
    let report = std::str::from_utf8(&output.stdout)?;
    // The rehearsal sets the expected policy. An accidental H2-only
    // replacement must not turn off the live H3 evidence checks below.
    let access = cutover.as_ref().map_or(Access::FixedH2, |case| case.access);
    let automatic = access != Access::FixedH2;
    let (shared, allowed, carrier) = match access {
        Access::AutomaticH3 => ("H2, H3", "h3_native,h2_reliable", "h3_native"),
        Access::FallbackH2 => ("H2", "h3_native,h2_reliable", "h2_reliable"),
        Access::FixedH2 => ("H2", "h2_reliable", "h2_reliable"),
    };
    for protocol in ["TCP", "UDP"] {
        let expected = format!("shared {protocol} carriers: {shared}");
        ensure!(
            report.lines().any(|line| line == expected),
            "unexpected {protocol} rollover policy"
        );
    }
    let verdict = if matches {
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
    let client_dir = path.parent().context("client directory")?;
    let mut flags = vec!["--diagnose-udp"];
    let report = cutover
        .as_ref()
        .filter(|_| automatic || !admitted)
        .map(|case| case.report);
    if let Some(file) = report {
        flags.extend(["--report", file]);
    }
    let mut client = Cli::spawn_binary(
        program,
        client_dir,
        "client",
        path.file_name()
            .and_then(|name| name.to_str())
            .context("client file")?,
        &flags,
        Some(tx),
    )?;
    let socks = client
        .ready(SOCKS_READY)
        .await
        .context("rollover SOCKS5 startup")?;
    client
        .ready(HTTP_READY)
        .await
        .context("rollover HTTP startup")?;
    let rejections = async || -> Result<(u64, u64, u64)> {
        let counters = soak::metrics(metrics).await?;
        let rejected = counters["unauthenticated_rejections"]
            .as_u64()
            .context("missing auth rejection counter")?;
        let hellos = if cutover.is_some() {
            counters["rejected_client_hellos"]
                .as_u64()
                .context("missing hello rejection counter")?
        } else {
            0
        };
        let accepted = counters["authenticated_sessions"]
            .as_u64()
            .context("missing authenticated session counter")?;
        Ok((rejected, hellos, accepted))
    };
    // A server can reserve the first H3 channel as soon as TLS completes.
    // Closing it on a pin mismatch can count as an unauthenticated close
    // without a single Maverick ClientHello. Neither refusal can log in.
    let expected = |(rejected, hellos, accepted): (u64, u64, u64), after: (u64, u64, u64)| {
        let (new_rejected, new_hellos, new_accepted) = after;
        new_accepted == accepted
            && if pin_matches {
                new_rejected > rejected && new_hellos > hellos
            } else {
                new_hellos == hellos
                    && (new_rejected == rejected || (automatic && new_rejected == rejected + 1))
            }
    };
    let before = rejections().await?;
    let mut after_tcp = before;
    if admitted {
        let tcp = TcpListener::bind("127.0.0.1:0").await?;
        tokio::try_join!(
            async { echo(tcp.accept().await?.0).await },
            exchange(socks, tcp.local_addr()?, false, b"rollover")
        )?;
    } else if cutover.is_some() {
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let (_, code) = timeout(
            Duration::from_secs(6),
            socks_connect(socks, target.local_addr()?),
        )
        .await
        .context("missing SOCKS response")??;
        ensure!(code != 0, "invalid cutover profile admitted");
        ensure!(
            timeout(Duration::from_millis(100), target.accept())
                .await
                .is_err(),
            "refused cutover connection reached the target"
        );
        after_tcp = rejections().await?;
        ensure!(
            expected(before, after_tcp),
            "unexpected TCP rejection stage {before:?} -> {after_tcp:?}, pin matched {pin_matches}"
        );
    } else {
        rejected_before_target(socks).await?;
    }

    let (control, app) = socks_udp(socks).await?;
    let target = UdpSocket::bind("127.0.0.1:0").await?;
    let address = target.local_addr()?;
    app.send(&packet(address, b"request")).await?;
    let event = |stage: &str, actual: &str| {
        format!("1 stage={stage} allowed={allowed} carrier={actual} target_reply=not_observed")
    };
    ensure!(next_event(&mut events).await? == event("opening", "unknown"));
    let mut buf = [0; 256];
    if admitted {
        ensure!(next_event(&mut events).await? == event("admitted", carrier));
        let (n, peer) = target.recv_from(&mut buf).await?;
        ensure!(&buf[..n] == b"request");
        for reply in [b"first".as_slice(), b"second"] {
            target.send_to(reply, peer).await?;
            let n = app.recv(&mut buf).await?;
            ensure!(buf[..n] == packet(address, reply));
        }
    } else {
        ensure!(next_event(&mut events).await? == event("open_failed", "unknown"));
        ensure!(
            matches!(target.try_recv(&mut buf), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock)
        );
        if cutover.is_some() {
            ensure!(
                timeout(Duration::from_millis(100), target.recv_from(&mut buf))
                    .await
                    .is_err(),
                "refused cutover datagram reached the target"
            );
        }
        let after_udp = rejections().await?;
        if cutover.is_some() {
            ensure!(
                expected(after_tcp, after_udp),
                "unexpected UDP rejection stage {after_tcp:?} -> {after_udp:?}, pin matched {pin_matches}"
            );
        } else {
            ensure!(
                after_udp.0 >= before.0 + 2,
                "both fresh opens must reach server authentication"
            );
        }
    }
    drop(control);
    client.stop("-INT").await?;
    if let Some(file) = report {
        let summary: serde_json::Value = serde_json::from_slice(&fs::read(client_dir.join(file))?)?;
        ensure!(
            summary["local"]["last_failure"].is_null(),
            "local proxy error during cutover"
        );
        if automatic {
            let tcp = &summary["tcp"];
            let udp = &summary["udp"];
            let fallback = u64::from(access == Access::FallbackH2);
            let h2 = u64::from(admitted && access == Access::FallbackH2);
            let h3 = u64::from(admitted && access == Access::AutomaticH3);
            let count = u64::from(admitted);
            ensure!(
                summary["configured"]["tcp_preference"] == "auto"
                    && summary["configured"]["udp_allowed"] == allowed
                    && summary["automatic_selection"]["h3_unavailable"] == fallback
                    && summary["automatic_selection"]["h3_cooldown_skips"] == fallback
                    && summary["automatic_selection"]["h3_udp_unsupported"] == 0
                    && tcp["h2_admitted"] == h2
                    && udp["h2_reliable_admitted"] == h2
                    && tcp["h3_admitted"] == h3
                    && udp["h3_native_admitted"] == h3
                    && tcp["flows_with_reply"] == count
                    && udp["target_replies"] == 2 * count
                    && udp["delivered_to_socket"] == 2 * count,
                "automatic rollover carrier or reply mismatch"
            );
        }
        for protocol in ["tcp", "udp"] {
            ensure!(
                summary[protocol]["open_failures"] == u64::from(!admitted),
                "unexpected {protocol} failure count"
            );
            if !pin_matches {
                // The live category is TLS. Only the separate offline
                // comparison with a valid credential isolates the stale pin.
                ensure!(
                    summary[protocol]["last_failure"] == "tls",
                    "expected {protocol} TLS rejection"
                );
            } else if access == Access::AutomaticH3 && !matches {
                ensure!(
                    summary[protocol]["last_failure"] == "handshake",
                    "expected {protocol} H3 authentication rejection"
                );
            }
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run with a verified native archive"]
async fn packaged_credential_rollover_and_restore() -> Result<()> {
    let drill = async {
        let fixture = Fixture::for_transport(false, 16)?;
        let dir = fixture.directory.path();
        fixture.server_config_with_metrics(false)?;
        // Keep other loopback tests off this port during offline preparation.
        let reserved = TcpListener::bind("127.0.0.1:0").await?;
        let address = reserved.local_addr()?;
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
        drop(reserved);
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
            let reported = server
                .ready(H2_SERVER_READY)
                .await
                .with_context(|| format!("{phase} server startup"))?;
            ensure!(reported == address, "{phase} server address");
            let metrics = server
                .ready(METRICS_READY)
                .await
                .with_context(|| format!("{phase} metrics startup"))?;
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

// Keep the assigned listener open. A failed server must never be
// mistaken for readiness or print the underlying error and file paths.
#[cfg(unix)]
#[tokio::test]
async fn rotation_reports_an_occupied_server_listener() -> Result<()> {
    let fixture = Fixture::for_transport(false, 2)?;
    fixture.server_config_with_metrics(false)?;
    let dir = fixture.directory.path();
    let reserved = TcpListener::bind("127.0.0.1:0").await?;
    let address = reserved.local_addr()?;
    pin_live_listener_for_restart(&dir.join("server.yaml"), address)?;
    let mut server = Cli::spawn(
        dir,
        "server",
        "server.yaml",
        &["--report", "before.json"],
        None,
    )?;
    let failure = server
        .ready(H2_SERVER_READY)
        .await
        .err()
        .context("unexpected readiness with an occupied address")?;
    ensure!(failure.to_string() == "CLI reported address in use before readiness");
    ensure!(!dir.join("before.json").exists());
    drop(server);
    drop(reserved);
    Ok(())
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prepared_rotation_and_server_summary() -> Result<()> {
    use serde_json::{json, Value};
    use std::os::unix::fs::PermissionsExt;
    use time::format_description::well_known::Rfc3339;
    let run = async |automatic: bool| -> Result<()> {
        let fixture = Fixture::for_transport(automatic, 16)?;
        let dir = fixture.directory.path();
        fs::create_dir(dir.join("public"))?;
        private_file(dir, "public/index.html", "Welcome")?;
        // Offline preparation needs a concrete address. Keep it occupied
        // until the real server owns a different OS-assigned port.
        let reserved = reserve_test_pair().await?;
        let address = reserved.0.local_addr()?.to_string();
        let mut args = vec![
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
            "--output",
            "first",
        ];
        if !automatic {
            args.extend(["--transport", "h2"]);
        }
        let prepared = packaged_command(dir, &args).await?;
        ensure!(prepared.status.success(), "create operator handoff");
        let server_file = dir.join("server.yaml");
        let mut server: Value = serde_json::from_slice(&fs::read(dir.join("first/server.yaml"))?)?;
        server["advanced"]["egress"]["allow_loopback"] = true.into();
        server["metrics"] = json!({"enabled":true,"listen":"127.0.0.1:0"});
        let old = "first/client/client.yaml";
        let new = "second/client/client.yaml";
        let mut client: Value = serde_json::from_slice(&fs::read(dir.join(old))?)?;
        ensure!(server["advanced"]["dual_h2_h3"] == automatic);
        if automatic {
            ensure!(
                client["advanced"]["auto_h3"] == true
                    && client["advanced"]["udp_policy"] == "allow_reliable",
                "unexpected default handoff policy"
            );
        }
        ensure!(client["local"]["http_connect"]["enabled"] == false);
        ensure!(server["listen"] == address && client["server"]["address"] == address);

        // Releasing a reservation before spawn lets a concurrent test
        // claim the port. Pin the live endpoint for all subsequent starts
        // and handoffs, including the portable copy.
        server["listen"] = json!("127.0.0.1:0");
        private_file(dir, "initial.yaml", serde_json::to_vec(&server)?)?;
        let marker = if automatic {
            DUAL_SERVER_READY
        } else {
            H2_SERVER_READY
        };
        let mut initial = Cli::spawn(
            dir,
            "server",
            "initial.yaml",
            &["--report", "before.json"],
            None,
        )?;
        let addr = initial
            .ready(marker)
            .await
            .context("before server startup")?;
        ensure!(addr.ip().is_loopback() && addr != reserved.0.local_addr()?);
        drop(reserved);
        let address = addr.to_string();
        server["listen"] = json!(address);
        client["server"]["address"] = json!(address);
        let original = serde_json::to_vec_pretty(&server)?;
        private_file(dir, "server.yaml", &original)?;
        fs::write(dir.join(old), serde_json::to_vec_pretty(&client)?)?;
        prepare_portable_copy(dir, old, &client).await?;
        client["local"]["http_connect"] = json!({"enabled":true,"listen":"127.0.0.1:0"});
        let before = serde_json::to_vec_pretty(&client)?;
        fs::write(dir.join(old), &before)?;
        let preview = packaged_command(
            dir,
            &[
                "doctor",
                "-c",
                old,
                "--relative-to-config",
                "--json",
                "--private-preview",
                "--show-certificate-pins",
            ],
        )
        .await?;
        ensure!(
            preview.status.success(),
            "check HTTP handoff before connecting"
        );
        let review: Value = serde_json::from_slice(&preview.stdout)?;
        let private = &review["private"];
        ensure!(
            review["remote"] == "unverified"
                && private["address"] == address
                && private["name"] == "localhost"
                && private["server_pin"].is_string()
                && private["server_pin"] == client["server"]["cert_pin"]
                && private["listeners"]["http"] == "127.0.0.1:0"
                && private["listeners"]["socks"] == client["local"]["socks5"]["listen"]
        );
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
        let mut initial = Some(initial);
        for (stage, bytes, old_slot, new_slot) in [
            ("before", &original, "active", "none"),
            ("overlap", &transition, "previous", "active"),
            ("retired", &retirement, "none", "active"),
            ("restored", &original, "active", "none"),
        ] {
            fs::write(&server_file, bytes)?;
            let name = format!("{stage}.json");
            let mut server = if let Some(first) = initial.take() {
                ensure!(stage == "before");
                first
            } else {
                let mut next =
                    Cli::spawn(dir, "server", "server.yaml", &["--report", &name], None)?;
                let reported = next
                    .ready(marker)
                    .await
                    .with_context(|| format!("{stage} server startup"))?;
                ensure!(reported == addr, "{stage} server address");
                next
            };
            let metrics = server
                .ready(METRICS_READY)
                .await
                .with_context(|| format!("{stage} metrics startup"))?;
            // The service and each handoff have separate private directories.
            let verify = async |file: &str, slot: &str| {
                let evidence = automatic.then_some(Cutover {
                    access: Access::direct(automatic),
                    pin_matches: true,
                    report: &name,
                });
                check_with_program(&tested_cli(), dir, file, metrics, "active", slot, evidence)
                    .await
            };
            if stage == "before" {
                verify("portable/client.yaml", "active")
                    .await
                    .context("portable operator handoff")?;
            }
            verify(old, old_slot).await.context("original handoff")?;
            verify(new, new_slot).await.context("replacement handoff")?;
            if stage == "restored" {
                prepare_without_overlap(dir, &mut server, automatic).await?;
            } else {
                server.stop("-TERM").await?;
            }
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
        if !automatic {
            shared_recovery::check(dir, &server, &client).await?;
        }
        shared_recovery::lost_device(dir, &server, &client, automatic).await?;
        joint_cutover(dir, automatic, "emergency", None).await?;
        // Start another rotation with the completed pair. Rolling back a
        // binary must never bring either of the revoked credentials back.
        let previous = "emergency/client/client.yaml";
        let prepared = packaged_command(
            dir,
            &[
                "rotate-credential",
                "--server",
                "emergency/retired.yaml",
                "--client",
                previous,
                "--prepare",
                "successor",
                "--no-overlap",
            ],
        )
        .await?;
        ensure!(
            prepared.status.success() && !dir.join("successor/overlap.yaml").exists(),
            "prepare a second replacement without overlap"
        );
        joint_cutover(dir, automatic, "successor", Some(previous)).await?;
        ensure!(fs::read(server_file)? == original && fs::read(dir.join(old))? == before);
        Ok(())
    };
    timeout(Duration::from_secs(60), async {
        run(false).await.context("fixed H2 credential rotation")?;
        run(true).await.context("automatic H3 credential rotation")
    })
    .await
    .context("prepared credential rotation timed out")?
}

// Use the public commands end to end. Never bind the starter port on a test host.
#[cfg(unix)]
async fn prepare_portable_copy(
    dir: &Path,
    source: &str,
    original: &serde_json::Value,
) -> Result<()> {
    let export = packaged_command(
        dir,
        &[
            "config-uri",
            "export",
            "--portable",
            "--client",
            source,
            "--relative-to-config",
            "--use-starter-port",
            "--credential-file",
            "transfer.credential",
            "--output",
            "transfer.uri",
        ],
    )
    .await?;
    ensure!(export.status.success() && export.stdout.is_empty());
    let import = tokio::process::Command::new(tested_cli())
        .current_dir(dir)
        .args([
            "config-uri",
            "import",
            "--uri",
            "-",
            "--credential-file",
            "transfer.credential",
            "--ca-cert",
            "first/client/server.pem",
            "--output",
            "imported.yaml",
        ])
        .stdin(fs::File::open(dir.join("transfer.uri"))?)
        .kill_on_drop(true)
        .output()
        .await?;
    ensure!(import.status.success());
    let staged = packaged_command(
        dir,
        &[
            "doctor",
            "-c",
            "imported.yaml",
            "--stage",
            "portable",
            "--socks-port",
            "0",
        ],
    )
    .await?;
    ensure!(staged.status.success());
    let path = dir.join("portable/client.yaml");
    let mut client: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    ensure!(
        &client == original,
        "staged handoff changed the original policy"
    );
    ensure!(
        fs::read(dir.join("portable/server.pem"))?
            == fs::read(dir.join("first/client/server.pem"))?,
        "restaged issuer changed"
    );
    // Use the same local HTTP fixture as the ordinary rotation exercise.
    client["local"]["http_connect"] = serde_json::json!({"enabled":true,"listen":"127.0.0.1:0"});
    fs::write(path, serde_json::to_vec(&client)?)?;
    Ok(())
}

// Preparing files cannot revoke running access. Keep one connection open
// across the offline operation, then stop this test service and verify EOF.
#[cfg(unix)]
async fn prepare_without_overlap(dir: &Path, server: &mut Cli, automatic: bool) -> Result<()> {
    let handoff = dir.join("first/client");
    let mut client = Cli::spawn(
        &handoff,
        "client",
        "client.yaml",
        &["--report", "held.json"],
        None,
    )?;
    let socks = client
        .ready(SOCKS_READY)
        .await
        .context("rollover SOCKS5 startup")?;
    client
        .ready(HTTP_READY)
        .await
        .context("rollover HTTP startup")?;
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let (mut local, status) = socks_connect(socks, target.local_addr()?).await?;
    ensure!(status == 0);
    let (mut peer, _) = target.accept().await?;
    local.write_u8(1).await?;
    ensure!(peer.read_u8().await? == 1);
    let result = packaged_command(
        dir,
        &[
            "rotate-credential",
            "--server",
            "server.yaml",
            "--client",
            "first/client/client.yaml",
            "--prepare",
            "emergency",
            "--no-overlap",
        ],
    )
    .await?;
    ensure!(result.status.success() && !dir.join("emergency/overlap.yaml").exists());
    peer.write_u8(2).await?;
    ensure!(local.read_u8().await? == 2);
    server.stop("-TERM").await?;
    for endpoint in [&mut local, &mut peer] {
        ensure!(timeout(Duration::from_secs(3), endpoint.read(&mut [0])).await?? == 0);
    }
    client.stop("-INT").await?;
    let held: serde_json::Value = serde_json::from_slice(&fs::read(handoff.join("held.json"))?)?;
    let carrier = if automatic { "h3" } else { "h2" };
    ensure!(
        held["tcp"]["last_admitted_carrier"] == carrier && held["tcp"]["flows_with_reply"] == 1,
        "unexpected carrier for the connection held through replacement"
    );
    Ok(())
}

// Rotate the leaf and key under the same DNS name. All clients receive
// the new public root so issuer errors cannot mask a pin mismatch. Test
// binary rollback exclusively with the replacement service configuration.
#[cfg(unix)]
async fn joint_cutover(
    original: &Path,
    automatic: bool,
    handoff: &str,
    previous: Option<&str>,
) -> Result<()> {
    use serde_json::{json, Value};
    let fresh = Fixture::for_transport(automatic, 16)?;
    let dir = fresh.directory.path();
    let load = |file: &str| -> Result<Value> {
        Ok(serde_json::from_slice(&fs::read(original.join(file))?)?)
    };
    let mut server = load(&format!("{handoff}/retired.yaml"))?;
    ensure!(server["advanced"]["dual_h2_h3"] == automatic);
    server["tls"]["cert_path"] = json!("cert.pem");
    server["tls"]["key_path"] = json!("key.pem");
    server["listen"] = json!("127.0.0.1:0");
    private_file(dir, "server.yaml", serde_json::to_vec(&server)?)?;
    let old = load("first/client/client.yaml")?;
    let replacement = load(&format!("{handoff}/client/client.yaml"))?;
    let previous = previous.map(load).transpose()?;
    ensure!(
        old["server"]["cert_pin"] == replacement["server"]["cert_pin"],
        "unexpected early pin change"
    );
    ensure!(
        old["server"]["secret"] != replacement["server"]["secret"],
        "replacement reused the original"
    );
    let programs = [
        Some(tested_cli()),
        std::env::var_os("MAVERICK_BASELINE_CLI"),
    ];
    for (index, executable) in programs.iter().flatten().enumerate() {
        let mut service = Cli::spawn_binary(executable, dir, "server", "server.yaml", &[], None)?;
        let address = service
            .ready(if automatic {
                DUAL_SERVER_READY
            } else {
                H2_SERVER_READY
            })
            .await
            .context("joint cutover server startup")?;
        let metrics = service
            .ready(METRICS_READY)
            .await
            .context("joint cutover metrics startup")?;
        let mut cases = vec![
            ("old", &old, false, "none"),
            ("stale-pin", &replacement, false, "active"),
            ("revoked", &old, true, "none"),
            ("renewed", &replacement, true, "active"),
        ];
        if let Some(ref earlier) = previous {
            cases.push(("prior-revoked", earlier, true, "none"));
        }
        for (case, credential, pin_matches, slot) in cases {
            let mut client = credential.clone();
            client["server"]["address"] = json!(address);
            client["server"]["ca_cert"] = json!("ca.pem");
            if pin_matches {
                client["server"]["cert_pin"] = json!(fresh.pin);
            }
            let file = format!("{index}-{case}.yaml");
            private_file(dir, &file, serde_json::to_vec(&client)?)?;
            // Preflight with the server version under test.
            let checked = tokio::process::Command::new(executable)
                .current_dir(dir)
                .args(["server-check", "-c", "server.yaml", "--client", &file])
                .env("LC_ALL", "C")
                .kill_on_drop(true)
                .output()
                .await?;
            ensure!(
                checked.status.success() == (case == "renewed"),
                "unexpected preflight verdict for {case}"
            );
            if case == "stale-pin" {
                ensure!(String::from_utf8_lossy(&checked.stderr).contains("leaf pin mismatch"));
            } else if matches!(case, "revoked" | "prior-revoked") {
                ensure!(String::from_utf8_lossy(&checked.stdout).contains(
                    "selected credential: no enabled credential in its acceptance window"
                ));
            }
            for (client_index, program) in programs.iter().flatten().enumerate() {
                let report = format!("{index}-{client_index}-{case}.json");
                let evidence = Cutover {
                    access: Access::direct(automatic),
                    pin_matches,
                    report: &report,
                };
                check_with_program(program, dir, &file, metrics, "active", slot, Some(evidence))
                    .await
                    .with_context(|| {
                        format!(
                            "joint cutover {handoff}/{case}, server {index}, client {client_index}"
                        )
                    })?;
            }
        }
        service.stop("-TERM").await?;
    }
    Ok(())
}
