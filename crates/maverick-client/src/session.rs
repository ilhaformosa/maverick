use std::sync::Arc;

use anyhow::{bail, Context, Result};
use bytes::Bytes;
use maverick_core::frame::{ErrorCode, Frame, FrameType, OpenTcpPayload};
use maverick_core::grpc::{TcpWriteBatch, H2_REQUEST_READ};
use maverick_core::padding::RuntimeBatcher;
use maverick_core::relay_activity::RelayActivity;
use maverick_core::ClientConfig;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::OwnedSemaphorePermit;
use tokio::time::{timeout, Duration};

use crate::diagnostics::{LocalTcpRequest, Observations, OpenFailure, TcpIdleTimeout};
use crate::socks5;
use crate::tunnel::ClientTunnel;
use crate::ClientTunnelPool;

const FLOW_ID: u64 = 1;

pub async fn handle_socks_connection(
    local: TcpStream,
    config: Arc<ClientConfig>,
    flow_permit: OwnedSemaphorePermit,
) -> Result<()> {
    crate::reject_retired_v1_h3(&config)?;
    let tunnel_pool = Arc::new(ClientTunnelPool::new(config));
    let result =
        handle_socks_connection_with_pool(local, Arc::clone(&tunnel_pool), flow_permit).await;
    tunnel_pool.shutdown();
    result
}

pub(crate) async fn handle_socks_connection_with_pool(
    mut local: TcpStream,
    tunnel_pool: Arc<ClientTunnelPool>,
    flow_permit: OwnedSemaphorePermit,
) -> Result<()> {
    crate::reject_retired_v1_h3(tunnel_pool.config())?;
    let read_timeout = Duration::from_millis(tunnel_pool.config().advanced.connect_timeout_ms);
    let mut method_selected = false;
    let handshake = async {
        socks5::negotiate_method(&mut local).await?;
        method_selected = true;
        socks5::read_command(&mut local).await
    };
    let request = match timeout(read_timeout, handshake).await {
        Ok(Ok(req)) => req,
        Ok(Err(err)) => {
            tunnel_pool
                .stats
                .local_failure(crate::diagnostics::LocalFailure::SocksRequest);
            // The parser owns method and request rejections. Appending a
            // target refusal would report a connection we never attempted.
            return Err(err);
        }
        Err(_) => {
            tunnel_pool.stats.handshake_timeout(ConnectReply::Socks5);
            if method_selected {
                let _ = socks5::write_reply(&mut local, 0x01).await;
            } else {
                let _ = local.write_all(&[5, 0xff]).await;
            }
            bail!("SOCKS request timed out");
        }
    };
    if request.command == socks5::SocksCommand::UdpAssociate {
        let control_peer = local.peer_addr().ok();
        return socks5::serve_udp_associate_with_pool(
            local,
            tunnel_pool,
            flow_permit,
            control_peer,
        )
        .await;
    }

    handle_local_connect(
        local,
        tunnel_pool,
        request.target,
        request.port,
        ConnectReply::Socks5,
        Bytes::new(),
        flow_permit,
    )
    .await
}

#[derive(Clone, Copy)]
pub(crate) enum ConnectReply {
    Socks5,
    HttpConnect,
}

// A listener task can be stopped during either opening or the local
// success write. Once a relay starts, its own guard records the ending.
struct PendingConnect<'a> {
    stats: &'a Observations,
    request: Option<LocalTcpRequest>,
}

impl PendingConnect<'_> {
    async fn acknowledge(
        mut self,
        local: &mut TcpStream,
        reply: &ConnectReply,
    ) -> Result<Option<LocalTcpRequest>> {
        let result = write_connect_success(local, reply).await;
        let request = self.request.take();
        if let (Err(_), Some(request)) = (&result, request) {
            self.stats.local_write_failed(request);
        }
        result.map(|()| request)
    }
}

impl Drop for PendingConnect<'_> {
    fn drop(&mut self) {
        if let Some(request) = self.request {
            self.stats.setup_cancelled(request);
        }
    }
}

