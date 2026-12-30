//! Opt-in TCP/native UDP session endpoint for a TLS-verified H3 frame channel.
//! Used by the explicit quiche listener and the isolated transport tests.

use super::*;
use maverick_core::h3_channel::{self, FrameChannel, FrameSender};
use maverick_core::relay_activity::RelayActivity;

#[derive(Clone)]
pub struct Server {
    state: ServerState,
}

impl Server {
    pub fn new(config: ServerConfig) -> Result<Self> {
        anyhow::ensure!(
            !config.advanced.end_to_end,
            "end-to-end protection requires the H2 transport"
        );
        validate_runtime_features(&config)?;
        Ok(Self {
            state: server_state(config)?,
        })
    }

    /// The caller supplies the request path, peer address, and exporter from
    /// the verified QUIC connection that owns this channel.
    pub async fn serve(
        &self,
        tunnel: FrameChannel,
        peer: SocketAddr,
        path: &str,
        binding: TlsChannelBinding,
    ) -> Result<()> {
        anyhow::ensure!(
            path == self.state.config.maverick.tunnel_path,
            "unknown H3 tunnel path"
        );
        let Some(_connection) = try_connection_limit(&self.state, peer) else {
            return Ok(());
        };
        let _active = ActiveConnectionMetricGuard::new(Arc::clone(&self.state.metrics));
        self.serve_admitted(tunnel, peer, path, binding, None).await
    }

    async fn serve_admitted(
        &self,
        mut tunnel: FrameChannel,
        peer: SocketAddr,
        path: &str,
        binding: TlsChannelBinding,
        admission: Option<OwnedSemaphorePermit>,
    ) -> Result<()> {
        let state = &self.state;
        anyhow::ensure!(
            path == state.config.maverick.tunnel_path,
            "unknown H3 tunnel path"
        );
        let pre_auth = if let Some(permit) = admission {
            state
                .metrics
                .active_pre_auth
                .fetch_add(1, Ordering::Relaxed);
            PreAuthPermit {
                _permit: permit,
                metrics: Arc::clone(&state.metrics),
            }
        } else {
            let Some(permit) = try_pre_auth_admission(state) else {
                return Ok(());
            };
            permit
        };
        let max = state.config.advanced.max_frame_size as usize;
        let first = timeout(
            unauthenticated_first_frame_timeout(&state.config),
            tunnel.read(max),
        )
        .await;
        let authenticated = match first {
            Ok(Ok(Some(frame))) => {
                authenticate_tunnel_frame(&frame, state, current_unix(), Some(binding)).await
            }
            _ => None,
        };
        let Some(authenticated) = authenticated else {
            state
                .metrics
                .unauthenticated_rejections
                .fetch_add(1, Ordering::Relaxed);
            record_auth_failure(state, peer).await;
            return Ok(());
        };
        drop(pre_auth);
        state
            .metrics
            .authenticated_sessions
            .fetch_add(1, Ordering::Relaxed);
        let user = state
            .policies
            .for_user(&authenticated.credential.user.id)
            .context("missing authenticated user policy")?;
        let max_flows = authenticated
            .credential
            .user
            .max_concurrent_flows
            .unwrap_or(state.config.maverick.max_concurrent_flows_per_user);
        let hello = authenticated.server_hello_payload(max as u32, max_flows, Some(binding))?;
        let policy = relay::TunnelRelayPolicy {
            idle_timeout: Duration::from_secs(state.config.advanced.idle_timeout_secs),
            rate_limiter: user.rate_limiter.clone(),
            padding: server_padding(state),
            cover_traffic: server_cover_traffic(state),
            shaping_metrics: Some(state.metrics.shaping_sinks()),
        };
        timeout(
            Duration::from_millis(state.config.advanced.handshake_timeout_ms),
            send(
                &tunnel.outbound,
                Frame::new(FrameType::ServerHello, 0, 0, hello),
                false,
                max,
                &policy,
            ),
        )
        .await
        .context("H3 ServerHello timed out")??;
        let open = timeout(
            Duration::from_millis(state.config.advanced.handshake_timeout_ms),
            tunnel.read(max),
        )
        .await;
        let open = match open {
            Ok(Ok(Some(frame)))
                if frame.frame_type == FrameType::OpenTcp
                    || (frame.frame_type == FrameType::OpenUdp && frame.flags == 1) =>
            {
                frame
            }
            _ => {
                return send(
                    &tunnel.outbound,
                    relay::error_frame(0, ErrorCode::ProtocolError),
                    true,
                    max,
                    &policy,
                )
                .await
            }
        };
        if open.frame_type == FrameType::OpenUdp {
            return serve_native_udp(tunnel, open, max, &policy, &user, state).await;
        }
        let request = match OpenTcpPayload::decode(&open.payload) {
            Ok(target) => target,
            Err(_) => {
                return send(
                    &tunnel.outbound,
                    relay::error_frame(open.flow_id, ErrorCode::ProtocolError),
                    true,
                    max,
                    &policy,
                )
                .await
            }
        };
        let Some(_flow) = try_user_flow_permit(state, &user) else {
            return send(
                &tunnel.outbound,
                relay::error_frame(open.flow_id, ErrorCode::FlowLimitExceeded),
                true,
                max,
                &policy,
            )
            .await;
        };
        let target_metrics = state.metrics.target_open_sinks();
        // Transport loss cancels setup; a request FIN leaves this sender open.
        let target = tokio::select! {
            _ = tunnel.outbound.closed() => return Ok(()),
            result = relay::open_target_with_metrics(
                &request,
                state.config.advanced.tcp_connect_timeout_ms,
                &state.config.advanced.egress,
                &target_metrics,
            ) => result,
        };
        let target = match target {
            Ok(target) => target,
            Err(_) => {
                return send(
                    &tunnel.outbound,
                    relay::error_frame(open.flow_id, ErrorCode::TargetConnectFailed),
                    true,
                    max,
                    &policy,
                )
                .await
            }
        };
        state.metrics.tcp_flows.fetch_add(1, Ordering::Relaxed);
        send(
            &tunnel.outbound,
            Frame::new(FrameType::WindowUpdate, 0, open.flow_id, Bytes::new()),
            false,
            max,
            &policy,
        )
        .await?;
        relay_tcp(
            target.into_split(),
            tunnel,
            relay::TcpFlow {
                id: open.flow_id,
                initial_data: request.initial_data,
            },
            max,
            policy,
        )
        .await
    }
}

