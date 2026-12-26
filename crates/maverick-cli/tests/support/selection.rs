use super::*;
use maverick_client::diagnostics::AutomaticTcpPath;
use maverick_core::{ClientConfig, ServerConfig};
use std::cell::Cell;
use tokio::net::UdpSocket;

pub(super) fn server_config(fixture: &Fixture) -> Result<ServerConfig> {
    fixture.server_config(true)?;
    let mut config = ServerConfig::from_yaml_str(&std::fs::read_to_string(
        fixture.directory.path().join("server.yaml"),
    )?)?;
    config.tls.cert_path = fixture.directory.path().join("cert.pem");
    config.tls.key_path = fixture.directory.path().join("key.pem");
    Ok(config)
}

pub(super) async fn server_with_guard<G>(
    config: ServerConfig,
    bind_guard: impl AsyncFn(SocketAddr) -> std::io::Result<G>,
) -> Result<(maverick_server::ServerHandle, G)> {
    port_guard::with_port_guard(
        async || {
            let server = maverick_server::start_server(config.clone()).await?;
            let address = server.local_addr;
            Ok((server, address))
        },
        bind_guard,
        maverick_server::ServerHandle::shutdown,
    )
    .await
}

pub(super) fn client_config(
    fixture: &Fixture,
    address: SocketAddr,
    fault: Fault,
    index: usize,
) -> Result<ClientConfig> {
    let name = format!("selection-{index}.yaml");
    fixture.client_config(&name, address, true, fault)?;
    let mut config = ClientConfig::from_yaml_str(&std::fs::read_to_string(
        fixture.directory.path().join(name),
    )?)?;
    config.server.ca_cert = Some(
        fixture
            .directory
            .path()
            .join(if matches!(fault, Fault::Ca) {
                "wrong-ca.pem"
            } else {
                "ca.pem"
            }),
    );
    config.advanced.quiche_h3 = false;
    config.advanced.auto_h3 = true;
    Ok(config)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dual_connection_limits_cover_pending_tls_on_both_carriers() -> Result<()> {
    timeout(Duration::from_secs(30), async {
        for (per_source, h3_first) in [(false, false), (true, false), (false, true), (true, true)] {
            let fixture = Fixture::for_transport(true, 8)?;
            let mut config = server_config(&fixture)?;
            config.advanced.quiche_h3 = false;
            config.advanced.dual_h2_h3 = true;
            config.advanced.max_concurrent_connections = if per_source { 8 } else { 1 };
            config.advanced.max_concurrent_connections_per_source = if per_source { 1 } else { 8 };
            config.advanced.pre_auth_max_concurrent = 8;
            config.advanced.handshake_timeout_ms = if h3_first { 1_000 } else { 5_000 };
            config.metrics = Some(maverick_core::config::MetricsConfig {
                enabled: true,
                listen: "127.0.0.1:0".parse()?,
            });
            let server = maverick_server::start_server(config).await?;
            let metrics = server.metrics_addr.context("missing metrics listener")?;
            let held_tcp = if h3_first {
                None
            } else {
                let tcp = TcpStream::connect(server.local_addr).await?;
                timeout(Duration::from_secs(2), async {
                    while soak::metrics(metrics).await?["active_connections"] != 1 {
                        tokio::task::yield_now().await;
                    }
                    Ok::<_, anyhow::Error>(())
                }).await.context("H2 pending TLS was not admitted")??;
                Some(tcp)
            };

            let spy = UdpSocket::bind("127.0.0.1:0").await?;
            let mut client = client_config(&fixture, spy.local_addr()?, Fault::None, 0)?;
            client.advanced.auto_h3 = false;
            client.advanced.quiche_h3 = true;
            let mut attempt = Box::pin(maverick_client::transport::connect(&client));
            let mut packet = [0; 1350];
            let (count, client_address) = tokio::select! {
                result = &mut attempt => bail!("H3 ended before Initial: {}", result.is_ok()),
                received = spy.recv_from(&mut packet) => received?,
            };
            spy.send_to(&packet[..count], server.local_addr).await?;
            let counter = if per_source { "source_connection_limit_rejections" } else { "connection_limit_rejections" };
            let rejected = if h3_first {
                timeout(Duration::from_secs(2), async {
                    loop {
                        let (_, from) = spy.recv_from(&mut packet).await?;
                        if from == server.local_addr { break; }
                        ensure!(from == client_address, "unexpected QUIC test peer");
                    }
                    Ok::<_, anyhow::Error>(())
                }).await.context("missing server TLS flight")??;
                // The flight is never forwarded, so this QUIC handshake remains
                // incomplete while its shared reservation must already be held.
                ensure!(soak::metrics(metrics).await?["active_connections"] == 1,
                    "pending H3 handshake did not hold shared capacity");
                let mut rejected_tcp = TcpStream::connect(server.local_addr).await?;
                let mut byte = [0];
                ensure!(timeout(Duration::from_secs(1), rejected_tcp.read(&mut byte)).await?? == 0,
                    "H2 bypassed pending H3 connection capacity");
                ensure!(soak::metrics(metrics).await?[counter].as_u64().unwrap_or(0) > 0);
                Ok(())
            } else { timeout(Duration::from_secs(2), async {
                loop {
                    tokio::select! {
                        received = spy.recv_from(&mut packet) => {
                            let (_, peer) = received?;
                            ensure!(peer != server.local_addr, "H3 allocated TLS state beyond the shared connection ceiling");
                        },
                        _ = tokio::time::sleep(Duration::from_millis(10)) => {
                            if soak::metrics(metrics).await?[counter].as_u64().unwrap_or(0) > 0 {
                                return Ok::<_, anyhow::Error>(());
                            }
                        },
                    }
                }
            }).await.context("H3 Initial did not reach shared admission")? };
            drop(attempt);
            drop(held_tcp);
            if rejected.is_ok() {
                soak::wait_for_drained(metrics, true).await?;
                client.server.address = server.local_addr.to_string();
                let proxy = maverick_client::start_client(client).await?;
                let target = TcpListener::bind("127.0.0.1:0").await?;
                tokio::try_join!(
                    async { echo(target.accept().await?.0).await },
                    exchange(proxy.local_addr, target.local_addr()?, false, b"capacity restored"),
                )?;
                proxy.shutdown().await?;
            }
            server.shutdown().await?;
            rejected?;
        }
        Ok(())
    }).await.context("dual pre-auth connection limit test timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dual_server_both_carriers_share_user_limit_and_release_listeners() -> Result<()> {
    timeout(Duration::from_secs(30), async {
        let fixture = Fixture::for_transport(true, 8)?;
        let mut config = server_config(&fixture)?;
        config.advanced.quiche_h3 = false;
        config.advanced.dual_h2_h3 = true;
        config.maverick.max_concurrent_flows_per_user = 1;
        let server = maverick_server::start_server(config.clone())
            .await
            .context("initial dual listener bind")?;
        let address = server.local_addr;
        let auto = maverick_client::start_client(client_config(&fixture, address, Fault::None, 0)?)
            .await?;
        let mut h2_config = client_config(&fixture, address, Fault::None, 1)?;
        h2_config.advanced.auto_h3 = false;
        let h2 = maverick_client::start_client(h2_config).await?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let (mut first, status) = socks_connect(auto.local_addr, target.local_addr()?).await?;
        ensure!(status == 0);
        let (mut origin, _) = target.accept().await?;
        ensure!(
            auto.h2_connection_pool_snapshot().connections_created == 0,
            "auto did not prefer H3"
        );
        let (_, status) = socks_connect(h2.local_addr, target.local_addr()?).await?;
        ensure!(status != 0, "H2 bypassed H3's shared user flow limit");
        first.write_all(b"still active").await?;
        let mut data = [0; 12];
        origin.read_exact(&mut data).await?;
        ensure!(&data == b"still active");
        drop(first);
        drop(origin);
        auto.shutdown().await?;
        // Wait for the server to observe the QUIC cancellation, then reuse the
        // exact shared permit through H2; no timing assumption about local EOF.
        timeout(Duration::from_secs(3), async {
            loop {
                let (local, status) = socks_connect(h2.local_addr, target.local_addr()?).await?;
                if status == 0 {
                    drop(local);
                    drop(target.accept().await?);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Ok::<_, anyhow::Error>(())
        })
        .await??;
        h2.shutdown().await?;
        server.shutdown().await?;
        // The completed task has released its listener, but macOS can briefly
        // retain the TCP endpoint while the final connection close settles.
        // Keep a bounded release assertion instead of assuming instant reuse.
        let tcp = timeout(Duration::from_secs(3), async {
            loop {
                match TcpListener::bind(address).await {
                    Ok(listener) => break Ok::<_, std::io::Error>(listener),
                    Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    Err(error) => break Err(error),
                }
            }
        })
        .await
        .context("TCP endpoint retained after dual shutdown")??;
        let udp = UdpSocket::bind(address)
            .await
            .context("UDP bind after dual shutdown")?;
        drop(tcp);
        drop(udp);
        // Failure to bind the second endpoint leaves no half-running server.
        config.listen = address;
        let occupied = UdpSocket::bind(address)
            .await
            .context("reserve UDP for bind-failure check")?;
        ensure!(maverick_server::start_server(config.clone()).await.is_err());
        let tcp = TcpListener::bind(address)
            .await
            .context("TCP bind after failed dual startup")?;
        drop(tcp);
        drop(occupied);
        let restarted = maverick_server::start_server(config)
            .await
            .context("dual listener restart")?;
        restarted.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("dual server lifecycle test timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auto_network_fallback_is_cached_and_existing_h3_flow_is_not_migrated() -> Result<()> {
    timeout(Duration::from_secs(45), async {
        let fixture = Fixture::for_transport(true, 8)?;
        let mut config = server_config(&fixture)?;
        let h3 = maverick_server::start_server(config.clone()).await?;
        config.advanced.quiche_h3 = false;
        let (h2, socket) = server_with_guard(config, UdpSocket::bind).await?;
        let h3_address = h3.local_addr;
        let (stop, mut stopped) = tokio::sync::oneshot::channel();
        let blocked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let blocked_copy = Arc::clone(&blocked);
        let recovered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let recovered_copy = Arc::clone(&recovered);
        // Forward only the first QUIC connection. Later source ports see a
        // silent UDP path, while its existing H3 connection remains usable.
        let relay = tokio::spawn(async move {
            let mut first_peer = None;
            prepare_quic_relay(&socket)?;
            let mut buffer = [0; PROBE_BUFFER];
            loop {
                tokio::select! {
                    _ = &mut stopped => break,
                    received = socket.recv_from(&mut buffer) => {
                        let (size, from) = received?;
                        if from == h3_address {
                            if let Some(peer) = first_peer { socket.send_to(&buffer[..size], peer).await?; }
                        } else if recovered_copy.load(std::sync::atomic::Ordering::Relaxed) || from == *first_peer.get_or_insert(from) {
                            first_peer = Some(from);
                            socket.send_to(&buffer[..size], h3_address).await?;
                        } else { blocked_copy.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
                    }
                }
            }
            Ok::<_, anyhow::Error>(())
        });
        let mut config = client_config(&fixture, h2.local_addr, Fault::None, 0)?;
        // Keep the first request live and require a second physical dial
        // so the relay can exercise selection and its negative cache.
        config.advanced.h3_pool_size = Some(2);
        let client = maverick_client::start_client(config).await?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let (mut first, status) = socks_connect(client.local_addr, target.local_addr()?).await?;
        ensure!(status == 0);
        let (mut origin, _) = target.accept().await?;
        ensure!(client.h2_connection_pool_snapshot().connections_created == 0);
        for _ in 0..2 {
            tokio::try_join!(async { echo(target.accept().await?.0).await }, exchange(client.local_addr, target.local_addr()?, false, b"new connection via H2"))?;
        }
        ensure!(blocked.load(std::sync::atomic::Ordering::Relaxed) > 0, "UDP failure was not exercised");
        ensure!(client.h2_connection_pool_snapshot().connections_created == 1, "fallback did not reuse H2");
        let previous = blocked.load(std::sync::atomic::Ordering::Relaxed);
        tokio::try_join!(async { echo(target.accept().await?.0).await }, exchange(client.local_addr, target.local_addr()?, false, b"cached fallback"))?;
        ensure!(blocked.load(std::sync::atomic::Ordering::Relaxed) == previous, "negative cache reprobed UDP");
        first.write_all(b"old H3").await?;
        let mut data = [0; 6];
        origin.read_exact(&mut data).await?;
        origin.write_all(&data).await?;
        first.read_exact(&mut data).await?;
        ensure!(&data == b"old H3", "existing flow was changed by new selection");
        drop(first);
        drop(origin);
        // The cache has a finite lifetime: restore UDP and remove H2, then
        // prove a new flow on the SAME client succeeds through H3 after expiry.
        h2.shutdown().await?;
        recovered.store(true, std::sync::atomic::Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(30_100)).await;
        tokio::try_join!(async { echo(target.accept().await?.0).await }, exchange(client.local_addr, target.local_addr()?, false, b"H3 after network recovery"))?;
        ensure!(client.h2_connection_pool_snapshot().connections_created == 1);
        client.shutdown().await?;
        let _ = stop.send(());
        relay.await??;
        h3.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    }).await.context("automatic new-connection selection test timed out")?
}

#[derive(Default)]
struct SilentPath {
    blocked: Cell<bool>,
    old_seen: Cell<bool>,
    replacement_seen: Cell<bool>,
}

impl SilentPath {
    async fn forward(&self, socket: &UdpSocket, server: SocketAddr) -> Result<()> {
        prepare_quic_relay(socket)?;
        let mut peer = None;
        let mut buf = [0; PROBE_BUFFER];
        loop {
            let (n, from) = socket.recv_from(&mut buf).await?;
            ensure!(n < buf.len());
            if self.blocked.get() {
                if Some(from) == peer {
                    self.old_seen.set(true);
                } else if from != server {
                    self.replacement_seen.set(true);
                }
                continue;
            }
            let to = if from == server {
                peer.context("response before request")?
            } else {
                peer = Some(from);
                server
            };
            socket.send_to(&buf[..n], to).await?;
        }
    }

    async fn warm_then_block(
        &self,
        socks: SocketAddr,
        target: &TcpListener,
    ) -> Result<(TcpStream, TcpStream)> {
        // Keep the original connection live so its local port cannot be
        // reassigned to the replacement while both paths are silent.
        let (mut warm, status) = socks_connect(socks, target.local_addr()?).await?;
        ensure!(status == 0);
        let mut origin = target.accept().await?.0;
        warm.write_u8(7).await?;
        ensure!(origin.read_u8().await? == 7);
        origin.write_u8(8).await?;
        ensure!(warm.read_u8().await? == 8);
        // Let the acknowledgement for the warmup arrive before silencing both directions.
        tokio::time::sleep(Duration::from_millis(100)).await;

        self.blocked.set(true);
        Ok((warm, origin))
    }
}

async fn check_silent_cli_diagnostics() -> Result<()> {
    let fixture = Fixture::for_transport(true, 8)?;
    let mut config = server_config(&fixture)?;
    let h3 = maverick_server::start_server(config.clone()).await?;
    config.advanced.quiche_h3 = false;
    let (h2, socket) = server_with_guard(config, UdpSocket::bind).await?;
    let dir = fixture.directory.path();
    fixture.client_config("client.yaml", h2.local_addr, true, Fault::None)?;
    let file = dir.join("client.yaml");
    let input = std::fs::read_to_string(&file)?;
    let yaml = input
        .replacen("  quiche_h3: true", "  auto_h3: true", 1)
        .replacen("connect_timeout_ms: 5000", "connect_timeout_ms: 2500", 1);
    std::fs::write(file, yaml)?;
    let (events, trace) = mpsc::unbounded_channel();
    let mut client = Cli::spawn(
        dir,
        "client",
        "client.yaml",
        &["--report", "report.json", "--diagnose-tcp"],
        Some(events),
    )?;
    let socks = client.ready(SOCKS_READY).await?;
    let http = client.ready(HTTP_READY).await?;
    let denied = TcpListener::bind("127.0.0.1:0").await?;
    let path = SilentPath::default();
    let exercise = async {
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let (warm, origin) = path.warm_then_block(socks, &target).await?;
        let (_, refusal) = http_response(http, denied.local_addr()?).await?;
        ensure!(refusal.starts_with(b"HTTP/1.1 504 "));
        ensure!(path.old_seen.get() && path.replacement_seen.get());
        drop((warm, origin));
        tokio::try_join!(
            async { echo(target.accept().await?.0).await },
            exchange(socks, target.local_addr()?, false, b"new request")
        )?;
        // A working H3 route must still be skipped during cooldown.
        path.blocked.set(false);
        tokio::try_join!(
            async { echo(target.accept().await?.0).await },
            exchange(http, target.local_addr()?, true, b"during cooldown")
        )?;
        client.stop("-INT").await?;
        Ok::<_, anyhow::Error>(())
    };
    tokio::select! {
        biased;
        accepted = denied.accept() => { accepted?; bail!("failed CLI request reached the target") }
        result = path.forward(&socket, h3.local_addr) => result,
        result = exercise => result,
    }?;
    drop(client);
    client_report::check_tcp_steps(
        trace,
        &["h3", "h2", "h2"],
        &[
            ("socks5/1", client_report::H3_STEPS),
            (
                "http_connect/1",
                &[
                    "h3_pool",
                    "h3_reuse",
                    "h3_authentication",
                    "h3_replacement",
                    "h3_pool",
                    "h3_connect",
                    "proxy_timeout",
                    "local_refusal",
                ],
            ),
            ("socks5/2", client_report::FALLBACK_STEPS),
            (
                "http_connect/2",
                &[
                    "h3_pool",
                    "h3_cooldown",
                    "h2_fallback",
                    "h2_checkout",
                    "h2_authentication",
                    "target_admission",
                    "h2",
                    "local_success",
                ],
            ),
        ],
    )?;
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("report.json"))?)?;
    let tcp = &report["tcp"];
    ensure!(tcp["requests"] == 4 && tcp["h3_admitted"] == 1 && tcp["h2_admitted"] == 2);
    ensure!(tcp["flows_with_reply"] == 3 && tcp["open_failures"] == 1);
    let listener = &report["local"]["http_tcp"];
    ensure!(
        listener["newest_failed_request"] == 1
            && listener["newest_failure_reason"] == "proxy_timeout"
            && listener["newest_failure_path"] == "h3_replacement"
            && listener["newest_admitted_path"] == "h2_cooldown"
            && report["local"]["socks_tcp"]["newest_admitted_path"] == "h2_fallback"
    );
    ensure!(listener["newest_replied_request"] == 2 && listener["unresolved_failure_request"] == 0);
    ensure!(
        report["h3_pool"]["idle_replacements"] == 1 && report["h3_pool"]["streams_reused"] == 1
    );
    ensure!(
        report["automatic_selection"]["h3_unavailable"] == 1
            && report["automatic_selection"]["h3_cooldown_skips"] == 1
    );
    h2.shutdown().await?;
    h3.shutdown().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auto_silent_reuse_and_replacement_then_fresh_h2_and_h3() -> Result<()> {
    use maverick_client::diagnostics::OpenFailure;
    use maverick_core::config::UdpPolicy;

    // Two destinations race to create sessions through one local association.
    // Check both replies independently of order and do not resend on failure.
    async fn udp_pair(socks: SocketAddr, phase: u8) -> Result<()> {
        let (_control, app) = native_udp::socks_udp(socks).await?;
        let targets = [
            UdpSocket::bind("127.0.0.1:0").await?,
            UdpSocket::bind("127.0.0.1:0").await?,
        ];
        let mut expected = Vec::new();
        for (i, target) in targets.iter().enumerate() {
            let wire = native_udp::packet(target.local_addr()?, &[phase, i as u8]);
            ensure!(app.send(&wire).await? == wire.len());
            expected.push(wire);
        }
        let mut buf = [0; 64];
        for (i, target) in targets.iter().enumerate() {
            let (n, peer) = target.recv_from(&mut buf).await?;
            ensure!(buf[..n] == [phase, i as u8]);
            ensure!(target.send_to(&buf[..n], peer).await? == n);
        }
        while !expected.is_empty() {
            let n = app.recv(&mut buf).await?;
            let i = expected
                .iter()
                .position(|wire| buf[..n] == *wire)
                .context("missing or duplicate fallback datagram")?;
            expected.swap_remove(i);
        }
        for target in &targets {
            ensure!(
                matches!(target.try_recv_from(&mut buf), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
                "unexpected queued datagram at target"
            );
        }
        Ok(())
    }

    let fixture = Fixture::for_transport(true, 8)?;
    let mut config = server_config(&fixture)?;
    let h3 = maverick_server::start_server(config.clone()).await?;
    config.advanced.quiche_h3 = false;
    let (h2, socket) = server_with_guard(config, UdpSocket::bind).await?;
    let mut config = client_config(&fixture, h2.local_addr, Fault::None, 0)?;
    config.advanced.udp_policy = Some(UdpPolicy::AllowReliable);
    config.advanced.connect_timeout_ms = 2500;
    let client = maverick_client::start_client(config).await?;
    let socks = client.local_addr;
    let http = client.http_connect_addr.context("missing HTTP listener")?;
    let denied = TcpListener::bind("127.0.0.1:0").await?;
    let path = SilentPath::default();
    let forward = path.forward(&socket, h3.local_addr);
    let exercise = async {
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let (warm, origin) = path.warm_then_block(socks, &target).await?;
        ensure!(client.connection_snapshot().tcp_h3 == 1);
        let address = denied.local_addr()?;
        let start = Instant::now();
        let ((a, socks_delay), (b, http_delay)) = timeout(Duration::from_millis(3500), async {
            tokio::join!(
                async { (socks_connect(socks, address).await, start.elapsed()) },
                async { (http_response(http, address).await, start.elapsed()) }
            )
        })
        .await
        .context("concurrent replacement exceeded the shared setup budget and test margin")?;
        let failed = start.elapsed();
        ensure!(a?.1 == 1 && b?.1.starts_with(b"HTTP/1.1 504 "));
        ensure!(
            path.old_seen.get() && path.replacement_seen.get(),
            "missing silent H3 attempt"
        );
        let stats = client.connection_snapshot();
        ensure!(stats.h3_streams_reused == 2 && stats.h3_idle_replacements == 1);
        ensure!(stats.tcp_open_failures == 2 && stats.tcp_h2 == 0);
        for listener in [stats.local.socks_tcp, stats.local.http_tcp] {
            ensure!(listener.open_failures == 1);
            ensure!(listener.newest_failure_path == Some(AutomaticTcpPath::H3Replacement));
            ensure!(
                listener.newest_failure_reason == Some(OpenFailure::ProxyTimeout),
                "unexpected silent replacement outcome: {:?}",
                listener.newest_failure_reason
            );
        }
        ensure!(stats.h3_unavailable == 0 && stats.h3_cooldown_skips == 0);
        ensure!(client.h2_connection_pool_snapshot().connections_created == 0);
        drop(warm);
        drop(origin);

        // A separate new open can select H2. It starts the shared cooldown.
        let fresh = Instant::now();
        tokio::try_join!(
            async { echo(target.accept().await?.0).await },
            exchange(socks, target.local_addr()?, false, b"fresh H2")
        )?;
        let h2_exchange = fresh.elapsed();
        let recovered = start.elapsed();
        let stats = client.connection_snapshot();
        ensure!(stats.tcp_h2 == 1 && stats.h3_unavailable == 1);
        path.blocked.set(false);
        udp_pair(socks, 1).await?;
        let stats = client.connection_snapshot();
        ensure!(stats.udp_h2_reliable == 2 && stats.h3_cooldown_skips == 2);
        ensure!(stats.udp_h3_native == 0 && stats.socks_udp.target_replies == 2);

        let cooldown = Instant::now();
        // Use the existing cooldown to observe a separate CLI on its own
        // loopback ports. Retain the live snapshot checks on this client.
        let until = tokio::time::Instant::now() + Duration::from_millis(30_100);
        timeout(Duration::from_secs(15), check_silent_cli_diagnostics())
            .await
            .context("silent CLI diagnostics timed out")??;
        tokio::time::sleep_until(until).await;
        let waited = cooldown.elapsed();
        let recheck = Instant::now();
        tokio::try_join!(
            async { echo(target.accept().await?.0).await },
            exchange(http, target.local_addr()?, true, b"fresh H3")
        )?;
        let h3_exchange = recheck.elapsed();
        let fresh = client.connection_snapshot().local.http_tcp;
        ensure!(fresh.newest_admitted_path == Some(AutomaticTcpPath::H3Connect));
        ensure!(fresh.newest_replied_request == 2 && fresh.newest_failed_request == 1);
        tokio::try_join!(
            async { echo(target.accept().await?.0).await },
            exchange(http, target.local_addr()?, true, b"reused H3")
        )?;
        udp_pair(socks, 2).await?;
        let stats = client.shutdown_with_snapshot().await?;
        ensure!(stats.tcp_h3 == 3 && stats.h3_connections == 2 && stats.tcp_h2 == 1);
        let http = stats.local.http_tcp;
        ensure!(http.newest_admitted_path == Some(AutomaticTcpPath::H3Reuse));
        ensure!(http.newest_replied_request == 3 && http.newest_failed_request == 1);
        ensure!(http.newest_failure_path == Some(AutomaticTcpPath::H3Replacement));
        ensure!(stats.local.socks_tcp.newest_admitted_path == Some(AutomaticTcpPath::H2Fallback));
        ensure!(stats.udp_h2_reliable == 2 && stats.udp_h3_native == 2);
        ensure!(stats.udp_open_failures == 0 && stats.h3_cooldown_skips == 2);
        let udp = stats.socks_udp;
        ensure!(udp.received == 4 && udp.queued == 4 && udp.target_replies == 4);
        ensure!(udp.delivered_to_socket == 4 && udp.queue_full == 0);
        ensure!(stats.tcp_with_reply == 4 && stats.tcp_open_failures == 2);
        println!(
            concat!(
                "silent_h3 failures={} socks_ms={} http_ms={} failed_pair_ms={} ",
                "fresh_h2_ms={} through_fresh_h2_exchange_ms={} ",
                "cooldown_wait_ms={} fresh_h3_us={}"
            ),
            stats.tcp_open_failures,
            socks_delay.as_millis(),
            http_delay.as_millis(),
            failed.as_millis(),
            h2_exchange.as_millis(),
            recovered.as_millis(),
            waited.as_millis(),
            h3_exchange.as_micros()
        );
        Ok::<_, anyhow::Error>(())
    };
    tokio::select! {
        result = timeout(Duration::from_secs(45), exercise) => result.context("automatic recovery timed out")?,
        result = forward => result,
        accepted = denied.accept() => { accepted?; bail!("failed request reached the target") }
    }?;
    h2.shutdown().await?;
    h3.shutdown().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auto_tls_pin_auth_and_protocol_failures_never_contact_h2() -> Result<()> {
    timeout(Duration::from_secs(40), async {
        let fixture = Fixture::for_transport(true, 16)?;
        let (server, spy) = server_with_guard(server_config(&fixture)?, TcpListener::bind).await?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        for (index, fault) in [
            Fault::Ca,
            Fault::Hostname,
            Fault::Pin,
            Fault::Secret,
            Fault::Path,
        ]
        .into_iter()
        .enumerate()
        {
            let client = maverick_client::start_client(client_config(
                &fixture,
                server.local_addr,
                fault,
                index,
            )?)
            .await?;
            let (_, status) = socks_connect(client.local_addr, target.local_addr()?).await?;
            ensure!(status != 0, "invalid H3 connection succeeded");
            let denied = client.connection_snapshot().local.socks_tcp;
            ensure!(denied.newest_failure_path == Some(AutomaticTcpPath::H3Connect));
            ensure!(denied.newest_admitted_path.is_none() && denied.newest_replied_request == 0);
            ensure!(
                timeout(Duration::from_millis(80), spy.accept())
                    .await
                    .is_err(),
                "security/protocol failure contacted H2"
            );
            ensure!(
                timeout(Duration::from_millis(80), target.accept())
                    .await
                    .is_err(),
                "rejected connection reached target"
            );
            client.shutdown().await?;
        }
        server.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("automatic selection security test timed out")?
}
