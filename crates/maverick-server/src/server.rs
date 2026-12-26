use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use bytes::{Bytes, BytesMut};
use futures_util::{SinkExt, StreamExt};
use h2::server::SendResponse;
use http::{HeaderMap, Method, Request, Response, StatusCode};
use maverick_core::auth::{
    current_unix, ClientHello, ClientHelloV2, ServerHello, ServerHelloV2, ServerHelloV2Params,
    TlsChannelBinding, AUTH_V2_PROTOCOL_VERSION, FEATURE_TLS_CHANNEL_BINDING, FEATURE_UDP_SESSION,
    PROTOCOL_VERSION, TLS_CHANNEL_BINDING_EXPORTER_LABEL,
};
use maverick_core::frame::{
    ErrorCode, Frame, FrameType, OpenTcpPayload, OpenUdpPayload, UdpPacketPayload, FRAME_HEADER_LEN,
};
use maverick_core::h2_io::{BULK_CONNECTION_WINDOW, BULK_STREAM_WINDOW};
use maverick_core::padding::{RuntimeCoverTraffic, RuntimePadding};
use maverick_core::replay::ReplayCache;
use maverick_core::util::{redact_id, redact_ip};
use maverick_core::{SecretString, ServerConfig};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, Mutex, Notify, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::{
    accept_hdr_async_with_config,
    tungstenite::{
        handshake::server::{
            Callback as WsCallback, ErrorResponse as WsErrorResponse, Request as WsRequest,
            Response as WsResponse,
        },
        protocol::WebSocketConfig,
        Message,
    },
    WebSocketStream,
};
use tracing::{debug, info};

use crate::auth_gate::{
    ActiveStreamTracker, AuthFailureDecision, AuthFailureTracker, ConnectionLimitGuard,
    ConnectionLimitRejection, ConnectionLimitTracker,
};
use crate::fallback::FallbackHandler;
use crate::h2_acceptor;
use crate::relay;
use crate::runtime_metrics::ServerRuntimeMetrics;
use crate::users::{CredentialMatch, UserStore};

const LISTENER_ERROR_BACKOFF: Duration = Duration::from_millis(50);
const UNAUTHENTICATED_FIRST_FRAME_TIMEOUT_MS: u64 = 1_000;
const MAX_FALLBACK_REQUEST_BODY_BYTES: usize = 1024 * 1024;
const REPLAY_CACHE_SHARDS: usize = 16;
const METRICS_READ_TIMEOUT: Duration = Duration::from_secs(2);
const H2_CONNECTION_WINDOW: u32 = 8 * 1024 * 1024;
// Bound the extra advertised credit across all connections to this server.
// This is a flow-control allowance, not preallocated storage or a heap limit.
const H2_BULK_SLOTS: usize =
    64 * 1024 * 1024 / (BULK_CONNECTION_WINDOW - H2_CONNECTION_WINDOW) as usize;

#[cfg(feature = "experimental-h3")]
#[path = "h3.rs"]
pub mod h3;

#[path = "reliable_udp.rs"]
mod reliable_udp;

fn server_padding(state: &ServerState) -> RuntimePadding {
    RuntimePadding::from_config(
        state.config.maverick.mode_default,
        &state.config.advanced.shaping,
    )
}

fn server_cover_traffic(state: &ServerState) -> RuntimeCoverTraffic {
    RuntimeCoverTraffic::from_config(
        state.config.maverick.mode_default,
        &state.config.advanced.shaping,
    )
}

async fn send_h2_server_frame(
    stream: &mut h2::SendStream<Bytes>,
    frame: Frame,
    max_frame_size: usize,
    end_stream: bool,
    state: &ServerState,
) -> Result<()> {
    let stall_timeout = if frame.frame_type == FrameType::ServerHello {
        Duration::from_millis(state.config.advanced.handshake_timeout_ms)
    } else {
        Duration::from_secs(state.config.advanced.idle_timeout_secs)
    };
    let complete_response = end_stream;
    let padding_bytes = relay::send_frame_with_padding(
        stream,
        frame,
        max_frame_size,
        false,
        stall_timeout,
        &server_padding(state),
        &server_cover_traffic(state),
    )
    .await?;
    state.metrics.record_shaping_padding(padding_bytes);
    if complete_response {
        // A fully delivered Maverick response (including an application-level
        // Error or timer-generated CloseFlow) is successful at the outer gRPC
        // transport layer. Incomplete H2/I/O paths return before this point and
        // remain resets.
        relay::send_grpc_ok_trailers(stream)?;
    }
    Ok(())
}

#[derive(Clone)]
struct ServerState {
    config: Arc<ServerConfig>,
    users: Arc<UserStore>,
    replay: Arc<Vec<Mutex<ReplayCache>>>,
    fallback: FallbackHandler,
    metrics: Arc<ServerRuntimeMetrics>,
    policies: Arc<ServerPolicies>,
    connection_limits: Arc<ConnectionLimitTracker>,
    h2_bulk_windows: Arc<Semaphore>,
    pre_auth_admission: Arc<Semaphore>,
    fallback_admission: Arc<Semaphore>,
    auth_failures: Arc<Mutex<AuthFailureTracker>>,
    dummy_auth_secret: SecretString,
    inner_acceptor: Option<tokio_rustls::TlsAcceptor>,
}

impl ServerState {
    fn direct_h2(&self) -> bool {
        !self.config.advanced.end_to_end && !self.config.advanced.tls_terminating_fronting_enabled()
    }
}

struct ActiveConnectionMetricGuard {
    metrics: Arc<ServerRuntimeMetrics>,
}

impl ActiveConnectionMetricGuard {
    fn new(metrics: Arc<ServerRuntimeMetrics>) -> Self {
        metrics.active_connections.fetch_add(1, Ordering::Relaxed);
        Self { metrics }
    }
}

impl Drop for ActiveConnectionMetricGuard {
    fn drop(&mut self) {
        self.metrics
            .active_connections
            .fetch_sub(1, Ordering::Relaxed);
    }
}

struct PreAuthPermit {
    _permit: OwnedSemaphorePermit,
    metrics: Arc<ServerRuntimeMetrics>,
}

impl Drop for PreAuthPermit {
    fn drop(&mut self) {
        self.metrics.active_pre_auth.fetch_sub(1, Ordering::Relaxed);
    }
}

struct FallbackPermit {
    _permit: OwnedSemaphorePermit,
    metrics: Arc<ServerRuntimeMetrics>,
}

impl Drop for FallbackPermit {
    fn drop(&mut self) {
        self.metrics
            .active_fallbacks
            .fetch_sub(1, Ordering::Relaxed);
    }
}

struct UserFlowPermit {
    _permit: OwnedSemaphorePermit,
    metrics: Arc<ServerRuntimeMetrics>,
}

impl Drop for UserFlowPermit {
    fn drop(&mut self) {
        self.metrics.active_flows.fetch_sub(1, Ordering::Relaxed);
    }
}

pub struct ServerHandle {
    pub local_addr: std::net::SocketAddr,
    pub metrics_addr: Option<std::net::SocketAddr>,
    counters: Arc<ServerRuntimeMetrics>,
    shutdown: Option<oneshot::Sender<()>>,
    join: tokio::task::JoinHandle<Result<()>>,
}

impl ServerHandle {
    /// Local evidence that a client hello reached authentication and was rejected.
    /// Transport failures and missing hellos do not count.
    pub fn rejected_client_hellos(&self) -> u64 {
        self.counters.rejected_client_hellos.load(Ordering::Relaxed)
    }

    pub async fn shutdown(mut self) -> Result<()> {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        self.join.await?
    }
}

/// Load the configured identity through the same TLS backends used at startup.
/// This synchronous check opens local files only. Errors omit paths and key material.
pub fn check_tls_material(config: &ServerConfig) -> Result<()> {
    validate_runtime_features(config)
        .map_err(|_| anyhow::anyhow!("invalid server configuration or unavailable transport"))?;
    if !config.advanced.quiche_h3 {
        h2_acceptor::rustls_server_config(config).map_err(|_| {
            anyhow::anyhow!(
                "H2 could not load a matching server TLS certificate chain and private key"
            )
        })?;
    }
    #[cfg(feature = "experimental-h3")]
    if config.advanced.quiche_h3 || config.advanced.dual_h2_h3 {
        h3::tls_context(config).map_err(|_| {
            anyhow::anyhow!(
                "H3 could not load a matching server TLS certificate chain and private key"
            )
        })?;
    }
    Ok(())
}

pub async fn start_server(config: ServerConfig) -> Result<ServerHandle> {
    config.validate().map_err(anyhow::Error::from)?;
    validate_runtime_features(&config)?;
    #[cfg(feature = "experimental-h3")]
    if config.advanced.dual_h2_h3 {
        return h3::start_dual(config).await;
    }
    #[cfg(feature = "experimental-h3")]
    if config.advanced.quiche_h3 {
        return h3::start(config).await;
    }
    let acceptor = h2_acceptor::prepare(h2_acceptor::acceptor(&config)?)?;
    let state = server_state(config)?;
    let listener = TcpListener::bind(state.config.listen).await?;
    let local_addr = listener.local_addr()?;
    let metrics_listener = bind_metrics_listener(&state.config).await?;
    let metrics_addr = match &metrics_listener {
        Some(listener) => Some(listener.local_addr()?),
        None => None,
    };
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let counters = Arc::clone(&state.metrics);
    let join = tokio::spawn(async move {
        serve(listener, metrics_listener, acceptor, state, shutdown_rx).await
    });
    Ok(ServerHandle {
        local_addr,
        metrics_addr,
        counters,
        shutdown: Some(shutdown_tx),
        join,
    })
}

/// Standalone server runner with process stop-signal handling. Embedded callers
/// that own signal policy should use start_server and ServerHandle::shutdown.
pub async fn run_server(config: ServerConfig) -> Result<()> {
    run_until_stop(config).await.map(|_| ())
}

