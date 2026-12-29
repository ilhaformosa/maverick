//! Local comparison of the native executables already checked by the
//! installer drill. All traffic and metrics stay on loopback. Rate and CPU
//! are observations, never thresholds tied to shared runner speed.
use super::*;
use soak::{LoadRoute, ObservedPair};
use std::ffi::OsStr;
use tokio::net::UdpSocket;

// Overrides are independent. In particular, one client worker does not
// imply that the server has to give up parallelism between users.
type Workers = [Option<usize>; 2];

#[path = "controls.rs"]
pub(super) mod controls;
use controls::Plan;
#[path = "delivery.rs"]
mod delivery;
#[path = "startup.rs"]
pub(super) mod startup;
#[cfg(target_os = "macos")]
#[path = "transition.rs"]
mod transition;
#[cfg(target_os = "macos")]
#[path = "transition_clocks.rs"]
mod transition_clocks;
#[path = "window.rs"]
pub(super) mod window;

fn program(exe: &OsStr, workers: Option<usize>) -> Command {
    let mut program = Command::new(exe);
    if let Some(count) = workers {
        program.env("TOKIO_WORKER_THREADS", count.to_string());
    }
    program
}

async fn pair(
    fixture: &Fixture,
    route: LoadRoute,
    client: &OsStr,
    server: &OsStr,
    report: bool,
    workers: Workers,
) -> Result<ObservedPair> {
    let client = program(client, workers[0]);
    let server = program(server, workers[1]);
    soak::start_programs(fixture, route, report, report, None, client, server).await
}

async fn mixed_versions(old: &OsStr, new: &OsStr, new_client: bool) -> Result<()> {
    let fixture = Fixture::for_transport(true, 8)?;
    let (client, server) = if new_client { (new, old) } else { (old, new) };
    let mut p = pair(
        &fixture,
        LoadRoute::H3,
        client,
        server,
        new_client,
        [None; 2],
    )
    .await?;
    let target = TcpListener::bind("127.0.0.1:0").await?;
    for _ in 0..3 {
        measured_flow(p.socks, &target, 256 * 1024, 512 * 1024).await?;
    }
    let (control, app) = native_udp::socks_udp(p.socks).await?;
    let a = UdpSocket::bind("127.0.0.1:0").await?;
    let b = UdpSocket::bind("127.0.0.1:0").await?;
    let mut buf = [0; 1250];
    for (target, data) in [(&a, &b"abc"[..]), (&b, &[8; 1024][..]), (&a, &[][..])] {
        let wire = native_udp::packet(target.local_addr()?, data);
        app.send(&wire).await?;
        let (n, peer) = target.recv_from(&mut buf).await?;
        ensure!(&buf[..n] == data, "wrong native UDP request");
        target.send_to(data, peer).await?;
        let len = app.recv(&mut buf).await?;
        ensure!(buf[..len] == wire, "wrong native UDP response");
    }
    drop(control);
    soak::wait_for_idle(p.metrics, Some(0)).await?;
    p.client.stop("-INT").await?;
    soak::wait_for_drained(p.metrics, true).await?;
    let state = soak::metrics(p.metrics).await?;
    ensure!(state["tcp_flows"] == 3);
    if new_client {
        let stats: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fixture.directory.path().join("stats.json"))?)?;
        ensure!(stats["tcp"]["h3_admitted"] == 3 && stats["udp"]["h3_native_admitted"] == 2);
        soak::check_relay_ends(&stats, 3)?;
        let pool = &stats["h3_pool"];
        if pool["single_stream_peers"]
            .as_u64()
            .context("missing legacy count")?
            > 0
        {
            ensure!(
                pool["connections_created"] == 5 && pool["streams_reused"] == 0,
                "legacy peer was multiplexed"
            );
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires verified previous and candidate executables"]
async fn h3_in_both_directions() -> Result<()> {
    let old = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline")?;
    let new = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing candidate")?;
    timeout(Duration::from_secs(60), async {
        mixed_versions(&old, &new, true)
            .await
            .context("candidate client and previous server")?;
        mixed_versions(&old, &new, false)
            .await
            .context("previous client and candidate server")
    })
    .await
    .context("installed H3 peer check timed out")?
}

fn transport_metrics(state: &serde_json::Value) -> serde_json::Value {
    serde_json::Value::Object(
        state
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, v)| key.starts_with("h3_") && v.is_u64())
            .map(|(key, v)| (key.clone(), v.clone()))
            .collect(),
    )
}

async fn profile(
    exe: &OsStr,
    route: LoadRoute,
    candidate: bool,
    workers: Workers,
    upload_first: bool,
) -> Result<()> {
    let sample = measure_profile(exe, route, candidate, workers, upload_first).await?;
    println!("native_profile {sample}");
    Ok(())
}

async fn measure_profile(
    exe: &OsStr,
    route: LoadRoute,
    candidate: bool,
    workers: Workers,
    upload_first: bool,
) -> Result<serde_json::Value> {
    profile_pair([exe, exe], route, candidate, workers, upload_first).await
}