pub(crate) async fn handle_local_connect(
    mut local: TcpStream,
    tunnel_pool: Arc<ClientTunnelPool>,
    target: maverick_core::frame::TargetAddr,
    port: u16,
    reply: ConnectReply,
    initial_data: Bytes,
    _flow_permit: OwnedSemaphorePermit,
) -> Result<()> {
    crate::reject_retired_v1_h3(tunnel_pool.config())?;
    let (opened, pending, trace) =
        open_tcp_from(&tunnel_pool, target, port, Some((reply, &local))).await;
    let tunnel = match opened {
        Ok(tunnel) => tunnel,
        Err(err) if err.downcast_ref::<OpenFailure>() == Some(&OpenFailure::Closed) => {
            // The application socket itself failed. There is no refusal to send.
            return Err(err);
        }
        Err(err) => {
            let response =
                write_connect_failure(&mut local, &reply, OpenFailure::classify(&err)).await;
            trace.stage(if response.is_ok() {
                "local_refusal"
            } else {
                "local_write_error"
            });
            return Err(err);
        }
    };
    let response = pending.acknowledge(&mut local, &reply).await;
    trace.stage(if response.is_ok() {
        "local_success"
    } else {
        "local_write_error"
    });
    let request = response?;
    let _ = relay_observed(
        &tunnel_pool.stats,
        local,
        tunnel,
        Duration::from_secs(tunnel_pool.config().advanced.idle_timeout_secs),
        request,
        initial_data,
    )
    .await?;
    Ok(())
}

pub(crate) async fn open_tcp_tunnel(
    tunnel_pool: &ClientTunnelPool,
    target: maverick_core::frame::TargetAddr,
    port: u16,
) -> Result<ClientTunnel> {
    // Direct SDK and packet connectors have no local proxy listener.
    crate::reject_retired_v1_h3(tunnel_pool.config())?;
    open_tcp_from(tunnel_pool, target, port, None).await.0
}

// A readable socket may hold eager application bytes or a legitimate
// half-close. Only a confirmed socket error can cancel a pending open.
async fn local_socket_error(local: &TcpStream) -> Option<std::io::Error> {
    let ready = local.ready(tokio::io::Interest::ERROR).await.ok()?;
    if !ready.is_error() {
        return None;
    }
    local.take_error().ok().flatten()
}

async fn open_tcp_from<'a>(
    tunnel_pool: &'a ClientTunnelPool,
    target: maverick_core::frame::TargetAddr,
    port: u16,
    listener: Option<(ConnectReply, &TcpStream)>,
) -> (
    Result<ClientTunnel>,
    PendingConnect<'a>,
    crate::diagnostics::TcpSetupTrace,
) {
    let started = tokio::time::Instant::now();
    let deadline = tunnel_pool.setup_deadline();
    let mut pending = PendingConnect {
        stats: &tunnel_pool.stats,
        request: tunnel_pool
            .stats
            .tcp_requested(listener.map(|(reply, _)| reply)),
    };
    let mut trace = crate::diagnostics::TcpSetupTrace::automatic(
        pending.request,
        started,
        tunnel_pool.config().advanced.auto_h3,
    );
    let opening = async {
        let tunnel = tunnel_pool.open_until(deadline, &mut trace).await?;
        trace.stage("target_admission");
        open_tcp_on_tunnel(tunnel, target, port, deadline).await
    };
    let result = if let Some((_, local)) = listener {
        // A false readiness indication disables only that branch. Continue
        // the same open under its original deadline without polling in a loop.
        tokio::select! {
            biased;
            Some(_) = local_socket_error(local) => Err(OpenFailure::Closed.into()),
            result = opening => result,
        }
    } else {
        opening.await
    };
    if let Some(request) = &mut pending.request {
        request.path = trace.path;
    }
    let elapsed = started.elapsed();
    trace.stage(match &result {
        Ok(tunnel) => tunnel.carrier().as_str(),
        Err(error) => OpenFailure::classify(error).as_str(),
    });
    tunnel_pool.stats.tcp(
        result.as_ref().map(ClientTunnel::carrier),
        elapsed,
        pending.request,
    );
    if result.is_err() {
        // The open failure is already final, including if the local refusal fails.
        pending.request = None;
    }
    (result, pending, trace)
}

pub(crate) async fn open_tcp_on_tunnel(
    tunnel: ClientTunnel,
    target: maverick_core::frame::TargetAddr,
    port: u16,
    deadline: tokio::time::Instant,
) -> Result<ClientTunnel> {
    tokio::time::timeout_at(deadline, admit_target(tunnel, target, port))
        .await
        .context(OpenFailure::TargetTimeout)?
}

