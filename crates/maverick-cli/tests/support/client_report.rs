use super::native_udp::{packet, socks_udp};
use super::*;
use tokio::net::UdpSocket;

pub(super) const H3_STEPS: &[&str] = &[
    "h3_pool",
    "h3_connect",
    "h3_authentication",
    "target_admission",
    "h3",
    "local_success",
];

pub(super) const FALLBACK_STEPS: &[&str] = &[
    "h3_pool",
    "h3_connect",
    "h2_fallback",
    "h2_checkout",
    "h2_authentication",
    "target_admission",
    "h2",
    "local_success",
];

#[test]
fn tcp_step_keeps_only_known_fields_and_numeric_request_ids() {
    assert_eq!(
        tcp_step("http_connect request=2 step=local_write_error elapsed_us=17").as_deref(),
        Some("step http_connect/2 local_write_error 17")
    );
    for fields in [
        "unknown request=1 step=h3 elapsed_us=1",
        "socks5 request=0 step=h3 elapsed_us=1",
        "socks5 request=unknown step=h3 elapsed_us=1",
        "socks5 request=1 step=unknown elapsed_us=1",
        "socks5 request=1 step=h3 elapsed_us=1 extra",
    ] {
        assert!(tcp_step(fields).is_none());
    }
}

pub(super) fn check_tcp_steps(
    mut events: mpsc::UnboundedReceiver<String>,
    choices: &[&str],
    expected: &[(&str, &[&str])],
) -> Result<()> {
    let mut requests = std::collections::BTreeMap::<String, (Vec<String>, u64)>::new();
    let mut observed = Vec::new();
    while let Ok(event) = events.try_recv() {
        if matches!(event.as_str(), "h2" | "h3") {
            observed.push(event);
            continue;
        }
        let fields = event
            .strip_prefix("step ")
            .context("unexpected TCP diagnostic")?;
        let (key, fields) = fields.split_once(' ').context("missing TCP request")?;
        let (step, elapsed) = fields.split_once(' ').context("missing TCP step time")?;
        let elapsed = elapsed.parse::<u64>()?;
        let (steps, last) = requests.entry(key.to_owned()).or_default();
        ensure!(elapsed >= *last, "TCP clock moved backwards for {key}");
        *last = elapsed;
        steps.push(step.to_owned());
    }
    ensure!(
        observed == choices,
        "unexpected automatic choices: {observed:?}"
    );
    ensure!(
        requests.len() == expected.len(),
        "unexpected TCP request count"
    );
    for &(key, stages) in expected {
        let (steps, _) = requests.get(key).context("missing TCP request")?;
        ensure!(
            steps.as_slice() == stages,
            "unexpected steps for {key}: {steps:?}"
        );
    }
    Ok(())
}