async fn profile_pair(
    [client, server]: [&OsStr; 2],
    route: LoadRoute,
    candidate: bool,
    workers: Workers,
    upload_first: bool,
) -> Result<serde_json::Value> {
    println!(
        "package trial: profile carrier={} candidate={candidate} workers={workers:?}",
        route.label()
    );
    let fixture = Fixture::for_transport(route.uses_h3(), 16)?;
    // The installed profile still runs both endpoints from one program.
    // Only the separate Mac comparison selects independent releases.
    let mut p = pair(&fixture, route, client, server, true, workers).await?;
    let tls = identity()?;
    let run = async |up, down| trial(route.label(), Some(p.socks), &tls, up, down, 0).await;
    let (first, _) = run(BLOCK, BLOCK).await?;
    let mut queue = Vec::new();
    let mut kernel = Vec::new();
    let mut sample_drops = async || -> Result<()> {
        if route.uses_h3() {
            queue.push(soak::metrics(p.metrics).await?["h3_packet_queue_drops"].clone());
            if let Some(drops) = socket_drops(&p)? {
                kernel.push(drops);
            }
        }
        Ok(())
    };
    let ids = [p.client.child.id(), p.server.child.id()];
    let measured = async |up, down| -> Result<_> {
        let before = soak::process_clocks(ids)?;
        let (setup, elapsed) = run(up, down).await?;
        let after = soak::process_clocks(ids)?;
        Ok((
            setup,
            elapsed,
            [0, 1].map(|i| after[i].elapsed_ms(before[i])),
        ))
    };
    let clocks = || soak::process_times([ids[0], ids[1], std::process::id()]);
    let before = clocks()?;
    let n = 64 * MIB;
    let mut samples = Vec::new();
    // Change the relative order of the unidirectional transfers only in
    // the manual H2 comparison. Retain the installed H3 counter boundaries.
    let (first_up, first_down) = if upload_first { (n, 0) } else { (0, n) };
    for round in 0..3 {
        let first = measured(first_up, first_down).await?;
        sample_drops().await?;
        let second = measured(first_down, first_up).await?;
        sample_drops().await?;
        let ((setup, down, download_cpu), (upload_setup, up, upload_cpu)) = if upload_first {
            (second, first)
        } else {
            (first, second)
        };
        let (duplex_setup, duplex, duplex_cpu) = measured(n, n).await?;
        sample_drops().await?;
        samples.push(json!({
            "round":round,"setup_ms":setup,"upload_setup_ms":upload_setup,
            "duplex_setup_ms":duplex_setup,
            "download_mbps":n as f64*8.0/1e6/down,
            "upload_mbps":n as f64*8.0/1e6/up,
            "duplex_mbps":n as f64*16.0/1e6/duplex,
            "cpu_ms":{"download":download_cpu,"upload":upload_cpu,"duplex":duplex_cpu}
        }));
    }
    let after = clocks()?;
    let target = Arc::new(TcpListener::bind("127.0.0.1:0").await?);
    let started = Instant::now();
    flow_batch(p.socks, &target, 8, 128 * 1024).await?;
    let burst_ms = started.elapsed().as_secs_f64() * 1000.0;
    let h2_requests = if route == LoadRoute::H2 {
        Some(window::h2_requests(p.socks, &tls).await?)
    } else {
        None
    };
    let expected = if h2_requests.is_some() {
        18 + 1 + 2 * 32
    } else {
        18
    };
    let state = soak::metrics(p.metrics).await?;
    let socket_drops = if route.uses_h3() {
        socket_drops(&p)?
    } else {
        None
    };
    soak::wait_for_flows(p.metrics).await?;
    p.client.stop("-INT").await?;
    soak::wait_for_drained(p.metrics, true).await?;
    let closed = soak::metrics(p.metrics).await?;
    ensure!(state["tcp_flows"] == expected);
    let stats: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.directory.path().join("stats.json"))?)?;
    let carrier = if route.uses_h3() {
        "h3_admitted"
    } else {
        "h2_admitted"
    };
    ensure!(stats["tcp"][carrier] == expected && stats["tcp"]["open_failures"] == 0);
    soak::check_relay_ends(&stats, expected)?;
    if route.uses_h3() {
        ensure!(
            stats["h3_pool"]["streams_reused"]
                .as_u64()
                .context("missing reuse count")?
                >= 8
        );
    }
    // The endpoints checked n bytes in each one-way transfer and 2n in duplex.
    let verified_bytes = samples.len() * 4 * n;
    let gib = verified_bytes as f64 / (1024. * 1024. * 1024.);
    Ok(json!({
        "candidate":candidate, "carrier":route.label(), "client_workers":workers[0], "server_workers":workers[1],
        "parallelism":std::thread::available_parallelism()?.get(),
        "queue_after_download_upload_duplex":queue, "socket_drops":socket_drops,
        "socket_after_download_upload_duplex":kernel,
        "quic":transport_metrics(&closed),
        "cold_open_ms":first, "samples":samples, "eight_flows_ms":burst_ms, "h2_requests":h2_requests,
        "upload_first":upload_first,"relay_ends":stats["tcp"]["relay_ends"],
        "client_cpu_per_gib":(after[0]-before[0])/gib,
        "server_cpu_per_gib":(after[1]-before[1])/gib,
        "driver_cpu_per_gib":(after[2]-before[2])/gib,"verified_bytes":verified_bytes,
        "queue_drops":state["h3_packet_queue_drops"],
        "h3_pool":stats["h3_pool"]
    }))
}