async fn admit_target(
    mut tunnel: ClientTunnel,
    target: maverick_core::frame::TargetAddr,
    port: u16,
) -> Result<ClientTunnel> {
    let open = OpenTcpPayload::new(target, port);
    tunnel
        .send_frame(
            Frame::new(FrameType::OpenTcp, 0, FLOW_ID, open.encode()?),
            false,
        )
        .await?;

    match tunnel.read_next_frame().await? {
        Some(frame) if frame.frame_type == FrameType::WindowUpdate && frame.flow_id == FLOW_ID => {
            Ok(tunnel)
        }
        Some(frame) if frame.frame_type == FrameType::Error => {
            let failure = OpenFailure::remote(&frame.payload);
            tunnel.finish_response().await?;
            Err(failure.into())
        }
        Some(frame) if frame.frame_type == FrameType::CloseFlow => {
            tunnel.finish_response().await?;
            Err(OpenFailure::TargetConnect.into())
        }
        Some(frame) if frame.frame_type == FrameType::TcpReset => {
            Err(OpenFailure::TargetConnect.into())
        }
        Some(_) => Err(OpenFailure::Protocol.into()),
        None => {
            Err(anyhow::Error::new(OpenFailure::Network)
                .context("server closed before flow opened"))
        }
    }
}

async fn write_connect_success(local: &mut TcpStream, reply: &ConnectReply) -> Result<()> {
    match reply {
        ConnectReply::Socks5 => socks5::write_success(local).await,
        ConnectReply::HttpConnect => {
            local
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await?;
            local.flush().await?;
            Ok(())
        }
    }
}

