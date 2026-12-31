//! Matched manual transfers. Only the actual CLI processes count toward proxy CPU.
use super::*;
use serde_json::json;
use tokio::task::JoinSet;
use tokio_rustls::{TlsAcceptor, TlsConnector};

#[path = "efficiency.rs"]
mod efficiency;
#[path = "installed.rs"]
mod installed;

// Use the original workload functions, outside all installed release gates.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual synthetic Mac datagram observation"]
async fn ingress_window() -> Result<()> {
    let exe = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing executable")?;
    ensure!(
        cfg!(debug_assertions)
            && cfg!(target_os = "macos")
            && Path::new(&exe).is_absolute()
            && std::env::var_os("TOKIO_WORKER_THREADS").is_none()
    );
    match std::env::var("MAVERICK_INGRESS_CASE")?.as_str() {
        "timed" => installed::ingress(&exe, false).await,
        "fixed" => installed::ingress(&exe, true).await,
        "return" => installed::startup::ingress(&exe).await,
        _ => bail!("unexpected ingress workload"),
    }
}

// Keep the opt-in control matrix outside the installed release gate.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual H3 delivery and scheduling controls"]
async fn delivery_controls() -> Result<()> {
    installed::controls::compare().await
}

// Keep this separate from both historical workloads. In particular, the
// installer selects ignored tests by the bulk::installed:: prefix.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual target admission, concurrent probes and recovery"]
async fn startup_controls() -> Result<()> {
    installed::startup::compare().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual comparison of Linux client and server worker counts"]
async fn role_comparison() -> Result<()> {
    installed::startup::compare_roles().await
}

// Only a subprocess of the opt-in single-association control runs this
// helper. Keep its name outside the installed release test prefix.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an inherited UDP socket and private control channel"]
async fn startup_udp_endpoint() -> Result<()> {
    installed::startup::isolated_endpoint().await
}

const MIB: usize = 1024 * 1024;
const BLOCK: usize = 64 * 1024;
const SHORT: usize = 32;

struct ShortRequest {
    id: u64,
    events: [Instant; 5], // due, start, connected, first reply byte, done
    setup: [Instant; 5],
    // Each endpoint records its first write, full read and read EOF.
    // A duplex target may write before it reads. An echo target cannot.
    target: [Instant; 3],
    app: [Instant; 3],
}

struct Tls(TlsConnector, TlsAcceptor);

fn identity() -> Result<Tls> {
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let leaf = cert.cert.der().clone();
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
    let server = rustls::ServerConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
        .with_no_client_auth()
        .with_single_cert(vec![leaf.clone()], key.into())?;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(leaf)?;
    let mut client =
        rustls::ClientConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
            .with_root_certificates(roots)
            .with_no_client_auth();
    client.resumption = rustls::client::Resumption::disabled();
    Ok(Tls(Arc::new(client).into(), Arc::new(server).into()))
}

async fn local_pair() -> Result<(TcpStream, TcpStream)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let (a, (b, _)) = tokio::try_join!(
        TcpStream::connect(listener.local_addr()?),
        listener.accept()
    )?;
    Ok((a, b))
}

async fn forward<S>(mut local: TcpStream, mut middle: S) -> Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    tokio::io::copy_bidirectional_with_sizes(&mut local, &mut middle, BLOCK, BLOCK).await?;
    Ok(())
}

async fn socks_pair(proxy: SocketAddr) -> Result<(TcpStream, TcpStream)> {
    socks_pair_observed(proxy, None).await
}

async fn socks_pair_observed(
    proxy: SocketAddr,
    mut stages: Option<&mut [Instant; 5]>,
) -> Result<(TcpStream, TcpStream)> {
    let target = TcpListener::bind("127.0.0.1:0").await?;
    if let Some(times) = &mut stages {
        times[0] = Instant::now();
    }
    let (a, status) =
        socks_connect_observed(proxy, target.local_addr()?, stages.as_deref_mut()).await?;
    ensure!(status == 0, "local benchmark admission rejected");
    if let Some(times) = stages {
        times[4] = Instant::now();
    }
    Ok((a, target.accept().await?.0))
}