/// Serve until a successful shutdown and return a local snapshot of counters.
/// Connection scopes still running at the last observation can be incomplete.
pub async fn run_with_summary(config: ServerConfig) -> Result<String> {
    Ok(run_until_stop(config).await?.json_snapshot())
}

async fn run_until_stop(config: ServerConfig) -> Result<Arc<ServerRuntimeMetrics>> {
    validate_runtime_features(&config)?;
    // Install Unix handlers before announcing readiness, including for systemd.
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
    let h3 = config.advanced.quiche_h3;
    let dual = config.advanced.dual_h2_h3;
    let mut handle = start_server(config).await?;
    if dual {
        info!(listen = %handle.local_addr, "Maverick H2/H3 server listening");
    } else if h3 {
        info!(listen = %handle.local_addr, "Maverick H3 server listening");
    } else {
        info!(listen = %handle.local_addr, "Maverick server listening");
    }
    if let Some(address) = handle.metrics_addr {
        info!(listen = %address, "Maverick local metrics listening");
    }
    let counters = Arc::clone(&handle.counters);
    tokio::select! {
        result = &mut handle.join => result?,
        _ = stopping => handle.shutdown().await,
    }?;
    Ok(counters)
}

fn validate_runtime_features(config: &ServerConfig) -> Result<()> {
    config.validate().map_err(anyhow::Error::from)?;
    #[cfg(not(feature = "experimental-h3"))]
    anyhow::ensure!(
        !config.advanced.quiche_h3 && !config.advanced.dual_h2_h3,
        "advanced.quiche_h3 requires the experimental-h3 build feature"
    );
    Ok(())
}

fn pre_auth_admission_limit(config: &ServerConfig) -> usize {
    config.advanced.pre_auth_max_concurrent as usize
}

fn fallback_admission_limit(config: &ServerConfig) -> usize {
    config.advanced.fallback_max_concurrent as usize
}

fn replay_caches(config: &ServerConfig) -> Vec<Mutex<ReplayCache>> {
    (0..REPLAY_CACHE_SHARDS)
        .map(|_| {
            Mutex::new(ReplayCache::new(
                config.maverick.replay_window_secs,
                config.maverick.replay_cache_entries_per_credential,
                config.maverick.replay_cache_max_credentials_per_shard,
            ))
        })
        .collect()
}

fn drain_finished_tasks(tasks: &mut JoinSet<()>) -> Result<()> {
    while let Some(joined) = tasks.try_join_next() {
        joined?;
    }
    Ok(())
}

fn rustls_server_channel_binding(
    connection: &rustls::ServerConnection,
    enabled: bool,
) -> Result<Option<TlsChannelBinding>> {
    if !enabled {
        return Ok(None);
    }
    let output = connection
        .export_keying_material([0u8; 32], TLS_CHANNEL_BINDING_EXPORTER_LABEL, None)
        .context("export TLS channel binding")?;
    Ok(Some(TlsChannelBinding::new(output)))
}

fn replay_shard<'a>(state: &'a ServerState, replay_key: &str) -> &'a Mutex<ReplayCache> {
    let mut hasher = DefaultHasher::new();
    replay_key.hash(&mut hasher);
    let idx = (hasher.finish() as usize) % state.replay.len();
    &state.replay[idx]
}

fn try_pre_auth_admission(state: &ServerState) -> Option<PreAuthPermit> {
    match state.pre_auth_admission.clone().try_acquire_owned() {
        Ok(permit) => {
            state
                .metrics
                .active_pre_auth
                .fetch_add(1, Ordering::Relaxed);
            Some(PreAuthPermit {
                _permit: permit,
                metrics: Arc::clone(&state.metrics),
            })
        }
        Err(_) => {
            state
                .metrics
                .pre_auth_admission_rejections
                .fetch_add(1, Ordering::Relaxed);
            None
        }
    }
}

fn try_connection_limit(state: &ServerState, peer: SocketAddr) -> Option<ConnectionLimitGuard> {
    match state.connection_limits.try_enter(peer.ip()) {
        Ok(guard) => Some(guard),
        Err(ConnectionLimitRejection::Global) => {
            state
                .metrics
                .connection_limit_rejections
                .fetch_add(1, Ordering::Relaxed);
            None
        }
        Err(ConnectionLimitRejection::PerSource) => {
            state
                .metrics
                .source_connection_limit_rejections
                .fetch_add(1, Ordering::Relaxed);
            None
        }
    }
}

fn try_fallback_admission(state: &ServerState) -> Option<FallbackPermit> {
    match state.fallback_admission.clone().try_acquire_owned() {
        Ok(permit) => {
            state
                .metrics
                .active_fallbacks
                .fetch_add(1, Ordering::Relaxed);
            Some(FallbackPermit {
                _permit: permit,
                metrics: Arc::clone(&state.metrics),
            })
        }
        Err(_) => {
            state
                .metrics
                .fallback_overload_rejections
                .fetch_add(1, Ordering::Relaxed);
            None
        }
    }
}

fn try_user_flow_permit(state: &ServerState, user_policy: &UserPolicy) -> Option<UserFlowPermit> {
    match user_policy.flow_limit.clone().try_acquire_owned() {
        Ok(permit) => {
            state.metrics.active_flows.fetch_add(1, Ordering::Relaxed);
            Some(UserFlowPermit {
                _permit: permit,
                metrics: Arc::clone(&state.metrics),
            })
        }
        Err(_) => {
            state
                .metrics
                .flow_limit_rejections
                .fetch_add(1, Ordering::Relaxed);
            None
        }
    }
}

fn websocket_config(max_frame_size: usize) -> WebSocketConfig {
    let encoded_limit = max_frame_size.saturating_add(FRAME_HEADER_LEN);
    WebSocketConfig::default()
        .max_message_size(Some(encoded_limit))
        .max_frame_size(Some(encoded_limit))
}

fn websocket_path_error() -> WsErrorResponse {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header("content-type", "text/plain; charset=utf-8")
        .body(Some("Not Found".to_owned()))
        .expect("static websocket error response is valid")
}

struct WebSocketPathValidator {
    tunnel_path: String,
}

impl WsCallback for WebSocketPathValidator {
    #[allow(clippy::result_large_err)]
    fn on_request(
        self,
        request: &WsRequest,
        response: WsResponse,
    ) -> std::result::Result<WsResponse, WsErrorResponse> {
        if request.uri().path() == self.tunnel_path {
            Ok(response)
        } else {
            Err(websocket_path_error())
        }
    }
}

fn server_state(config: ServerConfig) -> Result<ServerState> {
    let metrics = Arc::new(ServerRuntimeMetrics::default());
    let policies = Arc::new(ServerPolicies::from_config(&config));
    let connection_limits = Arc::new(ConnectionLimitTracker::new(
        config.advanced.max_concurrent_connections as usize,
        config.advanced.max_concurrent_connections_per_source as usize,
    ));
    let pre_auth_admission = Arc::new(Semaphore::new(pre_auth_admission_limit(&config)));
    let fallback_admission = Arc::new(Semaphore::new(fallback_admission_limit(&config)));
    let inner_acceptor = config
        .advanced
        .end_to_end
        .then(|| h2_acceptor::acceptor(&config))
        .transpose()?;
    Ok(ServerState {
        inner_acceptor,
        replay: Arc::new(replay_caches(&config)),
        users: Arc::new(UserStore::new(&config.users)?),
        fallback: FallbackHandler::from_config(&config.fallback),
        metrics: Arc::clone(&metrics),
        policies,
        connection_limits,
        h2_bulk_windows: Arc::new(Semaphore::new(H2_BULK_SLOTS)),
        pre_auth_admission,
        fallback_admission,
        auth_failures: Arc::new(Mutex::new(AuthFailureTracker::default())),
        dummy_auth_secret: SecretString::generate(),
        config: Arc::new(config),
    })
}