async fn write_connect_failure(
    local: &mut TcpStream,
    reply: &ConnectReply,
    failure: OpenFailure,
) -> Result<()> {
    match reply {
        // A general proxy failure does not establish a target TCP refusal.
        ConnectReply::Socks5 => socks5::write_reply(local, 0x01).await,
        ConnectReply::HttpConnect => {
            let status: &[u8] = match failure {
                OpenFailure::TargetTimeout
                | OpenFailure::ProxyTimeout
                | OpenFailure::HandshakeTimeout => b"HTTP/1.1 504 Gateway Timeout\r\n",
                OpenFailure::RemoteCapacity | OpenFailure::LocalCapacity => {
                    b"HTTP/1.1 503 Service Unavailable\r\n"
                }
                _ => b"HTTP/1.1 502 Bad Gateway\r\n",
            };
            local.write_all(status).await?;
            local.write_all(b"content-length: 0\r\n\r\n").await?;
            local.flush().await?;
            Ok(())
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RelayClose {
    Graceful,
    Reset,
}

pub(crate) async fn relay_observed<S>(
    stats: &Arc<Observations>,
    local: S,
    mut tunnel: ClientTunnel,
    idle_timeout: Duration,
    request: Option<LocalTcpRequest>,
    initial_data: Bytes,
) -> Result<RelayClose>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut relay = stats.observe_reply(local, request);
    let result = async {
        // An HTTP CONNECT read can include the first application bytes.
        // They are part of the relay even if this first send fails.
        if !initial_data.is_empty() {
            let frame = Frame::new(FrameType::TcpData, 0, FLOW_ID, initial_data);
            let websocket = matches!(tunnel, ClientTunnel::CloudflareWs(_));
            let send = tunnel.send_frame(frame, false);
            if websocket {
                timeout(idle_timeout, send)
                    .await
                    .context("WebSocket relay write timed out")??;
            } else {
                send.await?;
            }
        }
        relay_stream_and_tunnel(&mut relay, tunnel, idle_timeout).await
    }
    .await;
    relay.finish(&result);
    if result
        .as_ref()
        .is_err_and(|error| error.is::<TcpIdleTimeout>())
    {
        tracing::debug!(target: "maverick::tcp_open", "TCP stage=relay_ended reason=idle_timeout");
    }
    result
}

pub(crate) async fn relay_stream_and_tunnel<S>(
    local: S,
    tunnel: ClientTunnel,
    idle_timeout: Duration,
) -> Result<RelayClose>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let tunnel = match tunnel {
        ClientTunnel::H2(mut tunnel) => return relay_h2(local, &mut tunnel, idle_timeout).await,
        #[cfg(feature = "experimental-h3")]
        ClientTunnel::H3(tunnel) => return tunnel.relay(local, idle_timeout).await,
        other => other,
    };
    let mut tunnel = tunnel;
    let (mut local_read, mut local_write) = tokio::io::split(local);
    let mut local_buf = vec![0u8; 16 * 1024];
    let mut local_eof = false;
    let mut remote_eof = false;

    loop {
        if local_eof && remote_eof {
            break;
        }

        tokio::select! {
            _ = tokio::time::sleep(idle_timeout) => {
                return Err(TcpIdleTimeout.into());
            }
            local_read_result = local_read.read(&mut local_buf), if !local_eof => {
                let n = local_read_result?;
                local_eof = n == 0;
                let frame = if local_eof {
                    Frame::new(FrameType::TcpFin, 0, FLOW_ID, Bytes::new())
                } else {
                    Frame::new(FrameType::TcpData, 0, FLOW_ID, Bytes::copy_from_slice(&local_buf[..n]))
                };
                timeout(idle_timeout, tunnel.send_frame(frame, local_eof))
                    .await
                    .context("WebSocket relay write timed out")??;
            }
            remote_frame = tunnel.read_next_frame() => {
                match remote_frame? {
                    Some(frame) if frame.flow_id == FLOW_ID && frame.frame_type == FrameType::TcpFin => {
                        finish_local_write(&mut local_write, idle_timeout).await?;
                        tunnel.finish_response().await?;
                        remote_eof = true;
                    }
                    Some(frame) => {
                        let finish_response = response_frame_is_complete(frame.frame_type);
                        if let Some(close) =
                            handle_remote_frame(frame, &mut local_write, idle_timeout).await?
                        {
                            if finish_response {
                                tunnel.finish_response().await?;
                            }
                            return Ok(close);
                        }
                    }
                    None => bail!("WebSocket closed before TCP relay completion"),
                }
            }
        }
    }
    Ok(RelayClose::Graceful)
}

// Keep reading during the configured delay. The deadline starts with the
// first pending frame and never moves when more data arrives. FIN flushes
// pending data first. Each relay owns exactly one bounded batch.
pub(crate) async fn read_tcp_batch<R: AsyncRead + Unpin>(
    read: &mut R,
    bytes: &mut bytes::BytesMut,
    chunk: usize,
    batcher: &mut RuntimeBatcher,
    flow_id: u64,
    activity: &RelayActivity,
) -> Result<(Vec<Frame>, bool)> {
    let mut deadline = None;
    loop {
        bytes.reserve(chunk);
        let n = if let Some(at) = deadline {
            let available = batcher.remaining_payload().min(chunk);
            if available == 0 || tokio::time::Instant::now() >= at {
                return Ok((batcher.flush(), false));
            }
            let mut dst = bytes::BufMut::limit(&mut *bytes, available);
            match tokio::time::timeout_at(at, read.read_buf(&mut dst)).await {
                Ok(result) => result?,
                Err(_) => return Ok((batcher.flush(), false)),
            }
        } else {
            let mut dst = bytes::BufMut::limit(&mut *bytes, chunk);
            read.read_buf(&mut dst).await?
        };
        activity.mark();
        let frame = if n == 0 {
            Frame::new(FrameType::TcpFin, 0, flow_id, Bytes::new())
        } else {
            Frame::new(FrameType::TcpData, 0, flow_id, bytes.split().freeze())
        };
        let ready = batcher.push(frame);
        if !ready.is_empty() {
            return Ok((ready, n == 0));
        }
        if deadline.is_none() {
            deadline = batcher
                .flush_delay()
                .map(|d| tokio::time::Instant::now() + d);
        }
    }
}

async fn relay_h2<S>(
    local: S,
    tunnel: &mut crate::tunnel::H2ClientTunnel,
    idle: Duration,
) -> Result<RelayClose>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (mut local_read, mut local_write) = tokio::io::split(local);
    let activity = RelayActivity::default();
    let chunk_size = tunnel.tcp_read_size();
    let full_read = tunnel.max_frame_size.min(64 * 1024);
    let mut batcher = std::mem::replace(&mut tunnel.batcher, RuntimeBatcher::disabled());
    let combine = local_write.is_write_vectored() && tunnel.max_frame_size <= 64 * 1024;
    let (mut sender, mut receiver) = tunnel.split(Some(&activity));
    let unshaped = !batcher.is_enabled() && sender.unshaped();
    let mut study = if unshaped {
        crate::tunnel::UploadStudy::from_env()
    } else {
        None
    };
    let mut sent_fin = false;
    let completion: Result<(RelayClose, bool)> = {
        let upload = async {
            if unshaped {
                let first_read = chunk_size.min(H2_REQUEST_READ);
                let mut buf = bytes::BytesMut::new();
                loop {
                    let begin = study.as_ref().map_or(0, |path| path.now());
                    let (data, count) = if let Some(path) = study.as_deref_mut() {
                        let mut reader = path.begin_read().reader(&mut local_read);
                        tokio::select! {
                            read = maverick_core::grpc::read_tcp_block(
                                &mut reader, &mut buf, FLOW_ID, first_read, full_read
                            ) => read?,
                            reset = sender.wait_for_reset() => return reset,
                        }
                    } else {
                        tokio::select! {
                            read = maverick_core::grpc::read_tcp_block(
                                &mut local_read, &mut buf, FLOW_ID, first_read, full_read
                            ) => read?,
                            reset = sender.wait_for_reset() => return reset,
                        }
                    };
                    let sample = study.as_mut().and_then(|path| path.payload(begin, count));
                    activity.mark();
                    sender.send_tcp_message(data, count == 0, sample).await?;
                    if count == 0 {
                        sent_fin = true;
                        return Ok::<_, anyhow::Error>(());
                    }
                }
            }
            let mut bytes = bytes::BytesMut::new();
            loop {
                let (frames, fin) = tokio::select! {
                    batch = read_tcp_batch(&mut local_read, &mut bytes, chunk_size, &mut batcher, FLOW_ID, &activity) => batch?,
                    reset = sender.wait_for_reset() => return reset,
                };
                sender.send_batch(frames, fin).await?;
                if fin {
                    return Ok::<_, anyhow::Error>(());
                }
            }
        };
        let download = async {
            let mut deferred = None;
            loop {
                if combine && unshaped {
                    if let Some(batch) = receiver.read_tcp_batch(FLOW_ID, &mut deferred).await? {
                        activity.mark();
                        batch
                            .write_all(
                                &mut local_write,
                                idle,
                                "local relay write timed out",
                                Some(&activity),
                            )
                            .await?;
                        continue;
                    }
                }
                let Some(frame) = receiver.read_next_frame().await? else {
                    // HTTP end-of-body cannot finish a TCP direction. Surface
                    // any failing gRPC status even at a clean frame boundary.
                    receiver.finish_response(false).await?;
                    bail!("H2 response ended without a TCP terminal frame");
                };
                activity.mark();
                if frame.flow_id != FLOW_ID {
                    continue;
                }
                match frame.frame_type {
                    FrameType::TcpData => {
                        TcpWriteBatch::single(frame.payload)
                            .write_all(
                                &mut local_write,
                                idle,
                                "local relay write timed out",
                                Some(&activity),
                            )
                            .await?;
                    }
                    FrameType::TcpFin => {
                        finish_local_write(&mut local_write, idle).await?;
                        receiver.finish_response(false).await?;
                        return Ok(None);
                    }
                    FrameType::CloseFlow | FrameType::Error | FrameType::TcpReset => {
                        let close = if frame.frame_type == FrameType::CloseFlow {
                            RelayClose::Graceful
                        } else {
                            RelayClose::Reset
                        };
                        return Ok(Some((close, response_frame_is_complete(frame.frame_type))));
                    }
                    _ => {}
                }
            }
        };
        let relay = async {
            tokio::pin!(upload, download);
            tokio::select! {
                sent = &mut upload => {
                    sent?;
                    Ok(download.await?.unwrap_or((RelayClose::Graceful, false)))
                }
                received = &mut download => {
                    if let Some(close) = received? {
                        return Ok(close);
                    }
                    // A response FIN closes downloads only. The request may still
                    // carry upload data or be waiting for H2 send capacity.
                    upload.await?;
                    Ok((RelayClose::Graceful, false))
                }
            }
        };
        activity.run(idle, relay).await.ok_or(TcpIdleTimeout)?
    };
    let (close, finish_response) = completion?;
    if finish_response {
        // Full close/error stops the upload before exposing local EOF or
        // waiting for trailers. A response FIN keeps the upload alive above.
        let flushed = finish_local_write(&mut local_write, idle).await;
        receiver.finish_response(false).await?;
        if close == RelayClose::Graceful {
            flushed?;
        }
    }
    if sent_fin && close == RelayClose::Graceful {
        if let Some(study) = study {
            study.report();
        }
    }
    Ok(close)
}

