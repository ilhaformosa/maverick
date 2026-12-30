//! Manual, loopback-only measurements. UDP delays whole QUIC datagrams (ACKs
//! included). TCP delays the encrypted byte stream between two local sockets,
//! so the H2 control does not simulate a distant TCP congestion controller.
use super::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::net::UdpSocket;
use tokio::task::JoinSet;
use tokio::time::{sleep_until, Instant as Deadline};

fn delay_quic(
    socket: UdpSocket,
    server: SocketAddr,
    delay_for_packet: impl FnMut(usize, usize) -> Option<Duration>,
) -> impl std::future::Future<Output = Result<()>> {
    relay_quic(socket, server, delay_for_packet, None)
}

// Outer datagrams only. A completed send does not show what the peer received.
#[derive(Debug, Default)]
struct RelayCounts {
    received: usize,
    forwarded: usize,
    withheld: usize,
    largest_forwarded: usize,
    smallest_withheld: Option<usize>,
}

async fn relay_quic(
    socket: UdpSocket,
    server: SocketAddr,
    mut delay_for_packet: impl FnMut(usize, usize) -> Option<Duration>,
    mut counts: Option<&mut [RelayCounts; 2]>,
) -> Result<()> {
    let mut client = None;
    let mut pending: VecDeque<(Deadline, SocketAddr, Vec<u8>)> = VecDeque::new();
    prepare_quic_relay(&socket)?;
    let mut packet = [0; PROBE_BUFFER];
    let mut sequence = 0usize;
    loop {
        // Each packet gets its own deadline. Preserve order when delay
        // decreases, so earlier packets can hold later ones past that minimum.
        let next = pending.front().map(|item| item.0);
        tokio::select! {
            _ = sleep_until(next.unwrap_or_else(Deadline::now)), if next.is_some() => {
                while pending.front().is_some_and(|item| item.0 <= Deadline::now()) {
                    let (_, to, bytes) = pending.pop_front().unwrap();
                    let sent = socket.send_to(&bytes, to).await?;
                    if let Some(paths) = counts.as_deref_mut() {
                        ensure!(sent == bytes.len());
                        let path = &mut paths[usize::from(to != server)];
                        path.forwarded += 1;
                        path.largest_forwarded = path.largest_forwarded.max(sent);
                    }
                }
            }
            result = socket.recv_from(&mut packet) => {
                let (size, from) = result?;
                ensure!(from.ip().is_loopback() && size < packet.len(), "unexpected test datagram");
                let to = if from == server {
                    client.context("response before request")?
                } else {
                    ensure!(*client.get_or_insert(from) == from, "expected one QUIC connection");
                    server
                };
                sequence += 1;
                let delay = delay_for_packet(sequence, size);
                if let Some(paths) = counts.as_deref_mut() {
                    let path = &mut paths[usize::from(to != server)];
                    path.received += 1;
                    if delay.is_none() {
                        path.withheld += 1;
                        path.smallest_withheld = Some(path.smallest_withheld.unwrap_or(size).min(size));
                    }
                }
                let Some(delay) = delay else { continue };
                ensure!(pending.len() < 8192, "delay fixture queue exhausted");
                pending.push_back((Deadline::now() + delay, to, packet[..size].to_vec()));
            }
        }
    }
}

async fn delay_stream(
    mut reader: tokio::net::tcp::OwnedReadHalf,
    mut writer: tokio::net::tcp::OwnedWriteHalf,
    delay: Duration,
) -> Result<()> {
    let (send, mut recv) = mpsc::channel::<(Deadline, Vec<u8>)>(256);
    let receive = async move {
        let mut block = [0; 32 * 1024];
        loop {
            let n = reader.read(&mut block).await?;
            if n == 0 {
                return Ok::<_, anyhow::Error>(());
            }
            send.send((Deadline::now() + delay, block[..n].to_vec()))
                .await?;
        }
    };
    let transmit = async move {
        while let Some((at, bytes)) = recv.recv().await {
            if at > Deadline::now() {
                sleep_until(at).await;
            }
            writer.write_all(&bytes).await?;
        }
        writer.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    };
    tokio::try_join!(receive, transmit)?;
    Ok(())
}

async fn delay_tls(listener: TcpListener, server: SocketAddr, delay: Duration) -> Result<()> {
    let (down, _) = listener.accept().await?;
    let up = TcpStream::connect(server).await?;
    up.set_nodelay(true)?;
    down.set_nodelay(true)?;
    let (down_read, down_write) = down.into_split();
    let (up_read, up_write) = up.into_split();
    tokio::try_join!(
        delay_stream(down_read, up_write, delay),
        delay_stream(up_read, down_write, delay)
    )?;
    Ok(())
}