async fn serve(
    listener: TcpListener,
    metrics_listener: Option<TcpListener>,
    acceptor: tokio_rustls::TlsAcceptor,
    state: ServerState,
    mut shutdown: oneshot::Receiver<()>,
) -> Result<()> {
    let metrics = Arc::clone(&state.metrics);
    let (metrics_shutdown_tx, metrics_join) = if let Some(listener) = metrics_listener {
        let (tx, rx) = oneshot::channel();
        let join = tokio::spawn(serve_metrics(listener, Arc::clone(&metrics), rx));
        (Some(tx), Some(join))
    } else {
        (None, None)
    };
    let mut connection_tasks = JoinSet::new();

    loop {
        tokio::select! {
            _ = &mut shutdown => {
                info!("Maverick server shutdown requested");
                break;
            }
            joined = connection_tasks.join_next(), if !connection_tasks.is_empty() => {
                if let Some(joined) = joined {
                    joined?;
                }
            }
            accept = listener.accept() => {
                let (tcp, peer) = match accept {
                    Ok(accepted) => accepted,
                    Err(err) => {
                        debug!(error = %err, "server accept failed");
                        sleep(LISTENER_ERROR_BACKOFF).await;
                        continue;
                    }
                };
                let acceptor = acceptor.clone();
                let state = state.clone();
                let Some(connection_limit_guard) = try_connection_limit(&state, peer) else {
                    debug!("server connection limit reached");
                    continue;
                };
                let active_connection_guard =
                    ActiveConnectionMetricGuard::new(Arc::clone(&state.metrics));
                let Some(pre_auth_permit) = try_pre_auth_admission(&state) else {
                    debug!("server pre-auth admission limit reached");
                    continue;
                };
                connection_tasks.spawn(async move {
                    let _connection_limit_guard = connection_limit_guard;
                    let _active_connection_guard = active_connection_guard;
                    if let Err(err) = handle_tcp(tcp, peer, acceptor, state, pre_auth_permit).await {
                        debug!(
                            peer_ip = %redact_ip(peer.ip()),
                            error = %err,
                            "server connection ended"
                        );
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
    if let Some(tx) = metrics_shutdown_tx {
        let _ = tx.send(());
    }
    if let Some(join) = metrics_join {
        join.await??;
    }
    Ok(())
}

async fn bind_metrics_listener(config: &ServerConfig) -> Result<Option<TcpListener>> {
    let Some(metrics) = &config.metrics else {
        return Ok(None);
    };
    if !metrics.enabled {
        return Ok(None);
    }
    Ok(Some(TcpListener::bind(metrics.listen).await?))
}

async fn handle_tcp(
    tcp: TcpStream,
    peer: SocketAddr,
    acceptor: tokio_rustls::TlsAcceptor,
    state: ServerState,
    pre_auth_permit: PreAuthPermit,
) -> Result<()> {
    tcp.set_nodelay(true)
        .context("enable TCP_NODELAY on accepted client connection")?;
    let handshake_timeout = Duration::from_millis(state.config.advanced.handshake_timeout_ms);
    // rustls can ask for a TLS record in several small reads. Retrieve
    // already available ciphertext for a full H2 frame in one socket read.
    let buffered = tokio::io::BufReader::with_capacity(68 * 1024, tcp);
    let tls = timeout(handshake_timeout, acceptor.accept(buffered))
        .await
        .context("TLS accept timed out")?
        .context("TLS accept failed")?;
    if state.config.advanced.cloudflare_ws_enabled()
        && tls.get_ref().1.alpn_protocol() != Some(b"h2")
    {
        return handle_ws_tcp(tls, peer, state, pre_auth_permit).await;
    }
    let channel_binding = rustls_server_channel_binding(
        tls.get_ref().1,
        state.config.auth.channel_binding.enabled
            && !state.config.advanced.tls_terminating_fronting_enabled(),
    )?;
    let protected_outer = state.config.advanced.end_to_end;
    // A DATA frame can cause a TLS flush every 16 KiB. Let the connection
    // hand off one bounded batch of ready frames. The other direction and
    // the writer stay in the same task, including during cancellation.
    let idle = Duration::from_secs(state.config.advanced.idle_timeout_secs);
    // Allow one write plus TLS overhead without enlarging the records.
    let mut tls = tls;
    tls.get_mut()
        .1
        .set_buffer_limit(Some(relay::H2_WRITE_BATCH + 4096));
    let (read, write) = tokio::io::split(tls);
    // Use only one direction of the pair. Dropping the H2 endpoint on
    // idle expiry must wake the reader even without an explicit shutdown.
    let (source, sink) = tokio::io::duplex(relay::H2_WRITE_BATCH);
    let balance = cfg!(all(target_os = "macos", target_arch = "aarch64")) && state.direct_h2();
    let mut io = maverick_core::h2_io::H2ReadBudget::new(tokio::io::join(read, sink));
    if balance {
        io = io.with_write_backpressure(relay::H2_WRITE_BATCH);
    }
    let connection = serve_h2(
        io,
        peer,
        state,
        pre_auth_permit,
        channel_binding,
        protected_outer,
    );
    let writer = relay::forward_h2_writes(source, write, idle);
    if balance {
        // Drain the previous batch before H2 polls for more input. Alternating
        // the poll order can leave a full pipe in front of another read turn.
        tokio::try_join!(biased; writer, connection)?;
    } else {
        tokio::try_join!(connection, writer)?;
    }
    Ok(())
}

fn serve_h2<T>(
    tls: T,
    peer: SocketAddr,
    state: ServerState,
    pre_auth_permit: PreAuthPermit,
    channel_binding: Option<TlsChannelBinding>,
    protected_outer: bool,
) -> futures_util::future::BoxFuture<'static, Result<()>>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    Box::pin(async move {
        let handshake_timeout = Duration::from_millis(state.config.advanced.handshake_timeout_ms);
        let direct = state.direct_h2();
        // Reserve one receive turn for interactive work even when the
        // connection cannot grow and two full uploads stop draining.
        let stream_window = if direct {
            (H2_CONNECTION_WINDOW - 256 * 1024) / 2
        } else {
            H2_CONNECTION_WINDOW / 2
        };
        let mut h2 = timeout(
            handshake_timeout,
            h2::server::Builder::new()
                .max_concurrent_streams(state.config.advanced.h2_max_concurrent_streams)
                .max_concurrent_reset_streams(
                    state.config.advanced.h2_max_concurrent_reset_streams as usize,
                )
                .max_pending_accept_reset_streams(
                    state.config.advanced.h2_max_pending_accept_reset_streams as usize,
                )
                .max_local_error_reset_streams(Some(
                    state.config.advanced.h2_max_local_error_reset_streams as usize,
                ))
                .max_frame_size(maverick_core::grpc::H2_TCP_MESSAGE as u32)
                // Keep six ordinary responses below h2's 400 KiB default.
                // Avoid granting just a small part of a seventh message.
                .max_send_buffer_size(6 * maverick_core::grpc::H2_RESPONSE_MESSAGE)
                .initial_window_size(stream_window)
                .initial_connection_window_size(H2_CONNECTION_WINDOW)
                .handshake(tls),
        )
        .await
        .context("h2 server handshake timed out")?
        .context("h2 server handshake failed")?;
        let _connection_permit = pre_auth_permit;
        let idle_timeout = Duration::from_secs(state.config.advanced.idle_timeout_secs);
        let active_streams = ActiveStreamTracker::default();
        let mut stream_tasks = JoinSet::new();
        let demand = Arc::new(Notify::new());
        let mut can_grow = direct;
        let mut _bulk_permit = None;
        loop {
            drain_finished_tasks(&mut stream_tasks)?;
            let result = if active_streams.active_count() == 0 {
                tokio::select! {
                    result = h2.accept() => result,
                    _ = sleep(idle_timeout) => {
                        debug!("h2 connection idle timeout elapsed");
                        break;
                    }
                }
            } else {
                tokio::select! {
                    result = h2.accept() => result,
                    _ = demand.notified(), if can_grow => {
                        // Only an admitted TCP relay can signal bulk demand.
                        // Try once. A busy server or an outstanding SETTINGS
                        // acknowledgment leaves the original limits in place.
                        can_grow = false;
                        if let Ok(permit) = state.h2_bulk_windows.try_acquire() {
                            if h2.set_initial_window_size(BULK_STREAM_WINDOW).is_ok() {
                                h2.set_target_window_size(BULK_CONNECTION_WINDOW);
                                _bulk_permit = Some(permit);
                            }
                        }
                        continue;
                    }
                    _ = sleep(idle_timeout) => {
                        continue;
                    }
                }
            };
            let result = match result {
                Some(result) => result,
                None => break,
            };
            let (request, respond) = result?;
            let state = state.clone();
            let Some(pre_auth_permit) = try_pre_auth_admission(&state) else {
                if state.config.advanced.stealth.active_probe_resistance {
                    let method = request.method().clone();
                    let path = request
                        .uri()
                        .path_and_query()
                        .map(|value| value.as_str().to_owned())
                        .unwrap_or_else(|| request.uri().path().to_owned());
                    let headers = fallback_request_headers(request.headers());
                    if let Err(err) = send_fallback(respond, &state, &method, &path, &headers).await
                    {
                        debug!(
                            peer_ip = %redact_ip(peer.ip()),
                            error = %err,
                            "h2 pre-auth admission fallback failed"
                        );
                    }
                } else {
                    drop(respond);
                }
                drop(request);
                debug!(
                    peer_ip = %redact_ip(peer.ip()),
                    "h2 pre-auth admission limit reached"
                );
                continue;
            };
            let stream_guard = active_streams.enter();
            let upload_demand = can_grow.then(|| Arc::clone(&demand));
            stream_tasks.spawn(async move {
                let _stream_guard = stream_guard;
                let metrics = Arc::clone(&state.metrics);
                let result = if protected_outer
                    && request.method() == Method::POST
                    && request.uri().path() == state.config.maverick.tunnel_path
                {
                    handle_protected_request(request, respond, peer, state, pre_auth_permit).await
                } else {
                    handle_request(
                        request,
                        respond,
                        peer,
                        state,
                        pre_auth_permit,
                        channel_binding,
                        upload_demand,
                    )
                    .await
                };
                if let Err(err) = result {
                    metrics.record_h2_request_error(&err);
                    debug!(error = %err, "h2 request ended");
                }
            });
        }
        while let Some(joined) = stream_tasks.join_next().await {
            joined?;
        }
        Ok(())
    })
}

async fn handle_protected_request(
    request: Request<h2::RecvStream>,
    mut respond: SendResponse<Bytes>,
    peer: SocketAddr,
    state: ServerState,
    pre_auth_permit: PreAuthPermit,
) -> Result<()> {
    use maverick_core::h2_io::{H2Io, CONTENT_TYPE};
    if !request
        .headers()
        .get(http::header::CONTENT_TYPE)
        .is_some_and(|v| v == CONTENT_TYPE)
    {
        return send_fallback(
            respond,
            &state,
            request.method(),
            request.uri().path(),
            &fallback_request_headers(request.headers()),
        )
        .await;
    }
    let acceptor = state
        .inner_acceptor
        .as_ref()
        .context("inner TLS not configured")?
        .clone();
    let response = Response::builder()
        .status(StatusCode::OK)
        .header(http::header::CONTENT_TYPE, CONTENT_TYPE)
        .body(())?;
    let send = respond.send_response(response, false)?;
    let io = H2Io::new(request.into_body(), send);
    let tls = timeout(
        Duration::from_millis(state.config.advanced.handshake_timeout_ms),
        acceptor.accept(io),
    )
    .await
    .context("inner TLS accept timed out")?
    .context("inner TLS accept failed")?;
    anyhow::ensure!(
        tls.get_ref().1.alpn_protocol() == Some(b"h2"),
        "inner TLS requires h2 ALPN"
    );
    let binding = rustls_server_channel_binding(tls.get_ref().1, true)?;
    serve_h2(tls, peer, state, pre_auth_permit, binding, false).await
}

async fn handle_ws_tcp(
    tls: tokio_rustls::server::TlsStream<tokio::io::BufReader<TcpStream>>,
    peer: SocketAddr,
    state: ServerState,
    pre_auth_permit: PreAuthPermit,
) -> Result<()> {
    let handshake_timeout = Duration::from_millis(state.config.advanced.handshake_timeout_ms);
    let max_frame_size = state.config.advanced.max_frame_size as usize;
    let tunnel_path = state.config.maverick.tunnel_path.clone();
    let channel_binding = rustls_server_channel_binding(
        tls.get_ref().1,
        state.config.auth.channel_binding.enabled
            && !state.config.advanced.tls_terminating_fronting_enabled(),
    )?;
    let ws = timeout(
        handshake_timeout,
        accept_hdr_async_with_config(
            tls,
            WebSocketPathValidator { tunnel_path },
            Some(websocket_config(max_frame_size)),
        ),
    )
    .await
    .context("websocket handshake timed out")?
    .context("websocket handshake failed")?;
    handle_ws_tunnel(ws, peer, state, pre_auth_permit, channel_binding).await
}

async fn handle_request(
    request: Request<h2::RecvStream>,
    respond: SendResponse<Bytes>,
    peer: SocketAddr,
    state: ServerState,
    pre_auth_permit: PreAuthPermit,
    channel_binding: Option<TlsChannelBinding>,
    upload_demand: Option<Arc<Notify>>,
) -> Result<()> {
    if request.method() == Method::POST && request.uri().path() == state.config.maverick.tunnel_path
    {
        handle_tunnel(
            request,
            respond,
            peer,
            state,
            pre_auth_permit,
            channel_binding,
            upload_demand,
        )
        .await
    } else {
        let path_and_query = request
            .uri()
            .path_and_query()
            .map(|value| value.as_str().to_owned())
            .unwrap_or_else(|| request.uri().path().to_owned());
        let method = request.method().clone();
        let fallback_headers = fallback_request_headers(request.headers());
        let mut body_stream = request.into_body();
        let request_body = timeout(
            Duration::from_millis(state.config.advanced.handshake_timeout_ms),
            collect_fallback_request_body(&mut body_stream),
        )
        .await
        .context("fallback request body timed out")??;
        send_fallback_with_body(
            respond,
            &state,
            &method,
            &path_and_query,
            &fallback_headers,
            request_body,
        )
        .await
    }
}

struct AuthenticatedClientHello<'a> {
    credential: CredentialMatch<'a>,
    auth: AuthenticatedClientAuth,
    replay_key: String,
    feature_flags_selected: u64,
}

enum AuthenticatedClientAuth {
    V1 {
        client_nonce: [u8; 32],
        timestamp_unix: i64,
    },
    V2 {
        auth_epoch: u64,
        client_nonce: [u8; 32],
        timestamp_unix: i64,
    },
}

impl AuthenticatedClientHello<'_> {
    fn client_nonce(&self) -> [u8; 32] {
        match self.auth {
            AuthenticatedClientAuth::V1 { client_nonce, .. }
            | AuthenticatedClientAuth::V2 { client_nonce, .. } => client_nonce,
        }
    }

    fn timestamp_unix(&self) -> i64 {
        match self.auth {
            AuthenticatedClientAuth::V1 { timestamp_unix, .. }
            | AuthenticatedClientAuth::V2 { timestamp_unix, .. } => timestamp_unix,
        }
    }

    fn server_hello_payload(
        &self,
        max_frame_size: u32,
        max_concurrent_flows: u32,
        channel_binding: Option<TlsChannelBinding>,
    ) -> Result<Vec<u8>> {
        let client_nonce = self.client_nonce();
        let selected_channel_binding =
            selected_channel_binding_for_flags(self.feature_flags_selected, channel_binding);
        match self.auth {
            AuthenticatedClientAuth::V1 { .. } => Ok(ServerHello::try_new_with_channel_binding(
                self.credential.secret,
                &client_nonce,
                max_frame_size,
                max_concurrent_flows,
                self.feature_flags_selected,
                selected_channel_binding,
            )?
            .encode()),
            AuthenticatedClientAuth::V2 { auth_epoch, .. } => Ok(
                ServerHelloV2::try_new_with_channel_binding(ServerHelloV2Params {
                    secret: self.credential.secret,
                    selected_epoch: auth_epoch,
                    client_nonce: &client_nonce,
                    max_frame_size,
                    max_concurrent_flows,
                    feature_flags_selected: self.feature_flags_selected,
                    rotation_window_secs: 86_400,
                    channel_binding: selected_channel_binding,
                })?
                .encode()?,
            ),
        }
    }
}

async fn authenticate_tunnel_frame<'a>(
    frame: &Frame,
    state: &'a ServerState,
    now_unix: i64,
    channel_binding: Option<TlsChannelBinding>,
) -> Option<AuthenticatedClientHello<'a>> {
    if frame.frame_type != FrameType::ClientHello {
        return None;
    }
    let Some(authenticated) =
        authenticate_client_hello(&frame.payload, state, now_unix, channel_binding)
    else {
        state
            .metrics
            .rejected_client_hellos
            .fetch_add(1, Ordering::Relaxed);
        return None;
    };
    replay_shard(state, &authenticated.replay_key)
        .lock()
        .await
        .check_and_insert(
            &authenticated.replay_key,
            authenticated.client_nonce(),
            authenticated.timestamp_unix(),
            now_unix,
        )
        .ok()?;
    Some(authenticated)
}