fn response_frame_is_complete(frame_type: FrameType) -> bool {
    matches!(
        frame_type,
        FrameType::TcpFin | FrameType::CloseFlow | FrameType::Error
    )
}

// A buffered SDK writer can accept the whole response and fail only when
// shutdown flushes it. A stalled flush must not outlive the write budget.
pub(crate) async fn finish_local_write<W: AsyncWrite + Unpin>(
    writer: &mut W,
    idle: Duration,
) -> Result<()> {
    timeout(idle, writer.shutdown())
        .await
        .context("local relay shutdown timed out")??;
    Ok(())
}

async fn handle_remote_frame<W>(
    frame: Frame,
    local_write: &mut W,
    idle_timeout: Duration,
) -> Result<Option<RelayClose>>
where
    W: AsyncWrite + Unpin,
{
    if frame.flow_id != FLOW_ID {
        return Ok(None);
    }
    match frame.frame_type {
        FrameType::TcpData => {
            write_all_with_idle_timeout(local_write, &frame.payload, idle_timeout).await?;
            Ok(None)
        }
        FrameType::TcpFin | FrameType::CloseFlow => {
            finish_local_write(local_write, idle_timeout).await?;
            Ok(Some(RelayClose::Graceful))
        }
        FrameType::TcpReset | FrameType::Error => {
            // An explicit reset is already a failed transfer.
            let _ = finish_local_write(local_write, idle_timeout).await;
            Ok(Some(RelayClose::Reset))
        }
        _ => Ok(None),
    }
}

