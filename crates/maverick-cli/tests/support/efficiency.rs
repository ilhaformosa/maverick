//! Matched manual diagnostics. No speed threshold depends on the test host.
use super::*;
use soak::LoadRoute;

// A paired comparison can interleave one route at a time. The default
// matrices keep their complete historical coverage and order.
fn routes() -> Result<Vec<Option<LoadRoute>>> {
    std::env::var("MAVERICK_SINGLE_ROUTES")
        .unwrap_or_else(|_| "direct,h2-rustls,h2,h3,auto".into())
        .split(',')
        .map(|name| {
            Ok(match name {
                "direct" => None,
                "h2-rustls" => Some(LoadRoute::H2Rustls),
                "h2" => Some(LoadRoute::H2),
                "h3" => Some(LoadRoute::H3),
                "auto" => Some(LoadRoute::Auto),
                _ => bail!("unsupported single stream route"),
            })
        })
        .collect()
}

// Every cell transfers the same number of verified bytes at the same rate.
// Vary the write boundary and phase without assuming how TCP will split it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual H2 CPU and write-boundary comparison"]
async fn h2_boundaries() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "use --release");
    timeout(Duration::from_secs(180), async {
        let fixture = Fixture::for_transport(false, 32)?;
        let mut p = soak::start_observed_pair(&fixture, LoadRoute::H2, false).await?;
        const RATE: usize = 10 * BLOCK;
        const SIZE: usize = 4 * RATE;
        for chunk in [4096, 16384, 61440, 65481, 65517, BLOCK, 2 * BLOCK] {
            for stagger in [false, true] {
                let target = TcpListener::bind("127.0.0.1:0").await?;
                let mut peers = Vec::new();
                for _ in 0..16 {
                    let (local, status) = socks_connect(p.socks, target.local_addr()?).await?;
                    ensure!(status == 0);
                    peers.push((local, target.accept().await?.0));
                }
                let before = cpu(&p)?;
                let start = Instant::now();
                let mut tasks = JoinSet::new();
                let period = Duration::from_secs_f64(chunk as f64 / RATE as f64);
                for (i, (local, remote)) in peers.into_iter().enumerate() {
                    let at = if stagger {
                        start + period * i as u32 / 16
                    } else {
                        start
                    };
                    tasks.spawn(async move {
                        tokio::try_join!(
                            endpoint(local, SIZE, SIZE, RATE as u64, chunk, at, 0xa5),
                            endpoint(remote, SIZE, SIZE, RATE as u64, chunk, at, 0x5a)
                        )
                    });
                }
                while let Some(done) = tasks.join_next().await {
                    done??;
                }
                let seconds = start.elapsed().as_secs_f64();
                let after = cpu(&p)?;
                let mib = (SIZE * 32) as f64 / MIB as f64;
                println!(
                    "boundary {}",
                    json!({"chunk":chunk,"stagger":stagger,"mib":mib,"seconds":seconds,
                    "client_ms_mib":(after[0]-before[0])*1000./mib,
                    "server_ms_mib":(after[1]-before[1])*1000./mib})
                );
            }
        }
        p.client.stop("-INT").await?;
        soak::wait_for_drained(p.metrics, true).await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("boundary comparison timed out")?
}

// Measure CPU for each direction independently. Keep the historical matrix
// intact, including its order and inclusion of transfers as small as 8 MiB.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "long single streams and high-rate sources on loopback"]
async fn single_streams() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "use --release");
    timeout(Duration::from_secs(540), async {
        let tls = identity()?;
        for route in routes()? {
            let fixture = Fixture::for_transport(route.is_some_and(LoadRoute::uses_h3), 16)?;
            let mut pair = match route {
                Some(r) => Some(soak::start_observed_pair(&fixture, r, true).await?),
                None => None,
            };
            let socks = pair.as_ref().map(|p| p.socks);
            let label = route.map_or("direct", LoadRoute::label);
            trial(label, socks, &tls, BLOCK, BLOCK, 0).await?;
            for (mib, rate) in [(1024, 0), (4096, 0), (128, 2500), (128, 5000), (128, 10000)] {
                let n = mib * MIB;
                for (direction, up, down) in
                    [("download", 0, n), ("upload", n, 0), ("duplex", n, n)]
                {
                    if (rate > 0 || mib == 4096) && up > 0 {
                        continue;
                    }
                    let before = pair.as_ref().map(cpu).transpose()?;
                    let (setup_ms, seconds) = trial(label, socks, &tls, up, down, rate).await?;
                    let gib = (up + down) as f64 / (1024. * MIB as f64);
                    let after = pair.as_ref().map(cpu).transpose()?;
                    let usage = after
                        .zip(before)
                        .map(|(a, b)| [(a[0] - b[0]) / gib, (a[1] - b[1]) / gib]);
                    let drops = match &pair {
                        Some(p) => soak::metrics(p.metrics).await?["h3_packet_queue_drops"].clone(),
                        None => serde_json::Value::Null,
                    };
                    println!(
                        "single {}",
                        json!({
                            "route":label, "mib":mib, "direction":direction, "rate":rate,
                            "setup_ms":setup_ms, "seconds":seconds,
                            "mbit_s":(up + down) as f64 * 8.0 / 1e6 / seconds,
                            "client_server_cpu_s_gib":usage, "cumulative_queue_drops":drops
                        })
                    );
                }
            }
            if let Some(p) = &mut pair {
                p.client.stop("-INT").await?;
                soak::wait_for_drained(p.metrics, true).await?;
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("single streams exceeded budget")?
}

// File-backed control. Setup, source generation and a second read for
// verification are outside the timer. Include a destination sync in it.
// This intentionally uses the OS file cache, never a cold-disk claim.
async fn copy_file(
    a: TcpStream,
    b: TcpStream,
    source: &std::fs::File,
    bytes: u64,
) -> Result<(f64, serde_json::Value)> {
    use std::io::{Read, Seek};
    let mut out = tempfile::tempfile()?;
    let mut input = source.try_clone()?;
    input.rewind()?;
    let mut sender = b.into_std()?;
    let mut receiver = a.into_std()?;
    for s in [&sender, &receiver] {
        s.set_nonblocking(false)?;
        s.set_read_timeout(Some(Duration::from_secs(10)))?;
        s.set_write_timeout(Some(Duration::from_secs(10)))?;
    }
    let start = Instant::now();
    let tx = tokio::task::spawn_blocking(move || -> Result<Duration> {
        let mut block = vec![0; BLOCK];
        let mut reads = Duration::ZERO;
        for _ in 0..bytes / BLOCK as u64 {
            let read = Instant::now();
            input.read_exact(&mut block)?;
            reads += read.elapsed();
            sender.write_all(&block)?;
        }
        sender.shutdown(std::net::Shutdown::Write)?;
        ensure!(sender.read(&mut [0])? == 0);
        Ok(reads)
    });
    let rx = tokio::task::spawn_blocking(move || -> Result<_> {
        receiver.shutdown(std::net::Shutdown::Write)?;
        let mut block = vec![0; BLOCK];
        let mut writes = Duration::ZERO;
        for _ in 0..bytes / BLOCK as u64 {
            receiver.read_exact(&mut block)?;
            let write = Instant::now();
            out.write_all(&block)?;
            writes += write.elapsed();
        }
        ensure!(receiver.read(&mut [0])? == 0);
        let sync = Instant::now();
        out.sync_data()?;
        Ok((out, writes, sync.elapsed()))
    });
    let (sent, received) = tokio::join!(tx, rx);
    let reads = sent??;
    let (mut file, writes, sync) = received??;
    let seconds = start.elapsed().as_secs_f64();
    file.rewind()?;
    let mut block = vec![0; BLOCK];
    let mut expected = vec![0x5a; BLOCK];
    for i in 0..bytes / BLOCK as u64 {
        expected[..8].copy_from_slice(&i.to_be_bytes());
        file.read_exact(&mut block)?;
        ensure!(block == expected, "file contents or order differ");
    }
    // Reads can overlap both writes and transmission. Do not subtract
    // their sum from elapsed time to infer a network-only duration.
    Ok((
        seconds,
        json!({"read_us":reads.as_micros(),"write_us":writes.as_micros(),"sync_us":sync.as_micros()}),
    ))
}

fn file_source(size: u64) -> Result<std::fs::File> {
    let mut source = tempfile::tempfile()?;
    let mut block = vec![0x5a; BLOCK];
    for i in 0..size / BLOCK as u64 {
        block[..8].copy_from_slice(&i.to_be_bytes());
        source.write_all(&block)?;
    }
    source.sync_data()?;
    Ok(source)
}

// Run between complete blocks, never alongside a measured CLI. These
// controls expose changes in host speed without adjusting the CLI scores.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual transport comparison controls"]
async fn host_reference() -> Result<()> {
    use std::hint::black_box;
    ensure!(!cfg!(debug_assertions), "use --release");
    let tls = identity()?;
    let [before] = soak::process_times([std::process::id()])?;
    let start = Instant::now();
    let mut sum = black_box(1_u64);
    for i in 0..16_000_000 {
        sum = sum.wrapping_mul(31).wrapping_add(i);
    }
    black_box(sum);
    let compute_us = start.elapsed().as_micros();
    let src = vec![0x5a; 8 * MIB];
    let mut dst = src.clone();
    let start = Instant::now();
    for _ in 0..32 {
        black_box(&mut dst).copy_from_slice(black_box(&src));
    }
    let copy_us = start.elapsed().as_micros();
    ensure!(dst == src);
    let (_, plain) = trial("plain", None, &tls, 0, 128 * MIB, 0).await?;
    let (_, paced) = trial("plain", None, &tls, 0, 8 * MIB, 168).await?;
    let [after] = soak::process_times([std::process::id()])?;
    let file = if std::env::var_os("MAVERICK_REFERENCE_FILE").is_some() {
        let size = (64 * MIB) as u64;
        let source = file_source(size)?;
        let (a, b) = local_pair().await?;
        Some(copy_file(a, b, &source, size).await?.0)
    } else {
        None
    };
    println!(
        "reference {}",
        json!({"compute_us":compute_us,"copy_us":copy_us,
        "plain_s":plain,"paced_s":paced,"cpu_s":after-before,"file_s":file})
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual local file reads, writes and flush"]
async fn file_transfer() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "use --release");
    timeout(Duration::from_secs(180), async {
        let tls = identity()?;
        let mib = std::env::var("MAVERICK_FILE_MIB")
            .unwrap_or_else(|_| "256".into())
            .parse::<usize>()?;
        ensure!(matches!(mib, 256 | 1024), "expected a 256 or 1024 MiB file");
        let size = (mib * MIB) as u64;
        let source = file_source(size)?;
        for route in routes()? {
            let fixture = Fixture::for_transport(route.is_some_and(LoadRoute::uses_h3), 8)?;
            let mut pair = match route {
                Some(r) => Some(soak::start_observed_pair(&fixture, r, false).await?),
                None => None,
            };
            let label = route.map_or("direct", LoadRoute::label);
            for repeat in 0..3 {
                let (a, b) = open(
                    label,
                    pair.as_ref().map(|p| p.socks),
                    &tls,
                    &mut JoinSet::new(),
                )
                .await?;
                let before = pair.as_ref().map(cpu).transpose()?;
                let (seconds, io) = copy_file(a, b, &source, size).await?;
                let after = pair.as_ref().map(cpu).transpose()?;
                let usage = after.zip(before).map(|(end, start)| {
                    let gib = mib as f64 / 1024.;
                    [(end[0] - start[0]) / gib, (end[1] - start[1]) / gib]
                });
                println!(
                    "file_copy {}",
                    json!({"route":label,"repeat":repeat,"bytes":size,"mib":mib,"io":io,
                        "file_cpu_s_gib":usage,
                        "seconds":seconds,"mbit_s":size as f64*8./1e6/seconds})
                );
            }
            if let Some(p) = &mut pair {
                p.client.stop("-INT").await?;
                soak::wait_for_drained(p.metrics, true).await?;
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("file test timed out")?
}

// Sample the same server as independent client processes enter and leave.
// Count the actual connections. A first TLS handshake warms other state too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "manual server memory and descriptor samples, requires ps and lsof"]
async fn connection_memory() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "use --release");
    timeout(Duration::from_secs(90), async {
        let fixture = Fixture::for_transport(true, 32)?;
        let mut pair = soak::start_observed_pair(&fixture, LoadRoute::H3, false).await?;
        let server = pair.server.child.id();
        let tls = identity()?;
        for cycle in 0..3 {
            let mut clients = Vec::new();
            let before = soak::process_usage(server)?;
            let mut samples = Vec::new();
            for n in 1..=8 {
                let mut client = Cli::start(fixture.directory.path(), "client", "client.yaml")?;
                let proxy = client.ready(SOCKS_READY).await?;
                client.ready(HTTP_READY).await?;
                trial("h3", Some(proxy), &tls, 4096, 4096, 0).await?;
                clients.push(client);
                let state = soak::metrics(pair.metrics).await?;
                ensure!(state["active_connections"] == n, "unexpected pool size");
                samples.push(soak::process_usage(server)?);
            }
            for client in &mut clients {
                client.stop("-INT").await?;
            }
            soak::wait_for_drained(pair.metrics, true).await?;
            println!(
                "connections {}",
                json!({"cycle":cycle, "before":before, "one_to_eight":samples, "drained":soak::process_usage(server)?})
            );
        }
        pair.client.stop("-INT").await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("connection sampling timed out")?
}