fn authenticate_client_hello<'a>(
    payload: &[u8],
    state: &'a ServerState,
    now_unix: i64,
    channel_binding: Option<TlsChannelBinding>,
) -> Option<AuthenticatedClientHello<'a>> {
    let version = payload_version(payload)?;
    match version {
        PROTOCOL_VERSION if !state.config.auth.v2.require => {
            authenticate_client_hello_v1(payload, state, now_unix, channel_binding)
        }
        AUTH_V2_PROTOCOL_VERSION if state.config.auth.v2.enabled => {
            authenticate_client_hello_v2(payload, state, now_unix, channel_binding)
        }
        _ => None,
    }
}

fn authenticate_client_hello_v1<'a>(
    payload: &[u8],
    state: &'a ServerState,
    now_unix: i64,
    channel_binding: Option<TlsChannelBinding>,
) -> Option<AuthenticatedClientHello<'a>> {
    let hello = ClientHello::decode(payload).ok()?;
    if hello.protocol_version != PROTOCOL_VERSION {
        return None;
    }
    let credential_secret = state.users.lookup_secret(&hello.credential_id, now_unix);
    let verify_secret = credential_secret
        .as_ref()
        .map(|credential| credential.secret)
        .unwrap_or(&state.dummy_auth_secret);
    let feature_flags_selected =
        selected_client_feature_flags(hello.feature_flags, state, channel_binding)?;
    if !hello.verify_with_channel_binding(
        verify_secret,
        &state.config.maverick.tunnel_path,
        selected_channel_binding_for_flags(feature_flags_selected, channel_binding),
    ) {
        return None;
    }
    let credential = state
        .users
        .lookup_credential(&hello.credential_id, now_unix)?;
    Some(AuthenticatedClientHello {
        credential,
        replay_key: hello.credential_id,
        feature_flags_selected,
        auth: AuthenticatedClientAuth::V1 {
            client_nonce: hello.client_nonce,
            timestamp_unix: hello.timestamp_unix,
        },
    })
}

fn authenticate_client_hello_v2<'a>(
    payload: &[u8],
    state: &'a ServerState,
    now_unix: i64,
    channel_binding: Option<TlsChannelBinding>,
) -> Option<AuthenticatedClientHello<'a>> {
    let hello = ClientHelloV2::decode(payload).ok()?;
    if hello.protocol_version != AUTH_V2_PROTOCOL_VERSION
        || !state
            .config
            .auth
            .v2
            .accepted_epochs
            .contains(&hello.auth_epoch)
    {
        return None;
    }
    let credential_id = std::str::from_utf8(&hello.credential_hint).ok()?;
    let credential_secret = state.users.lookup_secret(credential_id, now_unix);
    let verify_secret = credential_secret
        .as_ref()
        .map(|credential| credential.secret)
        .unwrap_or(&state.dummy_auth_secret);
    let feature_flags_selected =
        selected_client_feature_flags(hello.feature_flags, state, channel_binding)?;
    if !hello.verify_with_channel_binding(
        verify_secret,
        &state.config.maverick.tunnel_path,
        selected_channel_binding_for_flags(feature_flags_selected, channel_binding),
    ) {
        return None;
    }
    let credential = state.users.lookup_credential(credential_id, now_unix)?;
    Some(AuthenticatedClientHello {
        credential,
        replay_key: format!("v2:{}:{credential_id}", hello.auth_epoch),
        feature_flags_selected,
        auth: AuthenticatedClientAuth::V2 {
            auth_epoch: hello.auth_epoch,
            client_nonce: hello.client_nonce,
            timestamp_unix: hello.timestamp_unix,
        },
    })
}

fn selected_client_feature_flags(
    requested: u64,
    state: &ServerState,
    channel_binding: Option<TlsChannelBinding>,
) -> Option<u64> {
    let requested_channel_binding = requested & FEATURE_TLS_CHANNEL_BINDING != 0;
    if (state.config.auth.channel_binding.require || state.config.advanced.end_to_end)
        && !requested_channel_binding
    {
        return None;
    }
    let features = requested & FEATURE_UDP_SESSION;
    if !requested_channel_binding {
        return Some(features);
    }
    if !state.config.auth.channel_binding.enabled || channel_binding.is_none() {
        return None;
    }
    Some(features | FEATURE_TLS_CHANNEL_BINDING)
}

fn selected_channel_binding_for_flags(
    selected: u64,
    channel_binding: Option<TlsChannelBinding>,
) -> Option<TlsChannelBinding> {
    if selected & FEATURE_TLS_CHANNEL_BINDING == 0 {
        return None;
    }
    channel_binding
}