// Exactly one command from the parent per fresh pair. The parent brackets
// the origin on its own clock so host counters can be related to each step.
#[cfg(target_os = "macos")]
pub(super) async fn transition_controls() -> Result<()> {
    let a = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline")?;
    let b = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing candidate")?;
    ensure!(std::env::var_os("TOKIO_WORKER_THREADS").is_none());
    let batch = std::env::var("MAVERICK_TRANSITION_BATCH")?.parse::<usize>()?;
    let hashes = || -> Result<_> {
        Ok([
            controls::executable_hash(&a)?,
            controls::executable_hash(&b)?,
        ])
    };
    let initial = hashes()?;
    ensure!(initial[0] != initial[1]);
    let ([route, listener], shape, pairs) = transition_batch(batch)?;
    println!(
        "transfer_begin {}",
        json!({"batch":batch,"route":route.label(),"listener":listener.label(),"shape":shape,
        "pairs":pairs,"programs":initial,"before":host_context::sample()?})
    );
    for (slot, pair) in pairs.iter().enumerate() {
        let program = |id| {
            if id == b'A' {
                a.as_os_str()
            } else {
                b.as_os_str()
            }
        };
        let exes = [program(pair.as_bytes()[0]), program(pair.as_bytes()[1])];
        let key = json!({"batch":batch,"slot":slot,"pair":pair});
        println!("transfer_ready {key}");
        std::io::stdout().flush()?;
        let mut command = String::new();
        std::io::stdin().read_line(&mut command)?;
        ensure!(command == "start\n");
        let origin = Instant::now();
        println!("transfer_started {key}");
        std::io::stdout().flush()?;
        let mut progress = transition::Progress::default();
        let action = async {
            if shape == "profile" {
                profile_pair(exes, route, false, [None; 2], false).await
            } else {
                transition::measure(
                    [route, listener],
                    exes[0],
                    exes[1],
                    shape,
                    origin,
                    &mut progress,
                )
                .await
            }
        };
        let sample = match timeout(Duration::from_secs(20), action).await {
            Ok(Ok(sample)) => sample,
            failure => {
                let reason = match failure {
                    Err(_) => "timeout",
                    Ok(Err(ref err)) if err.is::<std::io::Error>() => "io",
                    _ => "check",
                };
                // Do not print the error or an unfinished step as a sample.
                // Preserve earlier complete operations before leaving the driver.
                println!(
                    "transfer_unfinished {}",
                    json!({
                        "batch":batch,"slot":slot,"pair":pair,"route":route.label(),"listener":listener.label(),"shape":shape,
                        "reason":reason,"step":progress.step.unwrap_or(shape),
                        "completed":progress.completed,
                    })
                );
                bail!("incomplete transfer position");
            }
        };
        let row = json!({"batch":batch,"slot":slot,"route":route.label(),"listener":listener.label(),"shape":shape,
                         "pair":pair,"elapsed_us":origin.elapsed().as_micros(),"sample":sample});
        println!("transfer_sample {row}");
    }
    ensure!(
        hashes()? == initial,
        "verified executable changed during comparison"
    );
    println!(
        "transfer_complete {}",
        json!({"batch":batch,"positions":pairs.len(),"after":host_context::sample()?})
    );
    Ok(())
}

#[cfg(target_os = "macos")]
fn transition_batch(batch: usize) -> Result<([LoadRoute; 2], &'static str, [&'static str; 8])> {
    use LoadRoute::{Auto, H3};
    // The first character is the client. Each pair of letters starts
    // two new processes, even when both point to the same executable.
    if batch == 48 || batch == 49 {
        let other = if batch == 48 { "AB" } else { "BA" };
        return Ok((
            [H3; 2],
            "profile",
            ["AA", other, other, "AA", other, "AA", "AA", other],
        ));
    }
    ensure!(batch < 48, "unexpected transfer batch");
    let cell = batch / 3;
    let programs = (batch % 3 + cell) % 3;
    let routes = match cell {
        0 | 1 | 8 | 10 | 12 | 14 => [H3; 2],
        4 | 5 => [H3, Auto],
        6 | 7 => [Auto, H3],
        _ => [Auto; 2],
    };
    let shape = match cell {
        0 | 2 | 4 | 6 | 12 | 13 => "history",
        8 | 9 => "series",
        10 | 11 => "alone",
        _ => "change",
    };
    // Mirror the timed changes at the end. Keep both same-program
    // controls, and change one role at a time in the two crossovers.
    let alternating = if cell >= 14 {
        programs
    } else {
        cell + programs
    };
    let pairs = if matches!(cell, 12 | 13) {
        ["AA", "BA", "BB", "AB", "AB", "BB", "BA", "AA"]
    } else if alternating.is_multiple_of(2) {
        ["AA", "BB", "BB", "AA", "AA", "AA", "BB", "BB"]
    } else {
        ["BB", "BB", "AA", "AA", "BB", "AA", "AA", "BB"]
    };
    Ok((routes, shape, pairs))
}

