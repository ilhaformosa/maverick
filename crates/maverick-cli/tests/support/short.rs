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
    let p = soak::start_programs(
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
    finish(p, &fixture, route, work, report, reconnect).await
}

async fn finish(
    mut p: soak::ObservedPair,
    fixture: &Fixture,
    route: LoadRoute,
    work: usize,
    report: bool,
    reconnect: bool,
) -> Result<()> {
    let state = soak::metrics(p.metrics).await?;
    ensure!(
        state["tcp_flows"] == work
            && state["active_connections"] == 1
            && state["h3_packet_queue_drops"] == 0,
        "unexpected short transfer delivery, connection count or queue drops"
    );
    soak::wait_for_flows(p.metrics).await?;
    p.client.stop("-INT").await?;
    soak::wait_for_drained(p.metrics, true).await?;
    p.server.stop("-INT").await?;
    if report {
        let stats: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fixture.directory.path().join("stats.json"))?)?;
        let carrier = if route.uses_h3() {
            "h3_admitted"
        } else {
            "h2_admitted"
        };
        ensure!(stats["tcp"][carrier] == work && stats["tcp"]["open_failures"] == 0);
        soak::check_relay_ends(&stats, work)?;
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

// Start a new CLI pair per size and direction. Verify exactly one
// connection and exactly one reuse, rather than inferring it from time.
// The extra pair keeps the installed profile's 64 KiB warm-up followed by
// three rounds of 64 MiB down, up and duplex on the same connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual H3 size, direction and prior-stream controls"]
async fn h3_sizes() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "use --release");
    let block: usize = std::env::var("MAVERICK_H3_SIZE_BLOCK")?.parse()?;
    ensure!(block < 12 && routes()? == [Some(LoadRoute::H3)]);
    timeout(Duration::from_secs(180), async {
        let tls = identity()?;
        let start = Instant::now();
        println!("h3_size_before {}", host_context::sample()?);
        // Every case moves to a different quarter across four blocks.
        for position in 0..16 {
            let case = (position + block * 4 + block / 4) % 16;
            let profile = case == 15;
            let mib = if profile { 64 } else { H3_SIZES_MIB[case / 3] };
            let fixture = Fixture::for_transport(true, 16)?;
            let launch = Instant::now();
            let p = soak::start_observed_pair(&fixture, LoadRoute::H3, true).await?;
            let launch_ms = launch.elapsed().as_secs_f64() * 1000.;
            if profile {
                trial("h3", Some(p.socks), &tls, BLOCK, BLOCK, 0).await?;
            }
            let ids = [p.client.child.id(), p.server.child.id(), std::process::id()];
            let work = if profile { 9 } else { 2 };
            for i in 0..work {
                let (phase, index, repeat) = if profile {
                    ("profile", i % 3, i / 3)
                } else {
                    (["cold", "reuse"][i], case % 3, 0)
                };
                let (direction, up, down) = directions(mib * MIB)[index];
                let start_ms = start.elapsed().as_secs_f64() * 1000.;
                let before = soak::process_clocks(ids)?;
                let (setup_ms, seconds) = trial("h3", Some(p.socks), &tls, up, down, 0).await?;
                let after = soak::process_clocks(ids)?;
                let cpu = [0, 1, 2].map(|j| after[j].elapsed_ms(before[j]));
                let state = soak::metrics(p.metrics).await?;
                println!(
                    "h3_size {}",
                    json!({"route":"h3","block":block,"position":position,"phase":phase,
                    "direction":direction,"mib":mib,"repeat":repeat,"verified_bytes":up+down,
                    "launch_ms":launch_ms,"start_ms":start_ms,"setup_ms":setup_ms,
                    "transfer_ms":seconds*1000.,"cpu_ms":cpu,
                    "queue_drops":state["h3_packet_queue_drops"]})
                );
            }
            finish(
                p,
                &fixture,
                LoadRoute::H3,
                work + usize::from(profile),
                true,
                false,
            )
            .await?;
        }
        println!("h3_size_after {}", host_context::sample()?);
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("H3 size comparison exceeded budget")?
}

// Each size visits each position once over seven comparison blocks.
// Both binaries always see the same order within a block.
const SIZES_KIB: [usize; 7] = [4, 64, 256, 1024, 4096, 8192, 16384];
const DUE_US: [u64; 7] = [16337, 39298, 52683, 77441, 103739, 133697, 150119];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual small files sharing one connection with a large transfer"]
async fn overlapping_files() -> Result<()> {
    timeout(Duration::from_secs(120), measure_overlap())
        .await
        .context("overlapping files exceeded budget")?
}

async fn measure_overlap() -> Result<()> {
    let configured = routes()?;
    let [Some(route)] = configured.as_slice() else {
        bail!("select one proxy route");
    };
    let route = *route;
    let direction = std::env::var("MAVERICK_FILE_DIRECTION").unwrap_or_else(|_| "upload".into());
    let upload = match direction.as_str() {
        "upload" => true,
        "download" => false,
        _ => bail!("expected upload or download"),
    };
    let slot = std::env::var("MAVERICK_FILE_ROTATION")
        .unwrap_or_else(|_| "0".into())
        .parse::<usize>()?;
    ensure!(slot < SIZES_KIB.len(), "invalid file rotation");
    let mut sizes = SIZES_KIB;
    sizes.rotate_left(slot);
    let files = sizes
        .into_iter()
        .map(|kib| Ok((kib, file_source((kib * 1024) as u64)?)))
        .collect::<Result<Vec<_>>>()?;
    let bytes = (512 * MIB) as u64;
    let source = file_source(bytes)?;
    let fixture = Fixture::for_transport(route.uses_h3(), 64)?;
    let p = soak::start_observed_pair(&fixture, route, true).await?;
    let socks = p.socks;
    // Bound competing H3 test writers on macOS, as in the request test.
    let writers = if route.uses_h3() {
        1 + SIZES_KIB.len()
    } else {
        1
    };
    exchange(socks_pair(socks).await?, 2 * MIB, 16 * MIB, 0).await?;
    let (a, b) = pressure_pair(socks, writers).await?;
    let mut jobs = JoinSet::new();
    let start = Instant::now() + Duration::from_millis(25);
    for ((kib, file), due_us) in files.into_iter().zip(DUE_US) {
        jobs.spawn(async move {
            let due = start + Duration::from_micros(due_us);
            tokio::time::sleep_until(due.into()).await;
            let began = Instant::now();
            let (a, b) = pressure_pair(socks, writers).await?;
            let connected = Instant::now();
            let (receiver, sender) = if upload { (b, a) } else { (a, b) };
            let (copy, end, io) =
                file_interval(receiver, sender, &file, (kib * 1024) as u64).await?;
            let checked = Instant::now();
            let sample = json!({
                "kib":kib, "due_us":due_us,
                "start_delay_ms":(began-due).as_secs_f64()*1000.,
                "setup_ms":(connected-began).as_secs_f64()*1000.,
                "prepare_ms":(copy-connected).as_secs_f64()*1000.,
                "transfer_ms":(end-copy).as_secs_f64()*1000.,
                "from_plan_ms":(end-due).as_secs_f64()*1000., "io":io,
            });
            Ok::<_, anyhow::Error>((began, checked, sample))
        });
    }
    tokio::time::sleep_until(start.into()).await;
    let (receiver, sender) = if upload { (b, a) } else { (a, b) };
    let (began, end, io) = file_interval(receiver, sender, &source, bytes).await?;
    // Count only small transfers fully verified before the large copy's
    // measured end. Late samples still belong in the timing comparison.
    let mut overlap = 0;
    let mut samples = Vec::new();
    while let Some(done) = jobs.join_next().await {
        let (at, checked, sample) = done??;
        overlap += usize::from(at >= began && checked <= end);
        samples.push(sample);
    }
    ensure!(samples.len() == SIZES_KIB.len());
    samples.sort_by_key(|s| s["due_us"].as_u64());
    finish(p, &fixture, route, 2 + samples.len(), true, false).await?;
    println!(
        "overlap {}",
        json!({
            "route":route.label(), "direction":direction, "rotation":slot,
            "mib":bytes/MIB as u64, "bulk_ms":(end-began).as_secs_f64()*1000.,
            "bulk_io":io, "overlapped":overlap, "samples":samples,
        })
    );
    Ok(())
}