fn payload_version(payload: &[u8]) -> Option<u16> {
    let bytes: [u8; 2] = payload.get(..2)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

fn unauthenticated_first_frame_timeout(config: &ServerConfig) -> Duration {
    Duration::from_millis(
        config
            .advanced
            .handshake_timeout_ms
            .min(UNAUTHENTICATED_FIRST_FRAME_TIMEOUT_MS),
    )
}

async fn handle_tunnel(
    request: Request<h2::RecvStream>,
    mut respond: SendResponse<Bytes>,
    peer: SocketAddr,
    state: ServerState,
    pre_auth_permit: PreAuthPermit,
    channel_binding: Option<TlsChannelBinding>,
    upload_demand: Option<Arc<Notify>>,
) -> Result<()> {
    let fallback_headers = fallback_request_headers(request.headers());
    let method = request.method().clone();
    let path = request
        .uri()
        .path_and_query()
        .map(|value| value.as_str().to_owned())
        .unwrap_or_else(|| request.uri().path().to_owned());
    let mut recv_stream = request.into_body();
    let max_frame_size = state.config.advanced.max_frame_size as usize;
    let mut recv_buf = BytesMut::new();
    let mut fallback_body = BytesMut::new();
    let first_frame = match timeout(
        unauthenticated_first_frame_timeout(&state.config),
        relay::read_next_frame_capturing(
            &mut recv_stream,
            &mut recv_buf,
            max_frame_size,
            &mut fallback_body,
            MAX_FALLBACK_REQUEST_BODY_BYTES,
        ),
    )
    .await
    {
        Ok(result) => result,
        Err(_) => {
            info!("unauthenticated tunnel-like request rejected");
            return reject_tunnel_to_fallback(
                respond,
                &state,
                peer,
                &method,
                &path,
                &fallback_headers,
                fallback_body,
            )
            .await;
        }
    };
    let now_unix = current_unix();
    let authenticated = match first_frame {
        Ok(Some(frame)) if frame.frame_type == FrameType::ClientHello => {
            match authenticate_tunnel_frame(&frame, &state, now_unix, channel_binding).await {
                Some(authenticated) => authenticated,
                None => {
                    info!("unauthenticated tunnel-like request rejected");
                    return reject_tunnel_to_fallback(
                        respond,
                        &state,
                        peer,
                        &method,
                        &path,
                        &fallback_headers,
                        fallback_body,
                    )
                    .await;
                }
            }
        }
        _ => {
            info!("unauthenticated tunnel-like request rejected");
            return reject_tunnel_to_fallback(
                respond,
                &state,
                peer,
                &method,
                &path,
                &fallback_headers,
                fallback_body,
            )
            .await;
        }
    };
    info!(
        user = %redact_id(&authenticated.credential.user.id),
        credential_state = authenticated.credential.state.as_str(),
        "Maverick session authenticated"
    );
    drop(pre_auth_permit);
    state
        .metrics
        .authenticated_sessions
        .fetch_add(1, Ordering::Relaxed);
    let user_policy = state
        .policies
        .for_user(&authenticated.credential.user.id)
        .context("missing authenticated user policy")?;

    let response = Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "application/grpc")
        .body(())?;
    let mut send_stream = respond.send_response(response, false)?;
    let max_concurrent_flows = authenticated
        .credential
        .user
        .max_concurrent_flows
        .unwrap_or(state.config.maverick.max_concurrent_flows_per_user);
    let server_hello_payload = authenticated.server_hello_payload(
        state.config.advanced.max_frame_size,
        max_concurrent_flows,
        channel_binding,
    )?;
    send_h2_server_frame(
        &mut send_stream,
        Frame::new(FrameType::ServerHello, 0, 0, server_hello_payload),
        max_frame_size,
        false,
        &state,
    )
    .await?;

    let open_frame = match timeout(
        Duration::from_millis(state.config.advanced.handshake_timeout_ms),
        relay::read_next_frame(&mut recv_stream, &mut recv_buf, max_frame_size),
    )
    .await
    {
        Ok(Ok(Some(frame))) => frame,
        Ok(Ok(None)) | Err(_) => {
            send_h2_server_frame(
                &mut send_stream,
                relay::error_frame(0, ErrorCode::ProtocolError),
                max_frame_size,
                true,
                &state,
            )
            .await?;
            return Ok(());
        }
        Ok(Err(err)) => return Err(err),
    };
    if open_frame.frame_type == FrameType::DnsQuery {
        let _flow_permit = match try_user_flow_permit(&state, &user_policy) {
            Some(permit) => permit,
            None => {
                send_h2_server_frame(
                    &mut send_stream,
                    relay::error_frame(open_frame.flow_id, ErrorCode::FlowLimitExceeded),
                    max_frame_size,
                    true,
                    &state,
                )
                .await?;
                return Ok(());
            }
        };
        return handle_dns_query(
            open_frame,
            send_stream,
            &state,
            &user_policy,
            max_frame_size,
        )
        .await;
    }
    if open_frame.frame_type == FrameType::OpenUdp {
        let _flow_permit = match try_user_flow_permit(&state, &user_policy) {
            Some(permit) => permit,
            None => {
                send_h2_server_frame(
                    &mut send_stream,
                    relay::error_frame(open_frame.flow_id, ErrorCode::FlowLimitExceeded),
                    max_frame_size,
                    true,
                    &state,
                )
                .await?;
                return Ok(());
            }
        };
        if open_frame.flags == maverick_core::frame::RELIABLE_UDP_FLAGS
            && authenticated.feature_flags_selected & FEATURE_UDP_SESSION != 0
        {
            return reliable_udp::serve(
                open_frame,
                send_stream,
                recv_stream,
                recv_buf,
                &state,
                &user_policy,
                max_frame_size,
            )
            .await;
        }
        if open_frame.flags != 0 {
            send_h2_server_frame(
                &mut send_stream,
                relay::error_frame(open_frame.flow_id, ErrorCode::ProtocolError),
                max_frame_size,
                true,
                &state,
            )
            .await?;
            return Ok(());
        }
        return handle_udp_flow(
            open_frame,
            send_stream,
            recv_stream,
            recv_buf,
            &state,
            &user_policy,
            max_frame_size,
        )
        .await;
    }
    if open_frame.frame_type == FrameType::UdpPacket {
        let _flow_permit = match try_user_flow_permit(&state, &user_policy) {
            Some(permit) => permit,
            None => {
                send_h2_server_frame(
                    &mut send_stream,
                    relay::error_frame(open_frame.flow_id, ErrorCode::FlowLimitExceeded),
                    max_frame_size,
                    true,
                    &state,
                )
                .await?;
                return Ok(());
            }
        };
        return handle_udp_packet(
            open_frame,
            send_stream,
            &state,
            &user_policy,
            max_frame_size,
        )
        .await;
    }
    if open_frame.frame_type != FrameType::OpenTcp {
        send_h2_server_frame(
            &mut send_stream,
            relay::error_frame(open_frame.flow_id, ErrorCode::ProtocolError),
            max_frame_size,
            true,
            &state,
        )
        .await?;
        return Ok(());
    }
    let open = match OpenTcpPayload::decode(&open_frame.payload) {
        Ok(open) => open,
        Err(_) => {
            send_h2_server_frame(
                &mut send_stream,
                relay::error_frame(open_frame.flow_id, ErrorCode::ProtocolError),
                max_frame_size,
                true,
                &state,
            )
            .await?;
            return Ok(());
        }
    };
    let _flow_permit = match try_user_flow_permit(&state, &user_policy) {
        Some(permit) => permit,
        None => {
            send_h2_server_frame(
                &mut send_stream,
                relay::error_frame(open_frame.flow_id, ErrorCode::FlowLimitExceeded),
                max_frame_size,
                true,
                &state,
            )
            .await?;
            return Ok(());
        }
    };

    let target_metrics = state.metrics.target_open_sinks();
    // A request FIN leaves the response open. Only a transport reset
    // cancels pending resolution/connect and releases the user's slot.
    let target = tokio::select! {
        biased;
        reset = std::future::poll_fn(|cx| send_stream.poll_reset(cx)) => {
            return Err(anyhow::Error::new(h2::Error::from(reset?)).context(relay::H2PeerReset));
        }
        result = relay::open_target_with_metrics(
            &open,
            state.config.advanced.tcp_connect_timeout_ms,
            &state.config.advanced.egress,
            &target_metrics,
        ) => result,
    };
    let target = match target {
        Ok(target) => target,
        Err(_) => {
            send_h2_server_frame(
                &mut send_stream,
                relay::error_frame(open_frame.flow_id, ErrorCode::TargetConnectFailed),
                max_frame_size,
                true,
                &state,
            )
            .await?;
            return Ok(());
        }
    };
    state.metrics.tcp_flows.fetch_add(1, Ordering::Relaxed);

    send_h2_server_frame(
        &mut send_stream,
        Frame::new(FrameType::WindowUpdate, 0, open_frame.flow_id, Bytes::new()),
        max_frame_size,
        false,
        &state,
    )
    .await?;
    relay::relay_halves_and_tunnel(
        target.into_split(),
        send_stream,
        relay::H2Upload {
            stream: recv_stream,
            buffered: recv_buf,
            demand: upload_demand,
        },
        max_frame_size,
        relay::TcpFlow {
            id: open_frame.flow_id,
            initial_data: open.initial_data,
        },
        relay::TunnelRelayPolicy {
            idle_timeout: Duration::from_secs(state.config.advanced.idle_timeout_secs),
            rate_limiter: user_policy.rate_limiter.clone(),
            padding: server_padding(&state),
            cover_traffic: server_cover_traffic(&state),
            shaping_metrics: Some(state.metrics.shaping_sinks()),
        },
    )
    .await
}

async fn reject_ws_auth_failure<S>(
    ws: &mut WebSocketStream<S>,
    state: &ServerState,
    peer: SocketAddr,
) where
    S: AsyncRead + AsyncWrite + Unpin,
{
    state
        .metrics
        .unauthenticated_rejections
        .fetch_add(1, Ordering::Relaxed);
    let _ = record_auth_failure(state, peer).await;
    let _ = ws.close(None).await;
}