pub(crate) async fn write_all_with_idle_timeout<W>(
    writer: &mut W,
    mut bytes: &[u8],
    idle_timeout: Duration,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    while !bytes.is_empty() {
        let written = timeout(idle_timeout, writer.write(bytes))
            .await
            .context("local relay write timed out")??;
        if written == 0 {
            bail!("local relay writer closed before the frame was complete");
        }
        bytes = &bytes[written..];
    }
    Ok(())
}

#[allow(dead_code)]
fn _error_frame(code: ErrorCode) -> Frame {
    Frame::new(FrameType::Error, 0, FLOW_ID, code.encode())
}

#[cfg(test)]
mod tests {
    use super::*;
    use maverick_core::config::{
        ClientAdvancedConfig, ClientServerConfig, LocalConfig, LogConfig, Socks5Config,
    };
    use maverick_core::{Mode, SecretString};
    use tokio::net::TcpListener;

    fn upload_batcher(cap: u32) -> RuntimeBatcher {
        RuntimeBatcher::from_config(
            Mode::Auto,
            &maverick_core::config::ShapingConfig {
                enabled: true,
                max_delay_ms: 20,
                max_batch_bytes: cap,
                ..Default::default()
            },
        )
    }

    #[tokio::test(start_paused = true)]
    async fn tcp_batch_collects_until_the_first_deadline() -> Result<()> {
        let (mut app, mut read) = tokio::io::duplex(128);
        let activity = RelayActivity::default();
        let mut batcher = upload_batcher(512);
        app.write_all(b"first").await?;
        let started = tokio::time::Instant::now();
        let mut buf = bytes::BytesMut::new();
        let additional = async {
            tokio::time::sleep(Duration::from_millis(12)).await;
            app.write_all(b"second").await
        };
        let (batch, sent) = tokio::join!(
            read_tcp_batch(&mut read, &mut buf, 32, &mut batcher, 1, &activity),
            additional
        );
        let (frames, fin) = batch?;
        sent?;
        assert!(!fin && batcher.is_empty());
        assert_eq!(frames.len(), 2);
        assert_eq!(&frames[0].payload[..], b"first");
        assert_eq!(&frames[1].payload[..], b"second");
        assert!(
            (Duration::from_millis(20)..=Duration::from_millis(22)).contains(&started.elapsed())
        );
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn progress_renews_idle_time_without_a_separate_wakeup() {
        let activity = RelayActivity::default();
        let start = tokio::time::Instant::now();
        let result = activity
            .run(Duration::from_secs(1), async {
                tokio::time::sleep(Duration::from_millis(800)).await;
                activity.mark();
                activity.mark();
                std::future::pending::<()>().await
            })
            .await;
        assert_eq!(result, None);
        assert!(
            (Duration::from_millis(1800)..Duration::from_millis(1810)).contains(&start.elapsed())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn relay_result_wins_at_idle_deadline() {
        let activity = RelayActivity::default();
        let idle = Duration::from_secs(1);
        let result = activity
            .run(idle, async {
                tokio::time::sleep(idle).await;
                "write stalled"
            })
            .await;
        assert_eq!(result, Some("write stalled"));
    }

    #[tokio::test(start_paused = true)]
    async fn tcp_batch_flushes_at_cap_and_before_fin_without_sleeping() -> Result<()> {
        let (mut app, mut read) = tokio::io::duplex(128);
        let activity = RelayActivity::default();
        // Two headers plus six bytes. A four-byte read must leave two bytes
        // for the next batch instead of overfilling this one.
        let mut batcher = upload_batcher(34);
        app.write_all(b"abcdefgh").await?;
        app.shutdown().await?;
        let mut buf = bytes::BytesMut::new();
        let start = tokio::time::Instant::now();
        let (data, fin) =
            read_tcp_batch(&mut read, &mut buf, 4, &mut batcher, 1, &activity).await?;
        assert!(!fin);
        assert_eq!(data.len(), 2);
        assert_eq!(&data[0].payload[..], b"abcd");
        assert_eq!(&data[1].payload[..], b"ef");
        let (tail, fin) =
            read_tcp_batch(&mut read, &mut buf, 4, &mut batcher, 1, &activity).await?;
        assert!(fin);
        assert_eq!(&tail[0].payload[..], b"gh");
        assert_eq!(tail[1].frame_type, FrameType::TcpFin);
        assert!(batcher.is_empty());
        assert_eq!(start.elapsed(), Duration::ZERO);
        Ok(())
    }

    fn retired_h3_config() -> ClientConfig {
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
                credential_id: "u_socks".into(),
                secret: SecretString::generate(),
                ca_cert: None,
                cert_pin: None,
            },
            auth: Default::default(),
            log: LogConfig::default(),
            advanced: ClientAdvancedConfig {
                experimental_h3: true,
                ..ClientAdvancedConfig::default()
            },
        }
    }

    async fn connected_local_write_half() -> Result<(tokio::net::tcp::OwnedWriteHalf, TcpStream)> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let peer = TcpStream::connect(addr).await?;
        let (local, _) = listener.accept().await?;
        let (_, local_write) = local.into_split();
        Ok((local_write, peer))
    }