// A reserved non-listening port may silently drop the connect attempt.
// The proxy must have time to report that failure before the client expires.
fn server_for_target_error(fixture: &Fixture) -> Result<()> {
    fixture.server_config(true)?;
    let path = fixture.directory.path().join("server.yaml");
    let yaml = std::fs::read_to_string(&path)?;
    let shortened = yaml.replacen("  egress:", "  tcp_connect_timeout_ms: 500\n  egress:", 1);
    ensure!(shortened != yaml, "missing target timeout fixture");
    std::fs::write(path, shortened)?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_report_counts_actual_admissions_replies_and_local_drops() -> Result<()> {
    timeout(Duration::from_secs(30), async {
        for h3 in [false, true] {
            let fixture = Fixture::for_transport(h3, 8)?;
            server_for_target_error(&fixture)?;
            let dir = fixture.directory.path();
            let ready = if h3 { SERVER_READY } else { H2_SERVER_READY };
            let (mut server, address, _silent) = start_test_server(dir, ready, !h3).await?;
            fixture.client_config("client.yaml", address, true, Fault::None)?;
            let path = dir.join("client.yaml");
            let input = std::fs::read_to_string(&path)?;
            let yaml = input.replacen(
                &format!("  quiche_h3: {h3}"),
                "  auto_h3: true\n  max_concurrent_flows: 2\n  udp_policy: allow_reliable",
                1,
            );
            std::fs::write(&path, yaml)?;
            let (events, selection) = mpsc::unbounded_channel();
            let mut client = Cli::spawn(
                dir,
                "client",
                "client.yaml",
                if h3 {
                    &[
                        "--report",
                        "report.json",
                        "--diagnose-tcp",
                        "--ephemeral-ports",
                    ]
                } else {
                    &["--report", "report.json", "--diagnose-tcp"]
                },
                Some(events),
            )?;
            let proxy = client.ready(SOCKS_READY).await?;
            client.ready(HTTP_READY).await?;
            let target = TcpListener::bind("127.0.0.1:0").await?;
            // Keep TCP in one slot until UDP has used the other. A second UDP
            // target must hit the limit, independent of TCP cleanup after EOF.
            let (stream, status) = socks_connect(proxy, target.local_addr()?)
                .await
                .context("open report TCP flow")?;
            ensure!(status == 0, "report TCP flow rejected");
            let (control, socket) = socks_udp(proxy)
                .await
                .context("open report UDP association")?;
            let first = UdpSocket::bind("127.0.0.1:0").await?;
            let second = UdpSocket::bind("127.0.0.1:0").await?;
            let udp_addr = first.local_addr()?;
            socket.send(&packet(udp_addr, b"one")).await?;
            let mut buf = [0; 1600];
            let (n, peer) = first.recv_from(&mut buf).await?;
            ensure!(&buf[..n] == b"one");
            socket
                .send(&packet(second.local_addr()?, b"over budget"))
                .await?;
            if h3 {
                socket.send(&packet(udp_addr, &[0; 1201])).await?;
            }
            socket.send(&packet(udp_addr, b"two")).await?;
            let (n, source) = first.recv_from(&mut buf).await?;
            ensure!(source == peer && &buf[..n] == b"two");
            first.send_to(b"reply", source).await?;
            let n = socket.recv(&mut buf).await?;
            ensure!(&buf[..n] == packet(udp_addr, b"reply"));
            drop(control);
            tokio::try_join!(
                async { echo(target.accept().await?.0).await },
                exchange_payload(stream, b"private-report-payload")
            )
            .context("finish report TCP flow after UDP exchange")?;
            client.stop(if h3 { "-TERM" } else { "-INT" }).await?;
            let output = dir.join("report.json");
            let text = std::fs::read_to_string(&output)?;
            for value in [
                fixture.secret.expose_secret(),
                &fixture.pin,
                "local-test-user",
                "127.0.0.1",
                "localhost",
                "client.yaml",
                "private-report-payload",
                "ca.pem",
            ] {
                ensure!(
                    !text.contains(value),
                    "private field appeared in the report"
                );
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                ensure!(output.metadata()?.permissions().mode() & 0o077 == 0);
            }
            let report: serde_json::Value = serde_json::from_str(&text)?;
            let tcp = &report["tcp"];
            let udp = &report["udp"];
            ensure!(
                report["schema"] == 1
                    && report["configured"]["application_dns_path"] == "unverified"
            );
            ensure!(tcp["last_admitted_carrier"] == if h3 { "h3" } else { "h2" });
            // The package upgrade check uses this fixed label even for peers
            // that predate JSON reports. Check it against actual admission.
            drop(client);
            let carrier = tcp["last_admitted_carrier"]
                .as_str()
                .context("no admitted TCP carrier")?;
            check_tcp_steps(
                selection,
                &[carrier],
                &[("socks5/1", if h3 { H3_STEPS } else { FALLBACK_STEPS })],
            )?;
            ensure!(tcp["flows_with_reply"] == 1 && tcp["open_failures"] == 0);
            let socks = &report["local"]["socks_tcp"];
            ensure!(socks["requests"] == 1 && socks["newest_replied_request"] == 1);
            ensure!(socks["newest_admitted_path"] == if h3 { "h3_connect" } else { "h2_fallback" });
            ensure!(socks["newest_failure_path"].is_null());
            ensure!(socks["flows_with_reply"] == 1 && socks["open_failures"] == 0);
            ensure!(report["local"]["http_tcp"]["requests"] == 0);
            ensure!(tcp["idle_timeouts"] == 0);
            ensure!(udp["last_session_carrier"] == if h3 { "h3_native" } else { "h2_reliable" });
            ensure!(udp["received"] == if h3 { 4 } else { 3 });
            ensure!(udp["session_limit"] == 1 && udp["queued"] == 2);
            ensure!(udp["oversize"] == u64::from(h3));
            ensure!(
                udp["queue_full"] == 0
                    && udp["ingress_queue_full"] == 0
                    && udp["ingress_bytes_full"] == 0
                    && udp["ingress_slots_full"] == 0
                    && udp["session_queue_full"] == 0
            );
            ensure!(udp["target_replies"] == 1 && udp["delivered_to_socket"] == 1);
            let events = &report["activity"];
            ensure!(events["tcp_failed"].is_null() && events["udp_failed"].is_null());
            ensure!(events["tcp_first_reply"]["age_ms"].is_number());
            ensure!(events["udp_first_reply"]["age_ms"].is_number());
            let delivery = &events["udp_first_delivery"];
            ensure!(delivery["age_ms"].is_number());
            ensure!(
                delivery["sequence"].as_u64().context("delivery sequence")?
                    > events["udp_first_reply"]["sequence"]
                        .as_u64()
                        .context("target sequence")?
            );
            ensure!(events["h3_unavailable"].is_null() == h3);
            ensure!(events["h3_cooldown_skip"].is_null() == h3);
            let datagrams = &report["h3_datagrams"];
            ensure!(datagrams["finished_traffic"] == h3);
            ensure!(datagrams["datagrams_sent"] == if h3 { 2 } else { 0 });
            ensure!(datagrams["datagrams_received"] == u64::from(h3));
            ensure!(datagrams["datagrams_unread"] == 0 && datagrams["datagrams_evicted"] == 0);
            ensure!(
                datagrams["inbound_datagram_drops"] == 0
                    && datagrams["outbound_datagram_drops"] == 0
            );
            ensure!(udp["last_first_reply_ms"].is_number());
            if !h3 {
                ensure!(report["automatic_selection"]["h3_unavailable"] == 1);
                ensure!(report["automatic_selection"]["h3_cooldown_skips"] == 1);
            } else {
                // The automatic route is available, but the target refuses.
                // Use a fresh client to check the initial H3 handshake.
                let unused = tokio::net::TcpSocket::new_v4()?;
                unused.bind("127.0.0.1:0".parse()?)?;
                let (events, trace) = mpsc::unbounded_channel();
                let mut rejected = Cli::spawn(
                    dir,
                    "client",
                    "client.yaml",
                    &["--diagnose-tcp"],
                    Some(events),
                )?;
                let proxy = rejected.ready(SOCKS_READY).await?;
                rejected.ready(HTTP_READY).await?;
                let (_, code) = socks_connect(proxy, unused.local_addr()?).await?;
                ensure!(code != 0);
                rejected.stop("-INT").await?;
                drop(rejected);
                check_tcp_steps(
                    trace,
                    &["h3"],
                    &[(
                        "socks5/1",
                        &[
                            "h3_pool",
                            "h3_connect",
                            "h3_authentication",
                            "target_admission",
                            "target_connect",
                            "local_refusal",
                        ],
                    )],
                )?;
            }
            server.stop("-INT").await?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("client report test timed out")?
}

#[test]
fn udp_target_admission_timeout_reaches_the_cli_report() -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()?
        .block_on(async {
            timeout(Duration::from_secs(20), async {
                for h3 in [false, true] {
                    check_udp_target_timeout(h3).await?;
                }
                Ok::<_, anyhow::Error>(())
            })
            .await
            .context("UDP admission report timed out")?
        })
}

async fn check_udp_target_timeout(h3: bool) -> Result<()> {
    let fixture = Fixture::for_transport(h3, 4)?;
    let mut config = selection::server_config(&fixture)?;
    config.metrics = Some(maverick_core::config::MetricsConfig {
        enabled: true,
        listen: "127.0.0.1:0".parse()?,
    });
    config.advanced.tcp_connect_timeout_ms = 10_000;
    config.advanced.handshake_timeout_ms = 10_000;
    let server = maverick_server::start_server(config).await?;
    let metrics = server.metrics_addr.context("missing metrics listener")?;
    let dir = fixture.directory.path();
    fixture.client_config("client.yaml", server.local_addr, true, Fault::None)?;
    let file = dir.join("client.yaml");
    let yaml = std::fs::read_to_string(&file)?
        .replacen(
            "advanced:\n",
            "advanced:\n  udp_policy: allow_reliable\n",
            1,
        )
        .replacen("connect_timeout_ms: 5000", "connect_timeout_ms: 1500", 1);
    std::fs::write(file, yaml)?;
    let (send, mut events) = mpsc::unbounded_channel();
    let mut client = Cli::spawn(
        dir,
        "client",
        "client.yaml",
        &["--report", "report.json", "--diagnose-udp"],
        Some(send),
    )?;
    let socks = client.ready(SOCKS_READY).await?;
    client.ready(HTTP_READY).await?;
    let (control, local) = socks_udp(socks).await?;
    let target = UdpSocket::bind("127.0.0.1:0").await?;

    // Keep only this test server's localhost resolver pending. The independent
    // CLI must reach target admission before its own setup budget runs out.
    let (release, released) = std::sync::mpsc::channel::<()>();
    let (entered, blocked) = tokio::sync::oneshot::channel();
    let worker = tokio::task::spawn_blocking(move || {
        let _ = entered.send(());
        let _ = released.recv();
    });
    blocked.await?;
    let mut wire = vec![0, 0, 0, 3, 9];
    wire.extend_from_slice(b"localhost");
    wire.extend_from_slice(&target.local_addr()?.port().to_be_bytes());
    wire.push(7);
    ensure!(local.send(&wire).await? == wire.len());
    let carrier = if h3 { "h3_native" } else { "h2_reliable" };
    for stage in ["opening", "open_failed"] {
        let expected =
            format!("1 stage={stage} allowed={carrier} carrier=unknown target_reply=not_observed");
        ensure!(
            udp_diagnostics::next_event(&mut events).await? == expected,
            "unexpected UDP {carrier} {stage} diagnostic"
        );
        if stage == "opening" {
            timeout(Duration::from_secs(3), async {
                while soak::metrics(metrics).await?["active_flows"] != 1 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Ok::<_, anyhow::Error>(())
            })
            .await
            .context("server did not receive authenticated UDP target open")??;
        }
    }
    // Cancellation must release the pending target while the CLI and
    // control socket are still open and the resolver is still blocked.
    soak::wait_for_flows(metrics).await?;
    drop(control);
    client.stop("-INT").await?;
    soak::wait_for_drained(metrics, true).await?;
    drop(release);
    worker.await?;
    ensure!(
        matches!(target.try_recv(&mut [0; 1]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("report.json"))?)?;
    let udp = &report["udp"];
    ensure!(udp["last_failure"] == "target_timeout" && udp["open_failures"] == 1);
    ensure!(udp["received"] == 1 && udp["queued"] == 0 && udp["target_replies"] == 0);
    ensure!(udp["h2_reliable_admitted"] == 0 && udp["h3_native_admitted"] == 0);
    ensure!(udp.get("last_session_carrier") == Some(&serde_json::Value::Null));
    ensure!(report["activity"]["udp_failed"]["sequence"].is_number());
    ensure!(report["activity"].get("udp_admitted") == Some(&serde_json::Value::Null));
    server.shutdown().await
}

#[tokio::test]
async fn h2_udp_startup_burst_uses_bounded_space_before_admission() -> Result<()> {
    timeout(Duration::from_secs(12), async {
        let fixture = Fixture::for_transport(false, 4)?;
        let server = maverick_server::start_server(selection::server_config(&fixture)?).await?;
        let gate = TcpListener::bind("127.0.0.1:0").await?;
        let mut config = selection::client_config(&fixture, gate.local_addr()?, Fault::None, 0)?;
        config.advanced.auto_h3 = false;
        config.advanced.udp_policy = Some(maverick_core::config::UdpPolicy::AllowReliable);
        let client = maverick_client::start_client(config).await?;
        let (control, app) = socks_udp(client.local_addr).await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let addr = target.local_addr()?;

        // Hold the actual TLS exchange until the client has handled the burst.
        // No timing assumption about the speed of the handshake on this host.
        for seq in 0..65u8 {
            app.send(&packet(addr, &[seq])).await?;
            while client.connection_snapshot().socks_udp.received <= u64::from(seq) {
                tokio::task::yield_now().await;
            }
        }
        let before = client.connection_snapshot().socks_udp;
        ensure!(before.received == 65 && before.queued == 0);
        ensure!(
            before.ingress_queue_full == 1,
            "ingress drops: {}",
            before.ingress_queue_full
        );
        ensure!(before.queue_full == 1 && before.session_queue_full == 0);
        ensure!(before.ingress_slots_full == 1 && before.ingress_bytes_full == 0);

        let (mut downstream, _) = gate.accept().await?;
        let mut upstream = TcpStream::connect(server.local_addr).await?;
        let forward = tokio::io::copy_bidirectional(&mut downstream, &mut upstream);
        let verify = async {
            loop {
                let observed = client.connection_snapshot().socks_udp;
                ensure!(
                    observed.session_queue_full == 0,
                    "session drops: {}",
                    observed.session_queue_full
                );
                if observed.queued == 64 {
                    break;
                }
                tokio::task::yield_now().await;
            }
            let mut buf = [0; 16];
            for seq in 0..64u8 {
                let (n, source) = target.recv_from(&mut buf).await?;
                ensure!(buf[..n] == [seq], "startup burst changed or reordered");
                if seq == 63 {
                    target.send_to(b"ok", source).await?;
                }
            }
            let n = app.recv(&mut buf).await?;
            ensure!(buf[..n] == packet(addr, b"ok"));
            let after = client.connection_snapshot().socks_udp;
            ensure!(after.queued == 64 && after.ingress_queue_full == 1);
            ensure!(after.session_queue_full == 0 && after.queue_full == 1);
            drop(control);
            Ok::<_, anyhow::Error>(())
        };
        tokio::select! {
            result = forward => bail!("H2 test relay stopped early: {result:?}"),
            result = verify => result?,
        }
        client.shutdown().await?;
        server.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("H2 UDP startup burst timed out")?
}

#[tokio::test]
async fn local_idle_expiry_is_counted_after_admission() -> Result<()> {
    timeout(Duration::from_secs(12), async {
        let fixture = Fixture::for_transport(false, 4)?;
        fixture.server_config(true)?;
        let dir = fixture.directory.path();
        let mut server = Cli::start(dir, "server", "server.yaml")?;
        let address = server.ready(H2_SERVER_READY).await?;
        fixture.client_config("client.yaml", address, true, Fault::None)?;
        let path = dir.join("client.yaml");
        let yaml = std::fs::read_to_string(&path)?
            .replace("idle_timeout_secs: 10", "idle_timeout_secs: 1");
        std::fs::write(path, yaml)?;
        let mut client = Cli::spawn(
            dir,
            "client",
            "client.yaml",
            &["--report", "stats.json"],
            None,
        )?;
        let socks = client.ready(SOCKS_READY).await?;
        client.ready(HTTP_READY).await?;
        let destination = TcpListener::bind("127.0.0.1:0").await?;
        let (mut app, status) = socks_connect(socks, destination.local_addr()?).await?;
        ensure!(status == 0);
        let (_peer, _) = destination.accept().await?;
        ensure!(app.read(&mut [0]).await? == 0);
        client.stop("-TERM").await?;
        let stats: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("stats.json"))?)?;
        let tcp = &stats["tcp"];
        ensure!(tcp["h2_admitted"] == 1 && tcp["idle_timeouts"] == 1);
        let ends = &tcp["relay_ends"];
        ensure!(
            ends["idle_timeouts"] == 1
                && ends["interrupted"] == 0
                && ends["reset"] == 0
                && ends["cancelled"] == 0
                && ends["failures_after_reply"] == 0
        );
        ensure!(stats["local"]["socks_tcp"]["relay_ends"] == *ends);
        ensure!(stats["local"]["socks_tcp"]["newest_interrupted_request"] == 0);
        ensure!(stats["local"]["socks_tcp"]["latest_request_state"] == "idle_timeout");
        ensure!(stats["local"]["socks_tcp"]["newest_replied_request"] == 0);
        ensure!(
            tcp["flows_with_reply"] == 0
                && tcp["open_failures"] == 0
                && tcp["last_failure"].is_null()
        );
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("local idle report timed out")?
}

pub(super) fn control_client(dir: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(tested_cli());
    command
        .current_dir(dir)
        .kill_on_drop(true)
        .args(["client", "-c", "client.yaml", "--control-stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    command
}

pub(super) async fn read_control(
    lines: &mut tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
    fixture: &Fixture,
) -> Result<serde_json::Value> {
    let line = lines.next_line().await?.context("missing client status")?;
    for private in [
        fixture.secret.expose_secret(),
        &fixture.pin,
        "client.yaml",
        "local-test-user",
        "localhost",
        "not-in-a-report",
    ] {
        ensure!(
            !line.contains(private),
            "controller included private values"
        );
    }
    let status: serde_json::Value = serde_json::from_str(&line)?;
    ensure!(status["interface"] == 1);
    let report = status["report"].to_string();
    ensure!(!report.contains("127.0.0.1") && !report.contains("listeners"));
    Ok(status)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn control_stdio_reports_observations_and_releases_on_eof() -> Result<()> {
    use tokio::io::AsyncBufReadExt;
    timeout(Duration::from_secs(25), async {
        for h3 in [false, true] {
            let fixture = Fixture::for_transport(h3, 8)?;
            server_for_target_error(&fixture)?;
            let dir = fixture.directory.path();
            let mut server = Cli::start(dir, "server", "server.yaml")?;
            let addr = server
                .ready(if h3 { SERVER_READY } else { H2_SERVER_READY })
                .await?;
            fixture.client_config("client.yaml", addr, true, Fault::None)?;
            let mut child = control_client(dir)
                .stderr(Stdio::piped())
                .env("RUST_LOG", "trace")
                .spawn()?;
            let mut tx = child.stdin.take().unwrap();
            let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
            let first = read_control(&mut lines, &fixture).await?;
            ensure!(first["state"] == "listening");
            let socks: SocketAddr = serde_json::from_value(first["listeners"]["socks"].clone())?;
            let http: SocketAddr = serde_json::from_value(first["listeners"]["http"].clone())?;
            ensure!(first["report"]["activity"]["tcp_requested"].is_null());
            ensure!(first["report"]["tcp"]["last_admitted_carrier"].is_null());
            let mut wrong = TcpStream::connect(socks).await?;
            wrong.write_all(b"GE").await?;
            // The parser sends the rejection before the caller records it.
            // EOF also proves the listener did not append a second reply.
            let mut rejected_method = [0; 2];
            wrong.read_exact(&mut rejected_method).await?;
            ensure!(rejected_method == [5, 0xff]);
            ensure!(wrong.read(&mut [0]).await? == 0);
            tx.write_all(b"\n").await?;
            let refused = read_control(&mut lines, &fixture).await?;
            ensure!(refused["report"]["local"]["socks_accepted"] == 1);
            ensure!(refused["report"]["local"]["last_failure"] == "socks_request");
            ensure!(refused["report"]["tcp"]["requests"] == 0);
            ensure!(refused["report"]["local"]["socks_tcp"]["requests"] == 0);
            ensure!(refused["report"]["local"]["socks_tcp"]["handshake_recovery_pending"] == true);
            ensure!(refused["report"]["local"]["socks_tcp"]["latest_request_state"].is_null());
            ensure!(refused["report"]["activity"]["tcp_requested"].is_null());
            // Reserve a non-listening port for a real, failed TCP open.
            let unused = tokio::net::TcpSocket::new_v4()?;
            unused.bind("127.0.0.1:0".parse()?)?;
            ensure!(socks_connect(socks, unused.local_addr()?).await?.1 != 0);
            tx.write_all(b"\n").await?;
            let failed = read_control(&mut lines, &fixture).await?;
            let failure = failed["report"]["activity"]["tcp_failed"]["sequence"]
                .as_u64()
                .context("missing failure")?;
            ensure!(failed["report"]["tcp"]["last_failure"] == "target_connect");
            let rejected = &failed["report"]["local"]["socks_tcp"];
            ensure!(rejected["requests"] == 1 && rejected["open_failures"] == 1);
            ensure!(rejected["newest_failed_request"] == 1);
            ensure!(rejected["unresolved_failure_request"] == 1);
            ensure!(rejected["newest_failure_reason"] == "target_connect");
            ensure!(rejected["latest_request_state"] == "open_failed");
            ensure!(failed["report"]["local"]["http_tcp"]["requests"] == 0);

            // The local sockets predate the next status sample. Closing
            // them later must not turn a separate CONNECT into a failure.
            let mut quiet_socks = TcpStream::connect(socks).await?;
            let mut quiet_http = TcpStream::connect(http).await?;
            loop {
                tx.write_all(b"\n").await?;
                let status = read_control(&mut lines, &fixture).await?;
                let local = &status["report"]["local"];
                if local["http_accepted"] == 1 && local["socks_accepted"] == 3 {
                    ensure!(local["socks_invalid"] == 1 && local["http_invalid"] == 0);
                    ensure!(local["http_tcp"]["requests"] == 0);
                    break;
                }
            }

            let target = TcpListener::bind("127.0.0.1:0").await?;
            let mut stream = http_connect(http, target.local_addr()?).await?;
            let mut peer = target.accept().await?.0;
            stream.write_u8(1).await?;
            ensure!(peer.read_u8().await? == 1);
            tx.write_all(b"\n").await?;
            let active = read_control(&mut lines, &fixture).await?;
            ensure!(active["report"]["activity"]["tcp_first_reply"].is_null());
            ensure!(active["report"]["tcp"]["active_relays"] == 1);
            for socket in [&mut quiet_socks, &mut quiet_http] {
                socket.shutdown().await?;
                socket.read_to_end(&mut Vec::new()).await?;
            }
            tx.write_all(b"\n").await?;
            let closed = read_control(&mut lines, &fixture).await?;
            let local = &closed["report"]["local"];
            ensure!(local["http_invalid"] == 1 && local["socks_invalid"] == 2);
            let mut expected = active["report"]["local"]["http_tcp"].clone();
            ensure!(expected["handshake_recovery_pending"] == false);
            expected["handshake_recovery_pending"] = true.into();
            ensure!(local["http_tcp"] == expected);
            ensure!(&local["socks_tcp"] == rejected);
            ensure!(closed["report"]["tcp"]["requests"] == 2);
            let connected = &active["report"]["local"]["http_tcp"];
            ensure!(connected["requests"] == 1 && connected["admitted"] == 1);
            ensure!(connected["latest_request_state"] == "admitted");
            ensure!(connected["active_relays"] == 1 && connected["newest_admitted_request"] == 1);
            ensure!(connected["newest_replied_request"] == 0);
            ensure!(connected["relay_ends"]["graceful"] == 0);
            tokio::try_join!(echo(peer), exchange_payload(stream, b"not-in-a-report"))?;
            // Local EOF can precede the final protocol status. Observe the
            // completed relay before stopping the client.
            let success = loop {
                tx.write_all(b"\n").await?;
                let status = read_control(&mut lines, &fixture).await?;
                if status["report"]["tcp"]["active_relays"] == 0 {
                    break status;
                }
            };
            let now = &success["report"]["activity"];
            ensure!(success["report"]["local"]["http_accepted"] == 2);
            ensure!(success["report"]["tcp"]["requests"] == 2);
            let answered = &success["report"]["local"]["http_tcp"];
            let ends = &answered["relay_ends"];
            ensure!(ends["graceful"] == 1 && ends["failures_after_reply"] == 0);
            ensure!(success["report"]["tcp"]["relay_ends"] == *ends);
            ensure!(now["tcp_reset"].is_null() && now["tcp_interrupted"].is_null());
            ensure!(answered["newest_replied_request"] == 1 && answered["flows_with_reply"] == 1);
            ensure!(answered["unresolved_failure_request"] == 0);
            ensure!(answered["latest_request_state"] == "graceful");
            ensure!(answered["newest_local_write_error_request"] == 0);
            // This request predates the malformed HTTP handshake.
            ensure!(answered["handshake_recovery_pending"] == true);
            ensure!(answered["open_failures"] == 0 && answered["newest_failure_reason"].is_null());
            ensure!(&success["report"]["local"]["socks_tcp"] == rejected);
            ensure!(now["tcp_failed"]["sequence"] == failure);
            let admission = now["tcp_admitted"]["sequence"]
                .as_u64()
                .context("missing admission")?;
            let reply = now["tcp_first_reply"]["sequence"]
                .as_u64()
                .context("missing first reply")?;
            ensure!(failure < admission && admission < reply);
            ensure!(now["tcp_first_reply"]["age_ms"].is_number());
            ensure!(
                success["report"]["tcp"]["last_admitted_carrier"] == if h3 { "h3" } else { "h2" }
            );
            // A clean EOF with no payload also ends a request. It cannot
            // establish a recovery, even when an older request has replied.
            let mut empty = http_connect(http, target.local_addr()?).await?;
            let mut empty_peer = target.accept().await?.0;
            empty.shutdown().await?;
            ensure!(empty_peer.read(&mut [0]).await? == 0);
            empty_peer.shutdown().await?;
            ensure!(empty.read(&mut [0]).await? == 0);
            loop {
                tx.write_all(b"\n").await?;
                let status = read_control(&mut lines, &fixture).await?;
                let http = &status["report"]["local"]["http_tcp"];
                if http["active_relays"] == 0 {
                    ensure!(http["requests"] == 2 && http["newest_replied_request"] == 1);
                    ensure!(http["latest_request_state"] == "graceful");
                    ensure!(http["handshake_recovery_pending"] == true);
                    break;
                }
            }
            let stream = http_connect(http, target.local_addr()?).await?;
            let peer = target.accept().await?.0;
            tokio::try_join!(echo(peer), exchange_payload(stream, b"recovered"))?;
            drop(tx);
            let end = read_control(&mut lines, &fixture).await?;
            ensure!(end["state"] == "stopped" && end["report"]["tcp"]["active_relays"] == 0);
            ensure!(end["report"]["tcp"]["flows_with_reply"] == 2);
            ensure!(end["report"]["local"]["http_tcp"]["active_relays"] == 0);
            ensure!(end["report"]["local"]["http_tcp"]["newest_replied_request"] == 3);
            ensure!(end["report"]["local"]["http_tcp"]["handshake_recovery_pending"] == false);
            ensure!(&end["report"]["local"]["socks_tcp"] == rejected);
            ensure!(child.wait().await?.success());
            ensure!(lines.next_line().await?.is_none());
            let mut err = Vec::new();
            child.stderr.take().unwrap().read_to_end(&mut err).await?;
            ensure!(err.is_empty(), "controller emitted a raw diagnostic");
            let _a = TcpListener::bind(socks).await?;
            let _b = TcpListener::bind(http).await?;
            server.stop("-TERM").await?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("local control lifecycle timed out")?
}

#[tokio::test]
async fn control_stdio_rejects_invalid_private_input_without_logging_it() -> Result<()> {
    let dir = tempfile::tempdir()?;
    private_file(
        dir.path(),
        "private-name.yaml",
        "not-in-a-report: malformed",
    )?;
    let out = tokio::process::Command::new(tested_cli())
        .kill_on_drop(true)
        .current_dir(dir.path())
        .args(["client", "-c", "private-name.yaml", "--control-stdio"])
        .output()
        .await?;
    ensure!(!out.status.success());
    let line: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    ensure!(line["state"] == "error" && line["reason"] == "config");
    for raw in [out.stdout, out.stderr] {
        let text = String::from_utf8(raw)?;
        ensure!(!text.contains("private-name") && !text.contains("not-in-a-report"));
    }
    Ok(())
}
