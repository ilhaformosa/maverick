//! A fresh automatic client meets an H2-only peer. The silent UDP socket
//! protects the peer's port through the cold probe, mixed work and recovery.
use super::*;
use serde_json::Value;

pub(super) async fn measure(
    exe: &std::ffi::OsStr,
    workers: super::Workers,
) -> anyhow::Result<serde_json::Value> {
    ensure!(
        Path::new(exe).is_absolute()
            && std::env::var_os("TOKIO_WORKER_THREADS").is_none()
            && matches!(workers, [None | Some(2), None]),
        "expected the automatic client control and an unmodified server"
    );
    let mut stage = "setup";
    let result = timeout(Duration::from_secs(20), async {
        let fixture = Fixture::for_transport(false, 64)?;
        let dir = fixture.directory.path();
        fixture.server_config_with_metrics(true)?;
        // Like start_test_server, but never substitute the driver's built-in CLI.
        let ((mut server, address), silent) = port_guard::with_port_guard(
            async || {
                let mut server = Cli::spawn_binary(exe, dir, "server", "server.yaml", &[], None)?;
                let addr = server.ready(H2_SERVER_READY).await?;
                Ok(((server, addr), addr))
            },
            UdpSocket::bind,
            async |(mut server, _)| server.stop("-TERM").await,
        )
        .await?;
        let metrics = server.ready(METRICS_READY).await?;
        fixture.client_config("client.yaml", address, true, Fault::None)?;
        let path = dir.join("client.yaml");
        let text = std::fs::read_to_string(&path)?;
        ensure!(text.matches("  quiche_h3: false\n").count() == 1);
        // Keep the private fixture CA, certificate pin and channel binding.
        std::fs::write(
            path,
            text.replacen(
                "  quiche_h3: false\n",
                "  auto_h3: true\n  udp_policy: allow_reliable\n",
                1,
            ),
        )?;
        let mut client = Cli::spawn_command(
            program(exe, workers[0]),
            dir,
            "client",
            "client.yaml",
            &["--report", "stats.json"],
            None,
        )?;
        let socks = client.ready(SOCKS_READY).await?;
        client.ready(HTTP_READY).await?;

        stage = "initial probe and cold echo";
        let issued = Instant::now();
        let (cold, probe_us) =
            tokio::try_join!(efficiency::observed_echo(socks, 1, issued), async {
                let mut packet = [0; 2048];
                let (size, peer) = silent.recv_from(&mut packet).await?;
                ensure!(peer.ip().is_loopback() && size >= 1200 && packet[0] & 0x80 != 0);
                Ok::<_, anyhow::Error>(window::us(Instant::now(), issued))
            })?;
        let at = |time| window::us(time, issued);
        let cold = json!({"probe_observed_us":probe_us, "events_us":cold.events.map(at),
            "local_setup_us":cold.setup.map(at), "app_us":cold.app.map(at),
            "target_us":cold.target.map(at)});

        stage = "idle duplex probes";
        let idle = short_requests("auto-h2", socks, None).await?;
        let tls = identity()?;
        let ids = [std::process::id(), server.child.id(), client.child.id()];
        let mut controls = Vec::new();
        let proxies = [(socks, None)];
        let (tx, rx) = tokio::sync::oneshot::channel::<Instant>();
        let host = delivery::Host::sample();
        stage = "busy duplex and numbered UDP";
        // As in role_four, include setup and the tail, but exclude recovery.
        let before = soak::process_clocks(ids)?;
        let measured = Instant::now();
        let ((mut sample, _, start, end), loaded) = tokio::try_join!(
            window::run(&proxies, &mut controls, false, Plan::STANDARD, None, tx),
            async {
                let due = rx.await.context("missing load clock")? + Duration::from_millis(150);
                tokio::time::sleep_until(due.into()).await;
                short_requests("auto-h2", socks, Some(due)).await
            }
        )?;
        let elapsed = measured.elapsed().as_micros();
        let after = soak::process_clocks(ids)?;
        let cpu = [0, 1, 2].map(|i| after[i].elapsed_ms(before[i]));
        let row = &sample["samples"][0];
        let bytes = row["upload_bytes"].as_u64().context("no upload")?
            + row["download_bytes"].as_u64().context("no download")?;
        ensure!(bytes > 0);
        let gib = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let [driver_ms, server_ms, client_ms] =
            [0, 1, 2].map(|i| (after[i].total - before[i].total) * 1000.0 / gib);
        sample["host_delta"] = host.delta(delivery::Host::sample());
        sample["route"] = json!("auto");
        sample["listener"] = json!("h2");
        sample["workers"] = json!(workers);
        sample["cold"] = cold;
        sample["idle_p95_ms"] = json!(idle.p95_ms);
        sample["short"] = delivery::short_progress(&loaded.times, start, end, false)?;
        sample["verified_bulk_bytes"] = json!(bytes);
        sample["work_cpu_ms"] = json!({"driver":cpu[0], "server":cpu[1], "client":cpu[2],
            "elapsed_us":elapsed});
        sample["cpu_ms_per_gib"] = json!({"driver":driver_ms, "server":server_ms,
            "client":client_ms, "pair":client_ms + server_ms});

        stage = "live sockets and fresh recovery";
        let client_drops = live_udp_drops(ids[2])?.map(SocketDrops::total);
        let server_drops = live_udp_drops(ids[1])?.map(SocketDrops::total);
        sample["socket_drops"] = json!({"client":client_drops, "server":server_drops});
        let recovery_start = Instant::now();
        ensure!(recovery_start >= end);
        sample["recovery_start_us"] = json!(window::us(recovery_start, start));
        sample["recovery"] = delivery::verify_recovery(socks, &tls).await?;
        drop(controls);
        stage = "drain and shutdown";
        soak::wait_for_flows(metrics).await?;
        client.stop("-INT").await?;
        soak::wait_for_drained(metrics, true).await?;
        let ended = soak::metrics(metrics).await?;
        server.stop("-INT").await?;
        drop(silent);

        stage = "transport and delivery evidence";
        let report: Value = serde_json::from_slice(&std::fs::read(dir.join("stats.json"))?)?;
        check(&mut sample, &report, &ended).inspect_err(|_| {
            eprintln!("auto_h2_rejected {sample}");
        })?;
        Ok::<_, anyhow::Error>(sample)
    })
    .await;
    match result {
        Ok(Ok(sample)) => Ok(sample),
        Ok(Err(_)) => bail!("automatic H2 control failed during {stage}"),
        Err(_) => bail!("automatic H2 control exceeded 20 seconds during {stage}"),
    }
}

