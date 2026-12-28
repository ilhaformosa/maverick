//! Loopback evidence for independent requests on pooled HTTP/3 connections.
use super::*;
use maverick_core::config::MetricsConfig;
use std::net::Ipv4Addr;

pub(super) async fn server(f: &Fixture, flows: u32) -> Result<maverick_server::ServerHandle> {
    let mut config = selection::server_config(f)?;
    config.advanced.max_concurrent_connections = 1;
    config.advanced.max_concurrent_connections_per_source = 1;
    config.advanced.pre_auth_max_concurrent = 1;
    config.maverick.max_concurrent_flows_per_user = flows;
    config.metrics = Some(MetricsConfig {
        enabled: true,
        listen: "127.0.0.1:0".parse()?,
    });
    maverick_server::start_server(config).await
}

async fn connect(proxy: SocketAddr) -> Result<(TcpStream, TcpStream)> {
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let (local, status) = socks_connect(proxy, target.local_addr()?).await?;
    ensure!(status == 0, "pooled stream rejected");
    Ok((local, target.accept().await?.0))
}

async fn check_pair((local, remote): &mut (TcpStream, TcpStream), byte: u8) -> Result<()> {
    local.write_u8(byte).await?;
    ensure!(remote.read_u8().await? == byte);
    remote.write_u8(!byte).await?;
    ensure!(local.read_u8().await? == !byte);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn listener_shutdown_waits_for_unpooled_h3() -> Result<()> {
    timeout(Duration::from_secs(15), async {
        let fixture = Fixture::new()?;
        let server = server(&fixture, 1).await?;
        let metrics = server.metrics_addr.context("metrics unavailable")?;
        for index in 0..2 {
            let mut config =
                selection::client_config(&fixture, server.local_addr, Fault::None, index)?;
            config.advanced.auto_h3 = index == 1;
            config.advanced.quiche_h3 = !config.advanced.auto_h3;
            config.advanced.h3_pool_size = Some(0);
            let client = maverick_client::start_client(config).await?;
            upload_after_target_fin(client.local_addr).await?;
            let stats = client.shutdown_with_snapshot().await?;
            ensure!(stats.tcp_h3 == 1 && stats.tcp_relay_ends.graceful == 1);
            // This driver never had an entry in the reusable pool. Its
            // statistics are published only when the packet loop finishes.
            ensure!(stats.h3_finished_traffic, "H3 driver outlived shutdown");
            soak::wait_for_drained(metrics, true).await?;
        }
        server.shutdown().await
    })
    .await
    .context("unpooled H3 shutdown timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_h3_download_releases_a_silent_target_after_upload_fin() -> Result<()> {
    use maverick_client::connector::{ProxyConnector, TargetAddr};

    timeout(Duration::from_secs(15), async {
        let fixture = Fixture::new()?;
        // Keep the pooled connection alive past the flow-release check.
        // An idle connection expiring would also free the user slot.
        let mut service = selection::server_config(&fixture)?;
        service.advanced.idle_timeout_secs = 60;
        service.maverick.max_concurrent_flows_per_user = 1;
        service.metrics = Some(MetricsConfig {
            enabled: true,
            listen: "127.0.0.1:0".parse()?,
        });
        let server = maverick_server::start_server(service).await?;
        let metrics = server.metrics_addr.context("metrics unavailable")?;
        let mut config = selection::client_config(&fixture, server.local_addr, Fault::None, 0)?;
        config.advanced.quiche_h3 = true;
        config.advanced.auto_h3 = false;
        config.advanced.idle_timeout_secs = 60;
        let client = ProxyConnector::new(config)?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let port = target.local_addr()?.port();
        let address = TargetAddr::Ipv4(Ipv4Addr::LOCALHOST);
        let session = client.connect_tcp(address.clone(), port).await?;
        let mut peer = target.accept().await?.0;
        let (mut app, local) = tokio::io::duplex(32);
        let mut relay = Box::pin(session.relay(local));
        tokio::select! {
            _ = &mut relay => bail!("relay exited before cancellation"),
            result = async {
                app.write_u8(19).await?;
                app.shutdown().await?;
                ensure!(peer.read_u8().await? == 19 && peer.read(&mut [0]).await? == 0);
                // A normal half-close still permits the response.
                peer.write_u8(23).await?;
                ensure!(app.read_u8().await? == 23);
                Ok::<_, anyhow::Error>(())
            } => result?,
        }
        drop(relay);
        // Leave the target open and silent. Another write or EOF could
        // otherwise mask a missed cancellation at the server.
        soak::wait_for_flows(metrics).await?;
        let next = client.connect_tcp(address, port).await?;
        let mut fresh = target.accept().await?.0;
        let (mut second, io) = tokio::io::duplex(32);
        let exchange = async {
            second.write_u8(31).await?;
            second.shutdown().await?;
            ensure!(fresh.read_u8().await? == 31 && fresh.read(&mut [0]).await? == 0);
            fresh.write_u8(41).await?;
            fresh.shutdown().await?;
            ensure!(second.read_u8().await? == 41 && second.read(&mut [0]).await? == 0);
            Ok::<_, anyhow::Error>(())
        };
        tokio::try_join!(next.relay(io), exchange)?;
        let stats = client.connection_snapshot();
        ensure!(stats.h3_connections == 1 && stats.h3_streams_reused == 1);
        ensure!(stats.tcp_relay_ends.cancelled == 1 && stats.tcp_relay_ends.graceful == 1);
        drop(peer);
        client.close_and_wait(Duration::from_secs(3)).await?;
        soak::wait_for_drained(metrics, true).await?;
        server.shutdown().await
    })
    .await
    .context("cancelled H3 download retained a flow")?
}

#[tokio::test(flavor = "current_thread")]
async fn two_connection_capacity_turn() -> Result<()> {
    use maverick_client::connector::{ProxyConnector, TargetAddr};
    use maverick_client::diagnostics::OpenFailure;

    timeout(Duration::from_secs(30), async {
        let fixture = Fixture::new()?;
        let mut config = selection::server_config(&fixture)?;
        config.metrics = Some(MetricsConfig {
            enabled: true,
            listen: "127.0.0.1:0".parse()?,
        });
        let server = maverick_server::start_server(config).await?;
        let metrics = server.metrics_addr.context("metrics unavailable")?;
        let mut config = selection::client_config(&fixture, server.local_addr, Fault::None, 0)?;
        config.advanced.auto_h3 = false;
        config.advanced.quiche_h3 = true;
        config.advanced.h3_pool_size = Some(2);
        // Two extra SDK permits let callers reach the full 256-stream pool.
        config.advanced.max_concurrent_flows = 258;
        let client = ProxyConnector::new(config)?;
        let target = TargetAddr::Ipv4(Ipv4Addr::LOCALHOST);
        let fill = TcpListener::bind("127.0.0.1:0").await?;
        let first = TcpListener::bind("127.0.0.1:0").await?;
        let second = TcpListener::bind("127.0.0.1:0").await?;

        // Serial opens alternate between A and B until both hold 128 streams.
        let mut held = Vec::new();
        for _ in 0..256 {
            let session = client
                .connect_tcp(target.clone(), fill.local_addr()?.port())
                .await?;
            held.push((session, fill.accept().await?.0));
        }
        let full = soak::metrics(metrics).await?;
        ensure!(full["active_connections"] == 2 && full["active_flows"] == 256);

        // Return two SDK permits on B. On this runtime neither driver runs
        // until both new opens have been polled. A still wins a tie by load,
        // but only B can make progress. Keep both new sessions open together.
        tokio::task::yield_now().await;
        drop(held.swap_remove(3));
        drop(held.swap_remove(1));
        let (left, right) = tokio::try_join!(
            client.connect_tcp(target.clone(), first.local_addr()?.port()),
            client.connect_tcp(target.clone(), second.local_addr()?.port()),
        )
        .context("queued opens failed to use the other H3 connection")?;
        ensure!(client.connection_snapshot().tcp_requests == 258);

        // Both replacements are still live. Queue one open for capacity and
        // another behind it, then withdraw the first without polling the second.
        let blocked = TcpListener::bind("127.0.0.1:0").await?;
        let port = blocked.local_addr()?.port();
        let mut withdrawn = Box::pin(client.connect_tcp(target.clone(), port));
        let mut queued = Box::pin(client.connect_tcp(target.clone(), port));
        tokio::select! {
            biased;
            _ = &mut withdrawn => bail!("first open did not wait for capacity"),
            _ = &mut queued => bail!("second open did not wait for capacity"),
            _ = tokio::time::sleep(Duration::from_millis(10)) => {}
        }
        ensure!(client.connection_snapshot().tcp_requests == 260);
        drop(withdrawn);
        client.close();
        let rejected = client
            .connect_tcp(target, port)
            .await
            .err()
            .context("open after close")?;
        ensure!(OpenFailure::classify(&rejected) == OpenFailure::Closed);

        for (session, listener, tag) in [(left, first, 17), (right, second, 29)] {
            let mut peer = listener.accept().await?.0;
            let (mut local, app) = tokio::io::duplex(32);
            let exchange = async {
                local.write_u8(tag).await?;
                local.shutdown().await?;
                ensure!(peer.read_u8().await? == tag && peer.read(&mut [0]).await? == 0);
                peer.write_u8(!tag).await?;
                peer.shutdown().await?;
                ensure!(local.read_u8().await? == !tag && local.read(&mut [0]).await? == 0);
                Ok::<_, anyhow::Error>(())
            };
            tokio::try_join!(session.relay(app), exchange)?;
        }
        let stats = client.connection_snapshot();
        ensure!(stats.h3_connections == 2 && stats.h3_streams_reused == 256);
        ensure!(stats.tcp_requests == 260 && stats.tcp_h3 == 258 && stats.tcp_with_reply == 2);
        // Let the drivers handle outstanding resets in batches.
        while !held.is_empty() {
            held.truncate(held.len().saturating_sub(16));
            tokio::task::yield_now().await;
        }
        soak::wait_for_flows(metrics).await?;
        client.close();
        soak::wait_for_drained(metrics, true).await?;
        // Even after remote drain the caller still owns the queued open.
        let elapsed = client
            .close_and_wait(Duration::from_millis(10))
            .await
            .unwrap_err();
        ensure!(elapsed.is::<tokio::time::error::Elapsed>());
        drop(queued);
        client.close_and_wait(Duration::from_secs(2)).await?;
        ensure!(timeout(Duration::from_millis(10), blocked.accept())
            .await
            .is_err());
        let end = soak::metrics(metrics).await?;
        ensure!(end["authenticated_sessions"] == 258 && end["tcp_flows"] == 258);
        ensure!(end["flow_limit_rejections"] == 0 && end["h3_packet_queue_drops"] == 0);
        server.shutdown().await
    })
    .await
    .context("two-connection H3 capacity test timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn independent_tcp_targets_limits_and_idle_retirement() -> Result<()> {
    timeout(Duration::from_secs(30), async {
        for auto in [false, true] {
            let fixture = Fixture::new()?;
            let server = server(&fixture, 2).await?;
            let metrics = server.metrics_addr.context("metrics unavailable")?;
            let mut config = selection::client_config(&fixture, server.local_addr, Fault::None, 0)?;
            config.advanced.h3_pool_size = Some(1);
            config.advanced.quiche_h3 = !auto;
            config.advanced.auto_h3 = auto;
            let client = maverick_client::start_client(config).await?;
            let proxy = client.local_addr;
            let mut first = connect(proxy).await?;
            let mut second = connect(proxy).await?;
            first.0.write_u8(19).await?;
            second.0.write_u8(29).await?;
            ensure!(second.1.read_u8().await? == 29 && first.1.read_u8().await? == 19);

            let blocked = TcpListener::bind("127.0.0.1:0").await?;
            let (_, status) = socks_connect(proxy, blocked.local_addr()?).await?;
            ensure!(status != 0, "per-user flow limit was bypassed");
            ensure!(timeout(Duration::from_millis(60), blocked.accept())
                .await
                .is_err());
            let state = soak::metrics(metrics).await?;
            ensure!(state["active_connections"] == 1 && state["active_pre_auth"] == 0);
            ensure!(state["active_flows"] == 2 && state["authenticated_sessions"] == 3);
            ensure!(state["flow_limit_rejections"] == 1 && state["tcp_flows"] == 2);
            check_pair(&mut first, 71).await?;

            // Cancel a large download after half-closing its upload.
            second.0.shutdown().await?;
            ensure!(second.1.read(&mut [0]).await? == 0);
            second.1.write_all(&[3; 8192]).await?;
            second.0.read_u8().await?;
            drop(second.0);
            timeout(Duration::from_secs(3), async {
                while second.1.write_all(&[7; 16384]).await.is_ok() {}
                while soak::metrics(metrics).await?["active_flows"] != 1 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Ok::<_, anyhow::Error>(())
            })
            .await
            .context("cancellation retained the second stream")??;
            check_pair(&mut first, 91).await?;
            upload_after_target_fin(proxy).await?;
            check_pair(&mut first, 101).await?;
            let before_idle = client.connection_snapshot();
            ensure!(before_idle.h3_connections == 1 && before_idle.h3_streams_reused == 3);
            ensure!(before_idle.tcp_h2 == 0 && before_idle.h3_idle_replacements == 0);
            tokio::try_join!(transfer(first.0, 30, 40), transfer(first.1, 40, 30))?;
            soak::wait_for_drained(metrics, true).await?;
            let mut reopened = connect(proxy).await?;
            check_pair(&mut reopened, 105).await?;
            ensure!(client.connection_snapshot().h3_connections == 2);
            drop(reopened);
            client.shutdown().await?;
            server.shutdown().await?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("pooled TCP test timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replay_and_auth_timeout_on_siblings_leave_the_first_target_live() -> Result<()> {
    use maverick_client::transport::{self, TunnelRequestSender};
    use maverick_core::{
        auth::{ClientHelloV2, ClientHelloV2Params, FEATURE_TLS_CHANNEL_BINDING},
        frame::{Frame, FrameType, OpenTcpPayload, TargetAddr, DEFAULT_MAX_FRAME_SIZE as MAX},
    };
    timeout(Duration::from_secs(15), async {
        let fixture = Fixture::new()?;
        let server = server(&fixture, 3).await?;
        let metrics = server.metrics_addr.context("metrics unavailable")?;
        let config = selection::client_config(&fixture, server.local_addr, Fault::None, 0)?;
        let TunnelRequestSender::H3(mut first) = transport::connect(&config).await? else {
            bail!("expected H3");
        };
        let requester = first.requester.take().context("missing shared connection")?;
        let hello = ClientHelloV2::new_with_channel_binding(ClientHelloV2Params {
            credential_hint: config.server.credential_id.as_bytes().to_vec(),
            secret: &config.server.secret,
            auth_epoch: maverick_core::config::parse_auth_epoch(
                config.auth.rotation.active_epoch.as_deref().context("missing epoch")?)?,
            tunnel_path: &config.server.tunnel_path,
            mode: config.mode,
            feature_flags: FEATURE_TLS_CHANNEL_BINDING,
            rotation_flags: 0,
            channel_binding: Some(first.binding),
        })?;
        let frame = Frame::new(FrameType::ClientHello, 0, 0, hello.encode()?);
        first.channel.send(frame.clone(), false, MAX).await?;
        ensure!(matches!(first.channel.read(MAX).await?, Some(f) if f.frame_type == FrameType::ServerHello));
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let open = OpenTcpPayload::new(TargetAddr::Ipv4(Ipv4Addr::LOCALHOST), target.local_addr()?.port());
        first.channel.send(Frame::new(FrameType::OpenTcp, 0, 1, open.encode()?), false, MAX).await?;
        ensure!(matches!(first.channel.read(MAX).await?, Some(f) if f.frame_type == FrameType::WindowUpdate));
        let mut peer = target.accept().await?.0;

        let mut replay = requester.open().await?.context("missing replay channel")?;
        replay.channel.send(frame, false, MAX).await?;
        ensure!(!matches!(replay.channel.read(MAX).await, Ok(Some(_))), "replayed hello was accepted");
        let mut stalled = requester.open().await?.context("missing timeout channel")?;
        ensure!(!matches!(stalled.channel.read(MAX).await, Ok(Some(_))), "silent stream was admitted");
        let fresh = requester.open().await?.context("missing fresh channel")?;
        let _new = maverick_client::h3::open(&config, fresh.channel, fresh.binding).await?;
        peer.write_all(b"still active").await?;
        let data = first.channel.read(MAX).await?.context("first stream was closed")?;
        ensure!(data.frame_type == FrameType::TcpData && data.payload == b"still active"[..]);
        let state = soak::metrics(metrics).await?;
        ensure!(state["authenticated_sessions"] == 2 && state["unauthenticated_rejections"] == 2);
        ensure!(state["active_pre_auth"] == 0 && state["active_connections"] == 1);
        server.shutdown().await
    }).await.context("per-request authentication test timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tcp_and_native_udp_targets_share_one_connection_without_cross_delivery() -> Result<()> {
    use maverick_client::connector::{
        Bytes, ProxyConnector, TargetAddr, UdpCarrier, UdpPacketPayload,
    };
    use maverick_core::config::UdpPolicy;
    use tokio::net::UdpSocket;
    timeout(Duration::from_secs(35), async {
        let fixture = Fixture::new()?;
        let server = server(&fixture, 8).await?;
        let metrics = server.metrics_addr.context("metrics unavailable")?;
        let mut config = selection::client_config(&fixture, server.local_addr, Fault::None, 0)?;
        config.advanced.udp_policy = Some(UdpPolicy::NativeRequired);
        let connector = ProxyConnector::new(config)?;
        let target = TargetAddr::Ipv4(Ipv4Addr::LOCALHOST);
        let tcp = TcpListener::bind("127.0.0.1:0").await?;
        let session = connector
            .connect_tcp(target.clone(), tcp.local_addr()?.port())
            .await?;
        let mut peer = tcp.accept().await?.0;
        let (mut input, relay) = tokio::io::duplex(256);
        let mut tasks = tokio::task::JoinSet::new();
        tasks.spawn(session.relay(relay));
        let a = UdpSocket::bind("127.0.0.1:0").await?;
        let b = UdpSocket::bind("127.0.0.1:0").await?;
        let mut left = connector
            .open_native_udp(target.clone(), a.local_addr()?.port())
            .await?;
        let mut right = connector
            .open_udp(target.clone(), b.local_addr()?.port())
            .await?;
        ensure!(right.carrier() == UdpCarrier::H3Native);
        ensure!(left.send(Bytes::from_static(b"left"))?);
        ensure!(right.send(Bytes::from_static(b"right"))?);
        let mut buf = [0; 1200];
        let (size, ap) = a.recv_from(&mut buf).await?;
        ensure!(&buf[..size] == b"left");
        let (size, bp) = b.recv_from(&mut buf).await?;
        ensure!(&buf[..size] == b"right");
        // Leave the first session unread and use a different target first.
        a.send_to(b"one", ap).await?;
        b.send_to(b"two", bp).await?;
        ensure!(right.recv().await? == b"two"[..]);
        ensure!(left.recv().await? == b"one"[..]);
        left.close().await?;
        // Pass the one-byte quarter ID boundary and exhaust the original
        // stream credit. A live TCP flow and the second UDP session stay put.
        for seq in 0..132u16 {
            let payload = Bytes::copy_from_slice(&seq.to_be_bytes());
            let request =
                UdpPacketPayload::new(target.clone(), a.local_addr()?.port(), payload.clone());
            let reply = async {
                let (n, addr) = a.recv_from(&mut buf).await?;
                ensure!(buf[..n] == seq.to_be_bytes());
                a.send_to(&buf[..n], addr).await?;
                Ok::<_, anyhow::Error>(())
            };
            let (response, ()) = tokio::try_join!(connector.exchange_udp(request), reply)?;
            ensure!(response.data == payload);
        }
        ensure!(right.send(Bytes::new())?);
        let (len, addr) = b.recv_from(&mut buf).await?;
        ensure!(len == 0 && addr == bp);
        b.send_to(b"", addr).await?;
        ensure!(right.recv().await?.is_empty());
        let stats = connector.connection_snapshot();
        ensure!(stats.h3_connections == 1 && stats.h3_streams_reused == 134);
        ensure!(
            stats.udp_h3_native == 134
                && stats.udp_open_failures == 0
                && stats.udp_h2_reliable == 0
        );
        let state = soak::metrics(metrics).await?;
        ensure!(state["active_connections"] == 1 && state["authenticated_sessions"] == 135);
        ensure!(state["h3_packet_queue_drops"] == 0);
        connector.close();
        ensure!(connector
            .open_udp(target, a.local_addr()?.port())
            .await
            .is_err());
        // Closing a pool stops new requests, while existing caller-owned
        // sessions continue until the caller closes them.
        b.send_to(b"last", bp).await?;
        ensure!(right.recv().await? == b"last"[..]);
        right.close().await?;
        input.write_u8(37).await?;
        ensure!(peer.read_u8().await? == 37);
        peer.write_u8(41).await?;
        ensure!(input.read_u8().await? == 41);
        tokio::try_join!(input.shutdown(), peer.shutdown())?;
        tasks.join_next().await.context("missing TCP relay")???;
        soak::wait_for_drained(metrics, true).await?;
        server.shutdown().await
    })
    .await
    .context("mixed requests on a single H3 connection timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn silent_idle_path_is_replaced_once_before_target_admission() -> Result<()> {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tokio::net::UdpSocket;
    let fixture = Fixture::for_transport(true, 8)?;
    fixture.server_config_with_metrics(true)?;
    let (_server, address, metrics) = resilience::start_server(&fixture).await?;
    let (relay, trap) = port_guard::with_port_guard(
        async || {
            let socket = UdpSocket::bind("127.0.0.1:0").await?;
            let addr = socket.local_addr()?;
            Ok((socket, addr))
        },
        TcpListener::bind,
        async |_| Ok(()),
    )
    .await?;
    let mut config = selection::client_config(&fixture, relay.local_addr()?, Fault::None, 0)?;
    config.advanced.h3_pool_size = Some(1);
    let client = maverick_client::start_client(config).await?;
    let interrupted = AtomicBool::new(false);
    let drops = AtomicUsize::new(0);
    let forward = async {
        let mut original = None;
        let mut active = None;
        prepare_quic_relay(&relay)?;
        let mut bytes = [0; PROBE_BUFFER];
        loop {
            let (n, from) = relay.recv_from(&mut bytes).await?;
            ensure!(n < bytes.len());
            if from == address {
                if let Some(to) = active {
                    relay.send_to(&bytes[..n], to).await?;
                }
            } else if from == *original.get_or_insert(from) && interrupted.load(Ordering::Acquire) {
                drops.fetch_add(1, Ordering::Relaxed);
            } else {
                active = Some(from);
                relay.send_to(&bytes[..n], address).await?;
            }
        }
    };
    let exercise = async {
        let target = TcpListener::bind("127.0.0.1:0").await?;
        tokio::try_join!(
            async { echo(target.accept().await?.0).await },
            exchange(client.local_addr, target.local_addr()?, false, b"first"),
        )?;
        // Two requests encounter the same silent ID before either can
        // replace it. They must recover on one newly verified connection.
        tokio::time::sleep(Duration::from_millis(100)).await;
        interrupted.store(true, Ordering::Release);
        resilience::healthy_pair(
            client.local_addr,
            client.http_connect_addr.context("no HTTP endpoint")?,
        )
        .await?;
        ensure!(drops.load(Ordering::Relaxed) > 0);
        let stats = client.connection_snapshot();
        ensure!(stats.h3_idle_replacements == 1 && stats.h3_connections == 2);
        ensure!(stats.h3_streams_reused == 3 && stats.tcp_h3 == 3 && stats.tcp_h2 == 0);
        ensure!(soak::metrics(metrics).await?["tcp_flows"] == 3);
        ensure!(timeout(Duration::from_millis(60), target.accept())
            .await
            .is_err());
        client.shutdown().await
    };
    tokio::select! {
        result = timeout(Duration::from_secs(12), exercise) => result.context("stale idle recovery timed out")?,
        result = forward => result,
        _ = trap.accept() => bail!("a stale idle stream triggered H2"),
    }
}