async fn pressure_pair(socks: SocketAddr, pairs: usize) -> Result<(TcpStream, TcpStream)> {
    let pair = socks_pair(socks).await?;
    if cfg!(target_os = "macos") && pairs > 1 {
        // Share the original four-client budget (16 blocks per direction)
        // across the test writers. Keep writing without a rate limit.
        let send_bytes = 16 * BLOCK / pairs;
        for stream in [&pair.0, &pair.1] {
            socket2::SockRef::from(stream).set_send_buffer_size(send_bytes)?;
        }
    }
    Ok(pair)
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn exiting_peer_during_download_keeps_shared_listener_live() -> Result<()> {
    timeout(Duration::from_secs(30), async {
        let fixture = Fixture::for_transport(true, 16)?;
        let mut p = soak::start_observed_pair(&fixture, soak::LoadRoute::H3, false).await?;
        let tls = identity()?;
        trial("h3", Some(p.socks), &tls, 0, 2 * MIB, 0).await?;
        for _ in 0..2 {
            let mut other = Cli::start(fixture.directory.path(), "client", "client.yaml")?;
            let socks = other.ready(SOCKS_READY).await?;
            other.ready(HTTP_READY).await?;
            let (mut app, mut target) = socks_pair(socks).await?;
            let mut source = tokio::io::repeat(7);
            let mut buf = vec![0; 512 * 1024];
            tokio::select! {
                result = app.read_exact(&mut buf) => { result?; }
                _ = tokio::io::copy(&mut source, &mut target) => bail!("download ended before peer exit"),
            }
            ensure!(buf.iter().all(|&x| x == 7));
            // Kill and reap just this fixture client, leaving replies in
            // flight. A late ICMP error used to take down both listeners.
            drop(other);
            drop(app);
            tokio::time::sleep(Duration::from_millis(25)).await;
            soak::metrics(p.metrics).await?;
            trial("h3", Some(p.socks), &tls, 128 * 1024, 2 * MIB, 0).await?;
            ensure!(p.server.child.try_wait()?.is_none());
        }
        p.client.stop("-INT").await?;
        p.server.stop("-INT").await?;
        Ok::<_, anyhow::Error>(())
    }).await?
}

// Controls have the same three socket pairs as SOCKS / H2. Neither control
// authenticates a Maverick user or encodes frames. TLS uses fresh TLS 1.3.
async fn open(
    route: &str,
    socks: Option<SocketAddr>,
    tls: &Tls,
    tasks: &mut JoinSet<Result<()>>,
) -> Result<(TcpStream, TcpStream)> {
    if let Some(proxy) = socks {
        return socks_pair(proxy).await;
    }
    let (a, b) = local_pair().await?;
    if route == "direct" {
        return Ok((a, b));
    }
    let (c, d) = local_pair().await?;
    let (e, f) = local_pair().await?;
    if route == "tls" {
        let name = rustls::pki_types::ServerName::try_from("localhost")?;
        let (client, server) = tokio::try_join!(tls.0.connect(name, c), tls.1.accept(d))?;
        tasks.spawn(forward(b, client));
        tasks.spawn(forward(e, server));
    } else {
        ensure!(route == "plain");
        tasks.spawn(forward(b, c));
        tasks.spawn(forward(e, d));
    }
    Ok((a, f))
}

async fn endpoint(
    stream: TcpStream,
    send: usize,
    receive: usize,
    bytes_per_second: u64,
    chunk: usize,
    started: Instant,
    sender: u8,
) -> Result<()> {
    endpoint_observed(
        stream,
        [send, receive],
        bytes_per_second,
        chunk,
        started,
        sender,
        None,
    )
    .await
}

// Only the 4 KiB duplex probes request timestamps. Keep the same numbered
// data, independent halves, buffers and checks as the larger transfers.
async fn endpoint_observed(
    stream: TcpStream,
    [send, receive]: [usize; 2],
    bytes_per_second: u64,
    chunk: usize,
    started: Instant,
    sender: u8,
    stamps: Option<&mut [Instant; 4]>,
) -> Result<()> {
    let (mut write, mut reads) = stamps.map(|s| s.split_at_mut(1)).unzip();
    let side = match sender {
        0xa5 => "application",
        0x5a => "target",
        _ => "TCP endpoint",
    };
    let (mut reader, mut writer) = stream.into_split();
    let tx = async {
        let mut block = vec![sender; chunk];
        for offset in (0..send).step_by(chunk) {
            let n = chunk.min(send - offset);
            block[..8].copy_from_slice(&(offset as u64).to_be_bytes());
            if bytes_per_second > 0 {
                let due = Duration::from_secs_f64((offset + n) as f64 / bytes_per_second as f64);
                if started.elapsed() < due {
                    tokio::time::sleep_until((started + due).into()).await;
                }
            }
            if let Some(at) = write.take() {
                at[0] = Instant::now();
            }
            writer
                .write_all(&block[..n])
                .await
                .with_context(|| format!("{side} writing block at offset {offset} of {send}"))?;
        }
        writer
            .shutdown()
            .await
            .with_context(|| format!("{side} shutting down after {send} bytes"))?;
        Ok::<_, anyhow::Error>(())
    };
    let rx = async {
        let mut block = vec![0; chunk];
        let mut expected = vec![!sender; chunk];
        for offset in (0..receive).step_by(chunk) {
            let n = chunk.min(receive - offset);
            expected[..8].copy_from_slice(&(offset as u64).to_be_bytes());
            // Observe the first positive read without forcing a one-byte
            // syscall or waiting for all 4 KiB before taking the sample.
            let prefix = if let Some(at) = reads.as_mut().filter(|_| offset == 0) {
                let bytes = reader.read(&mut block[..n]).await?;
                ensure!(bytes > 0, "{side} closed before the first byte");
                at[0] = Instant::now();
                bytes
            } else {
                0
            };
            reader
                .read_exact(&mut block[prefix..n])
                .await
                .with_context(|| {
                    format!("{side} reading block after {offset} verified bytes of {receive}")
                })?;
            if let Some(at) = &mut reads {
                at[1] = Instant::now();
            }
            ensure!(block[..n] == expected[..n], "wrong payload or order");
        }
        ensure!(
            reader.read(&mut [0]).await.with_context(|| format!(
                "{side} waiting for EOF after {receive} verified bytes"
            ))? == 0,
            "unexpected extra data"
        );
        if let Some(at) = reads {
            at[2] = Instant::now();
        }
        Ok::<_, anyhow::Error>(())
    };
    tokio::try_join!(tx, rx)?;
    Ok(())
}

#[tokio::test]
async fn duplex_timing_requires_the_full_block_and_eof() -> Result<()> {
    timeout(Duration::from_secs(5), async {
        for bytes in [4095, 4096, 4097] {
            let (app, mut target) = local_pair().await?;
            let mut reply = vec![0x5a; bytes];
            reply[..8].fill(0); // First block starts at offset zero.
            target.write_all(&reply).await?;
            target.shutdown().await?;
            let start = Instant::now();
            let mut stamps = [start; 4];
            let result =
                endpoint_observed(app, [4096; 2], 0, BLOCK, start, 0xa5, Some(&mut stamps)).await;
            if bytes == 4096 {
                result?;
                assert!(stamps[1..].is_sorted());
            } else {
                assert!(result.is_err());
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

async fn trial(
    route: &str,
    socks: Option<SocketAddr>,
    tls: &Tls,
    upload: usize,
    download: usize,
    rate: u64,
) -> Result<(f64, f64)> {
    let mut relays = JoinSet::new();
    let started = Instant::now();
    let pair = open(route, socks, tls, &mut relays)
        .await
        .context("opening benchmark TCP connection")?;
    let setup_ms = started.elapsed().as_secs_f64() * 1000.0;
    let seconds = exchange(pair, upload, download, rate).await?;
    while let Some(r) = relays.join_next().await {
        r??;
    }
    Ok((setup_ms, seconds))
}

async fn exchange(
    (a, b): (TcpStream, TcpStream),
    upload: usize,
    download: usize,
    rate: u64,
) -> Result<f64> {
    let data = Instant::now();
    tokio::try_join!(
        endpoint(a, upload, download, rate * 125_000, BLOCK, data, 0xa5),
        endpoint(b, download, upload, rate * 125_000, BLOCK, data, 0x5a)
    )?;
    Ok(data.elapsed().as_secs_f64())
}

fn cpu(pair: &soak::ObservedPair) -> Result<[f64; 2]> {
    soak::process_times([pair.client.child.id(), pair.server.child.id()])
}

async fn measure(route: &str, tls: &Tls, paced: bool) -> Result<()> {
    use soak::LoadRoute;
    let carrier = match route {
        "h2" => Some(LoadRoute::H2),
        "h2-rustls" => Some(LoadRoute::H2Rustls),
        "h3" => Some(LoadRoute::H3),
        "auto" => Some(LoadRoute::Auto),
        "direct" | "plain" | "tls" => None,
        _ => bail!("unknown measurement route"),
    };
    let h3 = carrier.is_some_and(LoadRoute::uses_h3);
    let fixture = carrier
        .map(|mode| Fixture::for_transport(mode.uses_h3(), 16))
        .transpose()?;
    let pair = if let (Some(mode), Some(fixture)) = (carrier, &fixture) {
        Some(soak::start_observed_pair(fixture, mode, true).await?)
    } else {
        None
    };
    let socks = pair.as_ref().map(|p| p.socks);
    // First transfer uses fresh processes/pool. Every subsequent trial opens
    // a new end-to-end stream. H2 and H3 can both reuse the outer connection.
    let (cold, seconds) = timeout(
        Duration::from_secs(25),
        trial(route, socks, tls, 0, 32 * MIB, 0),
    )
    .await??;
    println!(
        "bulk_cold {}",
        json!({"route":route,"paced":paced,"mib":32,"setup_ms":cold,
        "mbit_s":(32*MIB) as f64 * 8.0 / 1e6 / seconds})
    );
    let mut count = 1;
    let before = pair.as_ref().map(cpu).transpose()?;
    let mut total = 0;
    let rates: &[u64] = if paced { &[100, 500, 1000, 2500] } else { &[0] };
    let sizes: &[usize] = if paced { &[32] } else { &[8, 32, 128, 256] };
    for repeat in 0..3 {
        for &rate in rates {
            for &size in sizes {
                let n = size * MIB;
                for (direction, up, down) in
                    [("download", 0, n), ("upload", n, 0), ("duplex", n, n)]
                {
                    if paced && up > 0 {
                        continue;
                    }
                    let (setup_ms, seconds) = timeout(
                        Duration::from_secs(25),
                        trial(route, socks, tls, up, down, rate),
                    )
                    .await
                    .context("bulk flow timed out")??;
                    count += 1;
                    total += up + down;
                    println!(
                        "bulk {}",
                        json!({
                            "route":route,"mib":size,"direction":direction,"rate":rate,
                            "repeat":repeat,"setup_ms":setup_ms,"seconds":seconds,
                            "mbit_s":(up+down) as f64*8.0/1e6/seconds,
                            "total_mbit_s":(up+down) as f64*8.0/1e6/(seconds+setup_ms/1000.)
                        })
                    );
                }
            }
        }
    }
    if let (Some(mut p), Some(before)) = (pair, before) {
        let after = cpu(&p)?;
        soak::wait_for_drained(p.metrics, h3).await?;
        let drops = soak::metrics(p.metrics).await?["h3_packet_queue_drops"].clone();
        p.client.stop("-TERM").await?;
        let report: serde_json::Value = serde_json::from_slice(&std::fs::read(
            fixture
                .as_ref()
                .context("missing fixture")?
                .directory
                .path()
                .join("stats.json"),
        )?)?;
        let reused = p
            .client
            .reader
            .take()
            .context("missing pool reader")?
            .join()
            .map_err(|_| anyhow::anyhow!("pool reader failed"))?
            .context("missing H2 shutdown count")?;
        ensure!(
            reused == if !h3 { count - 1 } else { 0 },
            "unexpected H2 reuse count {reused}"
        );
        ensure!(
            report["tcp"]["open_failures"] == 0
                && report["tcp"][if !h3 { "h2_admitted" } else { "h3_admitted" }] == count
        );
        let gib = total as f64 / 1024.0 / 1024.0 / 1024.0;
        println!(
            "bulk_cpu {}",
            json!({
                "route":route,"paced":paced,"gib":gib,"cold_ms":cold,
                "client_cpu_s_per_gib":(after[0]-before[0])/gib,
                "server_cpu_s_per_gib":(after[1]-before[1])/gib,
                "h3_packet_queue_drops":drops,"streams_reused":reused,
                "h3_pool":report["h3_pool"]
            })
        );
    }
    Ok(())
}

// Each request has its own target. The serial test opens fifty targets
// without adding a sleep between them. The parallel test uses four waves.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual release-mode comparison of per-request QUIC vs bounded pools"]
async fn connection_reuse() -> Result<()> {
    use soak::LoadRoute;
    ensure!(!cfg!(debug_assertions), "use --release");
    timeout(Duration::from_secs(180), async {
        for size in [0u8, 1, 2, 4] {
            for (parallel, waves, bytes) in [(1, 50, 4096), (16, 4, MIB)] {
                let fixture = Fixture::for_transport(true, 128)?;
                let mut pair =
                    soak::start_with_pool(&fixture, LoadRoute::H3, true, Some(size)).await?;
                let before = cpu(&pair)?;
                let mut setup = Vec::new();
                let started = Instant::now();
                for _ in 0..waves {
                    let mut tasks = JoinSet::new();
                    for _ in 0..parallel {
                        let proxy = pair.socks;
                        tasks.spawn(async move {
                            let target = TcpListener::bind("127.0.0.1:0").await?;
                            measured_flow(proxy, &target, bytes, bytes).await
                        });
                    }
                    while let Some(result) = tasks.join_next().await {
                        setup.push(result??.0);
                    }
                }
                let seconds = started.elapsed().as_secs_f64();
                let after = cpu(&pair)?;
                let client = soak::process_usage(pair.client.child.id())?;
                let server = soak::process_usage(pair.server.child.id())?;
                let total = setup.len();
                ensure!(total == waves * parallel);
                setup.sort_by(f64::total_cmp);
                soak::wait_for_drained(pair.metrics, true).await?;
                let state = soak::metrics(pair.metrics).await?;
                ensure!(state["authenticated_sessions"] == total && state["tcp_flows"] == total);
                pair.client.stop("-TERM").await?;
                let report: serde_json::Value = serde_json::from_slice(&std::fs::read(
                    fixture.directory.path().join("stats.json"),
                )?)?;
                let pool = &report["h3_pool"];
                let connections = pool["connections_created"]
                    .as_u64()
                    .context("connection count")?;
                let reused = pool["streams_reused"].as_u64().context("reuse count")?;
                ensure!(connections + reused == total as u64 && pool["idle_replacements"] == 0);
                if size == 0 {
                    ensure!(reused == 0, "per-request control reused a connection");
                } else {
                    ensure!(connections <= u64::from(size), "connection limit exceeded");
                }
                println!(
                    "reuse {}",
                    json!({
                        "limit":size, "parallel":parallel, "requests":total, "pool":pool,
                        "median_setup_ms":setup[total/2],"p95_setup_ms":setup[total*95/100],
                        "seconds":seconds,"mbit_s":(total*bytes*2) as f64 * 8.0 / 1e6 / seconds,
                        "client_cpu_s":after[0]-before[0],"server_cpu_s":after[1]-before[1],
                        "client_rss_kib":client["rss_kib"],"server_rss_kib":server["rss_kib"],
                        "queues_dropped":state["h3_packet_queue_drops"]
                    })
                );
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("connection pool comparison timed out")?
}

// Include setup on both sides. First-use initialization can move between
// process startup and the first handshake without reducing total latency.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "manual cold process starts and warm requests"]
async fn startup_and_first_request() -> Result<()> {
    use soak::LoadRoute;
    ensure!(!cfg!(debug_assertions), "use --release");
    let tls = identity()?;
    timeout(Duration::from_secs(90), async {
        for sample in 0..9 {
            for route in [LoadRoute::H2, LoadRoute::H2Rustls, LoadRoute::H3, LoadRoute::Auto] {
                let fixture = Fixture::for_transport(route.uses_h3(), 8)?;
                let start = Instant::now();
                let mut p = soak::start_observed_pair(&fixture, route, false).await?;
                let launch = start.elapsed().as_secs_f64() * 1000.0;
                let (first, _) = trial(route.label(), Some(p.socks), &tls, BLOCK, BLOCK, 0).await?;
                let completed = start.elapsed().as_secs_f64() * 1000.0;
                let (warm, _) = trial(route.label(), Some(p.socks), &tls, BLOCK, BLOCK, 0).await?;
                println!("startup {}", json!({
                    "route":route.label(), "sample":sample, "both_ready_ms":launch,
                    "first_open_ms":first, "through_first_transfer_ms":completed, "next_open_ms":warm
                }));
                p.client.stop("-TERM").await?;
            }
        }
        Ok::<_,anyhow::Error>(())
    }).await.context("startup measurements timed out")?
}

// Keep the historical Tokio pacing unchanged. At 2.5 Gbit/s a 64 KiB
// block is due every 210 us. Compare it with absolute deadlines on a
// separate writer thread and with deliberate sixteen-block trains.
async fn cadence(
    mut source: TcpStream,
    mode: &'static str,
    size: usize,
    start: Instant,
) -> Result<Vec<u64>> {
    const BPS: f64 = 2.5e9;
    let due = move |offset: usize| start + Duration::from_secs_f64(offset as f64 * 8.0 / BPS);
    let mut sent = Vec::with_capacity(size / BLOCK);
    let mut block = vec![0x5a; BLOCK];
    if matches!(mode, "steady" | "burst") {
        return tokio::task::spawn_blocking(move || {
            tokio::runtime::Handle::current().block_on(async {
                let group = if mode == "steady" { 1 } else { 16 };
                for offset in (0..size).step_by(BLOCK) {
                    if offset % (BLOCK * group) == 0 {
                        let at = due(offset + BLOCK * group);
                        let remaining = at.saturating_duration_since(Instant::now());
                        std::thread::sleep(remaining.saturating_sub(Duration::from_micros(65)));
                        while Instant::now() < at {
                            std::hint::spin_loop();
                        }
                    }
                    block[..8].copy_from_slice(&(offset as u64).to_be_bytes());
                    sent.push(start.elapsed().as_nanos() as u64);
                    source.write_all(&block).await?;
                }
                source.shutdown().await?;
                ensure!(source.read(&mut [0]).await? == 0);
                Ok::<_, anyhow::Error>(())
            })?;
            Ok::<_, anyhow::Error>(sent)
        })
        .await?;
    }
    for offset in (0..size).step_by(BLOCK) {
        block[..8].copy_from_slice(&(offset as u64).to_be_bytes());
        if mode == "tokio" && Instant::now() < due(offset + BLOCK) {
            tokio::time::sleep_until(due(offset + BLOCK).into()).await;
        }
        sent.push(start.elapsed().as_nanos() as u64);
        source.write_all(&block).await?;
    }
    source.shutdown().await?;
    ensure!(source.read(&mut [0]).await? == 0);
    Ok(sent)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual release-mode 2.5 Gbit/s source timing control"]
async fn compare_source_pacing() -> Result<()> {
    use soak::LoadRoute;
    ensure!(!cfg!(debug_assertions), "use --release");
    timeout(Duration::from_secs(120), async {
        let tls = identity()?;
        for mode in [
            None,
            Some(LoadRoute::H2),
            Some(LoadRoute::H3),
            Some(LoadRoute::Auto),
        ] {
            let route = mode.map_or("direct", LoadRoute::label);
            let fixture = Fixture::for_transport(mode.is_some_and(LoadRoute::uses_h3), 16)?;
            let pair = match mode {
                Some(r) => Some(soak::start_observed_pair(&fixture, r, false).await?),
                None => None,
            };
            let socks = pair.as_ref().map(|p| p.socks);
            for repeat in 0..3 {
                for pacing in ["tokio", "steady", "burst", "saturated"] {
                    let mut tasks = JoinSet::new();
                    let (sink, source) = open(route, socks, &tls, &mut tasks).await?;
                    let size = 64 * MIB;
                    let start = Instant::now();
                    let (sent, ()) = tokio::try_join!(
                        cadence(source, pacing, size, start),
                        endpoint(sink, 0, size, 0, BLOCK, start, 0xa5)
                    )?;
                    let seconds = start.elapsed().as_secs_f64();
                    ensure!(sent.len() == size / BLOCK);
                    let mut gaps: Vec<_> = sent.windows(2).map(|pair| pair[1] - pair[0]).collect();
                    gaps.sort_unstable();
                    println!(
                        "cadence {}",
                        json!({
                            "route":route, "pacing":pacing, "repeat":repeat, "bytes":size,
                            "mbit_s":size as f64 * 8.0 / 1e6 / seconds,
                            "gap_p50_us":gaps[gaps.len()/2] as f64/1e3,
                            "gap_p95_us":gaps[95*gaps.len()/100] as f64/1e3,
                            "under_100us":gaps.partition_point(|n| *n < 100_000),
                            "intervals":gaps.len()
                        })
                    );
                }
            }
            if let Some(p) = pair {
                soak::wait_for_drained(p.metrics, mode.unwrap().uses_h3()).await?;
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("source pacing comparison timed out")?
}

// Isolate the upload, download and duplex bursts seen with mixed applications.
// Keep 64 fresh flows per direction. Each target belongs to exactly one flow.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual release-mode burst throughput and QUIC queue pressure by direction"]
async fn concurrent_bursts() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "use --release");
    let flows = std::env::var("MAVERICK_BURST_FLOWS")
        .ok()
        .map(|n| n.parse::<u64>())
        .transpose()?
        .unwrap_or(4);
    ensure!(matches!(flows, 1 | 4 | 16 | 32), "use 1, 4, 16 or 32 flows");
    let waves = 64 / flows;
    timeout(Duration::from_secs(90), async {
        for route in [soak::LoadRoute::H2, soak::LoadRoute::H3] {
            let fixture = Fixture::for_transport(route.uses_h3(), 128)?;
            let pair = soak::start_observed_pair(&fixture, route, false).await?;
            let mut previous = 0;
            let mut completed = 0u64;
            for (direction, up, down) in [
                ("download", 0, MIB),
                ("upload", MIB, 0),
                ("duplex", MIB, MIB),
            ] {
                let before = cpu(&pair)?;
                let started = Instant::now();
                for _ in 0..waves {
                    let mut tasks = JoinSet::new();
                    for _ in 0..flows {
                        let proxy = pair.socks;
                        tasks.spawn(async move {
                            let target = TcpListener::bind("127.0.0.1:0").await?;
                            measured_flow(proxy, &target, up, down).await
                        });
                    }
                    while let Some(flow) = tasks.join_next().await {
                        flow??;
                        completed += 1;
                    }
                }
                let seconds = started.elapsed().as_secs_f64();
                let after = cpu(&pair)?;
                soak::wait_for_drained(pair.metrics, route.uses_h3()).await?;
                let state = soak::metrics(pair.metrics).await?;
                ensure!(state["tcp_flows"] == completed);
                let drops = state["h3_packet_queue_drops"]
                    .as_u64()
                    .context("missing packet count")?;
                let bytes = (up + down) as u64 * waves * flows;
                println!(
                    "burst {}",
                    json!({
                        "route":route.label(), "direction":direction, "waves":waves, "flows_per_wave":flows,
                        "bytes":bytes, "seconds":seconds, "mbit_s":bytes as f64 * 8.0 / seconds / 1e6,
                        "client_cpu_s":after[0]-before[0], "server_cpu_s":after[1]-before[1],
                        "packet_queue_drops":drops-previous,
                    })
                );
                previous = drops;
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("concurrent burst check timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual release-mode speed, source rate and endpoint CPU comparison"]
async fn transfer_matrix() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "requires --release");
    let routes = std::env::var("MAVERICK_BULK_ROUTES")
        .unwrap_or_else(|_| "direct,plain,tls,h2-rustls,h2,h3,auto".to_owned());
    let tls = identity()?;
    timeout(Duration::from_secs(600), async {
        for route in routes.split(',') {
            measure(route, &tls, false).await?;
            if std::env::var_os("MAVERICK_BULK_UNCAPPED_ONLY").is_none() {
                measure(route, &tls, true).await?;
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("bulk matrix exceeded ten minutes")?
}