async fn send(
    sender: &FrameSender,
    frame: Frame,
    end: bool,
    max: usize,
    policy: &relay::TunnelRelayPolicy,
) -> Result<()> {
    let mut emission = relay::PaddingEmission::default();
    timeout(policy.idle_timeout, async {
        if let Some(padding) =
            policy
                .padding
                .padding_frame(frame.frame_type, frame.payload.len(), max)
        {
            emission.padding_frames += 1;
            emission.padding_bytes += padding.payload.len();
            h3_channel::send_frame(sender, padding, false, max).await?;
        }
        for padding in
            policy
                .cover_traffic
                .padding_frames(frame.frame_type, frame.payload.len(), max)
        {
            emission.cover_traffic_padding_frames += 1;
            emission.cover_traffic_padding_bytes += padding.payload.len();
            h3_channel::send_frame(sender, padding, false, max).await?;
        }
        h3_channel::send_frame(sender, frame, end, max).await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("H3 frame send timed out")??;
    policy.record_padding(emission);
    Ok(())
}

async fn relay_tcp<R, W>(
    (mut read, mut write): (R, W),
    tunnel: FrameChannel,
    mut flow: relay::TcpFlow,
    max: usize,
    policy: relay::TunnelRelayPolicy,
) -> Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let flow_id = flow.id;
    // Separate directions preserve receive progress while the H3 sender is
    // backpressured, including a response after the client's TCP half-close.
    let FrameChannel {
        outbound,
        mut inbound,
        datagrams,
    } = tunnel;
    // The driver closes the response receiver after our FIN, even on a
    // live upload. Its capacity publisher lives for the entire request.
    // Keep only that lifetime signal, not either datagram endpoint.
    let mut request = datagrams.available.clone();
    drop(datagrams);
    let activity = RelayActivity::default();
    // Both halves are polled by the same relay. Only a completed
    // write-side shutdown after a normal FIN qualifies a response.
    let upload_finished = std::sync::atomic::AtomicBool::new(false);
    let upstream = async {
        let mut terminal = None;
        loop {
            let frame = match terminal.take() {
                Some(frame) => frame,
                None => flow
                    .next_upload(h3_channel::read_frame(&mut inbound, max))
                    .await?
                    .context("H3 request ended without TCP FIN")?,
            };
            activity.mark();
            if frame.flow_id != flow_id {
                continue;
            }
            match frame.frame_type {
                FrameType::TcpData => {
                    // Keep a single reservation and the original per-write
                    // deadlines if a complete upload outlives its transport.
                    let forward = async {
                        if let Some(rate) = &policy.rate_limiter {
                            rate.throttle(frame.payload.len()).await;
                        }
                        let mut bytes = frame.payload.as_ref();
                        while !bytes.is_empty() {
                            let written = timeout(policy.idle_timeout, write.write(bytes))
                                .await
                                .context("target relay write timed out")??;
                            anyhow::ensure!(
                                written > 0,
                                "target relay writer closed before the frame was complete"
                            );
                            bytes = &bytes[written..];
                            activity.mark();
                        }
                        Ok::<_, anyhow::Error>(())
                    };
                    tokio::pin!(forward);
                    tokio::select! {
                        biased;
                        result = &mut forward => result?,
                        _ = async { while request.changed().await.is_ok() {} } => {
                            // Inspect the single queued frame only after all
                            // upload senders have gone away.
                            if inbound.is_closed() {
                                let end = h3_channel::read_frame(&mut inbound, max)
                                    .await?
                                    .context("H3 request ended without TCP FIN")?;
                                anyhow::ensure!(
                                    end.flow_id == flow_id
                                        && matches!(end.frame_type, FrameType::TcpFin | FrameType::CloseFlow),
                                    "H3 request lost during target upload"
                                );
                                terminal = Some(end);
                            }
                            forward.await?;
                        }
                    }
                }
                FrameType::TcpFin | FrameType::CloseFlow => {
                    write.shutdown().await?;
                    if frame.frame_type == FrameType::TcpFin {
                        upload_finished.store(true, Ordering::Relaxed);
                    }
                    return Ok::<_, anyhow::Error>(frame.frame_type == FrameType::CloseFlow);
                }
                FrameType::TcpReset | FrameType::Error => anyhow::bail!("client reset TCP flow"),
                _ => {}
            }
        }
    };
    let downstream = async {
        if !policy.padding.is_enabled()
            && policy.rate_limiter.is_none()
            && !policy.cover_traffic.is_enabled()
        {
            h3_channel::forward_tcp(
                &mut read,
                &outbound,
                flow_id,
                max,
                policy.idle_timeout,
                || activity.mark(),
            )
            .await?;
            return Ok(());
        }
        // Fill native send batches on the download path without changing
        // the byte budget per paced or padded read.
        let chunk = if !policy.padding.is_enabled() && policy.rate_limiter.is_none() {
            64 * 1024
        } else {
            16 * 1024
        };
        let chunk = chunk.min(max);
        let plain = !policy.padding.is_enabled() && !policy.cover_traffic.is_enabled();
        let mut sent_body = false;
        let mut buf = bytes::BytesMut::new();
        loop {
            // Once our response FIN is sent, this direction is done and the
            // remaining upload must survive the driver's normal sender closure.
            let frame = tokio::select! {
                _ = outbound.closed() => anyhow::bail!("H3 response transport closed"),
                frame = h3_channel::read_tcp_frame(&mut read, &mut buf, flow_id, chunk) => frame?,
            };
            activity.mark();
            let fin = frame.frame_type == FrameType::TcpFin;
            if !fin {
                if let Some(rate) = &policy.rate_limiter {
                    // Losing the response during the wait ends this flow.
                    // The shared limiter keeps any bytes already reserved.
                    let response = plain && sent_body && upload_finished.load(Ordering::Relaxed);
                    tokio::select! {
                        _ = outbound.closed() => anyhow::bail!("H3 response transport closed"),
                        _ = rate.wait_for(frame.payload.len(), response) => {}
                    }
                }
            }
            send(&outbound, frame, fin, max, &policy).await?;
            if fin {
                return Ok::<_, anyhow::Error>(());
            }
            sent_body = true;
        }
    };
    let relay = async {
        tokio::pin!(upstream, downstream);
        tokio::select! {
            closed = &mut upstream => {
                let full_close = closed?;
                if !full_close {
                    downstream.await?;
                }
                Ok::<_, anyhow::Error>(full_close)
            }
            done = &mut downstream => {
                done?;
                // The response FIN was sent. Do not emit a second terminal.
                upstream.await?;
                Ok(false)
            }
        }
    };
    let acknowledge = activity
        .run(policy.idle_timeout, relay)
        .await
        .context("H3 relay idle timeout")??;
    if acknowledge {
        // The completed relay has dropped the downstream future, including
        // any reservation ahead of the close on a full response channel.
        drop(read);
        drop(write);
        send(
            &outbound,
            Frame::new(FrameType::CloseFlow, 0, flow_id, Bytes::new()),
            true,
            max,
            &policy,
        )
        .await?;
    }
    Ok(())
}

pub(super) fn tls_context(config: &ServerConfig) -> Result<boring::ssl::SslContextBuilder> {
    use boring::ssl::{SslContext, SslFiletype, SslMethod, SslVersion};
    let mut tls = SslContext::builder(SslMethod::tls())?;
    tls.set_min_proto_version(Some(SslVersion::TLS1_3))?;
    tls.set_max_proto_version(Some(SslVersion::TLS1_3))?;
    if !config.advanced.tls_key_exchange.is_preferred() {
        tls.set_curves_list("X25519MLKEM768")?;
        tls.set_session_cache_mode(boring::ssl::SslSessionCacheMode::OFF);
        tls.set_options(boring::ssl::SslOptions::NO_TICKET);
    }
    tls.set_certificate_chain_file(&config.tls.cert_path)
        .context("load H3 certificate chain")?;
    tls.set_private_key_file(&config.tls.key_path, SslFiletype::PEM)
        .context("load H3 private key")?;
    tls.check_private_key()
        .context("H3 certificate/key mismatch")?;
    Ok(tls)
}

pub(super) async fn start(config: ServerConfig) -> Result<ServerHandle> {
    let tls = tls_context(&config)?;
    let server = Server::new(config.clone())?;
    let socket = tokio::net::UdpSocket::bind(config.listen).await?;
    let local_addr = socket.local_addr()?;
    let socket = maverick_quiche::ServerSocket::prepare(socket)?;
    let metrics_listener = bind_metrics_listener(&config).await?;
    let metrics_addr = metrics_listener
        .as_ref()
        .map(TcpListener::local_addr)
        .transpose()?;
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let counters = Arc::clone(&server.state.metrics);
    let join = tokio::spawn(serve_listener(
        socket,
        tls,
        server,
        metrics_listener,
        shutdown_rx,
    ));
    Ok(ServerHandle {
        local_addr,
        metrics_addr,
        counters,
        shutdown: Some(shutdown_tx),
        join,
    })
}

async fn bind_dual(
    listen: SocketAddr,
    mut bind_udp: impl AsyncFnMut(SocketAddr) -> std::io::Result<tokio::net::UdpSocket>,
) -> Result<(TcpListener, tokio::net::UdpSocket, SocketAddr)> {
    // Port zero asks the OS to pick a port. A free TCP port can already
    // be in use for UDP. Only that case can try another OS-assigned pair.
    let mut attempts = if listen.port() == 0 { 4 } else { 1 };
    loop {
        let tcp = TcpListener::bind(listen)
            .await
            .context("bind dual TCP listener")?;
        let address = tcp.local_addr()?;
        attempts -= 1;
        match bind_udp(address).await {
            Ok(udp) => return Ok((tcp, udp, address)),
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse && attempts > 0 => {}
            Err(error) => return Err(error).context("bind dual UDP listener"),
        }
    }
}

/// Bind both carriers before publishing readiness. They share authentication,
/// replay, connection and per-user admission state.
pub(super) async fn start_dual(config: ServerConfig) -> Result<ServerHandle> {
    let acceptor = h2_acceptor::acceptor(&config)?;
    let tls = tls_context(&config)?;
    let state = server_state(config)?;
    let (tcp, udp, local_addr) =
        bind_dual(state.config.listen, tokio::net::UdpSocket::bind).await?;
    let udp = maverick_quiche::ServerSocket::prepare(udp)?;
    let metrics = bind_metrics_listener(&state.config).await?;
    let metrics_addr = metrics.as_ref().map(TcpListener::local_addr).transpose()?;
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
    let (h2_stop, h2_rx) = oneshot::channel();
    let (h3_stop, h3_rx) = oneshot::channel();
    let counters = Arc::clone(&state.metrics);
    let join = tokio::spawn(async move {
        let h3 = serve_listener(
            udp,
            tls,
            Server {
                state: state.clone(),
            },
            None,
            h3_rx,
        );
        // A dual listener can serve H3 while H2's provider initializes.
        let h2 = async move {
            let acceptor =
                tokio::task::spawn_blocking(move || h2_acceptor::prepare(acceptor)).await??;
            super::serve(tcp, metrics, acceptor, state, h2_rx).await
        };
        tokio::pin!(h2, h3);
        enum End {
            Stop,
            H2(Result<()>),
            H3(Result<()>),
        }
        let end = tokio::select! {
            _ = &mut shutdown_rx => End::Stop,
            result = &mut h2 => End::H2(result),
            result = &mut h3 => End::H3(result),
        };
        let _ = h2_stop.send(());
        let _ = h3_stop.send(());
        match end {
            End::Stop => {
                let (a, b) = tokio::join!(h2, h3);
                a.and(b)
            }
            End::H2(result) => result.and(h3.await),
            End::H3(result) => result.and(h2.await),
        }
    });
    Ok(ServerHandle {
        local_addr,
        metrics_addr,
        counters,
        shutdown: Some(shutdown_tx),
        join,
    })
}

async fn serve_listener(
    socket: maverick_quiche::ServerSocket,
    tls: boring::ssl::SslContextBuilder,
    server: Server,
    metrics_listener: Option<TcpListener>,
    mut shutdown: oneshot::Receiver<()>,
) -> Result<()> {
    let config = &server.state.config;
    let options = maverick_quiche::ServeOptions {
        path: config.maverick.tunnel_path.clone(),
        limits: maverick_quiche::Limits {
            max_frame_size: config.advanced.max_frame_size as usize,
            handshake_timeout: Duration::from_millis(config.advanced.handshake_timeout_ms),
            idle_timeout: Duration::from_secs(config.advanced.idle_timeout_secs),
        },
        max_connections: config.advanced.max_concurrent_connections as usize,
        max_connections_per_source: config.advanced.max_concurrent_connections_per_source as usize,
        admission: Arc::clone(&server.state.pre_auth_admission),
        packet_queue_drops: Arc::clone(&server.state.metrics.h3_packet_queue_drops),
    };
    let (accepted, mut connections) = tokio::sync::mpsc::channel(maverick_quiche::MAX_REQUESTS);
    let (stop_tx, stop_rx) = oneshot::channel();
    let driver = maverick_quiche::serve_observed(
        socket,
        tls,
        options,
        accepted,
        stop_rx,
        Arc::clone(&server.state.metrics.quic),
        |peer| {
            let connection = try_connection_limit(&server.state, peer)?;
            let active = ActiveConnectionMetricGuard::new(Arc::clone(&server.state.metrics));
            Some((connection, active))
        },
    );
    tokio::pin!(driver);
    let (metrics_stop, metrics_join) = if let Some(listener) = metrics_listener {
        let (tx, rx) = oneshot::channel();
        (
            Some(tx),
            Some(tokio::spawn(serve_metrics(
                listener,
                Arc::clone(&server.state.metrics),
                rx,
            ))),
        )
    } else {
        (None, None)
    };
    let mut tasks = JoinSet::new();
    let mut driver_finished = false;
    let result = loop {
        tokio::select! {
            _ = &mut shutdown => break Ok(()),
            result = &mut driver => { driver_finished = true; break result; }
            joined = tasks.join_next(), if !tasks.is_empty() => {
                if let Some(Err(error)) = joined { break Err(error.into()); }
            }
            connection = connections.recv() => {
                let Some(connection) = connection else { break Ok(()); };
                let server = server.clone();
                tasks.spawn(async move {
                    if let Err(error) = server.serve_admitted(
                        connection.channel, connection.peer, &server.state.config.maverick.tunnel_path,
                        connection.binding, connection.admission,
                    ).await {
                        debug!(error = %error, "H3 session ended");
                    }
                });
            }
        }
    };
    let _ = stop_tx.send(());
    let driver_result = if driver_finished {
        Ok(())
    } else {
        driver.await
    };
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    if let Some(stop) = metrics_stop {
        let _ = stop.send(());
    }
    if let Some(join) = metrics_join {
        join.await??;
    }
    result.and(driver_result)
}

async fn serve_native_udp(
    tunnel: FrameChannel,
    open: Frame,
    max: usize,
    policy: &relay::TunnelRelayPolicy,
    user: &UserPolicy,
    state: &ServerState,
) -> Result<()> {
    let FrameChannel {
        outbound,
        mut inbound,
        mut datagrams,
    } = tunnel;
    let target = match OpenTcpPayload::decode(&open.payload) {
        Ok(target) if target.initial_data.is_empty() => target,
        _ => {
            return send(
                &outbound,
                relay::error_frame(open.flow_id, ErrorCode::ProtocolError),
                true,
                max,
                policy,
            )
            .await
        }
    };
    let Some(_flow) = try_user_flow_permit(state, user) else {
        return send(
            &outbound,
            relay::error_frame(open.flow_id, ErrorCode::FlowLimitExceeded),
            true,
            max,
            policy,
        )
        .await;
    };
    let setup = async {
        datagrams.ready().await?;
        let address = relay::first_allowed_addr(
            &target.target.to_authority(target.port),
            state.config.advanced.tcp_connect_timeout_ms,
            &state.config.advanced.egress,
        )
        .await?;
        let socket = relay::bind_udp_for_target(address).await?;
        socket.connect(address).await?;
        Ok::<_, anyhow::Error>(socket)
    };
    let opened = tokio::select! {
        _ = outbound.closed() => return Ok(()),
        result = timeout(Duration::from_millis(state.config.advanced.handshake_timeout_ms), setup) => result,
    };
    let socket = match opened {
        Ok(Ok(value)) => value,
        _ => {
            return send(
                &outbound,
                relay::error_frame(open.flow_id, ErrorCode::TargetConnectFailed),
                true,
                max,
                policy,
            )
            .await
        }
    };
    // This is the application receive ceiling. The validated sending
    // path is independently enforced by each endpoint and can change.
    let capacity = h3_channel::MAX_NATIVE_UDP_PAYLOAD;
    datagrams.enable();
    send(
        &outbound,
        Frame::new(
            FrameType::WindowUpdate,
            1,
            open.flow_id,
            Bytes::copy_from_slice(&(capacity as u16).to_be_bytes()),
        ),
        false,
        max,
        policy,
    )
    .await?;
    use std::sync::atomic::Ordering::Relaxed;
    let (activity, mut progress) = tokio::sync::watch::channel(());
    let upload = async {
        while let Some(packet) = datagrams.inbound.recv().await {
            if packet.len() > capacity {
                continue;
            }
            if let Some(rate) = &policy.rate_limiter {
                rate.throttle(packet.len()).await;
            }
            socket.send(&packet).await?;
            state.metrics.h3_to_target.fetch_add(1, Relaxed);
            activity.send_replace(());
        }
        Ok::<_, anyhow::Error>(())
    };
    let download = async {
        let mut buffer = [0; h3_channel::MAX_NATIVE_UDP_PAYLOAD + 1];
        let mut first = true;
        loop {
            let count = socket.recv(&mut buffer).await?;
            state.metrics.h3_from_target.fetch_add(1, Relaxed);
            if count > capacity {
                continue;
            }
            if first {
                first = false;
                h3_channel::wait_for_initial_capacity(
                    &datagrams.available,
                    count,
                    Duration::from_millis(state.config.advanced.udp_idle_timeout_ms),
                )
                .await;
            }
            if let Some(rate) = &policy.rate_limiter {
                rate.throttle(count).await;
            }
            // Only this target's reply task waits. The common QUIC driver
            // and other targets stay independent. The enclosing select
            // still cancels the wait on timeout or control shutdown.
            let wait = (datagrams.outbound.capacity() == 0).then(std::time::Instant::now);
            if wait.is_some() {
                state
                    .metrics
                    .quic
                    .outbound_datagram_waits
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            if datagrams
                .outbound
                .send(Bytes::copy_from_slice(&buffer[..count]))
                .await
                .is_err()
            {
                break;
            }
            if let Some(start) = wait {
                let micros = start.elapsed().as_micros() as u64;
                state.metrics.h3_reply_wait_us.fetch_add(micros, Relaxed);
                state
                    .metrics
                    .h3_reply_wait_max_us
                    .fetch_max(micros, Relaxed);
            }
            activity.send_replace(());
        }
        Ok::<_, anyhow::Error>(())
    };
    let control = async {
        let frame = h3_channel::read_frame(&mut inbound, max).await?;
        anyhow::ensure!(
            frame
                .is_none_or(|frame| frame.frame_type == FrameType::CloseFlow
                    && frame.flow_id == open.flow_id),
            "unexpected native UDP control frame"
        );
        Ok::<_, anyhow::Error>(())
    };
    tokio::pin!(upload, download, control);
    let result = loop {
        tokio::select! {
            result = &mut upload => break result,
            result = &mut download => break result,
            result = &mut control => break result,
            _ = outbound.closed() => break Ok(()),
            changed = timeout(Duration::from_millis(state.config.advanced.udp_idle_timeout_ms), progress.changed()) => {
                if !matches!(changed, Ok(Ok(()))) { break Ok(()); }
            }
        }
    };
    let _ = send(
        &outbound,
        Frame::new(FrameType::CloseFlow, 0, open.flow_id, Bytes::new()),
        true,
        max,
        policy,
    )
    .await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::poll;
    use maverick_core::{frame::TargetAddr, Mode};
    use std::task::Poll;
    use tokio::time::{advance, Instant};

    #[tokio::test]
    async fn dual_port_zero_recovers_from_a_busy_udp_port() -> Result<()> {
        let mut attempts = 0;
        let (tcp, udp, selected) = bind_dual("127.0.0.1:0".parse()?, async |address| {
            attempts += 1;
            let _occupied = if attempts == 1 {
                Some(tokio::net::UdpSocket::bind(address).await?)
            } else {
                None
            };
            tokio::net::UdpSocket::bind(address).await
        })
        .await?;
        assert!(attempts >= 2);
        assert_ne!(selected.port(), 0);
        assert_eq!(tcp.local_addr()?, selected);
        assert_eq!(udp.local_addr()?, selected);
        Ok(())
    }

    #[tokio::test]
    async fn dual_port_zero_limits_reselection_to_udp_conflicts() -> Result<()> {
        use std::io::ErrorKind;
        for (kind, expected) in [(ErrorKind::AddrInUse, 4), (ErrorKind::PermissionDenied, 1)] {
            let mut attempts = 0;
            let error = bind_dual("127.0.0.1:0".parse()?, async |_| {
                attempts += 1;
                Err(kind.into())
            })
            .await
            .unwrap_err();
            assert_eq!(attempts, expected);
            assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), kind);
        }
        Ok(())
    }

    fn relay_policy() -> relay::TunnelRelayPolicy {
        relay::TunnelRelayPolicy {
            idle_timeout: Duration::from_secs(2),
            rate_limiter: None,
            padding: RuntimePadding::disabled(),
            cover_traffic: RuntimeCoverTraffic::disabled(),
            shaping_metrics: None,
        }
    }

    #[test]
    fn h3_endpoint_rejects_h2_protection_before_loading_keys() -> Result<()> {
        let secret = SecretString::generate();
        let config = ServerConfig::from_yaml_str(&format!(
            "version: 1\nlisten: '127.0.0.1:0'\ntls:\n  cert_path: unavailable-cert.pem\n  key_path: unavailable-key.pem\nmaverick:\n  tunnel_path: /protected\nusers:\n  - id: test-user\n    secret: '{}'\nfallback:\n  type: static\n  static_dir: public\nadvanced:\n  end_to_end: true\n",
            secret.expose_secret(),
        ))?;
        let error = match Server::new(config) {
            Ok(_) => anyhow::bail!("H3 endpoint accepted H2 protection"),
            Err(error) => error,
        };
        assert_eq!(
            error.to_string(),
            "end-to-end protection requires the H2 transport"
        );
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn transport_loss_releases_silent_target_after_fin_or_blocked_upload() -> Result<()> {
        for upload_finished in [true, false] {
            let (channel, transport) = h3_channel::channel();
            let (target, mut peer) = tokio::io::duplex(1);
            let mut relay = Box::pin(relay_tcp(
                tokio::io::split(target),
                channel,
                relay::TcpFlow {
                    id: 1,
                    initial_data: Bytes::new(),
                },
                65_536,
                relay_policy(),
            ));
            let frame = if upload_finished {
                Frame::new(FrameType::TcpFin, 0, 1, Bytes::new())
            } else {
                Frame::new(
                    FrameType::TcpData,
                    0,
                    1,
                    Bytes::from_static(b"blocked upload"),
                )
            };
            transport
                .inbound
                .try_send(Ok(Some(frame)))
                .map_err(|_| anyhow::anyhow!("cannot queue test upload"))?;
            let started = Instant::now();
            assert!(poll!(relay.as_mut()).is_pending());
            let mut first = [0];
            match poll!(Box::pin(peer.read(&mut first)).as_mut()) {
                Poll::Ready(result) => {
                    assert_eq!(result?, if upload_finished { 0 } else { 1 });
                    if !upload_finished {
                        assert_eq!(&first, b"b");
                    }
                }
                Poll::Pending => anyhow::bail!("upload did not reach the target"),
            }
            // In the data case the next byte fills the one-byte target buffer,
            // leaving the rest of the upload blocked while its read stays silent.
            assert!(poll!(relay.as_mut()).is_pending());
            drop(transport.outbound);
            match poll!(relay.as_mut()) {
                Poll::Ready(result) => {
                    assert!(
                        result.is_err(),
                        "transport loss completed as a graceful relay"
                    );
                }
                Poll::Pending => anyhow::bail!(
                    "transport loss retained a silent target (upload_finished={upload_finished})"
                ),
            }
            assert_eq!(
                Instant::now(),
                started,
                "cancellation waited for idle expiry"
            );
            assert!(transport.inbound.is_closed());
            match poll!(Box::pin(peer.write_all(b"late target response")).as_mut()) {
                Poll::Ready(result) => {
                    assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
                }
                Poll::Pending => anyhow::bail!("cancelled relay retained its target reader"),
            }
        }
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn cancelled_paced_response_releases_relay_without_refunding_bytes() -> Result<()> {
        for cancel in [false, true] {
            let (channel, mut transport) = h3_channel::channel();
            let (target, mut peer) = tokio::io::duplex(8);
            let rate = Arc::new(relay::RateLimiter::new(10));
            let mut policy = relay_policy();
            policy.rate_limiter = Some(rate.clone());
            let mut relay = Box::pin(relay_tcp(
                tokio::io::split(target),
                channel,
                relay::TcpFlow {
                    id: 1,
                    initial_data: Bytes::new(),
                },
                65_536,
                policy,
            ));
            transport
                .inbound
                .try_send(Ok(Some(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()))))
                .map_err(|_| anyhow::anyhow!("cannot queue upload FIN"))?;
            let start = Instant::now();
            assert!(poll!(relay.as_mut()).is_pending());
            assert_eq!(peer.read(&mut [0]).await?, 0);
            peer.write_all(b"response").await?;
            peer.shutdown().await?;
            assert!(poll!(relay.as_mut()).is_pending());
            advance(Duration::from_millis(100)).await;
            assert!(poll!(relay.as_mut()).is_pending());
            assert!(transport.outbound.is_empty());

            if cancel {
                transport.outbound.close();
                assert!(matches!(poll!(relay.as_mut()), Poll::Ready(Err(_))));
                assert!(transport.inbound.is_closed());
            } else {
                advance(Duration::from_millis(700)).await;
                assert!(poll!(relay.as_mut()).is_pending());
                let (data, end) = transport.outbound.try_recv()?;
                assert!(!end);
                assert_eq!(data.decode(65_536)?.payload.as_ref(), b"response");
                relay.await?;
                let (fin, end) = transport.outbound.try_recv()?;
                assert!(end);
                assert_eq!(fin.decode(65_536)?.frame_type, FrameType::TcpFin);
            }
            // The next byte still follows the original eight-byte reservation.
            rate.throttle(1).await;
            assert_eq!(start.elapsed(), Duration::from_millis(900));
        }
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn only_full_followup_responses_after_upload_fin_select_the_shared_timer() -> Result<()> {
        const BLOCK: usize = 16 * 1024;
        for (finish, size, selected) in [(false, BLOCK, 0), (true, BLOCK - 1, 0), (true, BLOCK, 1)]
        {
            let timer = Arc::new(crate::response_timer::ResponseTimer::default());
            let rate =
                Arc::new(relay::RateLimiter::new(20 << 20).with_response_timer(Some(&timer)));
            let (channel, mut transport) = h3_channel::channel();
            let (target, mut peer) = tokio::io::duplex(BLOCK);
            let mut policy = relay_policy();
            policy.rate_limiter = Some(rate.clone());
            let mut task = Box::pin(relay_tcp(
                tokio::io::split(target),
                channel,
                relay::TcpFlow {
                    id: 1,
                    initial_data: Bytes::new(),
                },
                65_536,
                policy,
            ));
            if finish {
                transport
                    .inbound
                    .try_send(Ok(Some(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()))))
                    .map_err(|_| anyhow::anyhow!("cannot queue upload FIN"))?;
                assert!(poll!(task.as_mut()).is_pending());
                assert_eq!(peer.read(&mut [0]).await?, 0);
            }
            peer.write_all(&[1; BLOCK]).await?;
            assert!(poll!(task.as_mut()).is_pending());
            assert_eq!(
                rate.notice_state(),
                (1, 0, Instant::now() + rate.delay_for(BLOCK))
            );
            advance(Duration::from_millis(2)).await;
            assert!(poll!(task.as_mut()).is_pending());
            let (first, end) = transport.outbound.try_recv()?;
            assert!(!end);
            assert_eq!(first.decode(65_536)?.payload.as_ref(), &[1; BLOCK]);

            let at = Instant::now() + rate.delay_for(size);
            peer.write_all(&vec![2; size]).await?;
            assert!(poll!(task.as_mut()).is_pending());
            assert_eq!(rate.notice_state(), (1, selected, at));
            assert!(transport.outbound.is_empty());
            transport.outbound.close();
            assert!(matches!(poll!(task.as_mut()), Poll::Ready(Err(_))));
            assert_eq!(rate.notice_state(), (0, selected, at));
            let mut ordinary = Box::pin(rate.throttle(BLOCK));
            assert!(poll!(ordinary.as_mut()).is_pending());
            assert_eq!(
                rate.notice_state(),
                (1, selected, at + rate.delay_for(BLOCK))
            );
            ordinary.await;
            assert!(Instant::now() >= at + rate.delay_for(BLOCK));
        }
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn paced_upload_after_response_fin_preserves_only_complete_requests() -> Result<()> {
        for complete in [true, false] {
            let (channel, mut transport) = h3_channel::channel();
            let (target, mut peer) = tokio::io::duplex(1);
            let rate = Arc::new(relay::RateLimiter::new(1));
            let mut policy = relay_policy();
            policy.rate_limiter = Some(rate.clone());
            let mut relay = Box::pin(relay_tcp(
                tokio::io::split(target),
                channel,
                relay::TcpFlow {
                    id: 1,
                    initial_data: Bytes::new(),
                },
                65_536,
                policy,
            ));
            peer.shutdown().await?;
            assert!(poll!(relay.as_mut()).is_pending());
            let (fin, end) = transport.outbound.try_recv()?;
            assert!(end);
            assert_eq!(fin.decode(65_536)?.frame_type, FrameType::TcpFin);
            transport.outbound.close();

            let start = Instant::now();
            let data = Frame::new(FrameType::TcpData, 0, 1, Bytes::from_static(b"x"));
            transport
                .inbound
                .try_send(Ok(Some(data)))
                .map_err(|_| anyhow::anyhow!("cannot queue paced upload"))?;
            assert!(poll!(relay.as_mut()).is_pending());
            assert_eq!(transport.inbound.capacity(), 1);
            if complete {
                transport
                    .inbound
                    .try_send(Ok(Some(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()))))
                    .map_err(|_| anyhow::anyhow!("cannot queue upload FIN"))?;
            }
            advance(Duration::from_millis(100)).await;
            assert!(poll!(relay.as_mut()).is_pending());
            assert!(poll!(Box::pin(peer.read_u8()).as_mut()).is_pending());
            drop(transport);

            if complete {
                assert!(poll!(relay.as_mut()).is_pending());
                advance(Duration::from_millis(900)).await;
                relay.await?;
                assert_eq!(peer.read_u8().await?, b'x');
                assert_eq!(start.elapsed(), Duration::from_secs(1));
            } else {
                assert!(
                    matches!(poll!(relay.as_mut()), Poll::Ready(Err(_))),
                    "cancelled upload waited for its rate reservation"
                );
                assert_eq!(start.elapsed(), Duration::from_millis(100));
            }
            assert_eq!(peer.read(&mut [0]).await?, 0);
            // Both paths must leave the original one-byte reservation intact.
            rate.throttle(1).await;
            assert_eq!(start.elapsed(), Duration::from_secs(2));
        }
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn full_terminals_release_both_h3_directions_without_target_eof() -> Result<()> {
        for kind in [FrameType::CloseFlow, FrameType::Error, FrameType::TcpReset] {
            let (channel, mut transport) = h3_channel::channel();
            let (target, mut peer) = tokio::io::duplex(8);
            transport
                .inbound
                .try_send(Ok(Some(Frame::new(kind, 0, 1, Bytes::new()))))
                .map_err(|_| anyhow::anyhow!("cannot queue terminal request"))?;
            let result = timeout(
                Duration::from_millis(10),
                relay_tcp(
                    tokio::io::split(target),
                    channel,
                    relay::TcpFlow {
                        id: 1,
                        initial_data: Bytes::new(),
                    },
                    65_536,
                    relay_policy(),
                ),
            )
            .await
            .context("full terminal retained a silent target")?;
            if kind == FrameType::CloseFlow {
                result?;
                let (reply, end) = transport.outbound.try_recv()?;
                assert!(end);
                assert_eq!(reply.decode(65_536)?.frame_type, FrameType::CloseFlow);
            } else {
                assert!(result.is_err());
            }
            assert!(transport.outbound.is_closed() && transport.outbound.is_empty());
            assert!(transport.inbound.is_closed());
            assert_eq!(peer.read(&mut [0]).await?, 0);
            assert!(peer.write_all(b"late").await.is_err());
        }
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn h3_full_close_releases_a_blocked_download_reservation() -> Result<()> {
        let (channel, mut transport) = h3_channel::channel();
        let (target, mut peer) = tokio::io::duplex(1);
        let mut relay = Box::pin(relay_tcp(
            tokio::io::split(target),
            channel,
            relay::TcpFlow {
                id: 1,
                initial_data: Bytes::new(),
            },
            65_536,
            relay_policy(),
        ));
        let limit = Duration::from_millis(10);
        // One queued message, one blocked sender, and one byte still at
        // the target. The third write proves the relay read the second.
        peer.write_all(b"a").await?;
        assert!(poll!(relay.as_mut()).is_pending());
        assert_eq!(transport.outbound.len(), 1);
        timeout(limit, peer.write_all(b"b")).await??;
        assert!(poll!(relay.as_mut()).is_pending());
        timeout(limit, peer.write_all(b"c")).await??;
        transport
            .inbound
            .try_send(Ok(Some(Frame::new(
                FrameType::CloseFlow,
                0,
                1,
                Bytes::new(),
            ))))
            .map_err(|_| anyhow::anyhow!("cannot queue full close"))?;
        assert!(poll!(relay.as_mut()).is_pending());
        assert_eq!(timeout(limit, peer.read(&mut [0])).await??, 0);
        let (first, end) = transport.outbound.try_recv()?;
        assert!(!end);
        assert_eq!(first.decode(65_536)?.payload.as_ref(), b"a");
        timeout(limit, relay)
            .await
            .context("blocked data retained the next slot")??;
        let (close, end) = transport.outbound.try_recv()?;
        assert!(end);
        assert_eq!(close.decode(65_536)?.frame_type, FrameType::CloseFlow);
        assert!(transport.outbound.is_closed() && transport.outbound.is_empty());
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn target_fin_preserves_upload_after_response_channel_closes() -> Result<()> {
        let (channel, mut transport) = h3_channel::channel();
        let (target, mut peer) = tokio::io::duplex(16);
        let mut relay = Box::pin(relay_tcp(
            tokio::io::split(target),
            channel,
            relay::TcpFlow {
                id: 1,
                initial_data: Bytes::new(),
            },
            65_536,
            relay_policy(),
        ));
        peer.shutdown().await?;
        assert!(poll!(relay.as_mut()).is_pending());
        assert!(transport.datagrams.outbound.is_closed());
        assert!(transport.datagrams.inbound.is_closed());
        let (fin, ended) = transport.outbound.try_recv()?;
        assert_eq!(fin.decode(65_536)?.frame_type, FrameType::TcpFin);
        assert!(ended);
        // The driver closes this receiver after sending the response FIN.
        // The target's read direction must still accept the client's upload.
        transport.outbound.close();
        let payload = b"late upload";
        transport
            .inbound
            .try_send(Ok(Some(Frame::new(
                FrameType::TcpData,
                0,
                1,
                Bytes::from_static(payload),
            ))))
            .map_err(|_| anyhow::anyhow!("cannot queue upload after target FIN"))?;
        assert!(poll!(relay.as_mut()).is_pending());
        let mut received = [0; 11];
        match poll!(Box::pin(peer.read_exact(&mut received)).as_mut()) {
            Poll::Ready(result) => {
                result?;
            }
            Poll::Pending => anyhow::bail!("target FIN prevented continued upload"),
        }
        assert_eq!(&received, payload);
        transport
            .inbound
            .try_send(Ok(Some(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()))))
            .map_err(|_| anyhow::anyhow!("cannot queue final upload FIN"))?;
        match poll!(relay.as_mut()) {
            Poll::Ready(result) => result?,
            Poll::Pending => {
                anyhow::bail!("relay did not complete after both TCP directions ended")
            }
        }
        let mut byte = [0];
        match poll!(Box::pin(peer.read(&mut byte)).as_mut()) {
            Poll::Ready(result) => assert_eq!(result?, 0),
            Poll::Pending => anyhow::bail!("final upload FIN did not reach target"),
        }
        assert!(transport.inbound.is_closed());
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn blocked_upload_after_response_fin_requires_a_queued_terminal_on_transport_loss(
    ) -> Result<()> {
        for (next, keep_upload) in [
            (Some(FrameType::TcpFin), false),
            (Some(FrameType::CloseFlow), false),
            (Some(FrameType::TcpData), true),
            (Some(FrameType::TcpData), false),
            (None, false),
        ] {
            let (channel, mut transport) = h3_channel::channel();
            let (target, mut peer) = tokio::io::duplex(1);
            let mut relay = Box::pin(relay_tcp(
                tokio::io::split(target),
                channel,
                relay::TcpFlow {
                    id: 1,
                    initial_data: Bytes::new(),
                },
                65_536,
                relay_policy(),
            ));
            let started = Instant::now();
            peer.shutdown().await?;
            assert!(poll!(relay.as_mut()).is_pending());
            let (fin, end) = transport.outbound.try_recv()?;
            assert!(end);
            assert_eq!(fin.decode(65_536)?.frame_type, FrameType::TcpFin);
            transport.outbound.close();

            let queue = |kind, payload| {
                transport
                    .inbound
                    .try_send(Ok(Some(Frame::new(
                        kind,
                        0,
                        1,
                        Bytes::from_static(payload),
                    ))))
                    .map_err(|_| anyhow::anyhow!("cannot queue test upload"))
            };
            queue(FrameType::TcpData, b"abc")?;
            assert!(poll!(relay.as_mut()).is_pending());
            assert_eq!(peer.read_u8().await?, b'a');
            // The second byte fills the target buffer. Its last byte cannot
            // make progress until the target resumes reading.
            assert!(poll!(relay.as_mut()).is_pending());
            if let Some(kind) = next {
                queue(
                    kind,
                    if kind == FrameType::TcpData {
                        b"d"
                    } else {
                        b""
                    },
                )?;
            }
            transport.datagrams.available.send_replace(Some(1200));
            assert!(poll!(relay.as_mut()).is_pending());
            let sender = keep_upload.then(|| transport.inbound.clone());
            drop(transport);

            if let Some(sender) = sender {
                // A separate upload sender can still complete the request.
                assert!(poll!(relay.as_mut()).is_pending());
                assert_eq!(peer.read_u8().await?, b'b');
                assert!(poll!(relay.as_mut()).is_pending());
                sender
                    .try_send(Ok(Some(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()))))
                    .map_err(|_| anyhow::anyhow!("cannot finish test upload"))?;
                drop(sender);
                assert_eq!(peer.read_u8().await?, b'c');
                relay.await?;
                assert_eq!(peer.read_u8().await?, b'd');
            } else if matches!(next, Some(FrameType::TcpFin | FrameType::CloseFlow)) {
                assert!(poll!(relay.as_mut()).is_pending());
                assert_eq!(peer.read_u8().await?, b'b');
                relay.await?;
                assert_eq!(peer.read_u8().await?, b'c');
            } else {
                assert!(
                    matches!(poll!(relay.as_mut()), Poll::Ready(Err(_))),
                    "lost request retained a blocked target with queued {next:?}"
                );
                assert_eq!(peer.read_u8().await?, b'b');
            }
            assert_eq!(peer.read(&mut [0]).await?, 0);
            assert_eq!(Instant::now(), started);
        }
        Ok(())
    }

    #[test]
    fn pending_target_resolution_releases_flow_when_transport_closes() -> Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()?
            .block_on(async {
                // Hold this private runtime's only blocking worker so the real
                // localhost resolver stays pending without network manipulation.
                // Dropping release also unblocks it if an assertion fails.
                let (release, released) = std::sync::mpsc::channel::<()>();
                let (entered, blocked) = oneshot::channel();
                let worker = tokio::task::spawn_blocking(move || {
                    let _ = entered.send(());
                    let _ = released.recv();
                });
                blocked.await?;

                let secret = SecretString::generate();
                let config = ServerConfig::from_yaml_str(&format!(
                    "version: 1\nlisten: '127.0.0.1:0'\ntls:\n  cert_path: cert.pem\n  key_path: key.pem\nmaverick:\n  tunnel_path: /pending-target\nusers:\n  - id: pending-target-user\n    secret: '{}'\n    max_concurrent_flows: 1\nfallback:\n  type: static\n  static_dir: public\nadvanced:\n  quiche_h3: true\n  egress:\n    allow_loopback: true\n",
                    secret.expose_secret(),
                ))?;
                let server = Server::new(config)?;
                let user = server
                    .state
                    .policies
                    .for_user("pending-target-user")
                    .context("missing test user policy")?;
                let metrics = &server.state.metrics;
                let target = TcpListener::bind("127.0.0.1:0").await?;
                let address = target.local_addr()?;
                let mut binding_bytes = [0; 32];
                boring::rand::rand_bytes(&mut binding_bytes)?;
                let binding = TlsChannelBinding::new(binding_bytes);
                let hello = ClientHello::try_new_with_channel_binding(
                    "pending-target-user",
                    &secret,
                    "/pending-target",
                    Mode::Stable,
                    FEATURE_TLS_CHANNEL_BINDING,
                    Some(binding),
                )?;
                let (channel, mut transport) = h3_channel::channel();
                let mut serving = Box::pin(server.serve(
                    channel,
                    address,
                    "/pending-target",
                    binding,
                ));
                transport
                    .inbound
                    .try_send(Ok(Some(Frame::new(
                        FrameType::ClientHello,
                        0,
                        0,
                        hello.encode(),
                    ))))
                    .map_err(|_| anyhow::anyhow!("cannot queue test ClientHello"))?;
                assert!(poll!(serving.as_mut()).is_pending());
                let (hello, ended) = transport.outbound.try_recv()?;
                assert_eq!(hello.decode(65_536)?.frame_type, FrameType::ServerHello);
                assert!(!ended);

                let open = OpenTcpPayload::new(
                    TargetAddr::Domain("localhost".into()),
                    address.port(),
                );
                transport
                    .inbound
                    .try_send(Ok(Some(Frame::new(FrameType::OpenTcp, 0, 1, open.encode()?))))
                    .map_err(|_| anyhow::anyhow!("cannot queue test OpenTcp"))?;
                assert!(poll!(serving.as_mut()).is_pending());
                assert_eq!(metrics.active_flows.load(Ordering::Relaxed), 1);
                assert_eq!(user.flow_limit.available_permits(), 0);
                assert_eq!(metrics.target_open_sinks().resolution_latency.snapshot().count, 0);

                // Upload FIN does not mean the response transport disappeared.
                transport
                    .inbound
                    .try_send(Ok(Some(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()))))
                    .map_err(|_| anyhow::anyhow!("cannot queue test TCP FIN"))?;
                assert!(poll!(serving.as_mut()).is_pending());
                assert_eq!(metrics.active_flows.load(Ordering::Relaxed), 1);

                drop(transport.outbound);
                match poll!(serving.as_mut()) {
                    Poll::Ready(result) => result?,
                    Poll::Pending => anyhow::bail!(
                        "disconnected H3 transport retained the pending target and flow slot"
                    ),
                }
                assert_eq!(metrics.active_flows.load(Ordering::Relaxed), 0);
                assert_eq!(metrics.active_connections.load(Ordering::Relaxed), 0);
                assert_eq!(user.flow_limit.available_permits(), 1);
                assert_eq!(metrics.target_open_sinks().resolution_latency.snapshot().count, 0);

                let reused = try_user_flow_permit(&server.state, &user)
                    .context("cancelled target retained the only user flow slot")?;
                drop(reused);
                release.send(())?;
                worker.await?;
                assert!(poll!(Box::pin(target.accept()).as_mut()).is_pending());
                Ok(())
            })
    }

    #[tokio::test(start_paused = true)]
    async fn target_write_progress_outlives_idle_timeout() -> Result<()> {
        let (channel, mut transport) = h3_channel::channel();
        let (target, mut peer) = tokio::io::duplex(1);
        let task = tokio::spawn(relay_tcp(
            tokio::io::split(target),
            channel,
            relay::TcpFlow {
                id: 1,
                initial_data: Bytes::new(),
            },
            65_536,
            relay_policy(),
        ));
        let payload = b"progress";
        transport
            .inbound
            .send(Ok(Some(Frame::new(
                FrameType::TcpData,
                0,
                1,
                Bytes::from_static(payload),
            ))))
            .await?;
        let started = Instant::now();
        for (index, expected) in payload.iter().enumerate() {
            let mut byte = [0];
            peer.read_exact(&mut byte)
                .await
                .context("target stopped while partial writes were advancing")?;
            assert_eq!(byte[0], *expected);
            if index + 1 < payload.len() {
                tokio::task::yield_now().await;
                advance(Duration::from_millis(500)).await;
            }
        }
        assert!(started.elapsed() > relay_policy().idle_timeout);
        transport
            .inbound
            .send(Ok(Some(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()))))
            .await?;
        peer.shutdown().await?;
        task.await??;
        let (fin, ended) = transport
            .outbound
            .recv()
            .await
            .context("missing target FIN")?;
        assert_eq!(fin.decode(65_536)?.frame_type, FrameType::TcpFin);
        assert!(ended);
        assert!(transport.outbound.recv().await.is_none());
        assert!(transport.inbound.is_closed());
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn target_write_stall_times_out_after_progress() -> Result<()> {
        let (channel, mut transport) = h3_channel::channel();
        let (target, mut peer) = tokio::io::duplex(1);
        let task = tokio::spawn(relay_tcp(
            tokio::io::split(target),
            channel,
            relay::TcpFlow {
                id: 1,
                initial_data: Bytes::new(),
            },
            65_536,
            relay_policy(),
        ));
        transport
            .inbound
            .send(Ok(Some(Frame::new(
                FrameType::TcpData,
                0,
                1,
                Bytes::from_static(b"progress then stop"),
            ))))
            .await?;
        let mut byte = [0];
        peer.read_exact(&mut byte).await?;
        assert_eq!(byte[0], b'p');
        tokio::task::yield_now().await;
        advance(Duration::from_secs(1)).await;
        peer.read_exact(&mut byte).await?;
        assert_eq!(byte[0], b'r');
        tokio::task::yield_now().await;
        // A partial write at t=1 must move the deadline past the original t=2.
        advance(Duration::from_millis(1500)).await;
        tokio::task::yield_now().await;
        assert!(
            !task.is_finished(),
            "target write expired before one idle window without progress"
        );
        advance(Duration::from_secs(1)).await;
        let error = task.await?.expect_err("stalled target write must time out");
        assert!(
            error.to_string().contains("target relay write timed out")
                || error.to_string().contains("H3 relay idle timeout")
        );
        assert!(transport.inbound.is_closed());
        assert!(transport.outbound.recv().await.is_none());
        Ok(())
    }
}