    #[tokio::test]
    async fn local_success_write_failure_preserves_remote_admission() -> Result<()> {
        use crate::diagnostics::ListenerTcpState;
        use crate::transport::TransportKind;

        for reply in [ConnectReply::Socks5, ConnectReply::HttpConnect] {
            let listener = TcpListener::bind("127.0.0.1:0").await?;
            let mut peer = TcpStream::connect(listener.local_addr()?).await?;
            let (mut local, _) = listener.accept().await?;
            // Close the actual write half before sending the success status.
            // A remote close alone can still let the first write succeed.
            local.shutdown().await?;
            assert_eq!(peer.read(&mut [0]).await?, 0);

            let stats = Observations::default();
            let request = stats.tcp_requested(Some(reply));
            stats.tcp(Ok(TransportKind::H2), Duration::ZERO, request);
            let pending = PendingConnect {
                stats: &stats,
                request,
            };
            assert!(pending.acknowledge(&mut local, &reply).await.is_err());
            let snapshot = *stats.counters();
            let tcp = match reply {
                ConnectReply::Socks5 => snapshot.local.socks_tcp,
                ConnectReply::HttpConnect => snapshot.local.http_tcp,
            };
            assert_eq!(
                tcp.latest_request_state,
                Some(ListenerTcpState::LocalWriteError)
            );
            assert_eq!((tcp.admitted, tcp.newest_admitted_request), (1, 1));
            assert_eq!(
                (
                    tcp.newest_local_write_error_request,
                    tcp.unresolved_failure_request
                ),
                (1, 1)
            );
            assert_eq!(
                (tcp.open_failures, tcp.flows_with_reply, tcp.active_relays),
                (0, 0, 0)
            );
            assert_eq!(tcp.relay_ends, Default::default());
            assert!(snapshot.activity.tcp_admitted.is_some());
            assert!(snapshot.activity.tcp_failed.is_none());
            assert_eq!((snapshot.tcp_h2, snapshot.tcp_open_failures), (1, 0));
        }
        Ok(())
    }

    #[test]
    fn cancelled_setup_does_not_leave_a_waiting_request() {
        use crate::diagnostics::ListenerTcpState;
        let stats = Observations::default();
        let request = stats.tcp_requested(Some(ConnectReply::HttpConnect));
        drop(PendingConnect {
            stats: &stats,
            request,
        });
        let tcp = stats.counters().local.http_tcp;
        assert_eq!(tcp.latest_request_state, Some(ListenerTcpState::Cancelled));
        assert_eq!(tcp.relay_ends.cancelled, 0);
    }

