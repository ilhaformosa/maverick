//! Maverick local client.

#![forbid(unsafe_code)]

#[cfg(feature = "browser-tls")]
mod browser_tls;
pub mod connection_manager;
pub mod connector;
pub mod diagnostics;
pub mod dns;
pub mod h2_transport;
#[cfg(feature = "experimental-h3")]
pub mod h3;
#[cfg(feature = "experimental-h3")]
mod h3_transport;
pub mod http_connect;
pub mod session;
pub mod socks5;
#[cfg(feature = "browser-tls")]
mod tls_distrust;
mod tls_handshake;
pub mod transport;
#[cfg(feature = "tun-runtime")]
mod tun_runtime;
pub mod tunnel;
pub mod udp;
pub mod udp_session;
pub mod ws_transport;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use maverick_core::ClientConfig;
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::{oneshot, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tracing::{debug, info, warn};

use connection_manager::{ClientTunnelPool, H2ConnectionPoolSnapshot, H2PoolShutdownSnapshot};

const ACCEPT_ERROR_BACKOFF: Duration = Duration::from_millis(50);

pub(crate) fn retired_v1_h3_error() -> anyhow::Error {
    anyhow::Error::new(maverick_core::Error::Config(
        "advanced.experimental_h3=true is retired for config version 1".into(),
    ))
}

pub(crate) fn reject_retired_v1_h3(config: &ClientConfig) -> Result<()> {
    if config.version == 1 && config.advanced.experimental_h3 {
        return Err(retired_v1_h3_error());
    }
    Ok(())
}

fn h2_pool_shutdown_summary(snapshot: H2PoolShutdownSnapshot) -> String {
    let pool = snapshot.pool;
    format!(
        concat!(
            "Maverick H2 pool shutdown summary: ",
            "connections_created={} ",
            "pooled_h2_client_observed_outer_tls12_connections={} ",
            "pooled_h2_client_observed_outer_tls13_connections={} ",
            "pooled_h2_client_observed_outer_tls_unknown_connections={} ",
            "pooled_h2_client_observed_outer_tls_group_x25519_mlkem768_connections={} ",
            "pooled_h2_client_observed_outer_tls_group_x25519_connections={} ",
            "pooled_h2_client_observed_outer_tls_group_secp256r1_connections={} ",
            "pooled_h2_client_observed_outer_tls_group_secp384r1_connections={} ",
            "pooled_h2_client_observed_outer_tls_group_other_or_unknown_connections={} ",
            "streams_opened={} ",
            "streams_reused={} ",
            "reconnects={} ",
            "readiness_failures={} ",
            "stream_open_failures={} ",
            "handshake_timeouts={} ",
            "timeout_retirements={} ",
            "timeout_recoveries={} ",
            "idle_retirements={} ",
            "closed_retirements={} ",
            "runtime_stream_resets={} ",
            "runtime_send_stalls={} ",
            "connection_setup_duration_ms_count={} ",
            "connection_setup_duration_ms_sum={} ",
            "connection_setup_duration_ms_le_10={} ",
            "connection_setup_duration_ms_le_25={} ",
            "connection_setup_duration_ms_le_50={} ",
            "connection_setup_duration_ms_le_100={} ",
            "connection_setup_duration_ms_le_250={} ",
            "connection_setup_duration_ms_le_500={} ",
            "connection_setup_duration_ms_le_1000={} ",
            "connection_setup_duration_ms_le_2500={} ",
            "connection_setup_duration_ms_le_5000={} ",
            "connection_setup_duration_ms_le_10000={} ",
            "connection_setup_duration_ms_le_inf={} ",
            "tunnel_open_duration_ms_count={} ",
            "tunnel_open_duration_ms_sum={} ",
            "tunnel_open_duration_ms_le_10={} ",
            "tunnel_open_duration_ms_le_25={} ",
            "tunnel_open_duration_ms_le_50={} ",
            "tunnel_open_duration_ms_le_100={} ",
            "tunnel_open_duration_ms_le_250={} ",
            "tunnel_open_duration_ms_le_500={} ",
            "tunnel_open_duration_ms_le_1000={} ",
            "tunnel_open_duration_ms_le_2500={} ",
            "tunnel_open_duration_ms_le_5000={} ",
            "tunnel_open_duration_ms_le_10000={} ",
            "tunnel_open_duration_ms_le_inf={} ",
            "active_streams={} ",
            "cached_connection={} ",
            "shutdown={}"
        ),
        pool.connections_created,
        snapshot.pooled_h2_client_observed_outer_tls12_connections,
        snapshot.pooled_h2_client_observed_outer_tls13_connections,
        snapshot.pooled_h2_client_observed_outer_tls_unknown_connections,
        snapshot.pooled_h2_client_observed_outer_tls_group_x25519_mlkem768_connections,
        snapshot.pooled_h2_client_observed_outer_tls_group_x25519_connections,
        snapshot.pooled_h2_client_observed_outer_tls_group_secp256r1_connections,
        snapshot.pooled_h2_client_observed_outer_tls_group_secp384r1_connections,
        snapshot.pooled_h2_client_observed_outer_tls_group_other_or_unknown_connections,
        pool.streams_opened,
        pool.streams_reused,
        pool.reconnects,
        pool.readiness_failures,
        pool.stream_open_failures,
        pool.handshake_timeouts,
        pool.timeout_retirements,
        pool.timeout_recoveries,
        pool.idle_retirements,
        pool.closed_retirements,
        pool.runtime_stream_resets,
        pool.runtime_send_stalls,
        pool.connection_setup_duration_ms.count,
        pool.connection_setup_duration_ms.sum_ms,
        pool.connection_setup_duration_ms.buckets[0],
        pool.connection_setup_duration_ms.buckets[1],
        pool.connection_setup_duration_ms.buckets[2],
        pool.connection_setup_duration_ms.buckets[3],
        pool.connection_setup_duration_ms.buckets[4],
        pool.connection_setup_duration_ms.buckets[5],
        pool.connection_setup_duration_ms.buckets[6],
        pool.connection_setup_duration_ms.buckets[7],
        pool.connection_setup_duration_ms.buckets[8],
        pool.connection_setup_duration_ms.buckets[9],
        pool.connection_setup_duration_ms.buckets[10],
        pool.tunnel_open_duration_ms.count,
        pool.tunnel_open_duration_ms.sum_ms,
        pool.tunnel_open_duration_ms.buckets[0],
        pool.tunnel_open_duration_ms.buckets[1],
        pool.tunnel_open_duration_ms.buckets[2],
        pool.tunnel_open_duration_ms.buckets[3],
        pool.tunnel_open_duration_ms.buckets[4],
        pool.tunnel_open_duration_ms.buckets[5],
        pool.tunnel_open_duration_ms.buckets[6],
        pool.tunnel_open_duration_ms.buckets[7],
        pool.tunnel_open_duration_ms.buckets[8],
        pool.tunnel_open_duration_ms.buckets[9],
        pool.tunnel_open_duration_ms.buckets[10],
        pool.active_streams,
        pool.cached_connection,
        pool.shutdown
    )
}

pub struct ClientHandle {
    pub local_addr: SocketAddr,
    pub dns_addr: Option<SocketAddr>,
    pub http_connect_addr: Option<SocketAddr>,
    shutdowns: Vec<oneshot::Sender<()>>,
    joins: Vec<tokio::task::JoinHandle<Result<()>>>,
    tunnel_pool: Arc<ClientTunnelPool>,
    #[cfg(any(test, feature = "tun-runtime"))]
    flow_limit: Arc<Semaphore>,
    #[cfg(feature = "tun-runtime")]
    tun_runtime: Option<maverick_tun::PacketRuntimeHandle>,
    #[cfg(feature = "tun-runtime")]
    tun_connector: Option<Arc<tun_runtime::MaverickTunConnector>>,
}

impl ClientHandle {
    /// Cumulative observations since this client started, without private endpoints.
    pub fn connection_snapshot(&self) -> diagnostics::ConnectionSnapshot {
        self.tunnel_pool.connection_snapshot()
    }

    pub fn h2_connection_pool_snapshot(&self) -> H2ConnectionPoolSnapshot {
        self.tunnel_pool.h2_snapshot()
    }

    #[cfg(feature = "tun-runtime")]
    pub fn tun_runtime_snapshot(&self) -> Option<maverick_tun::PacketRuntimeSnapshot> {
        self.tun_runtime.as_ref().map(|runtime| runtime.snapshot())
    }

    #[cfg(feature = "tun-runtime")]
    pub async fn start_tun_runtime(
        &mut self,
        mut runtime_config: maverick_tun::PacketRuntimeConfig,
        io: maverick_tun::PacketIo,
    ) -> Result<()> {
        anyhow::ensure!(
            self.tunnel_pool.config().advanced.experimental_tun,
            "advanced.experimental_tun must be enabled"
        );
        anyhow::ensure!(
            self.tun_runtime.is_none(),
            "TUN packet runtime is already started"
        );
        let shared_limit = self.tunnel_pool.config().advanced.max_concurrent_flows as usize;
        runtime_config.max_tcp_flows = runtime_config.max_tcp_flows.min(shared_limit);
        runtime_config.max_udp_associations = runtime_config.max_udp_associations.min(shared_limit);
        runtime_config.max_dns_queries = runtime_config.max_dns_queries.min(shared_limit);
        let max_tcp_tasks = runtime_config.max_tcp_flows;
        let connector = Arc::new(tun_runtime::MaverickTunConnector::new(
            Arc::clone(&self.tunnel_pool),
            Arc::clone(&self.flow_limit),
            runtime_config.tcp_buffer_bytes,
            runtime_config.dns_timeout,
            runtime_config.shutdown_timeout,
            max_tcp_tasks,
        ));
        let flow_connector: Arc<dyn maverick_tun::FlowConnector> = connector.clone();
        let runtime = maverick_tun::start_packet_runtime(runtime_config, io, flow_connector)
            .map_err(anyhow::Error::from)?;
        self.tun_connector = Some(connector);
        self.tun_runtime = Some(runtime);
        Ok(())
    }

    pub async fn shutdown(self) -> Result<()> {
        self.shutdown_with_snapshot().await.map(|_| ())
    }

    /// Stop the listeners and collect counters after their workers exit.
    /// After joining the listeners, wait up to two more seconds for SOCKS
    /// UDP target tasks and tracked transport drivers together. Return
    /// an error on timeout. This does not confirm remote delivery.
    pub async fn shutdown_with_snapshot(mut self) -> Result<diagnostics::ConnectionSnapshot> {
        for tx in self.shutdowns.drain(..) {
            let _ = tx.send(());
        }
        #[cfg(feature = "tun-runtime")]
        let tun_result = match self.tun_runtime.take() {
            Some(runtime) => runtime
                .shutdown()
                .await
                .map(|_| ())
                .map_err(anyhow::Error::from),
            None => Ok(()),
        };
        #[cfg(feature = "tun-runtime")]
        let connector_result = match self.tun_connector.take() {
            Some(connector) => connector.shutdown().await,
            None => Ok(()),
        };
        let mut join_result = self.tunnel_pool.stop_listeners().await;
        for join in self.joins.drain(..) {
            let result = match join.await {
                Ok(result) => result,
                Err(err) => Err(anyhow::Error::from(err)),
            };
            if let Err(err) = result {
                if join_result.is_ok() {
                    join_result = Err(err);
                }
            }
        }
        info!(
            "{}",
            h2_pool_shutdown_summary(self.tunnel_pool.h2_shutdown_snapshot())
        );
        #[cfg(feature = "tun-runtime")]
        tun_result?;
        #[cfg(feature = "tun-runtime")]
        connector_result?;
        join_result?;
        // No connection can spawn more targets now. Cancelling a connection
        // drops its JoinSet while a target may still be recording a local send.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        tokio::time::timeout_at(deadline, self.tunnel_pool.socks_udp_workers.closed())
            .await
            .context("SOCKS UDP target shutdown timed out")?;
        // Unpooled and retired H3 drivers are absent from the listener's
        // pool. Keep the runtime alive for their final ACKs and close.
        tokio::time::timeout_at(deadline, self.tunnel_pool.wait_closed())
            .await
            .context("client transport shutdown timed out")?;
        Ok(self.connection_snapshot())
    }
}

/// Check the listener runtime's compiled capabilities after validating the
/// policy. This does not open files, sockets or packet devices.
pub fn check_runtime_support(config: &ClientConfig) -> Result<()> {
    if !(cfg!(feature = "experimental-h3")
        || (!config.advanced.quiche_h3 && !config.advanced.auto_h3))
    {
        return Err(anyhow::Error::new(diagnostics::StartFailure::Unsupported)
            .context("advanced.quiche_h3 requires the experimental-h3 build feature"));
    }
    if !(cfg!(feature = "tun-runtime") || !config.advanced.experimental_tun) {
        return Err(anyhow::Error::new(diagnostics::StartFailure::Unsupported)
            .context("advanced.experimental_tun requires the tun-runtime build feature"));
    }
    Ok(())
}

pub async fn start_client(config: ClientConfig) -> Result<ClientHandle> {
    config.validate().map_err(anyhow::Error::from)?;
    check_runtime_support(&config)?;
    if !config.advanced.quiche_h3
        && config.advanced.stealth.tls_fingerprint
            == maverick_core::config::TlsFingerprintMode::RustlsDefault
    {
        // Trigger one-time entropy initialization before serving local requests.
        rustls::ClientConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
            .crypto_provider()
            .secure_random
            .fill(&mut [0u8; 1])
            .map_err(|_| anyhow::anyhow!("TLS random source unavailable"))?;
    }
    let listener = TcpListener::bind(config.local.socks5.listen)
        .await
        .context("bind local.socks5.listen")?;
    let local_addr = listener.local_addr()?;
    if !local_addr.ip().is_loopback() {
        warn!(
            listen = %local_addr,
            "SOCKS5 listener is not loopback-only; protect this port explicitly"
        );
    }
    // Bind every configured endpoint before spawning tasks, so failed startup
    // releases all of its listeners before returning to the caller.
    let dns_socket = match config
        .local
        .dns
        .as_ref()
        .filter(|dns| dns.enabled)
        .and_then(|dns| dns.listen)
    {
        Some(listen) => Some(
            UdpSocket::bind(listen)
                .await
                .context("bind local.dns.listen")?,
        ),
        None => None,
    };
    let dns_addr = dns_socket.as_ref().map(UdpSocket::local_addr).transpose()?;
    if let Some(addr) = dns_addr {
        if !addr.ip().is_loopback() {
            warn!(
                listen = %addr,
                "DNS listener is not loopback-only; protect this port explicitly"
            );
        }
    }
    let http_listener = match config
        .local
        .http_connect
        .as_ref()
        .filter(|http| http.enabled)
        .and_then(|http| http.listen)
    {
        Some(listen) => Some(
            TcpListener::bind(listen)
                .await
                .context("bind local.http_connect.listen")?,
        ),
        None => None,
    };
    let http_connect_addr = http_listener
        .as_ref()
        .map(TcpListener::local_addr)
        .transpose()?;
    if let Some(addr) = http_connect_addr {
        if !addr.ip().is_loopback() {
            warn!(
                listen = %addr,
                "HTTP CONNECT listener is not loopback-only; protect this port explicitly"
            );
        }
    }

    let flow_limit = Arc::new(Semaphore::new(
        config.advanced.max_concurrent_flows as usize,
    ));
    let config = Arc::new(config);
    let tunnel_pool = Arc::new(ClientTunnelPool::new(Arc::clone(&config)));
    let (socks_shutdown_tx, socks_shutdown_rx) = oneshot::channel();
    let socks_tunnel_pool = Arc::clone(&tunnel_pool);
    let socks_flow_limit = Arc::clone(&flow_limit);
    let socks_join = tokio::spawn(async move {
        serve_socks(
            listener,
            socks_tunnel_pool,
            socks_flow_limit,
            socks_shutdown_rx,
        )
        .await
    });

    let mut shutdowns = vec![socks_shutdown_tx];
    let mut joins = vec![socks_join];

    if let Some(socket) = dns_socket {
        let (dns_shutdown_tx, dns_shutdown_rx) = oneshot::channel();
        let dns_tunnel_pool = Arc::clone(&tunnel_pool);
        let dns_flow_limit = Arc::clone(&flow_limit);
        let dns_join = tokio::spawn(async move {
            dns::serve_dns_with_pool(socket, dns_tunnel_pool, dns_flow_limit, dns_shutdown_rx).await
        });
        shutdowns.push(dns_shutdown_tx);
        joins.push(dns_join);
    }
    if let Some(listener) = http_listener {
        let (http_shutdown_tx, http_shutdown_rx) = oneshot::channel();
        let http_tunnel_pool = Arc::clone(&tunnel_pool);
        let http_flow_limit = Arc::clone(&flow_limit);
        let http_join = tokio::spawn(async move {
            http_connect::serve_http_connect_with_pool(
                listener,
                http_tunnel_pool,
                http_flow_limit,
                http_shutdown_rx,
            )
            .await
        });
        shutdowns.push(http_shutdown_tx);
        joins.push(http_join);
    }

    Ok(ClientHandle {
        local_addr,
        dns_addr,
        http_connect_addr,
        shutdowns,
        joins,
        tunnel_pool,
        #[cfg(any(test, feature = "tun-runtime"))]
        flow_limit,
        #[cfg(feature = "tun-runtime")]
        tun_runtime: None,
        #[cfg(feature = "tun-runtime")]
        tun_connector: None,
    })
}

pub async fn run_client(config: ClientConfig) -> Result<()> {
    run_client_with_snapshot(config).await.map(|_| ())
}

/// Register stop signals for the standalone CLI. Embedded clients supply
/// their own lifecycle and should call start_client directly.
pub fn process_stop_signal() -> Result<impl std::future::Future<Output = ()>> {
    #[cfg(unix)]
    let stopping = {
        use tokio::signal::unix::{signal, SignalKind};
        let mut terminate = signal(SignalKind::terminate())?;
        let mut interrupt = signal(SignalKind::interrupt())?;
        async move {
            tokio::select! { _ = terminate.recv() => {}, _ = interrupt.recv() => {} }
        }
    };
    #[cfg(not(unix))]
    let stopping = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    Ok(stopping)
}

/// Standalone process entry point. Embedded callers own their signal policy.
pub async fn run_client_with_snapshot(
    config: ClientConfig,
) -> Result<diagnostics::ConnectionSnapshot> {
    let stopping = process_stop_signal()?;
    let handle = start_client(config).await?;
    let announce = |message: &str, listen: SocketAddr| {
        if listen.ip().is_loopback() {
            info!(target: "maverick::local_listener", %listen, "{message}");
        } else {
            // Keep non-loopback addresses subject to the normal log filter.
            info!(%listen, "{message}");
        }
    };
    announce("Maverick SOCKS5 client listening", handle.local_addr);
    if let Some(dns_addr) = handle.dns_addr {
        announce("Maverick DNS relay listening", dns_addr);
    }
    if let Some(http_addr) = handle.http_connect_addr {
        announce("Maverick HTTP CONNECT client listening", http_addr);
    }
    stopping.await;
    handle.shutdown_with_snapshot().await
}

async fn serve_socks(
    listener: TcpListener,
    tunnel_pool: Arc<ClientTunnelPool>,
    flow_limit: Arc<Semaphore>,
    mut shutdown: oneshot::Receiver<()>,
) -> Result<()> {
    let mut connection_tasks = JoinSet::new();
    loop {
        tokio::select! {
            _ = &mut shutdown => {
                info!("Maverick client shutdown requested");
                break;
            }
            joined = connection_tasks.join_next(), if !connection_tasks.is_empty() => {
                if let Some(joined) = joined {
                    joined?;
                }
            }
            accept = listener.accept() => {
                let (stream, peer) = match accept {
                    Ok(accepted) => accepted,
                    Err(err) => {
                        debug!(error = %err, "SOCKS5 accept failed");
                        tokio::time::sleep(ACCEPT_ERROR_BACKOFF).await;
                        continue;
                    }
                };
                if !allows_local_listener_peer(peer) {
                    warn!(%peer, "rejected non-loopback SOCKS5 peer");
                    continue;
                }
                tunnel_pool.stats.accepted(crate::session::ConnectReply::Socks5);
                let Some(flow_permit) = try_client_flow_permit(&flow_limit) else {
                    tunnel_pool.stats.local_failure(crate::diagnostics::LocalFailure::Capacity);
                    debug!(%peer, "SOCKS5 connection rejected by client flow limit");
                    continue;
                };
                let tunnel_pool = Arc::clone(&tunnel_pool);
                connection_tasks.spawn(async move {
                    if let Err(err) = session::handle_socks_connection_with_pool(stream, tunnel_pool, flow_permit).await {
                        tracing::debug!(%peer, error = %err, "SOCKS connection ended");
                    }
                });
            }
        }
    }
    connection_tasks.abort_all();
    while let Some(joined) = connection_tasks.join_next().await {
        if let Err(err) = joined {
            if !err.is_cancelled() {
                return Err(err.into());
            }
        }
    }
    Ok(())
}

pub(crate) fn try_client_flow_permit(flow_limit: &Arc<Semaphore>) -> Option<OwnedSemaphorePermit> {
    flow_limit.clone().try_acquire_owned().ok()
}

pub(crate) fn allows_local_listener_peer(peer: SocketAddr) -> bool {
    peer.ip().is_loopback()
}

pub(crate) async fn backoff_after_listener_error() {
    tokio::time::sleep(ACCEPT_ERROR_BACKOFF).await;
}

#[cfg(all(test, not(feature = "tun-runtime")))]
mod build_gate_tests {
    use super::*;
    use maverick_core::config::{
        ClientAdvancedConfig, ClientDnsConfig, ClientServerConfig, HttpConnectConfig, LocalConfig,
        LogConfig, Socks5Config,
    };
    use maverick_core::{Mode, SecretString};

    fn test_client_config() -> ClientConfig {
        ClientConfig {
            version: 1,
            mode: Mode::Auto,
            local: LocalConfig {
                socks5: Socks5Config {
                    listen: "127.0.0.1:0".parse().unwrap(),
                },
                dns: None,
                http_connect: None,
            },
            server: ClientServerConfig {
                address: "127.0.0.1:1".into(),
                server_name: "localhost".into(),
                tunnel_path: "/assets/upload".into(),
                credential_id: "u_test".into(),
                secret: SecretString::generate(),
                ca_cert: None,
                cert_pin: None,
            },
            auth: Default::default(),
            log: LogConfig::default(),
            advanced: ClientAdvancedConfig::default(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_snapshot_waits_for_the_last_udp_target() -> Result<()> {
        let client = start_client(test_client_config()).await?;
        let pool = Arc::clone(&client.tunnel_pool);
        let first = pool.socks_udp_workers.subscribe();
        let last = pool.socks_udp_workers.subscribe();
        let mut stop = Box::pin(client.shutdown_with_snapshot());
        drop(first);
        assert!(tokio::time::timeout(Duration::from_secs(1), &mut stop)
            .await
            .is_err());
        pool.stats.counters().socks_udp.delivered_to_socket += 1;
        drop(last);
        assert_eq!(stop.await?.socks_udp.delivered_to_socket, 1);
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn unfinished_udp_target_prevents_a_partial_shutdown_snapshot() -> Result<()> {
        let client = start_client(test_client_config()).await?;
        let _worker = client.tunnel_pool.socks_udp_workers.subscribe();
        let result =
            tokio::time::timeout(Duration::from_secs(3), client.shutdown_with_snapshot()).await?;
        let error = result.expect_err("returned a partial snapshot");
        assert!(error.is::<tokio::time::error::Elapsed>());
        assert_eq!(error.to_string(), "SOCKS UDP target shutdown timed out");
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn targets_and_drivers_share_one_shutdown_deadline() -> Result<()> {
        let client = start_client(test_client_config()).await?;
        let target = client.tunnel_pool.socks_udp_workers.subscribe();
        let _driver = client.tunnel_pool.lifetime();
        let mut stop = Box::pin(client.shutdown_with_snapshot());
        assert!(tokio::time::timeout(Duration::from_millis(1500), &mut stop)
            .await
            .is_err());
        drop(target);
        let result = tokio::time::timeout(Duration::from_secs(1), stop).await?;
        let error = result.expect_err("returned before the driver finished");
        assert!(error.is::<tokio::time::error::Elapsed>());
        assert_eq!(error.to_string(), "client transport shutdown timed out");
        Ok(())
    }

    #[tokio::test]
    async fn local_refusals_are_visible_before_any_proxy_open() -> Result<()> {
        use crate::diagnostics::LocalFailure;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpStream;
        let mut config = test_client_config();
        config.local.http_connect = Some(HttpConnectConfig {
            enabled: true,
            listen: Some("127.0.0.1:0".parse()?),
        });
        config.local.dns = Some(ClientDnsConfig {
            enabled: true,
            listen: Some("127.0.0.1:0".parse()?),
        });
        config.advanced.connect_timeout_ms = 120;
        config.advanced.max_concurrent_flows = 1;
        let client = start_client(config).await?;
        let http = client.http_connect_addr.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            let mut bad = TcpStream::connect(client.local_addr).await?;
            bad.write_all(b"GE").await?;
            let mut reply = Vec::new();
            bad.read_to_end(&mut reply).await?;
            assert_eq!(reply, [5, 0xff]);
            let first = client.connection_snapshot();
            assert_eq!(first.local.last_failure, Some(LocalFailure::SocksRequest));
            assert_eq!(first.local.socks_invalid, 1);
            // Wait for the first task to give up the only permit.
            let permit = client.flow_limit.acquire().await?;
            let mut full = TcpStream::connect(http).await?;
            assert_eq!(full.read(&mut [0; 1]).await?, 0);
            let dns = tokio::net::UdpSocket::bind("127.0.0.1:0").await?;
            dns.send_to(b"query", client.dns_addr.unwrap()).await?;
            while client.connection_snapshot().local.dns_failures == 0 {
                tokio::task::yield_now().await;
            }
            drop(permit);
            let mut invalid = TcpStream::connect(http).await?;
            invalid.write_all(b"GET / HTTP/1.1\r\n\r\n").await?;
            assert_eq!(invalid.read_u8().await?, b'H');
            drop(client.flow_limit.acquire().await?);
            let mut silent = TcpStream::connect(client.local_addr).await?;
            reply.clear();
            silent.read_to_end(&mut reply).await?;
            assert_eq!(reply, [5, 0xff]);
            let mut incomplete = TcpStream::connect(client.local_addr).await?;
            incomplete.write_all(&[5, 1, 0]).await?;
            reply.clear();
            incomplete.read_to_end(&mut reply).await?;
            assert_eq!(reply, [5, 0, 5, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
            let last = client.connection_snapshot();
            assert_eq!(
                last.local.last_failure,
                Some(LocalFailure::HandshakeTimeout)
            );
            assert_eq!(last.local.http_invalid, 1);
            assert_eq!(last.local.handshake_timeouts, 2);
            assert_eq!(last.local.capacity, 2);
            assert_eq!(last.local.dns_requests, 1);
            assert_eq!(
                (last.local.socks_accepted, last.local.http_accepted),
                (3, 2)
            );
            assert_eq!(last.tcp_requests, 0);
            assert!(last.activity.tcp_requested.is_none());
            assert!(
                last.activity.local_failed.unwrap().sequence
                    > last.activity.local_accepted.unwrap().sequence
            );
            assert!(last.last_tcp_failure.is_none());
            Ok::<_, anyhow::Error>(())
        })
        .await??;
        client.shutdown().await
    }

    #[cfg(not(feature = "experimental-h3"))]
    #[tokio::test]
    async fn new_h3_modes_require_runtime_feature() {
        let mut config = test_client_config();
        config.advanced.auto_h3 = true;
        config.advanced.stealth.tls_fingerprint =
            maverick_core::config::TlsFingerprintMode::BrowserMimic;
        let error = match start_client(config).await {
            Ok(handle) => {
                handle.shutdown().await.unwrap();
                panic!("automatic H3 started without client runtime support");
            }
            Err(error) => error,
        };
        assert!(error.to_string().contains("experimental-h3 build feature"));
    }

    #[test]
    fn h2_shutdown_summary_has_a_fixed_privacy_safe_schema() {
        let summary = h2_pool_shutdown_summary(H2PoolShutdownSnapshot {
            pool: H2ConnectionPoolSnapshot {
                connections_created: 126,
                streams_opened: 2,
                streams_reused: 3,
                reconnects: 4,
                readiness_failures: 5,
                stream_open_failures: 6,
                handshake_timeouts: 7,
                timeout_retirements: 8,
                timeout_recoveries: 9,
                idle_retirements: 10,
                closed_retirements: 11,
                runtime_stream_resets: 12,
                runtime_send_stalls: 13,
                connection_setup_duration_ms: connection_manager::H2DurationHistogramSnapshot {
                    count: 14,
                    sum_ms: 15,
                    buckets: [16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26],
                },
                tunnel_open_duration_ms: connection_manager::H2DurationHistogramSnapshot {
                    count: 27,
                    sum_ms: 28,
                    buckets: [29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39],
                },
                active_streams: 40,
                cached_connection: false,
                shutdown: true,
            },
            pooled_h2_client_observed_outer_tls12_connections: 41,
            pooled_h2_client_observed_outer_tls13_connections: 42,
            pooled_h2_client_observed_outer_tls_unknown_connections: 43,
            pooled_h2_client_observed_outer_tls_group_x25519_mlkem768_connections: 20,
            pooled_h2_client_observed_outer_tls_group_x25519_connections: 21,
            pooled_h2_client_observed_outer_tls_group_secp256r1_connections: 22,
            pooled_h2_client_observed_outer_tls_group_secp384r1_connections: 23,
            pooled_h2_client_observed_outer_tls_group_other_or_unknown_connections: 40,
        });

        assert_eq!(
            summary,
            concat!(
                "Maverick H2 pool shutdown summary: ",
                "connections_created=126 ",
                "pooled_h2_client_observed_outer_tls12_connections=41 ",
                "pooled_h2_client_observed_outer_tls13_connections=42 ",
                "pooled_h2_client_observed_outer_tls_unknown_connections=43 ",
                "pooled_h2_client_observed_outer_tls_group_x25519_mlkem768_connections=20 ",
                "pooled_h2_client_observed_outer_tls_group_x25519_connections=21 ",
                "pooled_h2_client_observed_outer_tls_group_secp256r1_connections=22 ",
                "pooled_h2_client_observed_outer_tls_group_secp384r1_connections=23 ",
                "pooled_h2_client_observed_outer_tls_group_other_or_unknown_connections=40 ",
                "streams_opened=2 ",
                "streams_reused=3 ",
                "reconnects=4 ",
                "readiness_failures=5 ",
                "stream_open_failures=6 ",
                "handshake_timeouts=7 ",
                "timeout_retirements=8 ",
                "timeout_recoveries=9 ",
                "idle_retirements=10 ",
                "closed_retirements=11 ",
                "runtime_stream_resets=12 ",
                "runtime_send_stalls=13 ",
                "connection_setup_duration_ms_count=14 ",
                "connection_setup_duration_ms_sum=15 ",
                "connection_setup_duration_ms_le_10=16 ",
                "connection_setup_duration_ms_le_25=17 ",
                "connection_setup_duration_ms_le_50=18 ",
                "connection_setup_duration_ms_le_100=19 ",
                "connection_setup_duration_ms_le_250=20 ",
                "connection_setup_duration_ms_le_500=21 ",
                "connection_setup_duration_ms_le_1000=22 ",
                "connection_setup_duration_ms_le_2500=23 ",
                "connection_setup_duration_ms_le_5000=24 ",
                "connection_setup_duration_ms_le_10000=25 ",
                "connection_setup_duration_ms_le_inf=26 ",
                "tunnel_open_duration_ms_count=27 ",
                "tunnel_open_duration_ms_sum=28 ",
                "tunnel_open_duration_ms_le_10=29 ",
                "tunnel_open_duration_ms_le_25=30 ",
                "tunnel_open_duration_ms_le_50=31 ",
                "tunnel_open_duration_ms_le_100=32 ",
                "tunnel_open_duration_ms_le_250=33 ",
                "tunnel_open_duration_ms_le_500=34 ",
                "tunnel_open_duration_ms_le_1000=35 ",
                "tunnel_open_duration_ms_le_2500=36 ",
                "tunnel_open_duration_ms_le_5000=37 ",
                "tunnel_open_duration_ms_le_10000=38 ",
                "tunnel_open_duration_ms_le_inf=39 ",
                "active_streams=40 ",
                "cached_connection=false ",
                "shutdown=true"
            )
        );
        for private_value in [
            "private.example",
            "192.0.2.25",
            "u_private",
            "secret-value",
            "https://private.example/path",
            "provider-account",
            "/private/cert.pem",
            "TLS handshake failed",
            "selected_group=X25519MLKEM768",
            "selected_curve=P-256",
        ] {
            assert!(!summary.contains(private_value));
        }
    }

    async fn start_error(config: ClientConfig) -> anyhow::Error {
        match start_client(config).await {
            Ok(handle) => {
                handle.shutdown().await.unwrap();
                panic!("client unexpectedly started");
            }
            Err(err) => err,
        }
    }

    #[tokio::test]
    async fn socks_bind_error_names_config_field() {
        let occupied = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = test_client_config();
        config.local.socks5.listen = occupied.local_addr().unwrap();

        let err = start_error(config).await;

        assert!(err.to_string().contains("local.socks5.listen"));
    }

    #[tokio::test]
    async fn retired_v1_h3_is_rejected_before_socks_bind() {
        let occupied = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = test_client_config();
        config.advanced.experimental_h3 = true;
        config.local.socks5.listen = occupied.local_addr().unwrap();

        let err = start_error(config).await;

        assert_eq!(
            err.to_string(),
            "configuration error: advanced.experimental_h3=true is retired for config version 1"
        );
    }

    #[tokio::test]
    async fn dns_bind_error_names_config_field() {
        let occupied = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mut config = test_client_config();
        config.local.dns = Some(ClientDnsConfig {
            enabled: true,
            listen: Some(occupied.local_addr().unwrap()),
        });

        let err = start_error(config).await;

        assert!(err.to_string().contains("local.dns.listen"));
    }

    #[tokio::test]
    async fn http_connect_bind_error_names_config_field() {
        let occupied = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = test_client_config();
        config.local.http_connect = Some(HttpConnectConfig {
            enabled: true,
            listen: Some(occupied.local_addr().unwrap()),
        });

        let err = start_error(config).await;

        assert!(err.to_string().contains("local.http_connect.listen"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn dns_bind_failure_releases_socks_before_return_and_allows_immediate_retry() -> Result<()>
    {
        let reserved_socks = std::net::TcpListener::bind("127.0.0.1:0")?;
        let socks_addr = reserved_socks.local_addr()?;
        let occupied_dns = std::net::UdpSocket::bind("127.0.0.1:0")?;
        let dns_addr = occupied_dns.local_addr()?;
        let mut config = test_client_config();
        config.local.socks5.listen = socks_addr;
        config.local.dns = Some(ClientDnsConfig {
            enabled: true,
            listen: Some(dns_addr),
        });
        drop(reserved_socks);

        let error = start_error(config.clone()).await;
        assert!(error.to_string().contains("local.dns.listen"));
        // No yield or sleep: an error must release earlier listeners before returning.
        let rebound_socks = std::net::TcpListener::bind(socks_addr)
            .context("failed DNS startup retained the SOCKS listener")?;
        assert!(std::net::UdpSocket::bind(dns_addr).is_err());
        drop(rebound_socks);
        drop(occupied_dns);

        let handle = start_client(config).await?;
        assert_eq!(handle.local_addr, socks_addr);
        assert_eq!(handle.dns_addr, Some(dns_addr));
        assert_eq!(handle.http_connect_addr, None);
        handle.shutdown().await?;
        let _socks = std::net::TcpListener::bind(socks_addr)?;
        let _dns = std::net::UdpSocket::bind(dns_addr)?;
        Ok(())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_bind_failure_releases_socks_and_dns_before_return_and_allows_immediate_retry(
    ) -> Result<()> {
        let reserved_socks = std::net::TcpListener::bind("127.0.0.1:0")?;
        let socks_addr = reserved_socks.local_addr()?;
        let reserved_dns = std::net::UdpSocket::bind("127.0.0.1:0")?;
        let dns_addr = reserved_dns.local_addr()?;
        let occupied_http = std::net::TcpListener::bind("127.0.0.1:0")?;
        let http_addr = occupied_http.local_addr()?;
        let mut config = test_client_config();
        config.local.socks5.listen = socks_addr;
        config.local.dns = Some(ClientDnsConfig {
            enabled: true,
            listen: Some(dns_addr),
        });
        config.local.http_connect = Some(HttpConnectConfig {
            enabled: true,
            listen: Some(http_addr),
        });
        drop(reserved_socks);
        drop(reserved_dns);

        let error = start_error(config.clone()).await;
        assert!(error.to_string().contains("local.http_connect.listen"));
        // Check both earlier listeners without scheduling their former accept loops.
        let rebound_socks = std::net::TcpListener::bind(socks_addr);
        let rebound_dns = std::net::UdpSocket::bind(dns_addr);
        assert_eq!(
            (rebound_socks.is_ok(), rebound_dns.is_ok()),
            (true, true),
            "failed HTTP startup retained an earlier listener"
        );
        assert!(std::net::TcpListener::bind(http_addr).is_err());
        drop(rebound_socks);
        drop(rebound_dns);
        drop(occupied_http);

        let handle = start_client(config).await?;
        assert_eq!(handle.local_addr, socks_addr);
        assert_eq!(handle.dns_addr, Some(dns_addr));
        assert_eq!(handle.http_connect_addr, Some(http_addr));
        handle.shutdown().await?;
        let _socks = std::net::TcpListener::bind(socks_addr)?;
        let _dns = std::net::UdpSocket::bind(dns_addr)?;
        let _http = std::net::TcpListener::bind(http_addr)?;
        Ok(())
    }

    #[cfg(feature = "experimental-h3")]
    #[tokio::test(flavor = "current_thread")]
    async fn quiche_h3_http_bind_failure_releases_socks_and_allows_immediate_retry() -> Result<()> {
        let reserved_socks = std::net::TcpListener::bind("127.0.0.1:0")?;
        let socks_addr = reserved_socks.local_addr()?;
        let occupied_http = std::net::TcpListener::bind("127.0.0.1:0")?;
        let http_addr = occupied_http.local_addr()?;
        let mut config = test_client_config();
        assert!(!config.advanced.quiche_h3);
        config.advanced.quiche_h3 = true;
        config.local.socks5.listen = socks_addr;
        config.local.http_connect = Some(HttpConnectConfig {
            enabled: true,
            listen: Some(http_addr),
        });
        drop(reserved_socks);

        let error = start_error(config.clone()).await;
        assert!(error.to_string().contains("local.http_connect.listen"));
        let rebound_socks = std::net::TcpListener::bind(socks_addr)
            .context("failed H3 HTTP startup retained the SOCKS listener")?;
        assert!(std::net::TcpListener::bind(http_addr).is_err());
        drop(rebound_socks);
        drop(occupied_http);

        let handle = start_client(config).await?;
        assert_eq!(handle.local_addr, socks_addr);
        assert_eq!(handle.http_connect_addr, Some(http_addr));
        assert_eq!(handle.dns_addr, None);
        handle.shutdown().await?;
        let _socks = std::net::TcpListener::bind(socks_addr)?;
        let _http = std::net::TcpListener::bind(http_addr)?;
        Ok(())
    }

    #[tokio::test]
    async fn tun_runtime_config_requires_build_feature() {
        let advanced = ClientAdvancedConfig {
            experimental_tun: true,
            ..ClientAdvancedConfig::default()
        };
        let config = ClientConfig {
            advanced,
            ..test_client_config()
        };

        let err = match start_client(config).await {
            Ok(handle) => {
                handle.shutdown().await.unwrap();
                panic!("TUN config unexpectedly started without build feature");
            }
            Err(err) => err,
        };

        assert!(err.to_string().contains("tun-runtime build feature"));
    }
}
