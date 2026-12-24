use super::native_udp::{packet, socks_udp};
use super::*;
use tokio::net::UdpSocket;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_report_counts_actual_admissions_replies_and_local_drops() -> Result<()> {
    timeout(Duration::from_secs(30), async {
        for h3 in [false, true] {
            let fixture = Fixture::for_transport(h3, 8)?;
            fixture.server_config(true)?;
            let dir = fixture.directory.path();
            let ((mut server, address), _silent) = port_guard::with_port_guard(
                async || {
                    let mut server = Cli::start(dir, "server", "server.yaml")?;
                    let addr = server
                        .ready(if h3 { SERVER_READY } else { H2_SERVER_READY })
                        .await?;
                    Ok(((server, addr), addr))
                },
                async |address| {
                    if h3 {
                        Ok(None)
                    } else {
                        UdpSocket::bind(address).await.map(Some)
                    }
                },
                async |(mut server, _)| server.stop("-TERM").await,
            )
            .await?;
            fixture.client_config("client.yaml", address, true, Fault::None)?;
            let path = dir.join("client.yaml");
            let input = std::fs::read_to_string(&path)?;
            let yaml = input.replacen(
                &format!("  quiche_h3: {h3}"),
                "  auto_h3: true\n  max_concurrent_flows: 2\n  udp_policy: allow_reliable",
                1,
            );
            std::fs::write(&path, yaml)?;
            let (events, mut selection) = mpsc::unbounded_channel();
            let mut client = Cli::spawn(
                dir,
                "client",
                "client.yaml",
                &["--report", "report.json", "--diagnose-tcp"],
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
            let chosen = selection
                .try_recv()
                .context("missing automatic TCP selection")?;
            ensure!(tcp["last_admitted_carrier"] == chosen && selection.try_recv().is_err());
            ensure!(tcp["flows_with_reply"] == 1 && tcp["open_failures"] == 0);
            let socks = &report["local"]["socks_tcp"];
            ensure!(socks["requests"] == 1 && socks["newest_replied_request"] == 1);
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
            }
            server.stop("-INT").await?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("client report test timed out")?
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

async fn read_control(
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
            fixture.server_config(true)?;
            let dir = fixture.directory.path();
            // Leave room for the server's target error to cross the tunnel
            // even on hosts that silently drop traffic to a reserved port.
            let path = dir.join("server.yaml");
            let yaml = std::fs::read_to_string(&path)?
                .replace("  egress:", "  tcp_connect_timeout_ms: 500\n  egress:");
            std::fs::write(path, yaml)?;
            let mut server = Cli::start(dir, "server", "server.yaml")?;
            let addr = server
                .ready(if h3 { SERVER_READY } else { H2_SERVER_READY })
                .await?;
            fixture.client_config("client.yaml", addr, true, Fault::None)?;
            let mut child = tokio::process::Command::new(tested_cli())
                .current_dir(dir)
                .kill_on_drop(true)
                .args(["client", "-c", "client.yaml", "--control-stdio"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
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
            ensure!(wrong.read_u8().await? == 5);
            tx.write_all(b"\n").await?;
            let refused = read_control(&mut lines, &fixture).await?;
            ensure!(refused["report"]["local"]["socks_accepted"] == 1);
            ensure!(refused["report"]["local"]["last_failure"] == "socks_request");
            ensure!(refused["report"]["tcp"]["requests"] == 0);
            ensure!(refused["report"]["local"]["socks_tcp"]["requests"] == 0);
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
            ensure!(failed["report"]["local"]["http_tcp"]["requests"] == 0);
            let target = TcpListener::bind("127.0.0.1:0").await?;
            let mut stream = http_connect(http, target.local_addr()?).await?;
            let mut peer = target.accept().await?.0;
            stream.write_u8(1).await?;
            ensure!(peer.read_u8().await? == 1);
            tx.write_all(b"\n").await?;
            let active = read_control(&mut lines, &fixture).await?;
            ensure!(active["report"]["activity"]["tcp_first_reply"].is_null());
            ensure!(active["report"]["tcp"]["active_relays"] == 1);
            let connected = &active["report"]["local"]["http_tcp"];
            ensure!(connected["requests"] == 1 && connected["admitted"] == 1);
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
            ensure!(success["report"]["local"]["http_accepted"] == 1);
            ensure!(success["report"]["tcp"]["requests"] == 2);
            let answered = &success["report"]["local"]["http_tcp"];
            let ends = &answered["relay_ends"];
            ensure!(ends["graceful"] == 1 && ends["failures_after_reply"] == 0);
            ensure!(success["report"]["tcp"]["relay_ends"] == *ends);
            ensure!(now["tcp_reset"].is_null() && now["tcp_interrupted"].is_null());
            ensure!(answered["newest_replied_request"] == 1 && answered["flows_with_reply"] == 1);
            ensure!(answered["unresolved_failure_request"] == 0);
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
            drop(tx);
            let end = read_control(&mut lines, &fixture).await?;
            ensure!(end["state"] == "stopped" && end["report"]["tcp"]["active_relays"] == 0);
            ensure!(end["report"]["tcp"]["flows_with_reply"] == 1);
            ensure!(end["report"]["local"]["http_tcp"]["active_relays"] == 0);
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