#[cfg(target_os = "macos")]
#[test]
fn separates_repeated_releases_and_cross_version_transfers() -> Result<()> {
    let mut mixed = 0;
    for batch in 0..50 {
        let (routes, shape, order) = transition_batch(batch)?;
        let [route, listener] = routes;
        ensure!(routes.iter().all(|r| r.uses_h3()));
        if route != listener {
            mixed += 1;
            ensure!(matches!(shape, "history" | "change"));
        }
        if batch >= 48 {
            ensure!(shape == "profile" && routes == [LoadRoute::H3; 2]);
            let fixed = usize::from(batch == 49);
            ensure!(order.iter().all(|p| p.as_bytes()[fixed] == b'A'));
        } else if matches!(batch / 3, 12 | 13) {
            for role in ["AA", "BA", "BB", "AB"] {
                ensure!(order.iter().filter(|p| **p == role).count() == 2);
            }
        } else {
            for id in ["AA", "BB"] {
                ensure!(order.iter().filter(|p| **p == id).count() == 4);
            }
            let swapped = if order[0] == order[1] { 4 } else { 0 };
            ensure!(order[swapped] != order[swapped + 1]);
            ensure!(order[swapped] == order[swapped + 3]);
            ensure!(order[swapped + 1] == order[swapped + 2]);
            let repeat = 4 - swapped;
            ensure!(order[repeat] == order[repeat + 1] && order[repeat + 2] == order[repeat + 3]);
            if batch >= 42 {
                let cell = batch / 3;
                let prior = if cell == 14 { 1 } else { 3 };
                let programs = (batch % 3 + cell) % 3;
                let (before, original, pairs) =
                    transition_batch(3 * prior + (programs + 3 - prior) % 3)?;
                ensure!(routes == before && shape == original);
                // Swap the control and comparison groups, reversing the
                // program roles inside each group.
                for index in 0..8 {
                    ensure!(pairs[index] != order[(index + 4) % 8]);
                }
            }
        }
        println!(
            "transfer_plan {}",
            json!({"batch":batch,"route":route.label(),"listener":listener.label(),"shape":shape,"pairs":order})
        );
    }
    ensure!(mixed == 12 && transition_batch(50).is_err());
    Ok(())
}

