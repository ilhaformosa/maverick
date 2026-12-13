//! Local comparison of the native executables already checked by the
//! installer drill. All traffic and metrics stay on loopback. Rate and CPU
//! are observations, never thresholds tied to shared runner speed.
use super::*;
use soak::{LoadRoute, ObservedPair};
use std::ffi::OsStr;
use tokio::net::UdpSocket;

async fn pair(
    fixture: &Fixture,
    route: LoadRoute,
    client: &OsStr,
    server: &OsStr,
    report: bool,
    workers: Option<usize>,
) -> Result<ObservedPair> {
    let mut client = Command::new(client);
    let mut server = Command::new(server);
    if let Some(count) = workers {
        client.env("TOKIO_WORKER_THREADS", count.to_string());
        server.env("TOKIO_WORKER_THREADS", count.to_string());
    }
    soak::start_programs(fixture, route, report, None, client, server).await
}

async fn mixed_versions(old: &OsStr, new: &OsStr, new_client: bool) -> Result<()> {
    let fixture = Fixture::for_transport(true, 8)?;
    let (client, server) = if new_client { (new, old) } else { (old, new) };
    let mut p = pair(&fixture, LoadRoute::H3, client, server, new_client, None).await?;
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

// Linux ps rounds short process CPU times to whole seconds. Read just the
// two process tick counts from /proc (stat fields 14 and 15).
#[cfg(target_os = "linux")]
fn cpu_times(p: &ObservedPair) -> Result<[f64; 2]> {
    let result = Command::new("getconf").arg("CLK_TCK").output()?;
    ensure!(result.status.success());
    let hz = std::str::from_utf8(&result.stdout)?.trim().parse::<u64>()?;
    ensure!(hz > 0);
    let read = |pid| -> Result<f64> {
        let raw = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
        let (_, fields) = raw.rsplit_once(')').context("missing process counters")?;
        let mut counters = fields.split_whitespace().skip(11);
        let user: u64 = counters.next().context("missing user time")?.parse()?;
        let sys: u64 = counters.next().context("missing system time")?.parse()?;
        Ok((user + sys) as f64 / hz as f64)
    };
    Ok([read(p.client.child.id())?, read(p.server.child.id())?])
}

#[cfg(not(target_os = "linux"))]
fn cpu_times(p: &ObservedPair) -> Result<[f64; 2]> {
    cpu(p)
}

async fn profile(
    exe: &OsStr,
    route: LoadRoute,
    candidate: bool,
    workers: Option<usize>,
) -> Result<()> {
    let fixture = Fixture::for_transport(route.uses_h3(), 16)?;
    let mut p = pair(&fixture, route, exe, exe, candidate, workers).await?;
    let tls = identity()?;
    let run = async |up, down| trial(route.label(), Some(p.socks), &tls, up, down, 0).await;
    let (first, _) = run(BLOCK, BLOCK).await?;
    let before = cpu_times(&p)?;
    let n = 64 * MIB;
    let mut samples = Vec::new();
    for _ in 0..3 {
        let (setup, down) = run(0, n).await?;
        let (_, up) = run(n, 0).await?;
        let (_, duplex) = run(n, n).await?;
        samples.push(json!({
            "setup_ms":setup,
            "download_mbps":n as f64*8.0/1e6/down,
            "upload_mbps":n as f64*8.0/1e6/up,
            "duplex_mbps":n as f64*16.0/1e6/duplex
        }));
    }
    let after = cpu_times(&p)?;
    let target = Arc::new(TcpListener::bind("127.0.0.1:0").await?);
    let started = Instant::now();
    flow_batch(p.socks, &target, 8, 128 * 1024).await?;
    let burst_ms = started.elapsed().as_secs_f64() * 1000.0;
    let state = soak::metrics(p.metrics).await?;
    p.client.stop("-INT").await?;
    ensure!(state["tcp_flows"] == 18);
    // The previous stable CLI predates --report. Validate its admissions at the server.
    let stats: serde_json::Value = if candidate {
        serde_json::from_slice(&std::fs::read(fixture.directory.path().join("stats.json"))?)?
    } else {
        serde_json::Value::Null
    };
    let carrier = if route.uses_h3() {
        "h3_admitted"
    } else {
        "h2_admitted"
    };
    if candidate {
        ensure!(stats["tcp"][carrier] == 18 && stats["tcp"]["open_failures"] == 0);
    }
    if candidate && route.uses_h3() {
        ensure!(
            stats["h3_pool"]["streams_reused"]
                .as_u64()
                .context("missing reuse count")?
                >= 8
        );
    }
    let gib = (12 * n) as f64 / (1024. * 1024. * 1024.);
    println!(
        "native_profile {}",
        json!({
            "candidate":candidate, "carrier":route.label(), "worker_override":workers,
            "cold_open_ms":first, "samples":samples, "eight_flows_ms":burst_ms,
            "client_cpu_per_gib":(after[0]-before[0])/gib,
            "server_cpu_per_gib":(after[1]-before[1])/gib,
            "queue_drops":state["h3_packet_queue_drops"],
            "h3_pool":stats["h3_pool"]
        })
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual native package comparison, including Linux workers"]
async fn compare_packages() -> Result<()> {
    let old = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline")?;
    let new = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing candidate")?;
    timeout(Duration::from_secs(150), async {
        for route in [LoadRoute::H2, LoadRoute::H3] {
            profile(&old, route, false, None).await?;
            profile(&new, route, true, None).await?;
        }
        if cfg!(target_os = "linux") {
            for workers in [1, 2, 4] {
                profile(&new, LoadRoute::H3, true, Some(workers)).await?;
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("native package comparison timed out")?
}
