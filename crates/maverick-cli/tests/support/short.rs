use super::*;

// Isolate a first stream, a reused connection, a transfer after a bulk
// upload and traffic after an idle interval. File preparation and the
// content readback stay outside the transfer clock, as in file_transfer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual short transfers with a single verified CLI pair"]
async fn short_transfers() -> Result<()> {
    timeout(Duration::from_secs(120), measure_short_transfers())
        .await
        .context("short transfers exceeded budget")?
}

async fn measure_short_transfers() -> Result<()> {
    let configured = routes()?;
    let [Some(route)] = configured.as_slice() else {
        bail!("select one proxy route");
    };
    let value = |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.into());
    let kib: usize = value("MAVERICK_SHORT_KIB", "65536").parse()?;
    ensure!(
        (4..=262144).contains(&kib) && kib.is_power_of_two(),
        "expected a power of two from 4 to 262144 KiB"
    );
    let n = kib * 1024;
    let mode = value("MAVERICK_SHORT_KIND", "download");
    let (upload, file) = match mode.as_str() {
        "download" => (false, false),
        "upload" => (true, false),
        "file-download" => (false, true),
        "file-upload" => (true, true),
        _ => bail!("expected download, upload, file-download or file-upload"),
    };
    let idle: u64 = value("MAVERICK_SHORT_IDLE_MS", "500").parse()?;
    ensure!(idle <= 8000, "maximum idle interval is 8000 ms");
    // The H3 client retires after 1 s idle with this fixture. The
    // server allows 2 s. Keep samples clear of both transitions.
    let reconnect = route.uses_h3() && idle >= 2500;
    ensure!(
        !route.uses_h3() || idle <= 500 || reconnect,
        "use up to 500 ms for H3 reuse or at least 2500 ms for reconnection"
    );
    let report: bool = value("MAVERICK_SHORT_REPORT", "true").parse()?;
    let reliable: bool = value("MAVERICK_SHORT_UDP", "true").parse()?;
    let source = file.then(|| file_source(n as u64)).transpose()?;
    let route = *route;
    let fixture = Fixture::for_transport(route.uses_h3(), 16)?;
    let exe = tested_cli();
    let pause = Duration::from_millis(idle);
    tokio::time::sleep(pause).await;
    let start = Instant::now();
    let mut p = soak::start_programs(
        &fixture,
        route,
        report,
        reliable,
        None,
        Command::new(&exe),
        Command::new(&exe),
    )
    .await?;
    let launch_ms = start.elapsed().as_secs_f64() * 1000.;
    let mut work = 0;
    let repeats = (64 * MIB / n).clamp(3, 32);
    for phase in ["first", "reuse", "primed", "resume"] {
        if phase == "primed" {
            // The 1 MiB upload threshold applies to admitted direct H2.
            // A warm-up cannot guarantee that the server granted the increase.
            exchange(socks_pair(p.socks).await?, 2 * MIB, 0, 0).await?;
            work += 1;
        } else if phase == "resume" {
            tokio::time::sleep(pause).await;
            if reconnect {
                let state = soak::metrics(p.metrics).await?;
                ensure!(
                    state["active_connections"] == 0 && state["active_flows"] == 0,
                    "H3 fixture did not drain before reconnection"
                );
            }
        }
        let count = if phase == "primed" { repeats } else { 1 };
        let mut samples = Vec::with_capacity(count);
        let ids = [p.client.child.id(), p.server.child.id(), std::process::id()];
        let before = soak::process_clocks(ids)?;
        for _ in 0..count {
            let opened = Instant::now();
            let (a, b) = socks_pair(p.socks).await?;
            let setup_ms = opened.elapsed().as_secs_f64() * 1000.;
            let (seconds, io) = if let Some(source) = &source {
                let (receiver, sender) = if upload { (b, a) } else { (a, b) };
                copy_file(receiver, sender, source, n as u64).await?
            } else {
                let (up, down) = if upload { (n, 0) } else { (0, n) };
                (
                    exchange((a, b), up, down, 0).await?,
                    serde_json::Value::Null,
                )
            };
            samples.push(json!({"setup_ms":setup_ms,"transfer_ms":seconds*1000.,
                "total_ms":setup_ms+seconds*1000.,"io":io}));
        }
        let after = soak::process_clocks(ids)?;
        let cpu_ms = std::array::from_fn::<_, 3, _>(|i| 1000. * (after[i].total - before[i].total));
        work += count;
        println!(
            "short_transfer {}",
            json!({"phase":phase,"route":route.label(),"kind":mode,
            "kib":kib,"idle_ms":idle,"reconnect_after_idle":reconnect,"report":report,"reliable":reliable,"launch_ms":launch_ms,
            "samples":samples,"batch_cpu_ms":cpu_ms,
            "cpu_ms":([0,1,2].map(|i|after[i].elapsed_ms(before[i])))})
        );
    }
    let state = soak::metrics(p.metrics).await?;
    ensure!(
        state["tcp_flows"] == work
            && state["active_connections"] == 1
            && state["h3_packet_queue_drops"] == 0,
        "unexpected short transfer delivery, connection count or queue drops"
    );
    p.client.stop("-INT").await?;
    soak::wait_for_drained(p.metrics, true).await?;
    if report {
        let stats: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fixture.directory.path().join("stats.json"))?)?;
        let carrier = if route.uses_h3() {
            "h3_admitted"
        } else {
            "h2_admitted"
        };
        ensure!(stats["tcp"][carrier] == work && stats["tcp"]["open_failures"] == 0);
        if route.uses_h3() {
            let expected = if reconnect { 2 } else { 1 };
            ensure!(
                stats["h3_pool"]["connections_created"] == expected
                    && stats["h3_pool"]["streams_reused"] == work - expected,
                "unexpected connection count or reuse after idle"
            );
        }
    }
    Ok(())
}