async fn sample(
    h3: bool,
    rtt_ms: u64,
    loss_every: usize,
    bytes: usize,
    download: bool,
) -> Result<()> {
    let fixture = Fixture::for_transport(h3, 8)?;
    fixture.server_config_with_metrics(true)?;
    let (_server, address, metrics) = resilience::start_server(&fixture).await?;
    let delay = Duration::from_millis(rtt_ms) / 2;
    let mut relay = JoinSet::new();
    let observed = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicUsize::new(0));
    let proxy = if h3 {
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        let addr = socket.local_addr()?;
        let packets = observed.clone();
        let losses = dropped.clone();
        relay.spawn(delay_quic(socket, address, move |sequence, _| {
            packets.store(sequence, Ordering::Relaxed);
            if loss_every != 0 && sequence.is_multiple_of(loss_every) {
                losses.fetch_add(1, Ordering::Relaxed);
                None
            } else {
                Some(delay)
            }
        }));
        addr
    } else {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        relay.spawn(delay_tls(listener, address, delay));
        addr
    };
    let (_client, socks, _) = resilience::start_client(&fixture, proxy).await?;
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let (upload_bytes, download_bytes) = if download { (0, bytes) } else { (bytes, 0) };
    let (setup, seconds) = tokio::select! {
        result = measured_flow(socks, &target, upload_bytes, download_bytes) => result?,
        ended = relay.join_next() => {
            ended.context("missing delay task")???;
            bail!("delay task closed before measurement completed")
        }
    };
    ensure!(
        setup >= rtt_ms as f64 && seconds > 0.0,
        "delay not observed"
    );
    let state = soak::metrics(metrics).await?;
    println!(
        "delayed_path {}",
        serde_json::json!({
            "carrier": if h3 { "h3_datagram_delay" } else { "h2_stream_delay" },
            "direction": if download { "download" } else { "upload" },
            "injected_rtt_ms": rtt_ms, "drop_every_nth_packet": loss_every,
            "relay_packets":observed.load(Ordering::Relaxed),
            "injected_drops":dropped.load(Ordering::Relaxed),
            "h3_packet_queue_drops": state["h3_packet_queue_drops"],
            "bytes": bytes, "cold_connect_ms": setup, "transfer_seconds": seconds,
            "mbit_s": bytes as f64 * 8.0 / 1e6 / seconds
        })
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "manual release-mode delay and throughput measurements"]
async fn compare_delayed_paths() -> Result<()> {
    timeout(VALIDATION_LIMIT, run_delayed_paths())
        .await
        .context("combined delay measurements exceeded one hour")?
}