// Run separately from the installation matrix. Both orders use fresh
// processes, a 64 KiB warm-up and the same eight trials per order. A prior
// upload can trigger window growth but does not prove the server granted it.
pub(super) async fn compare_h2_order() -> Result<()> {
    let old = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline")?;
    let new = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing candidate")?;
    ensure!(
        Path::new(&old).is_absolute() && Path::new(&new).is_absolute(),
        "use absolute CLI paths"
    );
    ensure!(
        std::env::var_os("TOKIO_WORKER_THREADS").is_none(),
        "use default workers"
    );
    let hashes = || -> Result<_> {
        Ok([
            controls::executable_hash(&old)?,
            controls::executable_hash(&new)?,
        ])
    };
    let initial = hashes()?;
    println!(
        "h2_order_begin {}",
        json!({"baseline":initial[0],"candidate":initial[1],
        "same":initial[0]==initial[1],"debug_assertions":cfg!(debug_assertions)})
    );
    let result = timeout(Duration::from_secs(150), async {
        for outer in [false, true] {
            for upload_first in [outer, !outer] {
                println!("h2_order_before {}", host_context::sample()?);
                for role in [outer, !outer, !outer, outer] {
                    let exe = if role { &new } else { &old };
                    profile(exe, LoadRoute::H2, role, [None; 2], upload_first).await?;
                }
                println!("h2_order_after {}", host_context::sample()?);
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await;
    ensure!(
        hashes()? == initial,
        "program changed during H2 order controls"
    );
    result.context("H2 order controls exceeded budget")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual native package comparison, including Linux workers"]
async fn compare_packages() -> Result<()> {
    let old = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline")?;
    let new = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing candidate")?;
    timeout(Duration::from_secs(150), async {
        // Run the paired four-client window before other heavy transfers.
        // It repeatedly stalled at the end of the unconstrained sequence.
        // Both programs still run every mode with the same load and deadlines.
        for (count, mode) in [
            (4, Pressure::Timed),
            (1, Pressure::FixedBytes),
            (1, Pressure::Timed),
            (4, Pressure::FixedBytes),
            (16, Pressure::Shared(0)),
        ] {
            // Compare both programs even if the control fails. Never retry
            // a failed measurement or use the other program to replace it.
            let measure = async |exe: &OsStr, candidate| {
                let started = Instant::now();
                pressure(exe, candidate, [None; 2], count, mode)
                    .await
                    .with_context(|| {
                        format!(
                            "native H3 pressure candidate={candidate} clients={count} mode={mode:?} after {} ms",
                            started.elapsed().as_millis()
                        )
                    })
            };
            let baseline = measure(&old, false).await;
            let current = measure(&new, true).await;
            if let (Err(first), Err(second)) = (&baseline, &current) {
                bail!("both pressure runs failed: {first:#} / {second:#}");
            }
            baseline?;
            current?;
        }
        pressure(&new, true, [None; 2], 1, Pressure::CatchUp)
            .await
            .context("native H3 sender catch-up")?;

        // Give each role both the inner and outer positions on this host.
        // Keep the full samples for within-block and between-block checks.
        for outer in [false, true] {
            for route in [LoadRoute::H2, LoadRoute::H3] {
                for candidate in [outer, !outer, !outer, outer] {
                    let exe = if candidate { &new } else { &old };
                    profile(exe, route, candidate, [None; 2], false).await?;
                }
            }
        }
        // A missing override now exercises the dedicated H3 default.
        // Include the former host-sized runtime explicitly as a control.
        let host = std::thread::available_parallelism()?.get();
        if cfg!(target_os = "linux") {
            let mut tested = Vec::new();
            for workers in [[1, host], [host, 1], [1, 1], [1, 2], [2, 1], [2, 2], [4, 4]] {
                if !tested.contains(&workers) {
                    tested.push(workers);
                    profile(&new, LoadRoute::H3, true, workers.map(Some), false).await?;
                }
            }
        }
        if cfg!(target_os = "linux") {
            // Distinguish drops at a busy QUIC socket from missing application
            // messages under the same four-client load as the default runtime.
            pressure(&new, true, [Some(1); 2], 4, Pressure::Timed).await?;
        }
        if cfg!(target_os = "linux") && host > 1 {
            pressure(&new, true, [Some(1); 2], 4, Pressure::FixedBytes).await?;
            pressure(&new, true, [Some(1), Some(host)], 4, Pressure::FixedBytes).await?;
            pressure(&new, true, [Some(host); 2], 4, Pressure::FixedBytes).await?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("native package comparison timed out")?
}

// In this fixture a client connects only its QUIC socket and the server
// connects only its upstream sockets. Keep both parts of each total.
#[derive(Default, Clone, Copy)]
struct LiveSockets {
    sockets: usize,
    drops: u64,
}

impl LiveSockets {
    fn merge(&mut self, other: Self) {
        self.sockets += other.sockets;
        self.drops += other.drops;
    }

    fn observed(self, minimum: usize) -> Option<u64> {
        (self.sockets >= minimum).then_some(self.drops)
    }
}

#[derive(Default, Clone, Copy)]
struct SocketDrops {
    connected: LiveSockets,
    unconnected: LiveSockets,
}

impl SocketDrops {
    fn merge(&mut self, other: Self) {
        self.connected.merge(other.connected);
        self.unconnected.merge(other.unconnected);
    }

    fn by_client(self) -> serde_json::Value {
        json!({"quic":self.connected.observed(1),"socks":self.unconnected.observed(1),
            "live":{"quic":self.connected.sockets,"socks":self.unconnected.sockets}})
    }

    fn total(self) -> u64 {
        self.connected.drops + self.unconnected.drops
    }
}

// The original pair of totals covers all observed live sockets. A role
// missing an expected socket cannot establish a zero for that role.
fn record_sockets(
    sample: &mut serde_json::Value,
    sockets: Option<(SocketDrops, SocketDrops)>,
    clients: usize,
    associations: usize,
    targets: usize,
) {
    sample["clients_server_socket_drops"] = json!(sockets.map(|(c, s)| [c.total(), s.total()]));
    sample["live_sockets_by_role"] = json!(sockets.map(|(c, s)| json!({
        "client_quic":c.connected.sockets,"client_socks":c.unconnected.sockets,
        "server_quic":s.unconnected.sockets,"server_target":s.connected.sockets})));
    sample["socket_drops_by_role"] = json!(sockets.map(|(c,s)| json!({
        "client_quic":c.connected.observed(clients),"client_socks":c.unconnected.observed(associations),
        "server_quic":s.unconnected.observed(1),"server_target":s.connected.observed(targets)})));
}

#[test]
fn missing_socket_roles_do_not_report_zero_drops() {
    let mut sample = json!({});
    let client = SocketDrops {
        connected: LiveSockets {
            sockets: 1,
            drops: 0,
        },
        unconnected: LiveSockets {
            sockets: 1,
            drops: 3,
        },
    };
    let mut clients = client;
    clients.merge(SocketDrops {
        connected: client.connected,
        ..SocketDrops::default()
    });
    record_sockets(&mut sample, Some((clients, client)), 2, 2, 2);
    assert_eq!(sample["clients_server_socket_drops"], json!([3, 3]));
    assert_eq!(sample["live_sockets_by_role"]["client_socks"], 1);
    assert_eq!(
        sample["socket_drops_by_role"],
        json!({
        "client_quic":0,"client_socks":null,"server_quic":3,"server_target":null})
    );
    record_sockets(&mut sample, None, 1, 1, 1);
    assert!(sample["live_sockets_by_role"].is_null() && sample["socket_drops_by_role"].is_null());
}

// Match live sockets by inode. No address or port goes into the report.
#[cfg(target_os = "linux")]
fn live_udp_drops(pid: u32) -> Result<Option<SocketDrops>> {
    let mut inodes = std::collections::HashSet::new();
    for fd in std::fs::read_dir(format!("/proc/{pid}/fd"))? {
        if let Ok(link) = std::fs::read_link(fd?.path()) {
            if let Some(id) = link
                .to_string_lossy()
                .strip_prefix("socket:[")
                .and_then(|s| s.strip_suffix(']'))
            {
                inodes.insert(id.to_string());
            }
        }
    }
    let mut drops = SocketDrops::default();
    // All installed test endpoints use IPv4 loopback.
    for line in std::fs::read_to_string(format!("/proc/{pid}/net/udp"))?
        .lines()
        .skip(1)
    {
        let mut fields = line.split_whitespace();
        let remote = fields.nth(2).context("missing UDP peer column")?;
        if fields.nth(6).is_some_and(|id| inodes.remove(id)) {
            let counter = if remote.ends_with(":0000") {
                &mut drops.unconnected
            } else {
                &mut drops.connected
            };
            counter.sockets += 1;
            counter.drops += fields
                .next_back()
                .context("missing UDP drop counter")?
                .parse::<u64>()?;
        }
    }
    ensure!(
        drops.connected.sockets + drops.unconnected.sockets > 0,
        "no live UDP counter for measured process"
    );
    Ok(Some(drops))
}

#[cfg(not(target_os = "linux"))]
fn live_udp_drops(_: u32) -> Result<Option<SocketDrops>> {
    Ok(None)
}

fn socket_drops(p: &ObservedPair) -> Result<Option<[u64; 2]>> {
    let client = live_udp_drops(p.client.child.id())?;
    let server = live_udp_drops(p.server.child.id())?;
    Ok(client.zip(server).map(|(c, s)| [c.total(), s.total()]))
}

struct ShortRequests {
    p95_ms: f64,
    times: Vec<ShortRequest>,
}

impl ShortRequests {
    fn within(&self, start: Instant, end: Instant) -> usize {
        self.times
            .iter()
            .filter(|t| t.events[1] >= start && t.events[4] <= end)
            .count()
    }
}

// This workload sends both ways at once, unlike the startup echo.
async fn short_requests(
    route: &str,
    socks: SocketAddr,
    mut first: Option<Instant>,
) -> Result<ShortRequests> {
    let mut total = Vec::with_capacity(SHORT);
    let mut times = Vec::with_capacity(SHORT);
    for id in 1..=SHORT as u64 {
        let due = first.take().unwrap_or_else(Instant::now);
        let exchange = async {
            let mut setup = [due; 5];
            let start = Instant::now();
            let (a, b) = socks_pair_observed(socks, Some(&mut setup)).await?;
            let connected = Instant::now();
            let mut app = [due; 4];
            let mut target = [due; 4];
            let data = Instant::now();
            tokio::try_join!(
                endpoint_observed(a, [4096; 2], 0, BLOCK, data, 0xa5, Some(&mut app)),
                endpoint_observed(b, [4096; 2], 0, BLOCK, data, 0x5a, Some(&mut target))
            )?;
            let done = Instant::now();
            total.push(((connected - start) + (done - data)).as_secs_f64() * 1000.);
            Ok::<_, anyhow::Error>(ShortRequest {
                id,
                events: [due, start, connected, app[1], done],
                setup,
                target: [target[0], target[2], target[3]],
                app: [app[0], app[2], app[3]],
            })
        };
        let request = exchange
            .await
            .inspect_err(|_| delivery::short_failure("duplex", id, times.len()))
            .with_context(|| format!("{route} short request {id} of {SHORT}"))?;
        times.push(request);
    }
    total.sort_by(f64::total_cmp);
    Ok(ShortRequests {
        p95_ms: total[(SHORT * 95).div_ceil(100) - 1],
        times,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pressure {
    FixedBytes,
    Timed,
    Role,
    CatchUp,
    Shared(u64),
    Control(Plan),
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual shared H3 comparison with pauses of the fixture server"]
async fn compare_shared_uploads() -> Result<()> {
    let old = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline")?;
    let new = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing candidate")?;
    timeout(Duration::from_secs(120), async {
        for delay in [0, 10, 20, 40, 60] {
            for (exe, candidate) in [(&old, false), (&new, true), (&new, true), (&old, false)] {
                pressure(exe, candidate, [None; 2], 16, Pressure::Shared(delay)).await?;
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

// The installed gates always run the original short requests on the
// first pool. Only manual controls can omit them or change their position.
async fn pressure(
    exe: &OsStr,
    candidate: bool,
    workers: Workers,
    count: usize,
    mode: Pressure,
) -> Result<()> {
    println!(
        "package trial: H3 candidate={candidate} clients={count} mode={mode:?} workers={workers:?}"
    );
    let started = Instant::now();
    let sustained = mode != Pressure::FixedBytes;
    let plan = match mode {
        Pressure::Shared(ms) => Plan {
            shared: true,
            pause_ms: ms,
            ..Plan::STANDARD
        },
        Pressure::Control(plan) => plan,
        _ => Plan::STANDARD,
    };
    let shared = plan.shared;
    let clients = if shared { 1 } else { count };
    let fixture = Fixture::for_transport(true, 64)?;
    let mut p = pair(&fixture, LoadRoute::H3, exe, exe, true, workers).await?;
    let mut extra = Vec::new();
    let mut proxies = vec![(p.socks, None)];
    for i in 1..count {
        if shared {
            // Independent targets, one client and one outer connection.
            proxies.push((p.socks, None));
            continue;
        }
        let report = format!("peer-{i}.json");
        let flags = ["--report", report.as_str()];
        let mut client = Cli::spawn_command(
            program(exe, workers[0]),
            fixture.directory.path(),
            "client",
            "client.yaml",
            &flags,
            None,
        )?;
        proxies.push((client.ready(SOCKS_READY).await?, Some(client.child.id())));
        client.ready(HTTP_READY).await?;
        extra.push(client);
    }
    let tls = identity()?;
    let endpoints: Vec<_> = proxies.iter().take(clients).map(|p| p.0).collect();
    let small = |addr, first| short_requests("h3", addr, first);
    for &(addr, _) in &proxies {
        trial("h3", Some(addr), &tls, BLOCK, BLOCK, 0).await?;
    }
    let idle = small(endpoints[plan.idle], None)
        .await
        .context("idle short requests")?;
    let mut controls = Vec::new();
    let setup_ms = started.elapsed().as_millis();
    let pause = (plan.pause_ms > 0).then_some(&p.server);
    let host = sustained.then(delivery::Host::sample);
    // Include setup of the measured flows and their tails, never recovery.
    // Keep driver work separate from the client and server processes.
    let mut ids = vec![std::process::id(), p.server.child.id(), p.client.child.id()];
    ids.extend(extra.iter().map(|c| c.child.id()));
    let clocks = || {
        ids.iter()
            .map(|&id| Ok(soak::process_clocks([id])?[0]))
            .collect::<Result<Vec<_>>>()
    };
    let before = sustained.then(clocks).transpose()?;
    let measured = Instant::now();
    let result = if sustained {
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        tokio::try_join!(
            window::run(
                &proxies,
                &mut controls,
                mode == Pressure::CatchUp,
                plan,
                pause,
                started_tx
            ),
            async {
                let start = started_rx.await.context("pressure window did not start")?;
                let Some(index) = plan.short else {
                    return Ok(None);
                };
                let due = start + Duration::from_millis(150);
                tokio::time::sleep_until(due.into()).await;
                small(endpoints[index], Some(due))
                    .await
                    .context("short requests during the pressure window")
                    .map(Some)
            }
        )
    } else {
        tokio::try_join!(fixed_bytes(proxies, p.socks), async {
            small(p.socks, None)
                .await
                .context("short requests during fixed transfer")
                .map(Some)
        })
    };
    let ((mut sample, others, start, end), loaded) = match result {
        Ok(value) => value,
        Err(error) => {
            // The elapsed time of a failed trial includes waiting for its
            // child processes. Keep those waits separate from the transfer.
            eprintln!(
                "pressure failure candidate={candidate} setup_ms={setup_ms} before_cleanup_ms={}",
                started.elapsed().as_millis()
            );
            // A single target with no replies ends the trial. Preserve
            // aggregate delivery counts before tearing down the other flows.
            if let Ok(state) = soak::metrics(p.metrics).await {
                eprintln!(
                    "pressure failure server counters {}",
                    transport_metrics(&state)
                );
            }
            drop(controls);
            for (i, client) in extra.into_iter().enumerate() {
                time_cleanup("client", i + 1, client);
            }
            time_cleanup("client", 0, p.client);
            time_cleanup("server", 0, p.server);
            return Err(error);
        }
    };
    if let Some(before) = before {
        let elapsed_us = measured.elapsed().as_micros();
        let times: Vec<_> = clocks()?
            .into_iter()
            .zip(before)
            .map(|(end, begin)| end.elapsed_ms(begin))
            .collect();
        sample["work_cpu_ms"] = json!({"driver":times[0],"server":times[1],
            "clients":times[2..],"elapsed_us":elapsed_us});
    }
    let state = soak::metrics(p.metrics).await?;
    if let Some(before) = host {
        sample["workload"] = plan.describe(count);
        sample["host_delta"] = before.delta(delivery::Host::sample());
        sample["short_progress"] = match &loaded {
            Some(series) => delivery::short_progress(&series.times, start, end, false)?,
            None => serde_json::Value::Null,
        };
    }
    let os = live_udp_drops(p.client.child.id())?
        .zip(live_udp_drops(p.server.child.id())?)
        .map(|(mut clients, server)| {
            if sustained && !shared {
                sample["samples"][0]["socket_drops"] = clients.by_client();
            }
            clients.merge(others);
            (clients, server)
        });
    // The fixed-byte UDP exchange belongs only to the primary client.
    let inputs = if sustained { count } else { 1 };
    record_sockets(&mut sample, os, clients, inputs, inputs);
    if sustained {
        for (i, addr) in endpoints.into_iter().enumerate() {
            let recovery = match delivery::verify_recovery(addr, &tls).await {
                Ok(result) => result,
                Err(error) => {
                    eprintln!("recovery failed for client {i}. Measured window {sample}");
                    return Err(error);
                }
            };
            if shared {
                sample["recovery"] = recovery;
            } else {
                sample["samples"][i]["recovery"] = recovery;
            }
        }
    }
    drop(controls);
    soak::wait_for_flows(p.metrics).await?;
    sample["flows_observed_idle_us"] = json!(window::us(Instant::now(), start));
    for client in &mut extra {
        client.stop("-INT").await?;
    }
    p.client.stop("-INT").await?;
    soak::wait_for_drained(p.metrics, true).await?;
    let ended = soak::metrics(p.metrics).await?;
    let stats: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.directory.path().join("stats.json"))?)?;
    let tcp = count * 2 + 32 + if plan.short.is_some() { 32 } else { 0 };
    ensure!(state["tcp_flows"] == tcp);
    let mut reports = vec![stats];
    for i in 1..clients {
        let path = fixture.directory.path().join(format!("peer-{i}.json"));
        reports.push(serde_json::from_slice(&std::fs::read(path)?)?);
    }
    if sustained {
        ensure!(ended["tcp_flows"] == tcp + clients);
        delivery::annotate(&mut sample, &reports, &ended, plan, count)?;
    } else {
        ensure!(reports[0]["udp"]["h3_native_admitted"] == 1);
        // One warm-up and one transfer per client. Only the first client
        // runs the two series of short requests in the fixed-byte case.
        for (i, report) in reports.iter().enumerate() {
            let expected = if i == 0 { 2 + 2 * 32 } else { 2 };
            ensure!(report["tcp"]["h3_admitted"] == expected);
            soak::check_relay_ends(report, expected)
                .with_context(|| format!("fixed transfer client {i}"))?;
        }
    }
    let stats = &reports[0];
    let queue_drops = if sustained {
        &sample["delivery"]["transport"]["client_queue_full"]
    } else {
        &stats["udp"]["queue_full"]
    };
    let extras = json!({"candidate":candidate,"clients":clients,"workers":workers,
        "idle_p95_ms":idle.p95_ms,"loaded_p95_ms":loaded.as_ref().map(|s|s.p95_ms),
        "short_in_window":loaded.as_ref().map(|s|s.within(start,end)),"client_queue_drops":queue_drops,
        "primary_udp":stats["udp"],"primary_datagrams":stats["h3_datagrams"],
        "queue_drops":state["h3_packet_queue_drops"],
        "quic":transport_metrics(&ended)});
    sample
        .as_object_mut()
        .context("pressure result missing")?
        .extend(extras.as_object().context("missing counters")?.clone());
    let label = match mode {
        Pressure::FixedBytes => "native_pressure",
        Pressure::Timed => "native_window",
        Pressure::Role => "role_four",
        Pressure::CatchUp => "native_catchup",
        Pressure::Shared(_) => "native_shared",
        Pressure::Control(_) => "native_control",
    };
    println!("{label} {sample}");
    p.server.stop("-INT").await?;
    Ok(())
}

fn time_cleanup(role: &str, index: usize, mut child: Cli) {
    let started = Instant::now();
    let exited = child.child.try_wait().ok().map(|status| status.is_some());
    drop(child);
    eprintln!(
        "pressure cleanup {role}={index} already_exited={exited:?} elapsed_ms={}",
        started.elapsed().as_millis()
    );
}

async fn fixed_bytes(
    proxies: Vec<(SocketAddr, Option<u32>)>,
    socks: SocketAddr,
) -> Result<(serde_json::Value, SocketDrops, Instant, Instant)> {
    let count = proxies.len();
    let n = 256 * MIB / count;
    let mut jobs = JoinSet::new();
    let start = Instant::now();
    for (index, (addr, pid)) in proxies.into_iter().enumerate() {
        jobs.spawn(async move {
            let pair = pressure_pair(addr, count)
                .await
                .with_context(|| format!("fixed TCP setup for client {index}"))?;
            exchange(pair, n, n, 0)
                .await
                .with_context(|| format!("fixed TCP transfer for client {index}"))?;
            let elapsed = start.elapsed();
            // Other clients can retire their idle sockets while the first
            // client still waits for UDP replies. Sample each one as soon
            // as its own transfer finishes, outside the throughput timer.
            let drops = match pid {
                Some(pid) => live_udp_drops(pid)?,
                None => None,
            };
            Ok::<_, anyhow::Error>((elapsed, drops))
        });
    }
    let bulk = async {
        let mut total = Duration::ZERO;
        let mut others = SocketDrops::default();
        while let Some(job) = jobs.join_next().await {
            let (elapsed, drops) = job??;
            total = total.max(elapsed);
            if let Some(n) = drops {
                others.merge(n);
            }
        }
        Ok::<_, anyhow::Error>((total, others))
    };
    let ((duration, others), (udp, missing)) = tokio::try_join!(bulk, async {
        crate::mixed_load::under_pressure(socks)
            .await
            .context("UDP during fixed transfer")
    })?;
    Ok((
        json!({"bulk_mbps":(count*n*2) as f64*8e-6/duration.as_secs_f64(),
        "sent_target_reply":udp,"first_last_missing_upload":missing}),
        others,
        start,
        start + duration,
    ))
}