async fn handle_ws_tunnel<S>(
    mut ws: WebSocketStream<S>,
    peer: SocketAddr,
    state: ServerState,
    pre_auth_permit: PreAuthPermit,
    channel_binding: Option<TlsChannelBinding>,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let max_frame_size = state.config.advanced.max_frame_size as usize;
    let mut ws_recv_buf = BytesMut::new();
    let first_frame = match timeout(
        unauthenticated_first_frame_timeout(&state.config),
        ws_read_next_frame(&mut ws, &mut ws_recv_buf, max_frame_size),
    )
    .await
    {
        Ok(result) => result,
        Err(_) => {
            info!("unauthenticated websocket tunnel request rejected");
            reject_ws_auth_failure(&mut ws, &state, peer).await;
            return Ok(());
        }
    };
    let now_unix = current_unix();
    let mut authenticated = match first_frame {
        Ok(Some(frame)) if frame.frame_type == FrameType::ClientHello => {
            match authenticate_tunnel_frame(&frame, &state, now_unix, channel_binding).await {
                Some(authenticated) => authenticated,
                None => {
                    info!("unauthenticated websocket tunnel request rejected");
                    reject_ws_auth_failure(&mut ws, &state, peer).await;
                    return Ok(());
                }
            }
        }
        _ => {
            info!("unauthenticated websocket tunnel request rejected");
            reject_ws_auth_failure(&mut ws, &state, peer).await;
            return Ok(());
        }
    };
    authenticated.feature_flags_selected &= !FEATURE_UDP_SESSION;
    info!(
        user = %redact_id(&authenticated.credential.user.id),
        credential_state = authenticated.credential.state.as_str(),
        "Maverick websocket session authenticated"
    );
    drop(pre_auth_permit);
    state
        .metrics
        .authenticated_sessions
        .fetch_add(1, Ordering::Relaxed);
    let user_policy = state
        .policies
        .for_user(&authenticated.credential.user.id)
        .context("missing authenticated user policy")?;
    let max_concurrent_flows = authenticated
        .credential
        .user
        .max_concurrent_flows
        .unwrap_or(state.config.maverick.max_concurrent_flows_per_user);
    let server_hello_payload = authenticated.server_hello_payload(
        state.config.advanced.max_frame_size,
        max_concurrent_flows,
        channel_binding,
    )?;
    ws_send_server_frame(
        &mut ws,
        Frame::new(FrameType::ServerHello, 0, 0, server_hello_payload),
        max_frame_size,
        &state,
    )
    .await?;

    let open_frame = match timeout(
        Duration::from_millis(state.config.advanced.handshake_timeout_ms),
        ws_read_next_frame(&mut ws, &mut ws_recv_buf, max_frame_size),
    )
    .await
    {
        Ok(Ok(Some(frame))) => frame,
        Ok(Ok(None)) | Err(_) => {
            ws_send_server_frame(
                &mut ws,
                relay::error_frame(0, ErrorCode::ProtocolError),
                max_frame_size,
                &state,
            )
            .await?;
            return Ok(());
        }
        Ok(Err(err)) => return Err(err),
    };
    if open_frame.frame_type != FrameType::OpenTcp {
        ws_send_server_frame(
            &mut ws,
            relay::error_frame(open_frame.flow_id, ErrorCode::ProtocolError),
            max_frame_size,
            &state,
        )
        .await?;
        return Ok(());
    }
    let open = match OpenTcpPayload::decode(&open_frame.payload) {
        Ok(open) => open,
        Err(_) => {
            ws_send_server_frame(
                &mut ws,
                relay::error_frame(open_frame.flow_id, ErrorCode::ProtocolError),
                max_frame_size,
                &state,
            )
            .await?;
            return Ok(());
        }
    };
    let _flow_permit = match try_user_flow_permit(&state, &user_policy) {
        Some(permit) => permit,
        None => {
            ws_send_server_frame(
                &mut ws,
                relay::error_frame(open_frame.flow_id, ErrorCode::FlowLimitExceeded),
                max_frame_size,
                &state,
            )
            .await?;
            return Ok(());
        }
    };
    let target_metrics = state.metrics.target_open_sinks();
    let target = match relay::open_target_with_metrics(
        &open,
        state.config.advanced.tcp_connect_timeout_ms,
        &state.config.advanced.egress,
        &target_metrics,
    )
    .await
    {
        Ok(target) => target,
        Err(_) => {
            ws_send_server_frame(
                &mut ws,
                relay::error_frame(open_frame.flow_id, ErrorCode::TargetConnectFailed),
                max_frame_size,
                &state,
            )
            .await?;
            return Ok(());
        }
    };
    state.metrics.tcp_flows.fetch_add(1, Ordering::Relaxed);

    ws_send_server_frame(
        &mut ws,
        Frame::new(FrameType::WindowUpdate, 0, open_frame.flow_id, Bytes::new()),
        max_frame_size,
        &state,
    )
    .await?;
    relay_ws_target_and_tunnel(
        target,
        ws,
        ws_recv_buf,
        max_frame_size,
        relay::TcpFlow {
            id: open_frame.flow_id,
            initial_data: open.initial_data,
        },
        relay::TunnelRelayPolicy {
            idle_timeout: Duration::from_secs(state.config.advanced.idle_timeout_secs),
            rate_limiter: user_policy.rate_limiter.clone(),
            padding: server_padding(&state),
            cover_traffic: server_cover_traffic(&state),
            shaping_metrics: Some(state.metrics.shaping_sinks()),
        },
    )
    .await
}

async fn ws_send_frame<S>(
    ws: &mut WebSocketStream<S>,
    frame: Frame,
    max_frame_size: usize,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    ws.send(Message::Binary(frame.encode(max_frame_size)?))
        .await?;
    Ok(())
}

async fn ws_send_server_frame<S>(
    ws: &mut WebSocketStream<S>,
    frame: Frame,
    max_frame_size: usize,
    state: &ServerState,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut emission = relay::PaddingEmission::default();
    if let Some(padding_frame) =
        server_padding(state).padding_frame(frame.frame_type, frame.payload.len(), max_frame_size)
    {
        emission.padding_frames += 1;
        emission.padding_bytes += padding_frame.payload.len();
        ws_send_frame(ws, padding_frame, max_frame_size).await?;
    }
    for cover_frame in server_cover_traffic(state).padding_frames(
        frame.frame_type,
        frame.payload.len(),
        max_frame_size,
    ) {
        emission.cover_traffic_padding_frames += 1;
        emission.cover_traffic_padding_bytes += cover_frame.payload.len();
        ws_send_frame(ws, cover_frame, max_frame_size).await?;
    }
    ws_send_frame(ws, frame, max_frame_size).await?;
    state.metrics.record_shaping_padding(emission);
    Ok(())
}

async fn ws_read_next_frame<S>(
    ws: &mut WebSocketStream<S>,
    buf: &mut BytesMut,
    max_frame_size: usize,
) -> Result<Option<Frame>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    loop {
        if let Some(frame) = Frame::decode_from(buf, max_frame_size)? {
            if frame.frame_type == FrameType::Padding {
                continue;
            }
            return Ok(Some(frame));
        }
        let Some(message) = ws.next().await else {
            return Ok(None);
        };
        match message? {
            Message::Binary(bytes) => buf.extend_from_slice(&bytes),
            Message::Ping(payload) => {
                ws.send(Message::Pong(payload)).await?;
            }
            Message::Close(_) => return Ok(None),
            _ => {}
        }
    }
}

async fn ws_relay_write<W>(ws: &mut W, message: Message, idle: Duration) -> Result<()>
where
    W: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    timeout(idle, ws.send(message))
        .await
        .context("WebSocket relay write timed out")??;
    Ok(())
}

async fn ws_send_frame_with_policy<W>(
    ws: &mut W,
    frame: Frame,
    max_frame_size: usize,
    policy: &relay::TunnelRelayPolicy,
) -> Result<()>
where
    W: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    let mut emission = relay::PaddingEmission::default();
    let mut send = async |frame: Frame| {
        ws_relay_write(
            ws,
            Message::Binary(frame.encode(max_frame_size)?),
            policy.idle_timeout,
        )
        .await
    };
    if let Some(padding_frame) =
        policy
            .padding
            .padding_frame(frame.frame_type, frame.payload.len(), max_frame_size)
    {
        emission.padding_frames += 1;
        emission.padding_bytes += padding_frame.payload.len();
        send(padding_frame).await?;
    }
    for cover_frame in
        policy
            .cover_traffic
            .padding_frames(frame.frame_type, frame.payload.len(), max_frame_size)
    {
        emission.cover_traffic_padding_frames += 1;
        emission.cover_traffic_padding_bytes += cover_frame.payload.len();
        send(cover_frame).await?;
    }
    send(frame).await?;
    policy.record_padding(emission);
    Ok(())
}