fn check(sample: &mut Value, report: &Value, server: &Value) -> Result<()> {
    let tcp = &report["tcp"];
    let udp = &report["udp"];
    let auto = &report["automatic_selection"];
    let local = &report["local"];
    // One cold echo, two short series, one bulk stream and one fresh echo.
    // The first TCP request waits for H3. All other TCP and both UDP sessions
    // encounter the same cooldown. No H3 or legacy UDP traffic is allowed.
    let flows = 1 + 2 * SHORT + 1 + 1;
    sample["admissions"] = json!({
        "tcp_h2":tcp["h2_admitted"].as_u64(), "tcp_h3":tcp["h3_admitted"].as_u64(),
        "udp_h2":udp["h2_reliable_admitted"].as_u64(), "udp_h3":udp["h3_native_admitted"].as_u64(),
        "h3_unavailable":auto["h3_unavailable"].as_u64(),
        "cooldown_skips":auto["h3_cooldown_skips"].as_u64(),
        "server_tcp":server["tcp_flows"].as_u64(), "active_flows":server["active_flows"].as_u64(),
        "active_connections":server["active_connections"].as_u64(),
        "active_pre_auth":server["active_pre_auth"].as_u64()
    });
    ensure!(
        server["tcp_flows"] == flows
            && server["active_flows"] == 0
            && server["active_connections"] == 0
            && server["active_pre_auth"] == 0
            && tcp["h2_admitted"] == flows
            && tcp["flows_with_reply"] == flows
            && tcp["h3_admitted"] == 0
            && tcp["websocket_admitted"] == 0
            && udp["h2_reliable_admitted"] == 2
            && udp["h3_native_admitted"] == 0
            && udp["h2_legacy_admitted"] == 0
            && udp["open_failures"] == 0
            && auto["h3_unavailable"] == 1
            && auto["h3_cooldown_skips"] == flows + 1
            && auto["h3_udp_unsupported"] == 0
            && report["h3_pool"]["connections_created"] == 0
            && local["socks_tcp"]["newest_admitted_path"] == "h2_cooldown"
    );
    soak::check_relay_ends(report, flows)?;
    // Keep the fresh, verified UDP reply separate from all load counts.
    let count = |field: &str| {
        udp[field]
            .as_u64()
            .and_then(|n| n.checked_sub(1))
            .context("missing recovery handoff")
    };
    let row = &sample["samples"][0]["udp"];
    let counts = [
        row["sent_in_window"].as_u64().context("no UDP sends")?,
        count("received")?,
        count("queued")?,
        row["at_target"].as_u64().context("no uploads")?,
        row["target_sent"].as_u64().context("no echoes")?,
        count("target_replies")?,
        count("delivered_to_socket")?,
        row["replies"].as_u64().context("no replies")?,
    ];
    let ordered = counts.windows(2).all(|pair| pair[0] >= pair[1]);
    let complete = counts == [window::MESSAGES as u64; 8]
        && udp["queue_full"] == 0
        && udp["session_limit"] == 0
        && local["udp_receive_errors"] == 0
        && local["udp_send_errors"] == 0
        && local["udp_invalid"] == 0;
    sample["delivery"] = json!({"counts":{"sent":counts[0], "local_received":counts[1],
        "local_queued":counts[2], "at_target":counts[3], "target_sent":counts[4],
        "client_replies":counts[5], "local_delivered":counts[6], "at_app":counts[7]},
        "ordered":ordered, "complete":complete, "recovery_replies":1,
        "queue_full":udp["queue_full"].as_u64(), "session_limit":udp["session_limit"].as_u64(),
        "invalid":local["udp_invalid"].as_u64(), "receive_errors":local["udp_receive_errors"].as_u64(),
        "send_errors":local["udp_send_errors"].as_u64()});
    // Preserve lossy observations without substituting a cleaner run.
    ensure!(ordered && counts[0] == window::MESSAGES as u64);
    Ok(())
}