    #[tokio::test]
    async fn remote_tcp_data_is_written_to_local_stream() -> Result<()> {
        let (mut local_write, mut peer) = connected_local_write_half().await?;
        let frame = Frame::new(FrameType::TcpData, 0, FLOW_ID, Bytes::from_static(b"hello"));

        let close = handle_remote_frame(frame, &mut local_write, Duration::from_secs(1)).await?;

        assert_eq!(close, None);
        let mut buf = [0u8; 5];
        peer.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"hello");
        Ok(())
    }

    #[tokio::test]
    async fn public_socks_helper_rejects_retired_h3_before_local_eof_read() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let peer = TcpStream::connect(addr).await?;
        let (local, _) = listener.accept().await?;
        drop(peer);
        let permit = Arc::new(tokio::sync::Semaphore::new(1))
            .acquire_owned()
            .await?;

        let error = handle_socks_connection(local, Arc::new(retired_h3_config()), permit)
            .await
            .unwrap_err();

        assert_eq!(
            error.to_string(),
            "configuration error: advanced.experimental_h3=true is retired for config version 1"
        );
        Ok(())
    }

    #[tokio::test]
    async fn remote_close_frame_shuts_down_local_stream() -> Result<()> {
        for frame_type in [FrameType::TcpReset, FrameType::Error] {
            let (mut local_write, mut peer) = connected_local_write_half().await?;
            let frame = Frame::new(frame_type, 0, FLOW_ID, Bytes::new());

            let close =
                handle_remote_frame(frame, &mut local_write, Duration::from_secs(1)).await?;

            assert_eq!(close, Some(RelayClose::Reset));
            let mut buf = [0u8; 1];
            assert_eq!(peer.read(&mut buf).await?, 0);
        }
        Ok(())
    }

    #[tokio::test]
    async fn compatibility_close_reports_a_failed_local_flush() -> Result<()> {
        for kind in [FrameType::TcpFin, FrameType::CloseFlow] {
            let (writer, reader) = tokio::io::duplex(1);
            let mut output = tokio::io::BufWriter::new(writer);
            output.write_all(b"pending").await?;
            drop(reader);
            let frame = Frame::new(kind, 0, FLOW_ID, Bytes::new());
            let error = handle_remote_frame(frame, &mut output, Duration::from_secs(1))
                .await
                .expect_err("a failed flush cannot finish a local response");
            assert!(error.is::<std::io::Error>());
        }
        Ok(())
    }

    #[tokio::test]
    async fn remote_fin_remains_graceful() -> Result<()> {
        for frame_type in [FrameType::TcpFin, FrameType::CloseFlow] {
            let (mut local_write, mut peer) = connected_local_write_half().await?;
            let frame = Frame::new(frame_type, 0, FLOW_ID, Bytes::new());

            let close =
                handle_remote_frame(frame, &mut local_write, Duration::from_secs(1)).await?;

            assert_eq!(close, Some(RelayClose::Graceful));
            let mut buf = [0u8; 1];
            assert_eq!(peer.read(&mut buf).await?, 0);
        }
        Ok(())
    }

    #[tokio::test]
    async fn unrelated_flow_frame_is_ignored() -> Result<()> {
        let (mut local_write, mut peer) = connected_local_write_half().await?;
        let frame = Frame::new(
            FrameType::TcpData,
            0,
            FLOW_ID + 1,
            Bytes::from_static(b"ignored"),
        );

        let close = handle_remote_frame(frame, &mut local_write, Duration::from_secs(1)).await?;

        assert_eq!(close, None);
        let mut buf = [0u8; 1];
        assert!(timeout(Duration::from_millis(25), peer.read(&mut buf))
            .await
            .is_err());
        Ok(())
    }

    #[tokio::test]
    async fn blocked_local_sink_does_not_outlive_idle_timeout() -> Result<()> {
        let (local, _blocked_peer) = tokio::io::duplex(1);
        let (_, mut local_write) = tokio::io::split(local);
        let frame = Frame::new(
            FrameType::TcpData,
            0,
            FLOW_ID,
            Bytes::from(vec![0x33; 64 * 1024]),
        );

        let result = timeout(
            Duration::from_secs(1),
            handle_remote_frame(frame, &mut local_write, Duration::from_millis(25)),
        )
        .await
        .expect("blocked local write outlived the relay idle timeout");
        assert!(result.is_err(), "blocked local write should time out");
        Ok(())
    }

    // The peer and its deadline share a virtual clock. Keep the full payload
    // check and require progress over more than one timeout interval.
    #[tokio::test(start_paused = true)]
    async fn slow_local_sink_with_continuous_progress_does_not_time_out() -> Result<()> {
        let payload = Bytes::from_static(b"slow-progress");
        let (local, mut peer) = tokio::io::duplex(1);
        let (_, mut local_write) = tokio::io::split(local);
        let expected_len = payload.len();
        let reader = tokio::spawn(async move {
            let mut received = Vec::with_capacity(expected_len);
            for _ in 0..expected_len {
                let mut byte = [0u8; 1];
                peer.read_exact(&mut byte).await?;
                received.push(byte[0]);
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Result::<Vec<u8>>::Ok(received)
        });
        let started = tokio::time::Instant::now();

        write_all_with_idle_timeout(&mut local_write, &payload, Duration::from_millis(100)).await?;

        assert!(
            started.elapsed() > Duration::from_millis(100),
            "test must take longer than one idle-timeout interval"
        );
        assert_eq!(reader.await??, payload);
        Ok(())
    }
}