async fn relay_ws_target_and_tunnel<S>(
    target: TcpStream,
    ws: WebSocketStream<S>,
    mut recv_buf: BytesMut,
    max_frame_size: usize,
    mut flow: relay::TcpFlow,
    policy: relay::TunnelRelayPolicy,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    use futures_util::future::Either;
    let flow_id = flow.id;
    let (mut sink, mut messages) = ws.split();
    let (mut target_read, mut target_write) = target.into_split();
    let mut target_buf = vec![0u8; 16 * 1024];
    let mut client_eof = false;
    let mut target_eof = false;

    loop {
        if client_eof && target_eof {
            break;
        }

        tokio::select! {
            _ = tokio::time::sleep(policy.idle_timeout) => {
                break;
            }
            target_read_result = target_read.read(&mut target_buf), if !target_eof => {
                let n = target_read_result?;
                if n == 0 {
                    target_eof = true;
                    ws_send_frame_with_policy(
                        &mut sink,
                        Frame::new(FrameType::TcpFin, 0, flow_id, Bytes::new()),
                        max_frame_size,
                        &policy,
                    ).await?;
                    continue;
                }
                if let Some(limiter) = &policy.rate_limiter {
                    limiter.throttle(n).await;
                }
                ws_send_frame_with_policy(
                    &mut sink,
                    Frame::new(FrameType::TcpData, 0, flow_id, Bytes::copy_from_slice(&target_buf[..n])),
                    max_frame_size,
                    &policy,
                ).await?;
            }
            input = async {
                if let Some(frame) = flow.take_initial_frame() {
                    return Ok::<_, anyhow::Error>(Either::Left(frame));
                }
                if let Some(frame) = Frame::decode_from(&mut recv_buf, max_frame_size)? {
                    return Ok(Either::Left(frame));
                }
                Ok(Either::Right(messages.next().await.transpose()?))
            } => {
                match input? {
                    Either::Right(Some(Message::Binary(bytes))) => recv_buf.extend_from_slice(&bytes),
                    Either::Right(Some(Message::Ping(payload))) => {
                        ws_relay_write(&mut sink, Message::Pong(payload), policy.idle_timeout).await?;
                    }
                    Either::Left(frame) if frame.flow_id == flow_id => match frame.frame_type {
                        FrameType::TcpData => {
                            if let Some(limiter) = &policy.rate_limiter {
                                limiter.throttle(frame.payload.len()).await;
                            }
                            relay::write_all_with_idle_timeout(
                                &mut target_write, &frame.payload,
                                policy.idle_timeout, "target relay write timed out",
                            ).await?;
                        }
                        FrameType::TcpFin => {
                            target_write.shutdown().await?;
                            client_eof = true;
                        }
                        FrameType::CloseFlow => {
                            target_write.shutdown().await?;
                            if !target_eof {
                                ws_send_frame_with_policy(
                                    &mut sink,
                                    Frame::new(FrameType::CloseFlow, 0, flow_id, Bytes::new()),
                                    max_frame_size,
                                    &policy,
                                ).await?;
                            }
                            break;
                        }
                        FrameType::Error | FrameType::TcpReset => {
                            let _ = target_write.shutdown().await;
                            break;
                        }
                        _ => {}
                    },
                    Either::Left(_) | Either::Right(Some(_)) => {}
                    Either::Right(None) => {
                        let _ = target_write.shutdown().await;
                        break;
                    }
                }
            }
        }
    }
    Ok(())
}

async fn handle_udp_packet(
    frame: Frame,
    mut send_stream: h2::SendStream<Bytes>,
    state: &ServerState,
    user_policy: &UserPolicy,
    max_frame_size: usize,
) -> Result<()> {
    let packet = match UdpPacketPayload::decode(&frame.payload) {
        Ok(packet) => packet,
        Err(_) => {
            send_h2_server_frame(
                &mut send_stream,
                relay::error_frame(frame.flow_id, ErrorCode::ProtocolError),
                max_frame_size,
                true,
                state,
            )
            .await?;
            return Ok(());
        }
    };
    if let Some(limiter) = &user_policy.rate_limiter {
        limiter.throttle(packet.data.len()).await;
    }
    match relay::relay_udp_packet(
        &packet,
        state.config.advanced.tcp_connect_timeout_ms,
        &state.config.advanced.egress,
    )
    .await
    {
        Ok(response) => {
            if let Some(limiter) = &user_policy.rate_limiter {
                limiter.throttle(response.data.len()).await;
            }
            send_h2_server_frame(
                &mut send_stream,
                Frame::new(FrameType::UdpPacket, 0, frame.flow_id, response.encode()?),
                max_frame_size,
                true,
                state,
            )
            .await?
        }
        Err(_) => {
            send_h2_server_frame(
                &mut send_stream,
                relay::error_frame(frame.flow_id, ErrorCode::TargetConnectFailed),
                max_frame_size,
                true,
                state,
            )
            .await?
        }
    }
    Ok(())
}

async fn handle_udp_flow(
    frame: Frame,
    mut send_stream: h2::SendStream<Bytes>,
    mut recv_stream: h2::RecvStream,
    mut recv_buf: BytesMut,
    state: &ServerState,
    user_policy: &UserPolicy,
    max_frame_size: usize,
) -> Result<()> {
    let idle_timeout_ms = match udp_idle_timeout_ms(&frame, state) {
        Ok(timeout) => timeout,
        Err(_) => {
            send_h2_server_frame(
                &mut send_stream,
                relay::error_frame(frame.flow_id, ErrorCode::ProtocolError),
                max_frame_size,
                true,
                state,
            )
            .await?;
            return Ok(());
        }
    };
    send_h2_server_frame(
        &mut send_stream,
        Frame::new(FrameType::WindowUpdate, 0, frame.flow_id, Bytes::new()),
        max_frame_size,
        false,
        state,
    )
    .await?;

    loop {
        let next_frame = timeout(
            Duration::from_millis(idle_timeout_ms),
            relay::read_next_frame(&mut recv_stream, &mut recv_buf, max_frame_size),
        )
        .await;
        let frame = match next_frame {
            Ok(Ok(Some(frame))) => frame,
            Ok(Ok(None)) => break,
            Ok(Err(err)) => return Err(err),
            Err(_) => {
                send_h2_server_frame(
                    &mut send_stream,
                    Frame::new(FrameType::CloseFlow, 0, frame.flow_id, Bytes::new()),
                    max_frame_size,
                    true,
                    state,
                )
                .await?;
                break;
            }
        };
        if frame.frame_type == FrameType::CloseFlow {
            // This is an explicit, complete application close. Bare request
            // EOF and receive errors leave the response open so h2 resets it.
            relay::send_grpc_ok_trailers(&mut send_stream)?;
            return Ok(());
        }
        if frame.frame_type != FrameType::UdpPacket {
            send_h2_server_frame(
                &mut send_stream,
                relay::error_frame(frame.flow_id, ErrorCode::ProtocolError),
                max_frame_size,
                false,
                state,
            )
            .await?;
            continue;
        }
        send_udp_packet_response(frame, &mut send_stream, state, user_policy, max_frame_size)
            .await?;
    }
    Ok(())
}

fn udp_idle_timeout_ms(frame: &Frame, state: &ServerState) -> Result<u64> {
    let requested = OpenUdpPayload::decode(&frame.payload)?;
    if requested.idle_timeout_ms == 0 {
        anyhow::bail!("UDP idle timeout must be non-zero");
    }
    Ok(requested
        .idle_timeout_ms
        .min(state.config.advanced.udp_idle_timeout_ms))
}

async fn send_udp_packet_response(
    frame: Frame,
    send_stream: &mut h2::SendStream<Bytes>,
    state: &ServerState,
    user_policy: &UserPolicy,
    max_frame_size: usize,
) -> Result<()> {
    let packet = match UdpPacketPayload::decode(&frame.payload) {
        Ok(packet) => packet,
        Err(_) => {
            send_h2_server_frame(
                send_stream,
                relay::error_frame(frame.flow_id, ErrorCode::ProtocolError),
                max_frame_size,
                false,
                state,
            )
            .await?;
            return Ok(());
        }
    };
    if let Some(limiter) = &user_policy.rate_limiter {
        limiter.throttle(packet.data.len()).await;
    }
    match relay::relay_udp_packet(
        &packet,
        state.config.advanced.tcp_connect_timeout_ms,
        &state.config.advanced.egress,
    )
    .await
    {
        Ok(response) => {
            if let Some(limiter) = &user_policy.rate_limiter {
                limiter.throttle(response.data.len()).await;
            }
            send_h2_server_frame(
                send_stream,
                Frame::new(FrameType::UdpPacket, 0, frame.flow_id, response.encode()?),
                max_frame_size,
                false,
                state,
            )
            .await?
        }
        Err(_) => {
            send_h2_server_frame(
                send_stream,
                relay::error_frame(frame.flow_id, ErrorCode::TargetConnectFailed),
                max_frame_size,
                false,
                state,
            )
            .await?
        }
    }
    Ok(())
}

async fn handle_dns_query(
    frame: Frame,
    mut send_stream: h2::SendStream<Bytes>,
    state: &ServerState,
    user_policy: &UserPolicy,
    max_frame_size: usize,
) -> Result<()> {
    state.metrics.dns_queries.fetch_add(1, Ordering::Relaxed);
    let Some(dns) = &state.config.dns else {
        send_h2_server_frame(
            &mut send_stream,
            relay::error_frame(frame.flow_id, ErrorCode::InternalError),
            max_frame_size,
            true,
            state,
        )
        .await?;
        return Ok(());
    };
    if let Some(limiter) = &user_policy.rate_limiter {
        limiter.throttle(frame.payload.len()).await;
    }

    match relay::relay_dns_query(
        &frame.payload,
        &dns.upstream,
        dns.timeout_ms,
        &state.config.advanced.egress,
    )
    .await
    {
        Ok(response) => {
            if let Some(limiter) = &user_policy.rate_limiter {
                limiter.throttle(response.len()).await;
            }
            send_h2_server_frame(
                &mut send_stream,
                Frame::new(FrameType::DnsResponse, 0, frame.flow_id, response),
                max_frame_size,
                true,
                state,
            )
            .await?
        }
        Err(_) => {
            send_h2_server_frame(
                &mut send_stream,
                relay::error_frame(frame.flow_id, ErrorCode::InternalError),
                max_frame_size,
                true,
                state,
            )
            .await?
        }
    }
    Ok(())
}

async fn record_auth_failure(state: &ServerState, peer: SocketAddr) -> AuthFailureDecision {
    let decision = {
        let mut tracker = state.auth_failures.lock().await;
        tracker.record_failure(
            peer.ip(),
            std::time::Instant::now(),
            Duration::from_secs(state.config.advanced.auth_failure_window_secs),
            state.config.advanced.max_auth_failures_per_window,
            state.config.advanced.auth_failure_cache_max_entries as usize,
        )
    };
    if decision == AuthFailureDecision::RateLimited {
        state
            .metrics
            .auth_rate_limit_rejections
            .fetch_add(1, Ordering::Relaxed);
    }
    decision
}

