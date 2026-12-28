//! Matched manual diagnostics. No speed threshold depends on the test host.
use super::*;
use soak::LoadRoute;

#[path = "short.rs"]
mod short;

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual matched H2 download-first and upload-first controls"]
async fn h2_profile_order() -> Result<()> {
    installed::compare_h2_order().await
}

// The resource soak deliberately uses constant payloads. Independently
// exercise its 16-flow, 64 KiB, 100 ms shape with a distinct tag per
// direction and flow, and a verified byte offset in every block.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn paced_blocks_preserve_flow_direction_and_order() -> Result<()> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
    for route in [LoadRoute::H2, LoadRoute::H3, LoadRoute::Auto] {
        let name = route.label();
        tokio::time::timeout_at(deadline, paced_blocks(route))
            .await
            .with_context(|| format!("numbered TCP transfers exceeded budget on {name}"))?
            .with_context(|| format!("numbered TCP transfers on {name}"))?;
    }
    Ok(())
}

async fn paced_blocks(route: LoadRoute) -> Result<()> {
    use client_report::read_control;
    use tokio::io::AsyncBufReadExt;

    const FLOWS: usize = 16;
    const SIZE: usize = 8 * BLOCK;
    const RATE: u64 = 10 * BLOCK as u64;
    let fixture = Fixture::for_transport(route.uses_h3(), 2 * FLOWS)?;
    let (mut server, metrics) =
        soak::prepare_routes(&fixture, [route; 2], true, None, Command::new(tested_cli())).await?;
    let mut client = client_report::control_client(fixture.directory.path())
        .stderr(Stdio::null())
        .spawn()?;
    let mut tx = client.stdin.take().unwrap();
    let mut lines = tokio::io::BufReader::new(client.stdout.take().unwrap()).lines();
    let first = timeout(Duration::from_secs(8), read_control(&mut lines, &fixture))
        .await
        .context("client startup timed out")??;
    ensure!(first["state"] == "listening");
    let socks: SocketAddr = serde_json::from_value(first["listeners"]["socks"].clone())?;
    let http: SocketAddr = serde_json::from_value(first["listeners"]["http"].clone())?;
    ensure!(
        [socks, http]
            .iter()
            .all(|addr| addr.ip() == std::net::Ipv4Addr::LOCALHOST && addr.port() != 0),
        "expected both client listeners on assigned loopback ports"
    );
    let mut pairs = Vec::new();
    for _ in 0..FLOWS {
        pairs.push(socks_pair(socks).await?);
    }
    let mut tasks = JoinSet::new();
    let start = Instant::now();
    for (i, (app, target)) in pairs.into_iter().enumerate() {
        let tag = i as u8;
        tasks.spawn(endpoint(app, SIZE, SIZE, RATE, BLOCK, start, tag));
        tasks.spawn(endpoint(target, SIZE, SIZE, RATE, BLOCK, start, !tag));
    }
    while let Some(done) = tasks.join_next().await {
        done??;
    }
    soak::wait_for_flows(metrics).await?;

    // EOF and the server's last flow can both precede client trailers.
    // Stop only after observing the client's own terminal counts.
    let check = |report: &serde_json::Value| -> Result<()> {
        let carrier = if route.uses_h3() {
            "h3_admitted"
        } else {
            "h2_admitted"
        };
        ensure!(report["tcp"][carrier] == FLOWS && report["tcp"]["flows_with_reply"] == FLOWS);
        soak::check_relay_ends(report, FLOWS)
    };
    loop {
        tx.write_all(b"\n").await?;
        let status = read_control(&mut lines, &fixture).await?;
        ensure!(status["state"] == "listening");
        let report = &status["report"];
        if report["tcp"]["active_relays"]
            .as_u64()
            .context("missing active relays")?
            == 0
        {
            check(report).context("before client shutdown")?;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    Cli::signal_pid(
        client.id().context("client exited before shutdown")?,
        "-TERM",
    )?;
    timeout(Duration::from_secs(5), async {
        let last = read_control(&mut lines, &fixture).await?;
        ensure!(last["state"] == "stopped");
        check(&last["report"]).context("after client shutdown")?;
        ensure!(client.wait().await?.success());
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("client did not stop")??;
    soak::wait_for_drained(metrics, true).await?;
    server.stop("-TERM").await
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
            let mut completed = 1;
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
                    completed += 1;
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
                soak::wait_for_flows(p.metrics).await?;
                p.client.stop("-INT").await?;
                soak::wait_for_drained(p.metrics, true).await?;
                let report = serde_json::from_slice(&std::fs::read(
                    fixture.directory.path().join("stats.json"),
                )?)?;
                soak::check_relay_ends(&report, completed)?;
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
    let (start, end, io) = file_interval(a, b, source, bytes).await?;
    Ok(((end - start).as_secs_f64(), io))
}

pub(super) async fn file_interval(
    a: TcpStream,
    b: TcpStream,
    source: &std::fs::File,
    bytes: u64,
) -> Result<(Instant, Instant, serde_json::Value)> {
    copy_interval(a, b, Some(source), bytes).await
}

// Use the same blocking sockets, block numbers and half-close order in both
// modes. The memory control generates and checks one block at a time.
pub(super) async fn copy_interval(
    a: TcpStream,
    b: TcpStream,
    source: Option<&std::fs::File>,
    bytes: u64,
) -> Result<(Instant, Instant, serde_json::Value)> {
    use std::io::{Read, Seek};
    let prepare = Instant::now();
    let chunk = bytes.min(BLOCK as u64) as usize;
    ensure!(
        chunk >= 8 && bytes.is_multiple_of(chunk as u64),
        "expected complete numbered blocks"
    );
    let blocks = bytes / chunk as u64;
    let mut out = source.map(|_| tempfile::tempfile()).transpose()?;
    let mut input = source.map(std::fs::File::try_clone).transpose()?;
    if let Some(file) = &mut input {
        ensure!(file.metadata()?.len() == bytes, "incorrect source size");
        file.rewind()?;
    }
    let mut sender = b.into_std()?;
    let mut receiver = a.into_std()?;
    for s in [&sender, &receiver] {
        s.set_nonblocking(false)?;
        s.set_read_timeout(Some(Duration::from_secs(10)))?;
        s.set_write_timeout(Some(Duration::from_secs(10)))?;
    }
    let start = Instant::now();
    let tx = tokio::task::spawn_blocking(move || -> Result<_> {
        let mut block = vec![0x5a; chunk];
        let mut reads = Duration::ZERO;
        for i in 0..blocks {
            if let Some(file) = &mut input {
                let read = Instant::now();
                file.read_exact(&mut block)?;
                reads += read.elapsed();
            } else {
                block[..8].copy_from_slice(&i.to_be_bytes());
            }
            sender.write_all(&block)?;
        }
        let written = Instant::now();
        sender.shutdown(std::net::Shutdown::Write)?;
        let closed = Instant::now();
        ensure!(sender.read(&mut [0])? == 0, "unexpected reverse payload");
        Ok((reads, [written, closed, Instant::now()]))
    });
    let rx = tokio::task::spawn_blocking(move || -> Result<_> {
        receiver.shutdown(std::net::Shutdown::Write)?;
        let closed = Instant::now();
        let mut full = closed;
        let mut block = vec![0; chunk];
        let mut expected = if out.is_none() {
            vec![0x5a; chunk]
        } else {
            Vec::new()
        };
        let mut writes = Duration::ZERO;
        for i in 0..blocks {
            receiver.read_exact(&mut block)?;
            full = Instant::now();
            if let Some(file) = &mut out {
                file.write_all(&block)?;
                writes += full.elapsed();
            } else {
                expected[..8].copy_from_slice(&i.to_be_bytes());
                ensure!(block == expected, "memory contents or order differ");
            }
        }
        ensure!(receiver.read(&mut [0])? == 0, "unexpected trailing payload");
        let eof = Instant::now();
        let mut flush = None;
        let mut sync = None;
        if let Some(file) = &mut out {
            // The file is unbuffered. Flush alone does not prove durability.
            let begin = Instant::now();
            file.flush()?;
            flush = Some(begin.elapsed().as_micros());
            let begin = Instant::now();
            file.sync_data()?;
            sync = Some(begin.elapsed().as_micros());
        }
        Ok((out, writes, flush, sync, [closed, full, eof]))
    });
    let (sent, received) = tokio::join!(tx, rx);
    let (reads, tx) = sent??;
    let (out, writes, flush, sync, rx) = received??;
    let end = Instant::now();
    let readback = if let Some(mut file) = out {
        file.rewind()?;
        let mut block = vec![0; chunk];
        let mut expected = vec![0x5a; chunk];
        for i in 0..blocks {
            expected[..8].copy_from_slice(&i.to_be_bytes());
            file.read_exact(&mut block)?;
            ensure!(block == expected, "file contents or order differ");
        }
        ensure!(
            file.read(&mut [0])? == 0,
            "unexpected trailing destination data"
        );
        Some(end.elapsed().as_micros())
    } else {
        None
    };
    // Overlapping reads and writes cannot be subtracted from elapsed time.
    // All endpoint completion timestamps use the transfer start as origin.
    let us = |t: Instant| (t - start).as_micros();
    Ok((
        start,
        end,
        json!({"read_us":source.map(|_|reads.as_micros()),"write_us":source.map(|_|writes.as_micros()),
            "flush_us":flush,"sync_us":sync,"prepare_us":start.duration_since(prepare).as_micros(),
            "readback_us":readback,"sender_write_us":us(tx[0]),"sender_shutdown_us":us(tx[1]),
            "sender_eof_us":us(tx[2]),"receiver_shutdown_us":us(rx[0]),
            "receiver_full_us":us(rx[1]),"receiver_eof_us":us(rx[2])}),
    ))
}

pub(super) fn file_source(size: u64) -> Result<std::fs::File> {
    let chunk = size.min(BLOCK as u64) as usize;
    let mut source = tempfile::tempfile()?;
    let mut block = vec![0x5a; chunk];
    for i in 0..size / chunk as u64 {
        block[..8].copy_from_slice(&i.to_be_bytes());
        source.write_all(&block)?;
    }
    source.sync_data()?;
    Ok(source)
}

const H3_SIZES_MIB: [usize; 5] = [8, 32, 64, 128, 256];

fn directions(n: usize) -> [(&'static str, usize, usize); 3] {
    [("download", 0, n), ("upload", n, 0), ("duplex", n, n)]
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
    let mut reference = json!({"compute_us":compute_us,"copy_us":copy_us,
        "plain_s":plain,"paced_s":paced,"cpu_s":after-before,"file_s":file});
    if std::env::var_os("MAVERICK_H3_SIZE_BLOCK").is_some() {
        for mib in H3_SIZES_MIB {
            for (direction, up, down) in directions(mib * MIB) {
                let (_, elapsed) = trial("direct", None, &tls, up, down, 0).await?;
                reference[format!("direct_{direction}_{mib}_s")] = json!(elapsed);
            }
        }
    }
    println!("reference {reference}");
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
        ensure!(
            matches!(mib, 1 | 4 | 8 | 16 | 32 | 64 | 128 | 256 | 1024),
            "unsupported file size"
        );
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

// An echo after the request FIN measures application progress through the
// whole proxy, including setup. Give each request its own target and ID.
async fn timed_echo(socks: SocketAddr, id: u64, due: Instant) -> Result<[Instant; 5]> {
    Ok(observed_echo(socks, id, due).await?.events)
}

pub(super) async fn observed_echo(
    socks: SocketAddr,
    id: u64,
    due: Instant,
) -> Result<ShortRequest> {
    let start = Instant::now();
    let mut setup = [due; 5];
    let (mut app, mut peer) = socks_pair_observed(socks, Some(&mut setup)).await?;
    let connected = Instant::now();
    let mut data = vec![0x57; 4096];
    data[..8].copy_from_slice(&id.to_be_bytes());
    let echo = async {
        let mut buf = vec![0; data.len()];
        peer.read_exact(&mut buf).await.context("target request")?;
        let full = Instant::now();
        ensure!(peer.read(&mut [0]).await? == 0, "extra request data");
        let eof = Instant::now();
        ensure!(buf == data, "incorrect request");
        let write = Instant::now();
        peer.write_all(&buf).await?;
        peer.shutdown().await?;
        Ok::<_, anyhow::Error>([write, full, eof])
    };
    let receive = async {
        let write = Instant::now();
        app.write_all(&data).await?;
        app.shutdown().await?;
        let mut reply = vec![0; data.len()];
        reply[0] = app.read_u8().await.context("first echo byte")?;
        let first = Instant::now();
        app.read_exact(&mut reply[1..]).await.context("echo body")?;
        let full = Instant::now();
        ensure!(app.read(&mut [0]).await? == 0, "extra echo data");
        let eof = Instant::now();
        ensure!(reply == data, "incorrect echo");
        Ok::<_, anyhow::Error>((
            [write, full, eof],
            [due, start, connected, first, Instant::now()],
        ))
    };
    let (target, (app, events)) = tokio::try_join!(echo, receive)?;
    Ok(ShortRequest {
        id,
        events,
        setup,
        target,
        app,
    })
}

// Match the same planned arrivals on both programs. A regular, frequent
// echo can keep a connection busy sending replies and mask the cost of
// starting a new request during an otherwise uninterrupted download.
fn request_offsets(timing: &str) -> Result<Vec<Duration>> {
    let (count, start, step, jitter): (u64, u64, u64, fn(u64) -> u64) = match timing {
        "regular" => (400, 250_000, 11_000, |_| 0),
        "varied" => (400, 200_000, 11_333, |i| {
            (i * 2393 + i * i * 97 + 3197) % 5297
        }),
        "sparse" => (120, 170_000, 38_500, |i| {
            (i * 7283 + i * i * 173 + 20123) % 23209
        }),
        _ => bail!("expected regular, varied or sparse request timing"),
    };
    Ok((0..count)
        .map(|i| Duration::from_micros(start + step * i + jitter(i)))
        .collect())
}

#[test]
fn request_plans_are_ordered_and_fit_the_window() -> Result<()> {
    for (timing, count) in [("regular", 400), ("varied", 400), ("sparse", 120)] {
        let offsets = request_offsets(timing)?;
        assert_eq!(offsets.len(), count);
        assert!(offsets.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(offsets[count - 1] < Duration::from_millis(4800));
        if timing == "regular" {
            assert_eq!(offsets[0], Duration::from_millis(250));
            assert_eq!(offsets[399], Duration::from_millis(4639));
        }
    }
    assert!(request_offsets("unknown").is_err());
    Ok(())
}

async fn request_window(route: LoadRoute, streams: u8, load: &str, timing: &str) -> Result<()> {
    use installed::window::transfer;
    let (one_request, one_reply) = match load {
        "duplex" => (false, false),
        "download" => (true, false),
        "upload" => (false, true),
        _ => bail!("expected duplex, download or upload bulk traffic"),
    };
    let planned = request_offsets(timing)?;
    let count = planned.len();
    let f = Fixture::for_transport(route.uses_h3(), 64)?;
    let mut pair = soak::start_observed_pair(&f, route, true).await?;
    let socks = pair.socks;
    timed_echo(socks, 0, Instant::now()).await?;
    let mut prepared = Vec::new();
    for _ in 0..streams {
        prepared.push(pressure_pair(socks, streams.into()).await?);
    }

    let mut transfers = JoinSet::new();
    let mut requests = JoinSet::new();
    let start = Instant::now();
    let end = start + Duration::from_secs(5);
    for (i, (a, b)) in prepared.into_iter().enumerate() {
        transfers.spawn(async move {
            let tag = 2 * i as u8;
            let (l, r) = tokio::try_join!(
                transfer(a, end, tag, one_request),
                transfer(b, end, tag + 1, one_reply)
            )?;
            ensure!(!one_request || l.0 == BLOCK, "expected one request block");
            ensure!(!one_reply || l.1 == BLOCK, "expected one reply block");
            ensure!(l.0 == r.1 && l.1 == r.0 && l.0 > 0 && l.1 > 0);
            Ok::<_, anyhow::Error>((i, [l.0, l.1], Instant::now()))
        });
    }
    // A slow reply must never postpone the next scheduled request.
    for (i, offset) in planned.into_iter().enumerate() {
        let at = start + offset;
        tokio::time::sleep_until(at.into()).await;
        requests.spawn(timed_echo(socks, i as u64 + 1, at));
    }
    let mut times = Vec::with_capacity(count);
    while let Some(done) = requests.join_next().await {
        times.push(done??);
    }
    ensure!(times.len() == count);
    let mut by_stream = vec![[0, 0]; usize::from(streams)];
    let mut drained = start;
    while let Some(done) = transfers.join_next().await {
        let (index, counts, at) = done??;
        by_stream[index] = counts;
        drained = drained.max(at);
    }
    let state = soak::metrics(pair.metrics).await?;
    soak::wait_for_flows(pair.metrics).await?;
    pair.client.stop("-TERM").await?;
    soak::wait_for_drained(pair.metrics, true).await?;
    pair.server.stop("-TERM").await?;
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(f.directory.path().join("stats.json"))?)?;
    let tcp = &report["tcp"];
    let expected = 1 + usize::from(streams) + count;
    soak::check_relay_ends(&report, expected)?;
    let carrier = if route.uses_h3() {
        "h3_admitted"
    } else {
        "h2_admitted"
    };
    ensure!(
        state["tcp_flows"] == expected
            && tcp[carrier] == expected
            && tcp["flows_with_reply"] == expected
            && tcp["open_failures"] == 0,
        "unexpected carrier or missing reply in scheduled requests"
    );
    let summary = |from: usize, to: usize| {
        let v: Vec<_> = times
            .iter()
            .map(|t| (t[to] - t[from]).as_secs_f64() * 1000.0)
            .collect();
        [50, 95, 99, 100].map(|p| percentile(&v, p))
    };
    println!(
        "scheduled_requests {}",
        json!({
            "route":route.label(), "bulk_streams":streams, "requests":times.len(),
            "bulk_load":load, "request_timing":timing,
            "window_seconds":(end-start).as_secs(),
            "started_in_window":times.iter().filter(|t| t[1] < end).count(),
            "in_window":times.iter().filter(|t| t[4] <= end).count(),
            "percentiles":[50,95,99,100], "start_delay_ms":summary(0,1),
            "setup_ms":summary(1,2), "first_byte_ms":summary(1,3),
            "first_from_plan_ms":summary(0,3),
            "elapsed_ms":summary(1,4), "from_plan_ms":summary(0,4),
            "verified_bytes":by_stream.iter().flatten().sum::<usize>(),
            "bulk_upload_download_bytes":by_stream,
            "bulk_seconds":(drained-start).as_secs_f64(),
            "connections_after_load":state["active_connections"],
            "h2_admitted":tcp["h2_admitted"], "h3_admitted":tcp["h3_admitted"],
            "queue_drops":state["h3_packet_queue_drops"]
        })
    );
    ensure!(state["active_connections"] == 1, "unexpected pool size");
    if route.uses_h3() {
        let pool = &report["h3_pool"];
        ensure!(
            pool["connections_created"] == 1 && pool["streams_reused"] == expected - 1,
            "expected every request on the warm H3 connection"
        );
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual independent request schedule with zero, one and four busy streams"]
async fn scheduled_requests() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "use --release");
    timeout(Duration::from_secs(180), async {
        let carriers: Vec<_> = routes()?.into_iter().flatten().collect();
        ensure!(!carriers.is_empty(), "select a proxy route");
        let timing = std::env::var("MAVERICK_REQUEST_TIMING").unwrap_or_else(|_| "regular".into());
        let load = std::env::var("MAVERICK_REQUEST_LOAD").unwrap_or_else(|_| "duplex".into());
        for route in carriers {
            for count in [0, 1, 4] {
                request_window(route, count, &load, &timing).await?;
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "native H2 progress with two paused readers on one connection"]
async fn paused_readers() -> Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SIZE: usize = 32 * MIB;
    timeout(Duration::from_secs(60), async {
        for route in [LoadRoute::H2, LoadRoute::H2Rustls] {
            let f = Fixture::for_transport(false, 16)?;
            let mut p = soak::start_observed_pair(&f, route, true).await?;
            for upload in [true, false] {
                println!(
                    "package trial: paused readers carrier={} upload={upload}",
                    route.label()
                );
                let established = socks_pair(p.socks).await?;
                let progress = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
                let mut tasks = JoinSet::new();
                let mut readers = Vec::new();
                for (i, tag) in [0xa5u8, 0xc3].into_iter().enumerate() {
                    let (app, target) = pressure_pair(p.socks, 2).await?;
                    let (mut tx, rx) = if upload { (app, target) } else { (target, app) };
                    readers.push((rx, !tag));
                    let counts = progress.clone();
                    tasks.spawn(async move {
                        let mut block = vec![tag; BLOCK];
                        for offset in (0..SIZE).step_by(BLOCK) {
                            block[..8].copy_from_slice(&(offset as u64).to_be_bytes());
                            tx.write_all(&block).await?;
                            counts[i].store(offset + BLOCK, Ordering::Relaxed);
                        }
                        tx.shutdown().await?;
                        ensure!(tx.read(&mut [0]).await? == 0);
                        Ok::<_, anyhow::Error>(())
                    });
                }

                // Verify that both producers really stopped making progress.
                // Leave both readers open and unread until the probes finish.
                let counts = || progress.each_ref().map(|v| v.load(Ordering::Relaxed));
                loop {
                    let before = counts();
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    if let Some(done) = tasks.try_join_next() {
                        done??;
                        bail!("early writer exit");
                    }
                    ensure!(!before.contains(&SIZE), "reader never exerted backpressure");
                    if before == counts() && before.iter().all(|&n| n >= MIB) {
                        break;
                    }
                }
                let start = Instant::now();
                tokio::try_join!(
                    exchange(established, 4096, 4096, 0),
                    timed_echo(p.socks, 1, start)
                )?;
                let state = soak::metrics(p.metrics).await?;
                ensure!(state["active_connections"] == 1);
                println!(
                    "paused_readers {}",
                    json!({
                        "route":route.label(), "upload":upload, "bytes_before_resume":counts(),
                        "probe_ms":start.elapsed().as_secs_f64()*1000.
                    })
                );
                for (rx, tag) in readers {
                    tasks.spawn(endpoint(rx, 0, SIZE, 0, BLOCK, Instant::now(), tag));
                }
                while let Some(done) = tasks.join_next().await {
                    done??;
                }
                soak::wait_for_drained(p.metrics, false).await?;
            }
            p.client.stop("-TERM").await?;
            soak::wait_for_drained(p.metrics, true).await?;
            p.server.stop("-TERM").await?;
            let report =
                serde_json::from_slice(&std::fs::read(f.directory.path().join("stats.json"))?)?;
            // Each direction uses two blocked writers and two successful probes.
            soak::check_relay_ends(&report, 2 * (2 + 2))?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("H2 sharing or recovery timed out with two paused readers")?
}
