use super::*;
use maverick_client::h3::NativeUdpAssociation;
use maverick_core::frame::TargetAddr;
use tokio::net::UdpSocket;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auto_native_udp_respects_single_slot_and_control_cancellation() -> Result<()> {
    timeout(Duration::from_secs(30), async {
        let fixture = Fixture::for_transport(true, 4)?;
        fixture.server_config_with_metrics(true)?;
        let ((server, metrics), spy) = port_guard::with_port_guard(
            async || {
                let mut server = Cli::start(fixture.directory.path(), "server", "server.yaml")?;
                let address = server.ready(SERVER_READY).await?;
                let metrics = server.ready(METRICS_READY).await?;
                Ok(((server, metrics), address))
            },
            TcpListener::bind,
            async |(server, _)| {
                drop(server);
                Ok(())
            },
        )
        .await?;
        let address = spy.local_addr()?;
        fixture.client_config("client.yaml", address, true, Fault::None)?;
        let path = fixture.directory.path().join("client.yaml");
        let source = std::fs::read_to_string(&path)?.replace(
            "quiche_h3: true",
            "auto_h3: true\n  max_concurrent_flows: 1",
        );
        std::fs::write(path, source)?;
        let mut client = Cli::start(fixture.directory.path(), "client", "client.yaml")?;
        let socks = client.ready(SOCKS_READY).await?;
        client.ready(HTTP_READY).await?;
        let first = UdpSocket::bind("127.0.0.1:0").await?;
        let second = UdpSocket::bind("127.0.0.1:0").await?;
        let (control, udp) = socks_udp(socks).await?;
        let mut buffer = [0; 1200];
        udp.send(&packet(first.local_addr()?, b"one slot")).await?;
        first.recv_from(&mut buffer).await?;
        udp.send(&packet(second.local_addr()?, b"over limit"))
            .await?;
        ensure!(
            timeout(Duration::from_millis(100), second.recv_from(&mut buffer))
                .await
                .is_err()
        );
        ensure!(soak::metrics(metrics).await?["active_flows"] == 1);
        drop(control);
        soak::wait_for_drained(metrics, true).await?;
        let (control, udp) = socks_udp(socks).await?;
        udp.send(&packet(second.local_addr()?, b"reused slot"))
            .await?;
        let (size, _) = second.recv_from(&mut buffer).await?;
        ensure!(&buffer[..size] == b"reused slot");
        drop(control);
        soak::wait_for_drained(metrics, true).await?;
        // A native UDP open against a silent QUIC endpoint never tries H2.
        drop(server);
        let silent = UdpSocket::bind(address).await?;
        let mut config = maverick_core::ClientConfig::from_yaml_str(&std::fs::read_to_string(
            fixture.directory.path().join("client.yaml"),
        )?)?;
        config.server.ca_cert = Some(fixture.directory.path().join("ca.pem"));
        config.advanced.connect_timeout_ms = 200;
        ensure!(NativeUdpAssociation::open(
            &config,
            TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST),
            second.local_addr()?.port()
        )
        .await
        .is_err());
        ensure!(
            timeout(Duration::from_millis(80), spy.accept())
                .await
                .is_err(),
            "native UDP fell back to H2"
        );
        drop(silent);
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("native UDP admission/cancellation test timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_udp_drops_lost_packets_and_survives_packet_reordering() -> Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    timeout(Duration::from_secs(30), async {
        let fixture = Fixture::new()?;
        fixture.server_config(true)?;
        let mut server = Cli::start(fixture.directory.path(), "server", "server.yaml")?;
        let address = server.ready(SERVER_READY).await?;
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        fixture.client_config("client.yaml", socket.local_addr()?, true, Fault::None)?;
        let mut config = maverick_core::ClientConfig::from_yaml_str(&std::fs::read_to_string(fixture.directory.path().join("client.yaml"))?)?;
        config.server.ca_cert = Some(fixture.directory.path().join("ca.pem"));
        let mode = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        let reordered = Arc::new(tokio::sync::Notify::new());
        let (m, d, r) = (Arc::clone(&mode), Arc::clone(&dropped), Arc::clone(&reordered));
        let (stop, mut stopped) = tokio::sync::oneshot::channel();
        let relay = tokio::spawn(async move {
            let mut peer = None;
            let mut held = None;
            prepare_quic_relay(&socket)?;
            let mut buffer = [0; PROBE_BUFFER];
            loop {
                tokio::select! {
                    _ = &mut stopped => break,
                    received = socket.recv_from(&mut buffer) => {
                        let (size, from) = received?;
                        if from == address {
                            if let Some(peer) = peer { socket.send_to(&buffer[..size], peer).await?; }
                        } else {
                            peer = Some(from);
                            match m.load(Ordering::Relaxed) {
                                1 => { d.fetch_add(1, Ordering::Relaxed); }
                                2 if held.is_none() => { held = Some(buffer[..size].to_vec()); }
                                _ => {
                                    socket.send_to(&buffer[..size], address).await?;
                                    if let Some(packet) = held.take() {
                                        socket.send_to(&packet, address).await?;
                                        m.store(0, Ordering::Relaxed);
                                        r.notify_one();
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Ok::<_, anyhow::Error>(())
        });
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let association = NativeUdpAssociation::open(&config, TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST), target.local_addr()?.port()).await?;
        mode.store(1, Ordering::Relaxed);
        ensure!(association.send(b"lost".as_slice().into())?);
        let mut buffer = [0; 1200];
        ensure!(timeout(Duration::from_millis(250), target.recv_from(&mut buffer)).await.is_err());
        ensure!(dropped.load(Ordering::Relaxed) > 0);
        mode.store(0, Ordering::Relaxed);
        ensure!(association.send(b"delivered".as_slice().into())?);
        let (size, _) = target.recv_from(&mut buffer).await?;
        ensure!(&buffer[..size] == b"delivered", "lost UDP payload was retransmitted");
        mode.store(2, Ordering::Relaxed);
        ensure!(association.send(b"a".as_slice().into())?);
        tokio::time::sleep(Duration::from_millis(30)).await;
        ensure!(association.send(b"b".as_slice().into())?);
        // The relay reorders encrypted QUIC packets, without claiming which
        // frames share a packet. Both application datagrams must still arrive.
        let mut values = Vec::new();
        for _ in 0..2 {
            let (size, _) = target.recv_from(&mut buffer).await?;
            values.push(buffer[..size].to_vec());
        }
        values.sort();
        ensure!(values == [b"a".to_vec(), b"b".to_vec()]);
        // The target can receive both datagrams before the relay resumes
        // after its second send. Require its confirmation before closing.
        reordered.notified().await;
        ensure!(timeout(Duration::from_millis(150), target.recv_from(&mut buffer)).await.is_err());
        association.close().await?;
        let _ = stop.send(());
        relay.await??;
        Ok::<_, anyhow::Error>(())
    }).await.context("native UDP loss/reordering test timed out")?
}

pub(super) async fn socks_udp(proxy: SocketAddr) -> Result<(TcpStream, UdpSocket)> {
    let mut control = TcpStream::connect(proxy).await?;
    control.write_all(&[5, 1, 0]).await?;
    let mut greeting = [0; 2];
    control.read_exact(&mut greeting).await?;
    ensure!(greeting == [5, 0]);
    control.write_all(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    let mut reply = [0; 10];
    control.read_exact(&mut reply).await?;
    ensure!(reply[..4] == [5, 0, 0, 1], "native UDP ASSOCIATE rejected");
    let address = SocketAddr::from((
        [reply[4], reply[5], reply[6], reply[7]],
        u16::from_be_bytes([reply[8], reply[9]]),
    ));
    let udp = UdpSocket::bind("127.0.0.1:0").await?;
    udp.connect(address).await?;
    Ok((control, udp))
}

pub(super) fn packet(target: SocketAddr, data: &[u8]) -> Vec<u8> {
    let IpAddr::V4(ip) = target.ip() else {
        panic!("IPv4 fixture")
    };
    let mut packet = vec![0, 0, 0, 1];
    packet.extend_from_slice(&ip.octets());
    packet.extend_from_slice(&target.port().to_be_bytes());
    packet.extend_from_slice(data);
    packet
}

#[tokio::test]
async fn native_only_oversize_first_packet_leaves_the_only_target_slot_free() -> Result<()> {
    use maverick_core::config::UdpPolicy::{AllowReliable, NativeRequired};
    timeout(Duration::from_secs(20), async {
        let fixture = Fixture::new()?;
        let server = pooled::server(&fixture, 1).await?;
        let metrics = server.metrics_addr.context("missing server metrics")?;
        let rejected = UdpSocket::bind("127.0.0.1:0").await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        for (index, (auto, policy)) in [
            (false, Some(NativeRequired)),
            (true, Some(NativeRequired)),
            (false, Some(AllowReliable)),
            (true, None),
        ]
        .into_iter()
        .enumerate()
        {
            let mut config =
                selection::client_config(&fixture, server.local_addr, Fault::None, index)?;
            config.advanced.quiche_h3 = !auto;
            config.advanced.auto_h3 = auto;
            config.advanced.udp_policy = policy;
            config.advanced.max_concurrent_flows = 1;
            let client = maverick_client::start_client(config).await?;
            let (control, socket) = socks_udp(client.local_addr).await?;
            let other = UdpSocket::bind("127.0.0.1:0").await?;
            other.connect(socket.peer_addr()?).await?;
            let oversize = packet(rejected.local_addr()?, &[9; 1201]);
            ensure!(other.send(&oversize).await? == oversize.len());
            while client.connection_snapshot().socks_udp.received == 0 {
                tokio::task::yield_now().await;
            }
            let before = client.connection_snapshot();
            ensure!(before.socks_udp.oversize == 1 && before.socks_udp.queued == 0);
            ensure!(before.h3_connections == 0 && before.udp_h3_native == 0);
            let idle = soak::metrics(metrics).await?;
            ensure!(idle["active_flows"] == 0 && idle["authenticated_sessions"] == index);

            // Only the first valid application packet binds the association.
            // Change the target and alternate sizes at the inclusive ceiling.
            let mut buf = [0; 1280];
            let sizes = if auto { [1199, 1200] } else { [1200, 1199] };
            for (i, size) in sizes.into_iter().enumerate() {
                if i == 1 {
                    // Wrong-source packets must not change the loss counters.
                    ensure!(other.send(&oversize).await? == oversize.len());
                    other.send(b"x").await?;
                }
                let payload = vec![5; size];
                socket.send(&packet(target.local_addr()?, &payload)).await?;
                let (n, peer) = target.recv_from(&mut buf).await?;
                ensure!(buf[..n] == payload);
                target.send_to(b"ok", peer).await?;
                let n = socket.recv(&mut buf).await?;
                ensure!(buf[..n] == packet(target.local_addr()?, b"ok"));
            }
            let active = soak::metrics(metrics).await?;
            ensure!(active["active_flows"] == 1 && active["authenticated_sessions"] == index + 1);
            ensure!(active["flow_limit_rejections"] == 0);
            drop(control);
            let stats = client.shutdown_with_snapshot().await?;
            ensure!(stats.udp_h3_native == 1 && stats.udp_h2_reliable == 0);
            ensure!(stats.udp_open_failures == 0 && stats.h3_connections == 1);
            let udp = stats.socks_udp;
            ensure!(udp.received == 3 && udp.queued == 2 && udp.oversize == 1);
            ensure!(stats.local.udp_invalid == 0);
            ensure!(udp.session_limit == 0 && udp.queue_full == 0 && udp.session_closed == 0);
            ensure!(udp.target_replies == 2 && udp.delivered_to_socket == 2);
            soak::wait_for_drained(metrics, true).await?;
        }
        server.shutdown().await
    })
    .await
    .context("native-only first packet test timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cold_auto_udp_burst_accounts_for_drops_before_h2_admission() -> Result<()> {
    use maverick_core::config::UdpPolicy;
    const SLOTS: usize = 256;

    timeout(Duration::from_secs(12), async {
        let fixture = Fixture::for_transport(true, 8)?;
        let mut config = selection::server_config(&fixture)?;
        config.advanced.quiche_h3 = false;
        let server = maverick_server::start_server(config).await?;
        // Use the real H3 timeout. Gate only the TCP forwarding so a slow
        // runner cannot start draining the queue before the final offer.
        let (silent, gate) = port_guard::with_port_guard(
            async || {
                let socket = UdpSocket::bind("127.0.0.1:0").await?;
                let address = socket.local_addr()?;
                Ok((socket, address))
            },
            TcpListener::bind,
            async |_| Ok(()),
        )
        .await?;
        let mut config = selection::client_config(&fixture, gate.local_addr()?, Fault::None, 0)?;
        config.advanced.udp_policy = Some(UdpPolicy::AllowReliable);
        let client = maverick_client::start_client(config).await?;
        let (control, socket) = socks_udp(client.local_addr).await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let address = target.local_addr()?;
        let offered = SLOTS + 8;
        for endpoint in [&socket, &target] {
            let options = socket2::SockRef::from(endpoint);
            if options.recv_buffer_size()? < 256 * 1024 {
                options.set_recv_buffer_size(256 * 1024)?;
            }
        }

        // Wait for local intake in small groups to keep kernel drops out of
        // this measurement. No traffic precedes the first numbered packet.
        for seq in 0..offered {
            let wire = packet(address, &seq.to_be_bytes());
            ensure!(socket.send(&wire).await? == wire.len());
            let sent = seq + 1;
            if sent.is_multiple_of(16) || sent == 200 || sent == offered {
                while client.connection_snapshot().socks_udp.received < sent as u64 {
                    tokio::task::yield_now().await;
                }
                if sent == 200 {
                    // The old 192-slot limit rejected the last eight.
                    ensure!(client.connection_snapshot().socks_udp.queue_full == 0);
                }
            }
        }
        let (n, peer) = silent.recv_from(&mut [0; PROBE_BUFFER]).await?;
        ensure!(n > 0 && peer.ip().is_loopback(), "missing H3 attempt");
        // The receive counter advances immediately before the enqueue.
        loop {
            let pending = client.connection_snapshot();
            ensure!(pending.udp_h2_reliable == 0 && pending.udp_open_failures == 0);
            ensure!(pending.socks_udp.queued == 0);
            if pending.socks_udp.ingress_queue_full == 8 {
                break;
            }
            tokio::task::yield_now().await;
        }
        let (mut front, _) = gate.accept().await?;
        let mut back = TcpStream::connect(server.local_addr).await?;

        // Keep draining the target while checking replies. Only the final
        // marker waits for the entire accepted prefix to reach the app.
        let echo = async {
            let mut buf = [0; 64];
            let mut source = None;
            for seq in (0..SLOTS).chain([offered]) {
                let (n, peer) = target.recv_from(&mut buf).await?;
                ensure!(*source.get_or_insert(peer) == peer && buf[..n] == seq.to_be_bytes());
                ensure!(target.send_to(&buf[..n], peer).await? == n);
            }
            Ok::<_, anyhow::Error>(())
        };
        let replies = async {
            let mut buf = [0; 64];
            for seq in (0..SLOTS).chain([offered]) {
                let expected = packet(address, &seq.to_be_bytes());
                if seq == offered {
                    ensure!(socket.send(&expected).await? == expected.len());
                }
                let n = socket.recv(&mut buf).await?;
                ensure!(buf[..n] == expected);
            }
            Ok::<_, anyhow::Error>(())
        };
        tokio::select! {
            result = async { tokio::try_join!(echo, replies) } => { result?; },
            result = tokio::io::copy_bidirectional(&mut front, &mut back) => {
                result?;
                bail!("H2 ended during the cold UDP burst");
            }
        }
        drop(control);
        let stats = client.shutdown_with_snapshot().await?;
        drop((front, back));
        ensure!(stats.h3_unavailable == 1 && stats.h3_cooldown_skips == 0);
        ensure!(stats.udp_h2_reliable == 1 && stats.udp_h3_native == 0);
        ensure!(stats.udp_open_failures == 0);
        let udp = stats.socks_udp;
        ensure!(udp.received == offered as u64 + 1);
        ensure!(udp.ingress_queue_full == 8 && udp.queue_full == 8 && udp.session_queue_full == 0);
        ensure!(udp.ingress_slots_full == 8 && udp.ingress_bytes_full == 0);
        ensure!(udp.received == udp.queued + udp.ingress_queue_full);
        ensure!(udp.queued == udp.target_replies && udp.queued == udp.delivered_to_socket);
        server.shutdown().await
    })
    .await
    .context("cold UDP fallback burst timed out")?
}

#[tokio::test]
async fn legacy_h2_udp_reopens_after_server_idle_on_the_same_control() -> Result<()> {
    use maverick_core::config::MetricsConfig;

    timeout(Duration::from_secs(15), async {
        let fixture = Fixture::for_transport(false, 4)?;
        let mut server = selection::server_config(&fixture)?;
        server.advanced.udp_idle_timeout_ms = 500;
        server.maverick.max_concurrent_flows_per_user = 1;
        server.metrics = Some(MetricsConfig {
            enabled: true,
            listen: "127.0.0.1:0".parse()?,
        });
        let server = maverick_server::start_server(server).await?;
        let metrics = server.metrics_addr.context("missing metrics listener")?;
        let mut config = selection::client_config(&fixture, server.local_addr, Fault::None, 0)?;
        config.advanced.auto_h3 = false;
        config.advanced.udp_idle_timeout_ms = 10_000;
        config.advanced.max_concurrent_flows = 1;
        ensure!(config.advanced.udp_policy.is_none());
        let client = maverick_client::start_client(config).await?;
        let (control, udp) = socks_udp(client.local_addr).await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let address = target.local_addr()?;
        for seq in 1u8..=3 {
            let wire = packet(address, &[seq]);
            ensure!(udp.send(&wire).await? == wire.len());
            let mut bytes = [0; 64];
            let (n, peer) = timeout(Duration::from_secs(3), target.recv_from(&mut bytes))
                .await
                .with_context(|| format!("missing legacy UDP request {seq}"))??;
            ensure!(bytes[..n] == [seq], "wrong legacy UDP request at {seq}");
            ensure!(target.send_to(&[seq], peer).await? == 1);
            let n = timeout(Duration::from_secs(3), udp.recv(&mut bytes))
                .await
                .with_context(|| format!("missing legacy UDP reply {seq}"))??;
            ensure!(bytes[..n] == wire, "wrong legacy UDP reply at {seq}");
            if seq == 1 {
                // The server expires this flow before the client's requested
                // deadline. Keep the SOCKS control and both UDP sockets open.
                ensure!(soak::metrics(metrics).await?["active_flows"] == 1);
                soak::wait_for_flows(metrics).await?;
                // Server release alone does not imply that its close has
                // reached the client. Require retirement without another send.
                timeout(Duration::from_secs(2), async {
                    while client.h2_connection_pool_snapshot().active_streams != 0 {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .context("legacy stream still held after peer close")?;
            }
        }
        ensure!(soak::metrics(metrics).await?["flow_limit_rejections"] == 0);
        drop(control);
        let stats = client.shutdown_with_snapshot().await?;
        ensure!(stats.udp_h2_legacy == 2 && stats.udp_h2_reliable == 0);
        ensure!(stats.udp_open_failures == 0 && stats.udp_h3_native == 0);
        ensure!(stats.socks_udp.received == 3 && stats.socks_udp.delivered_to_socket == 3);
        soak::wait_for_drained(metrics, true).await?;
        server.shutdown().await
    })
    .await
    .context("legacy H2 UDP server idle timed out")?
}

#[tokio::test]
async fn reliable_udp_reopens_for_packets_received_during_idle_close() -> Result<()> {
    use maverick_core::config::{MetricsConfig, UdpPolicy};

    timeout(Duration::from_secs(15), async {
        let fixture = Fixture::for_transport(false, 4)?;
        let mut server = selection::server_config(&fixture)?;
        server.maverick.max_concurrent_flows_per_user = 1;
        server.metrics = Some(MetricsConfig {
            enabled: true,
            listen: "127.0.0.1:0".parse()?,
        });
        let server = maverick_server::start_server(server).await?;
        let metrics = server.metrics_addr.context("missing metrics listener")?;
        let gate = TcpListener::bind("127.0.0.1:0").await?;
        let mut config = selection::client_config(&fixture, gate.local_addr()?, Fault::None, 0)?;
        config.advanced.auto_h3 = false;
        config.advanced.udp_policy = Some(UdpPolicy::AllowReliable);
        config.advanced.udp_idle_timeout_ms = 500;
        config.advanced.max_concurrent_flows = 1;
        let client = maverick_client::start_client(config).await?;
        let (control, udp) = socks_udp(client.local_addr).await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let address = target.local_addr()?;
        udp.send(&packet(address, &[0])).await?;
        let (mut front, _) = gate.accept().await?;
        let mut back = TcpStream::connect(server.local_addr).await?;
        {
            let (mut from_client, mut to_client) = front.split();
            let (mut from_server, mut to_server) = back.split();
            let up = tokio::io::copy(&mut from_client, &mut to_server);
            let down = tokio::io::copy(&mut from_server, &mut to_client);
            tokio::pin!(up, down);
            for seq in 0..=5u8 {
                if seq == 2 || seq == 5 {
                    // Forward the idle close but withhold its response. The
                    // server has released the only slot, while the client
                    // still owns the old stream on this SOCKS association.
                    ensure!(soak::metrics(metrics).await?["active_flows"] == 1);
                    tokio::select! {
                        result = &mut up => bail!("upload ended during idle close: {result:?}"),
                        result = soak::wait_for_flows(metrics) => result?,
                    }
                    ensure!(client.h2_connection_pool_snapshot().active_streams == 1);
                    for n in [seq, seq + 1] {
                        udp.send(&packet(address, &[n])).await?;
                    }
                    while client.connection_snapshot().socks_udp.received < u64::from(seq) + 2 {
                        tokio::task::yield_now().await;
                    }
                    if seq == 5 {
                        // The second close loses its response. Pending packets
                        // must be counted as closed, never replayed.
                        break;
                    }
                } else if seq == 1 || seq == 4 {
                    udp.send(&packet(address, &[seq])).await?;
                }
                let exchange = async {
                    let mut bytes = [0; 64];
                    let (n, peer) = target.recv_from(&mut bytes).await?;
                    ensure!(bytes[..n] == [seq], "wrong UDP request at {seq}");
                    target.send_to(&[seq], peer).await?;
                    let n = udp.recv(&mut bytes).await?;
                    ensure!(
                        bytes[..n] == packet(address, &[seq]),
                        "wrong reply at {seq}"
                    );
                    Ok::<_, anyhow::Error>(())
                };
                tokio::select! {
                    result = &mut up => bail!("upload ended at {seq}: {result:?}"),
                    result = &mut down => bail!("download ended at {seq}: {result:?}"),
                    result = timeout(Duration::from_secs(3), exchange) => {
                        result.with_context(|| format!("missing UDP exchange {seq}"))??;
                    }
                }
            }
        }
        drop((front, back));
        while client.connection_snapshot().socks_udp.session_closed < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        drop(control);
        let stats = client.shutdown_with_snapshot().await?;
        soak::wait_for_drained(metrics, true).await?;
        ensure!(stats.udp_h2_reliable == 2 && stats.udp_open_failures == 0);
        let counts = stats.socks_udp;
        ensure!(counts.received == 7 && counts.queued == 5 && counts.delivered_to_socket == 5);
        ensure!(counts.session_limit == 0 && counts.session_closed == 2 && counts.queue_full == 0);
        server.shutdown().await
    })
    .await
    .context("idle UDP handoff timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_udp_idle_reopen_preserves_the_other_target() -> Result<()> {
    use maverick_core::config::UdpPolicy;

    timeout(Duration::from_secs(20), async {
        for auto in [false, true] {
            let fixture = Fixture::new()?;
            let server = pooled::server(&fixture, 2).await?;
            let metrics = server.metrics_addr.context("missing metrics listener")?;
            let mut config = selection::client_config(&fixture, server.local_addr, Fault::None, 0)?;
            config.advanced.auto_h3 = auto;
            config.advanced.quiche_h3 = !auto;
            config.advanced.h3_pool_size = Some(1);
            config.advanced.udp_policy = Some(UdpPolicy::NativeRequired);
            config.advanced.udp_idle_timeout_ms = 500;
            config.advanced.max_concurrent_flows = 2;
            let client = maverick_client::start_client(config).await?;
            let (control, udp) = socks_udp(client.local_addr).await?;
            let idle = UdpSocket::bind("127.0.0.1:0").await?;
            let live = UdpSocket::bind("127.0.0.1:0").await?;
            let mut expected = 0u64;
            let mut roundtrip = async |target: &UdpSocket, seq: u8| -> Result<SocketAddr> {
                let wire = packet(target.local_addr()?, &[seq]);
                udp.send(&wire).await?;
                let mut bytes = [0; 64];
                let (n, peer) = target.recv_from(&mut bytes).await?;
                ensure!(bytes[..n] == [seq]);
                target.send_to(&[seq], peer).await?;
                let n = udp.recv(&mut bytes).await?;
                ensure!(bytes[..n] == wire);
                expected += 1;
                Ok(peer)
            };
            roundtrip(&idle, 0).await?;
            let peer = roundtrip(&live, 1).await?;
            ensure!(soak::metrics(metrics).await?["active_flows"] == 2);
            while soak::metrics(metrics).await?["active_flows"] == 2 {
                tokio::time::sleep(Duration::from_millis(50)).await;
                ensure!(roundtrip(&live, 2).await? == peer);
            }
            roundtrip(&idle, 3).await?;
            ensure!(roundtrip(&live, 4).await? == peer);
            let state = soak::metrics(metrics).await?;
            ensure!(state["active_flows"] == 2 && state["flow_limit_rejections"] == 0);
            drop(control);
            let stats = client.shutdown_with_snapshot().await?;
            ensure!(stats.udp_h3_native == 3 && stats.h3_connections == 1);
            ensure!(stats.udp_h2_reliable == 0 && stats.udp_open_failures == 0);
            let counts = stats.socks_udp;
            let mode = if auto { "auto" } else { "fixed" };
            ensure!(
                counts.received == expected
                    && counts.queued == expected
                    && counts.target_replies == expected
                    && counts.delivered_to_socket == expected,
                "mode={mode} expected={expected} received={} queued={} target_replies={} delivered_to_socket={}",
                counts.received, counts.queued, counts.target_replies, counts.delivered_to_socket
            );
            soak::wait_for_drained(metrics, true).await?;
            server.shutdown().await?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("native UDP idle reopen timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn configured_native_udp_independent_replies_limits_and_cleanup() -> Result<()> {
    timeout(Duration::from_secs(30), async {
        let fixture = Fixture::for_transport(true, 2)?;
        fixture.server_config_with_metrics(false)?;
        let mut server = Cli::start(fixture.directory.path(), "server", "server.yaml")?;
        let address = server.ready(SERVER_READY).await?;
        let metrics = server.ready(METRICS_READY).await?;
        fixture.client_config("client.yaml", address, false, Fault::None)?;
        let path = fixture.directory.path().join("client.yaml");
        let input = std::fs::read_to_string(&path)?.replacen(
            "advanced:\n",
            "advanced:\n  max_concurrent_flows: 2\n  udp_idle_timeout_ms: 1000\n",
            1,
        );
        std::fs::write(path, input)?;
        let mut client = Cli::start(fixture.directory.path(), "client", "client.yaml")?;
        let socks = client.ready(SOCKS_READY).await?;
        client.ready(HTTP_READY).await?;
        let (control, udp) = socks_udp(socks).await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let second = UdpSocket::bind("127.0.0.1:0").await?;
        let mut buffer = [0; 1400];
        // One upload, several independent replies, including an empty packet.
        udp.send(&packet(target.local_addr()?, b"one request"))
            .await?;
        let (size, peer) = target.recv_from(&mut buffer).await?;
        ensure!(&buffer[..size] == b"one request");
        for payload in [&b"first"[..], &b""[..], &b"third"[..]] {
            target.send_to(payload, peer).await?;
            let count = udp.recv(&mut buffer).await?;
            ensure!(&buffer[..count] == packet(target.local_addr()?, payload));
        }
        // The second destination has its own authenticated association.
        udp.send(&packet(second.local_addr()?, b"second target"))
            .await?;
        let (size, peer2) = second.recv_from(&mut buffer).await?;
        ensure!(&buffer[..size] == b"second target");
        second.send_to(b"second reply", peer2).await?;
        let count = udp.recv(&mut buffer).await?;
        ensure!(&buffer[..count] == packet(second.local_addr()?, b"second reply"));
        // Oversize packets in either direction drop without corrupting the session.
        udp.send(&packet(target.local_addr()?, &[7; 1201])).await?;
        target.send_to(&[7; 1201], peer).await?;
        ensure!(
            timeout(Duration::from_millis(80), target.recv_from(&mut buffer))
                .await
                .is_err()
        );
        ensure!(timeout(Duration::from_millis(80), udp.recv(&mut buffer))
            .await
            .is_err());
        udp.send(&packet(target.local_addr()?, &[])).await?;
        let (size, _) = target.recv_from(&mut buffer).await?;
        ensure!(size == 0, "empty native datagram lost");
        // Idle associations release server slots while the SOCKS control remains open.
        soak::wait_for_drained(metrics, true).await?;
        udp.send(&packet(target.local_addr()?, b"after idle"))
            .await?;
        let (size, _) = target.recv_from(&mut buffer).await?;
        ensure!(&buffer[..size] == b"after idle");
        drop(control);
        soak::wait_for_drained(metrics, true).await?;
        let tcp = TcpListener::bind("127.0.0.1:0").await?;
        tokio::try_join!(
            async { echo(tcp.accept().await?.0).await },
            exchange(socks, tcp.local_addr()?, false, b"TCP after native UDP")
        )?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("native UDP CLI test timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_udp_sdk_authentication_and_egress_are_required() -> Result<()> {
    timeout(Duration::from_secs(30), async {
        let fixture = Fixture::for_transport(true, 8)?;
        fixture.server_config(true)?;
        let mut server = Cli::start(fixture.directory.path(), "server", "server.yaml")?;
        let address = server.ready(SERVER_READY).await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        for (index, fault) in [
            Fault::Secret,
            Fault::Ca,
            Fault::Hostname,
            Fault::Pin,
            Fault::None,
        ]
        .into_iter()
        .enumerate()
        {
            let name = format!("client-{index}.yaml");
            fixture.client_config(&name, address, true, fault)?;
            let mut config = maverick_core::ClientConfig::from_yaml_str(&std::fs::read_to_string(
                fixture.directory.path().join(name),
            )?)?;
            config.server.ca_cert = Some(fixture.directory.path().join(
                if matches!(fault, Fault::Ca) {
                    "wrong-ca.pem"
                } else {
                    "ca.pem"
                },
            ));
            let result = NativeUdpAssociation::open(
                &config,
                TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST),
                target.local_addr()?.port(),
            )
            .await;
            if matches!(fault, Fault::None) {
                let mut association = result?;
                ensure!(!association.send(vec![0; association.max_payload() + 1].into())?);
                ensure!(association.send(b"authorized".as_slice().into())?);
                let mut buffer = [0; 1200];
                let (size, peer) = target.recv_from(&mut buffer).await?;
                ensure!(&buffer[..size] == b"authorized");
                target.send_to(&buffer[..size], peer).await?;
                ensure!(association.recv().await? == b"authorized"[..]);
                let maximum = vec![19; association.max_payload()];
                ensure!(association.send(maximum.clone().into())?);
                let (size, peer) = target.recv_from(&mut buffer).await?;
                ensure!(buffer[..size] == maximum);
                target.send_to(&buffer[..size], peer).await?;
                ensure!(association.recv().await?.as_ref() == maximum);
                association.close().await?;
            } else {
                ensure!(
                    result.is_err(),
                    "native UDP accepted invalid identity/authentication"
                );
            }
        }
        drop(server);
        let mut denied = maverick_core::ServerConfig::from_yaml_str(&std::fs::read_to_string(
            fixture.directory.path().join("server.yaml"),
        )?)?;
        denied.tls.cert_path = fixture.directory.path().join("cert.pem");
        denied.tls.key_path = fixture.directory.path().join("key.pem");
        denied.advanced.egress.allow_loopback = false;
        let server = maverick_server::start_server(denied).await?;
        fixture.client_config("denied.yaml", server.local_addr, true, Fault::None)?;
        let mut config = maverick_core::ClientConfig::from_yaml_str(&std::fs::read_to_string(
            fixture.directory.path().join("denied.yaml"),
        )?)?;
        config.server.ca_cert = Some(fixture.directory.path().join("ca.pem"));
        ensure!(
            NativeUdpAssociation::open(
                &config,
                TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST),
                target.local_addr()?.port()
            )
            .await
            .is_err(),
            "native UDP bypassed egress policy"
        );
        server.shutdown().await?;
        let mut buffer = [0; 1];
        ensure!(
            timeout(Duration::from_millis(80), target.recv_from(&mut buffer))
                .await
                .is_err()
        );
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("native UDP authentication test timed out")?
}