async fn reject_to_fallback(
    respond: SendResponse<Bytes>,
    state: &ServerState,
    peer: SocketAddr,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    request_body: Bytes,
) -> Result<()> {
    state
        .metrics
        .unauthenticated_rejections
        .fetch_add(1, Ordering::Relaxed);
    if record_auth_failure(state, peer).await == AuthFailureDecision::RateLimited
        && !state.config.advanced.stealth.active_probe_resistance
    {
        return Ok(());
    }
    send_fallback_with_body(respond, state, method, path, headers, request_body).await
}

async fn reject_tunnel_to_fallback(
    respond: SendResponse<Bytes>,
    state: &ServerState,
    peer: SocketAddr,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    captured_body: BytesMut,
) -> Result<()> {
    reject_to_fallback(
        respond,
        state,
        peer,
        method,
        path,
        headers,
        captured_body.freeze(),
    )
    .await
}

async fn send_fallback(
    respond: SendResponse<Bytes>,
    state: &ServerState,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
) -> Result<()> {
    send_fallback_with_body(respond, state, method, path, headers, Bytes::new()).await
}

async fn send_fallback_with_body(
    mut respond: SendResponse<Bytes>,
    state: &ServerState,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    request_body: Bytes,
) -> Result<()> {
    let Some(_fallback_permit) = try_fallback_admission(state) else {
        return send_fallback_overload(respond, method).await;
    };
    state
        .metrics
        .fallback_requests
        .fetch_add(1, Ordering::Relaxed);
    let fallback_response = match state
        .fallback
        .response_for_with_body(method, path, headers, request_body)
        .await
    {
        Ok(response) => response,
        Err(_) => fallback_bad_gateway_response()?,
    };
    let (parts, body) = fallback_response.into_parts();
    let response = Response::from_parts(parts, ());
    let end_stream = body.is_empty() || *method == Method::HEAD;
    let mut stream = respond.send_response(response, end_stream)?;
    if !end_stream {
        stream.send_data(body, true)?;
    }
    Ok(())
}

fn fallback_request_headers(headers: &HeaderMap) -> HeaderMap {
    let mut fallback_headers = HeaderMap::new();
    for (name, value) in headers {
        fallback_headers.append(name, value.clone());
    }
    fallback_headers
}

async fn send_fallback_overload(mut respond: SendResponse<Bytes>, method: &Method) -> Result<()> {
    let body = Bytes::from_static(b"Service unavailable");
    let response = Response::builder()
        .status(StatusCode::SERVICE_UNAVAILABLE)
        .header("content-type", "text/plain; charset=utf-8")
        .body(())?;
    let head = *method == Method::HEAD;
    let mut stream = respond.send_response(response, head)?;
    if !head {
        stream.send_data(body, true)?;
    }
    Ok(())
}

fn fallback_bad_gateway_response() -> Result<Response<Bytes>> {
    Ok(Response::builder()
        .status(StatusCode::BAD_GATEWAY)
        .header("content-type", "text/plain; charset=utf-8")
        .body(Bytes::from_static(b"Bad Gateway"))?)
}

async fn collect_fallback_request_body(recv_stream: &mut h2::RecvStream) -> Result<Bytes> {
    let mut body = BytesMut::new();
    while let Some(chunk) = recv_stream.data().await {
        let chunk = chunk?;
        let consumed = chunk.len();
        if body.len() + consumed > MAX_FALLBACK_REQUEST_BODY_BYTES {
            anyhow::bail!("fallback request body exceeded size limit");
        }
        recv_stream.flow_control().release_capacity(consumed)?;
        body.extend_from_slice(&chunk);
    }
    Ok(body.freeze())
}

#[derive(Clone)]
struct UserPolicy {
    flow_limit: Arc<Semaphore>,
    rate_limiter: Option<Arc<relay::RateLimiter>>,
}

struct ServerPolicies {
    users: HashMap<String, UserPolicy>,
}

impl ServerPolicies {
    fn from_config(config: &ServerConfig) -> Self {
        let users = config
            .users
            .iter()
            .filter(|user| user.enabled)
            .map(|user| {
                let max_flows = user
                    .max_concurrent_flows
                    .unwrap_or(config.maverick.max_concurrent_flows_per_user)
                    .max(1) as usize;
                let rate_limiter = user
                    .rate_limit
                    .as_ref()
                    .map(|rate| Arc::new(relay::RateLimiter::new(rate.bytes_per_second)));
                (
                    user.id.clone(),
                    UserPolicy {
                        flow_limit: Arc::new(Semaphore::new(max_flows)),
                        rate_limiter,
                    },
                )
            })
            .collect();
        Self { users }
    }

    fn for_user(&self, user_id: &str) -> Option<UserPolicy> {
        self.users.get(user_id).cloned()
    }
}

async fn serve_metrics(
    listener: TcpListener,
    metrics: Arc<ServerRuntimeMetrics>,
    mut shutdown: oneshot::Receiver<()>,
) -> Result<()> {
    let mut metric_tasks = JoinSet::new();
    loop {
        tokio::select! {
            _ = &mut shutdown => break,
            joined = metric_tasks.join_next(), if !metric_tasks.is_empty() => {
                if let Some(joined) = joined {
                    joined?;
                }
            }
            accept = listener.accept() => {
                let (stream, _) = match accept {
                    Ok(accepted) => accepted,
                    Err(err) => {
                        debug!(error = %err, "metrics accept failed");
                        sleep(LISTENER_ERROR_BACKOFF).await;
                        continue;
                    }
                };
                let metrics = Arc::clone(&metrics);
                metric_tasks.spawn(async move {
                    let _ = handle_metrics_connection(stream, metrics).await;
                });
            }
        }
    }
    metric_tasks.abort_all();
    while let Some(joined) = metric_tasks.join_next().await {
        if let Err(err) = joined {
            if !err.is_cancelled() {
                return Err(err.into());
            }
        }
    }
    Ok(())
}

async fn handle_metrics_connection(
    mut stream: TcpStream,
    metrics: Arc<ServerRuntimeMetrics>,
) -> Result<()> {
    let mut buf = [0u8; 1024];
    let n = timeout(METRICS_READ_TIMEOUT, stream.read(&mut buf))
        .await
        .context("metrics request read timed out")??;
    let request = std::str::from_utf8(&buf[..n]).unwrap_or_default();
    if request.starts_with("GET /metrics ") {
        let body = metrics.json_snapshot();
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes()).await?;
    } else {
        stream
            .write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .await?;
    }
    Ok(())
}

#[cfg(test)]
#[tokio::test(start_paused = true)]
async fn websocket_blocked_relay_write_respects_idle_budget() -> Result<()> {
    use tokio_tungstenite::tungstenite::protocol::Role;

    let (stream, _held_peer) = tokio::io::duplex(1);
    let mut ws = WebSocketStream::from_raw_socket(stream, Role::Server, None).await;
    let idle = Duration::from_secs(2);
    let error = timeout(
        idle * 2,
        ws_send_frame_with_policy(
            &mut ws,
            Frame::new(FrameType::TcpData, 0, 1, Bytes::from_static(b"blocked")),
            65_536,
            &relay::TunnelRelayPolicy {
                idle_timeout: idle,
                rate_limiter: None,
                padding: RuntimePadding::disabled(),
                cover_traffic: RuntimeCoverTraffic::disabled(),
                shaping_metrics: None,
            },
        ),
    )
    .await
    .context("stalled WebSocket write outlived its budget")?
    .expect_err("stalled WebSocket write should time out");
    assert_eq!(error.to_string(), "WebSocket relay write timed out");
    Ok(())
}

#[cfg(test)]
mod retirement_tests {
    use super::*;
    use maverick_core::config::{
        FallbackConfig, LogConfig, MaverickServerConfig, Mode, ServerAdvancedConfig,
        ServerAuthConfig, TlsConfig, UserConfig,
    };

    fn retired_h3_config(listen: SocketAddr) -> ServerConfig {
        ServerConfig {
            version: 1,
            listen,
            tls: TlsConfig {
                cert_path: "missing-retired-h3-cert.pem".into(),
                key_path: "missing-retired-h3-key.pem".into(),
            },
            maverick: MaverickServerConfig {
                tunnel_path: "/assets/upload".into(),
                mode_default: Mode::Auto,
                replay_window_secs: 120,
                replay_cache_entries_per_credential: 16,
                replay_cache_max_credentials_per_shard: 16,
                max_concurrent_flows_per_user: 128,
            },
            users: vec![UserConfig {
                id: "u_server".into(),
                name: None,
                secret: SecretString::generate(),
                enabled: true,
                rate_limit: None,
                max_concurrent_flows: None,
                rotation: None,
            }],
            fallback: FallbackConfig::Static {
                static_dir: "missing-retired-h3-static".into(),
                index: "index.html".into(),
            },
            auth: ServerAuthConfig::default(),
            dns: None,
            metrics: None,
            log: LogConfig::default(),
            advanced: ServerAdvancedConfig {
                experimental_h3: true,
                ..ServerAdvancedConfig::default()
            },
        }
    }

    #[cfg(not(feature = "experimental-h3"))]
    #[tokio::test]
    async fn new_h3_modes_require_runtime_feature() {
        let mut config = retired_h3_config("127.0.0.1:0".parse().unwrap());
        config.advanced.experimental_h3 = false;
        config.advanced.dual_h2_h3 = true;
        let error = start_server(config)
            .await
            .err()
            .expect("dual H3 started without server runtime support");
        assert!(error.to_string().contains("experimental-h3 build feature"));
    }

    #[tokio::test]
    async fn server_start_rejects_retired_h3_before_bind_or_file_io() -> Result<()> {
        let occupied = TcpListener::bind("127.0.0.1:0").await?;
        let config = retired_h3_config(occupied.local_addr()?);

        let error = match start_server(config).await {
            Ok(handle) => {
                handle.shutdown().await?;
                anyhow::bail!("retired config-v1 H3 unexpectedly started")
            }
            Err(error) => error,
        };

        assert_eq!(
            error.to_string(),
            "configuration error: advanced.experimental_h3=true is retired for config version 1"
        );
        Ok(())
    }
}