async fn run_delayed_paths() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "requires --release");
    let loss_every = std::env::var("MAVERICK_DROP_EVERY")
        .ok()
        .map(|s| s.parse::<usize>())
        .transpose()?
        .unwrap_or(0);
    ensure!(
        loss_every == 0 || loss_every >= 20,
        "drop interval must be zero or at least 20"
    );
    let times = std::env::var("MAVERICK_RTT_MS").unwrap_or_else(|_| "20,50,100,200".into());
    let mib = std::env::var("MAVERICK_DELAY_MIB")
        .ok()
        .map(|s| s.parse::<usize>())
        .transpose()?
        .unwrap_or(2);
    ensure!((1..=32).contains(&mib), "transfer size outside 1..=32 MiB");
    for rtt in times.split(',') {
        let rtt = rtt.parse::<u64>()?;
        ensure!((1..=200).contains(&rtt), "RTT outside 1..=200 ms");
        for h3 in [false, true] {
            if !h3 && loss_every != 0 {
                continue; // Dropping bytes would corrupt TLS rather than model TCP loss.
            }
            for download in [false, true] {
                sample(h3, rtt, loss_every, mib * 1024 * 1024, download)
                    .await
                    .with_context(|| {
                        format!("delayed sample rtt={rtt} h3={h3} download={download}")
                    })?;
            }
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changing_path() -> Result<()> {
    let fixture = Fixture::new()?;
    fixture.server_config_with_metrics(true)?;
    let (_server, address, metrics) = resilience::start_server(&fixture).await?;
    let socket = UdpSocket::bind("127.0.0.1:0").await?;
    let addr = socket.local_addr()?;
    let (set_delay, current) = tokio::sync::watch::channel(Some(Duration::from_millis(10)));
    let drops = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&drops);
    let relay = delay_quic(socket, address, move |_, _| {
        let delay = *current.borrow();
        if delay.is_none() {
            observed.fetch_add(1, Ordering::Relaxed);
        }
        delay
    });
    let exercise = async {
        let (_client, socks, _) = resilience::start_client(&fixture, addr).await?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let (mut local, status) = socks_connect(socks, target.local_addr()?).await?;
        ensure!(status == 0, "changing path setup failed");
        let (mut peer, _) = target.accept().await?;
        let mut echoes = Vec::new();
        for rtt in [20, 100, 200, 50] {
            let _ = set_delay.send_replace(Some(Duration::from_millis(rtt / 2)));
            let start = Instant::now();
            local.write_u8(rtt as u8).await?;
            ensure!(peer.read_u8().await? == rtt as u8);
            peer.write_u8(rtt as u8).await?;
            ensure!(local.read_u8().await? == rtt as u8);
            let elapsed = start.elapsed();
            ensure!(elapsed >= Duration::from_millis(rtt), "delay bypassed");
            echoes.push(elapsed.as_millis());
        }
        // Drop both directions while unique bytes are outstanding. Keep the
        // same process, SOCKS connection, target stream and UDP endpoints.
        let _ = set_delay.send_replace(None);
        local.write_u8(0x35).await?;
        peer.write_u8(0x6a).await?;
        tokio::time::sleep(Duration::from_secs(1)).await;
        for stream in [&local, &peer] {
            ensure!(
                matches!(stream.try_read(&mut [0]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
                "data arrived or the connection closed during the outage"
            );
        }
        let dropped = drops.load(Ordering::Relaxed);
        ensure!(dropped > 0, "no traffic reached the interrupted relay");
        let restored = Instant::now();
        let _ = set_delay.send_replace(Some(Duration::from_millis(10)));
        ensure!(local.read_u8().await? == 0x6a && peer.read_u8().await? == 0x35);
        let recovery_ms = restored.elapsed().as_millis();
        tokio::try_join!(
            transfer(local, 256 * 1024, 256 * 1024),
            transfer(peer, 256 * 1024, 256 * 1024)
        )?;
        soak::wait_for_drained(metrics, true).await?;
        let state = soak::metrics(metrics).await?;
        ensure!(state["tcp_flows"] == 1, "expected exactly one admission");
        println!(
            "changing_path {}",
            serde_json::json!({
                "echo_ms":echoes, "blackout_drops":dropped, "recovery_ms":recovery_ms,
                "h3_packet_queue_drops":state["h3_packet_queue_drops"]
            })
        );
        Ok::<_, anyhow::Error>(())
    };
    tokio::select! {
        result = timeout(Duration::from_secs(25), exercise) => result.context("changing path timed out")?,
        result = relay => { result?; bail!("relay stopped during the changing path test") }
    }
}

// Compare equal total payload on one server. Each independent client uses
// one delayed relay so no extra routing or packet parsing is needed.
async fn duplex(concurrency: usize) -> Result<()> {
    const BYTES: usize = 16 * 1024 * 1024;
    let fixture = Fixture::for_transport(true, 8)?;
    fixture.server_config_with_metrics(true)?;
    let (server, address, metrics) = resilience::start_server(&fixture).await?;
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let mut relays = JoinSet::new();
    let mut clients = Vec::new();
    let mut pairs = Vec::new();
    for i in 0..concurrency {
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        let addr = socket.local_addr()?;
        relays.spawn(delay_quic(socket, address, |_, _| {
            Some(Duration::from_millis(50))
        }));
        let name = format!("client-{i}.yaml");
        fixture.client_config(&name, addr, true, Fault::None)?;
        let mut client = Cli::start(fixture.directory.path(), "client", &name)?;
        let socks = client.ready(SOCKS_READY).await?;
        clients.push(client);
        let (local, status) = socks_connect(socks, target.local_addr()?).await?;
        ensure!(status == 0, "duplex setup failed");
        pairs.push((local, target.accept().await?.0));
    }
    let before = soak::process_usage(server.child.id())?;
    let bytes = BYTES / concurrency;
    let mut flows = JoinSet::new();
    let started = Instant::now();
    for (local, peer) in pairs {
        flows.spawn(async move {
            tokio::try_join!(transfer(local, bytes, bytes), transfer(peer, bytes, bytes))
        });
    }
    while !flows.is_empty() {
        tokio::select! {
            done = flows.join_next() => { done.context("missing transfer")???; }
            stopped = relays.join_next() => {
                stopped.context("missing delay relay")???;
                bail!("delay relay stopped during transfer")
            }
        }
    }
    let seconds = started.elapsed().as_secs_f64();
    let after = soak::process_usage(server.child.id())?;
    soak::wait_for_drained(metrics, true).await?;
    let state = soak::metrics(metrics).await?;
    ensure!(state["tcp_flows"] == concurrency);
    println!(
        "delayed_duplex {}",
        serde_json::json!({
            "connections":concurrency, "rtt_ms":100, "bytes_per_direction":BYTES,
            "transfer_seconds":seconds, "combined_mbit_s":2.0 * BYTES as f64 * 8.0 / 1e6 / seconds,
            "server_before":before, "server_after":after,
            "h3_packet_queue_drops":state["h3_packet_queue_drops"]
        })
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual release-mode delayed duplex measurement with ps and lsof"]
async fn compare_delayed_duplex() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "requires --release");
    for concurrency in [1, 4] {
        timeout(Duration::from_secs(120), duplex(concurrency))
            .await
            .context("delayed duplex test timed out")??;
    }
    Ok(())
}

// A real path can reject every large discovery probe, or shrink while
// the same connection is carrying data. Only drop entire UDP datagrams.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn constrained_datagrams() -> Result<()> {
    for (initial, during_search) in [
        (1200, false),
        (1350, false),
        (8192, false),
        (16_320, false),
        (5000, true),
    ] {
        let fixture = Fixture::new()?;
        fixture.server_config_with_metrics(true)?;
        let (_server, address, metrics) = resilience::start_server(&fixture).await?;
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        let addr = socket.local_addr()?;
        let limit = AtomicUsize::new(initial);
        let losses = AtomicUsize::new(0);
        let relay = delay_quic(socket, address, |_, len| {
            if len > limit.load(Ordering::Relaxed) {
                losses.fetch_add(1, Ordering::Relaxed);
                None
            } else {
                // Let one intermediate probe succeed, then reject packets
                // at that size before discovery can converge.
                if during_search && len > 1350 {
                    limit.store(1350, Ordering::Relaxed);
                }
                Some(Duration::from_millis(1))
            }
        });
        let exercise = async {
            let (_client, socks, _) = resilience::start_client(&fixture, addr).await?;
            let target = TcpListener::bind("127.0.0.1:0").await?;
            let (mut local, status) = socks_connect(socks, target.local_addr()?).await?;
            ensure!(status == 0, "MTU test setup failed");
            let (mut remote, _) = target.accept().await?;
            let data = vec![19; 128 * 1024];
            let mut bytes = vec![0; data.len()];
            tokio::try_join!(local.write_all(&data), remote.read_exact(&mut bytes))?;
            ensure!(data == bytes);
            if !during_search {
                limit.fetch_min(1350, Ordering::Relaxed);
            }
            tokio::try_join!(
                async {
                    transfer(local, 512 * 1024, 512 * 1024)
                        .await
                        .context("application end")
                },
                async {
                    transfer(remote, 512 * 1024, 512 * 1024)
                        .await
                        .context("target end")
                }
            )
            .with_context(|| {
                format!("path ceiling initially {initial}, during search {during_search}")
            })?;
            ensure!(
                limit.load(Ordering::Relaxed) == initial.min(1350),
                "intermediate large packet missing"
            );
            soak::wait_for_drained(metrics, true).await?;
            let stats = soak::metrics(metrics).await?;
            ensure!(stats["tcp_flows"] == 1);
            println!(
                "path_ceiling {}",
                serde_json::json!({
                    "initial":initial,"during_search":during_search,"final":limit.load(Ordering::Relaxed),
                    "oversize":losses.load(Ordering::Relaxed),
                    "h3_packet_queue_drops":stats["h3_packet_queue_drops"],
                })
            );
            Ok::<_, anyhow::Error>(())
        };
        tokio::select! {
            result = timeout(Duration::from_secs(20), exercise) =>
                result.with_context(|| format!("MTU test timed out at {initial}"))??,
            result = relay => { result?; bail!("constrained path relay exited") }
        }
    }
    Ok(())
}

// Share one bottleneck between directions. Limit the queue by service
// time, vary the rate and introduce deterministic loss during slow periods.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "manual bounded congestion, queue and recovery check"]
async fn congestion_and_recovery() -> Result<()> {
    let fixture = Fixture::new()?;
    fixture.server_config_with_metrics(true)?;
    let (_server, address, metrics) = resilience::start_server(&fixture).await?;
    let socket = UdpSocket::bind("127.0.0.1:0").await?;
    let addr = socket.local_addr()?;
    let (rate, current) = tokio::sync::watch::channel(24_u64);
    let losses = AtomicUsize::new(0);
    let overflow = AtomicUsize::new(0);
    let mut next = Deadline::now();
    let relay = delay_quic(socket, address, |sequence, len| {
        let mbps = *current.borrow();
        if mbps == 6 && sequence.is_multiple_of(157) {
            losses.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let now = Deadline::now();
        if next.saturating_duration_since(now) > Duration::from_millis(80) {
            overflow.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        next = next.max(now) + Duration::from_nanos(len as u64 * 8_000 / mbps);
        Some(next - now + Duration::from_millis(10))
    });
    let exercise = async {
        let (_client, socks, _) = resilience::start_client(&fixture, addr).await?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let (mut local, status) = socks_connect(socks, target.local_addr()?).await?;
        ensure!(status == 0);
        let mut remote = target.accept().await?.0;
        const BYTES: usize = 1024 * 1024;
        let mut received = vec![0; BYTES];
        for (index, mbps) in [24, 6, 24, 6, 24].into_iter().enumerate() {
            rate.send_replace(mbps);
            let data = vec![index as u8; BYTES];
            let start = Instant::now();
            tokio::try_join!(remote.write_all(&data), local.read_exact(&mut received))?;
            let elapsed = start.elapsed();
            ensure!(received == data, "corruption after rate change");
            ensure!(
                elapsed.as_secs_f64() >= BYTES as f64 * 8.0 / (mbps as f64 * 1e6),
                "queue bypassed"
            );
            local.write_u8(index as u8).await?;
            ensure!(remote.read_u8().await? == index as u8);
            println!(
                "congestion {}",
                serde_json::json!({"mbps":mbps,"bytes":BYTES,
                "seconds":elapsed.as_secs_f64(),"injected_drops":losses.load(Ordering::Relaxed),
                "bottleneck_drops":overflow.load(Ordering::Relaxed)})
            );
        }
        ensure!(losses.load(Ordering::Relaxed) > 0);
        tokio::try_join!(
            transfer(local, 65536, 65536),
            transfer(remote, 65536, 65536)
        )?;
        soak::wait_for_drained(metrics, true).await?;
        let state = soak::metrics(metrics).await?;
        ensure!(state["tcp_flows"] == 1 && state["h3_packet_queue_drops"] == 0);
        Ok::<_, anyhow::Error>(())
    };
    tokio::select! {
        result = timeout(Duration::from_secs(60), exercise) => result.context("congestion test timed out")?,
        result = relay => { result?; bail!("congestion relay stopped") }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_datagram_capacity_on_smaller_paths() -> Result<()> {
    use maverick_client::connector::{Bytes, ProxyConnector, TargetAddr};
    use maverick_core::config::UdpPolicy;
    for limit in [1200, 1350, 1472] {
        let fixture = Fixture::new()?;
        let server = maverick_server::start_server(selection::server_config(&fixture)?).await?;
        let relay = UdpSocket::bind("127.0.0.1:0").await?;
        let mut config = selection::client_config(&fixture, relay.local_addr()?, Fault::None, 0)?;
        config.advanced.udp_policy = Some(UdpPolicy::NativeRequired);
        config.advanced.auto_h3 = false;
        config.advanced.quiche_h3 = true;
        let connector = ProxyConnector::new(config)?;
        let packets = delay_quic(relay, server.local_addr, |_, len| {
            (len <= limit).then_some(Duration::from_millis(1))
        });
        let exchange = async {
            let target = UdpSocket::bind("127.0.0.1:0").await?;
            let mut session = connector
                .open_udp(
                    TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST),
                    target.local_addr()?.port(),
                )
                .await?;
            let mut buf = [0; 1200];
            let start = session.max_payload();
            for i in 0..36 {
                // The two directions validate independently. Exercise the
                // growing ceiling without requiring both ACKs on the same tick.
                let payload = Bytes::from(vec![i; start.min(1100)]);
                ensure!(session.send(payload.clone())?);
                let (size, peer) = target.recv_from(&mut buf).await?;
                ensure!(payload[..] == buf[..size]);
                target.send_to(&buf[..size], peer).await?;
                ensure!(session.recv().await? == payload);
            }
            if limit == 1200 {
                ensure!(session.max_payload() < 1200);
                ensure!(!session.send(Bytes::from(vec![1; 1200]))?);
            } else {
                ensure!(
                    session.max_payload() == 1200,
                    "path discovery did not raise UDP capacity"
                );
            }
            println!(
                "native_ceiling {}",
                serde_json::json!({
                    "path":limit, "on_open":start, "after":session.max_payload()
                })
            );
            session.close().await
        };
        tokio::select! {
            result = timeout(Duration::from_secs(6), exchange) =>
                result.with_context(|| format!("native datagram path {limit} timed out"))??,
            result = packets => { result?; bail!("native relay closed") }
        }
        server.shutdown().await?;
    }
    Ok(())
}

fn first_native_delay(_: usize, len: usize) -> Option<Duration> {
    (len <= 1350).then_some(Duration::from_millis(1))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_native_datagram_survives_large_probe_loss() -> Result<()> {
    let setup = |step: &str| anyhow::anyhow!("first native datagram setup failed step={step}");
    let fixture = Fixture::new().map_err(|_| setup("fixture"))?;
    fixture
        .server_config_with_metrics(true)
        .map_err(|_| setup("config"))?;
    let (_server, addr, metrics) = resilience::start_server(&fixture)
        .await
        .map_err(|_| setup("server"))?;
    let relay = UdpSocket::bind("127.0.0.1:0")
        .await
        .map_err(|_| setup("relay_bind"))?;
    let local = relay.local_addr().map_err(|_| setup("relay_local"))?;
    let (_client, socks, _) = resilience::start_client(&fixture, local)
        .await
        .map_err(|_| setup("client"))?;

    let mut paths = Default::default();
    let packets = relay_quic(relay, addr, first_native_delay, Some(&mut paths));
    let mut step = "socks";
    let (mut input_sent, mut target_read, mut reply_sent, mut app_read) = (None, None, None, None);
    let start = Instant::now();
    let mark = |bytes: usize| Some((bytes, start.elapsed().as_millis()));
    let exchange = async {
        let (_control, socket) = native_udp::socks_udp(socks).await?;
        step = "target_bind";
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let payload = vec![9; 1200];
        let input = native_udp::packet(target.local_addr()?, &payload);
        let mut buf = [0; 1250];
        step = "input_send";
        let sent = socket.send(&input).await?;
        input_sent = mark(sent);
        ensure!(sent == input.len());
        step = "target_recv";
        let (n, from) = target.recv_from(&mut buf).await?;
        target_read = mark(n);
        step = "target_check";
        ensure!(buf[..n] == payload);
        step = "reply_send";
        let sent = target.send_to(&payload, from).await?;
        reply_sent = mark(sent);
        ensure!(sent == payload.len());
        step = "app_recv";
        let count = socket.recv(&mut buf).await?;
        app_read = mark(count);
        step = "app_check";
        ensure!(buf[..count] == input);
        step = "target_quiet";
        ensure!(timeout(Duration::from_millis(60), target.recv(&mut buf))
            .await
            .is_err());
        Ok::<_, anyhow::Error>(())
    };
    let reason = tokio::select! {
        result = timeout(Duration::from_secs(5), exchange) => match result {
            Ok(Ok(())) => return Ok(()),
            Ok(Err(_)) => "first native datagram exchange failed",
            Err(_) => "first native datagram exchange timed out during path discovery",
        },
        _ = packets => "first native datagram relay stopped",
    };
    let elapsed_ms = start.elapsed().as_millis();
    let [to_server, to_client] = paths;
    // Sample once after the exchange has stopped. Never extend the delivery deadline.
    let server_after = soak::metrics(metrics).await.ok().map(|state| {
        [
            "authenticated_sessions",
            "h3_to_target",
            "h3_from_target",
            "h3_inbound_datagram_drops",
            "h3_outbound_datagram_drops",
            "h3_packet_queue_drops",
        ]
        .map(|key| (key, state[key].as_u64()))
    });
    bail!(
        "{reason} step={step} elapsed_ms={elapsed_ms} (bytes,ms) input_sent={input_sent:?} \
         target_read={target_read:?} reply_sent={reply_sent:?} app_read={app_read:?} \
         to_server={to_server:?} to_client={to_client:?} server_after={server_after:?}"
    )
}
