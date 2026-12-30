use crate::diagnostics::OpenFailure;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use bytes::{Bytes, BytesMut};
use futures_util::{SinkExt, StreamExt};
use http::Request;
use maverick_core::auth::{
    ClientHello, ClientHelloV2, ClientHelloV2Params, ServerHello, ServerHelloV2, TlsChannelBinding,
    AUTH_V2_PROTOCOL_VERSION, FEATURE_TLS_CHANNEL_BINDING, FEATURE_UDP_SESSION, PROTOCOL_VERSION,
};
use maverick_core::config::{parse_auth_epoch, select_client_credential_at_unix};
use maverick_core::frame::{Frame, FrameType, DEFAULT_MAX_FRAME_SIZE, MAX_NEGOTIATED_FRAME_SIZE};
use maverick_core::grpc::{decode_grpc_frame_from, encode_grpc_frame, ReadProbe, StudyClock};
use maverick_core::padding::{RuntimeBatcher, RuntimeCoverTraffic, RuntimePadding};
use maverick_core::relay_activity::RelayActivity;
use maverick_core::{ClientConfig, SecretString};
use std::future::poll_fn;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

use crate::transport::{self, TunnelRequestSender};

#[derive(Debug)]
pub(crate) struct H2SendStalled;

impl std::fmt::Display for H2SendStalled {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("h2 send stalled while waiting for receiver capacity")
    }
}

impl std::error::Error for H2SendStalled {}

pub enum ClientTunnel {
    H2(Box<H2ClientTunnel>),
    CloudflareWs(Box<WsClientTunnel>),
    #[cfg(feature = "experimental-h3")]
    H3(Box<crate::h3::H3ClientTunnel>),
}

pub struct H2ClientTunnel {
    pub(crate) udp_sessions: bool,
    pub send_stream: h2::SendStream<Bytes>,
    pub recv_stream: h2::RecvStream,
    pub recv_buf: BytesMut,
    pub max_frame_size: usize,
    padding: RuntimePadding,
    cover_traffic: RuntimeCoverTraffic,
    pub(crate) batcher: RuntimeBatcher,
    send_stall_timeout: Duration,
    connection_lease: Option<crate::connection_manager::H2ConnectionLease>,
}

pub(crate) struct H2Sender<'a> {
    stream: &'a mut h2::SendStream<Bytes>,
    padding: RuntimePadding,
    cover_traffic: &'a RuntimeCoverTraffic,
    batcher: &'a mut RuntimeBatcher,
    max_frame_size: usize,
    stall_timeout: Duration,
    lease: Option<&'a crate::connection_manager::H2ConnectionLease>,
    activity: Option<&'a RelayActivity>,
}

pub(crate) struct H2Receiver<'a> {
    recv_stream: &'a mut h2::RecvStream,
    recv_buf: &'a mut BytesMut,
    max_frame_size: usize,
    stall_timeout: Duration,
    lease: Option<&'a crate::connection_manager::H2ConnectionLease>,
}

// One bounded trace per unshaped loopback upload. A missing trace rejects
// the study window, including overflow, without interrupting the transfer.
const UPLOAD_LIMIT: usize = 4096;
type UploadRow = [u64; 24];

pub(crate) struct UploadStudy {
    clock: StudyClock,
    probe: Option<ReadProbe>,
    rows: Vec<UploadRow>,
    invalid: bool,
}

pub(crate) struct UploadFrame<'a> {
    clock: &'a StudyClock,
    row: &'a mut UploadRow,
}

impl UploadStudy {
    pub(crate) fn from_env() -> Option<Box<Self>> {
        StudyClock::from_env().map(|clock| {
            Box::new(Self {
                clock,
                probe: None,
                rows: Vec::with_capacity(UPLOAD_LIMIT),
                invalid: false,
            })
        })
    }

    pub(crate) fn now(&self) -> u64 {
        self.clock.now()
    }

    pub(crate) fn begin_read(&mut self) -> &mut ReadProbe {
        self.probe.insert(ReadProbe::new(self.clock))
    }

    pub(crate) fn payload(&mut self, begin: u64, bytes: usize) -> Option<UploadFrame<'_>> {
        if bytes == 0 {
            return None;
        }
        let done = self.clock.now();
        let Some(polls) = self.probe.take().and_then(ReadProbe::finish) else {
            self.invalid = true;
            return None;
        };
        let Some(row) = upload_read(&mut self.rows, begin, done, bytes, polls) else {
            self.invalid = true;
            return None;
        };
        Some(UploadFrame {
            clock: &self.clock,
            row,
        })
    }

    pub(crate) fn report(&self) {
        use std::io::Write;
        if self.invalid || self.rows.is_empty() {
            return;
        }
        let [start, end, uncertainty, drift] = self.clock.finish();
        let _ = writeln!(
            std::io::stdout().lock(),
            "h2_path_client [{start},{end},{uncertainty},{drift},{:?}]",
            self.rows
        );
    }
}

// Cumulative payload excludes both wire headers. Fields 3 through 7
// hold total and longest capacity call, call count, enqueue end, and the
// start of the first longest call. Append the raw ReadProbe fields.
fn upload_read(
    rows: &mut Vec<UploadRow>,
    begin: u64,
    done: u64,
    bytes: usize,
    polls: [u64; 16],
) -> Option<&mut UploadRow> {
    if rows.len() == UPLOAD_LIMIT {
        return None;
    }
    let total = rows.last().map_or(0, |row| row[0]) + bytes as u64;
    let mut row = [0; 24];
    row[..3].copy_from_slice(&[total, begin, done]);
    row[8..].copy_from_slice(&polls);
    rows.push(row);
    rows.last_mut()
}

fn upload_capacity(row: &mut UploadRow, begin: u64, end: u64) {
    let elapsed = end - begin;
    row[3] += elapsed;
    if row[5] == 0 || elapsed > row[4] {
        row[4] = elapsed;
        row[7] = begin;
    }
    row[5] += 1;
}

impl H2ClientTunnel {
    pub(crate) fn tcp_read_size(&self) -> usize {
        maverick_core::grpc::tcp_read_size(self.max_frame_size, self.padding.is_enabled())
    }

    pub(crate) fn split<'a>(
        &'a mut self,
        activity: Option<&'a RelayActivity>,
    ) -> (H2Sender<'a>, H2Receiver<'a>) {
        (
            H2Sender {
                stream: &mut self.send_stream,
                padding: self.padding,
                cover_traffic: &self.cover_traffic,
                batcher: &mut self.batcher,
                max_frame_size: self.max_frame_size,
                stall_timeout: self.send_stall_timeout,
                lease: self.connection_lease.as_ref(),
                activity,
            },
            H2Receiver {
                recv_stream: &mut self.recv_stream,
                recv_buf: &mut self.recv_buf,
                max_frame_size: self.max_frame_size,
                stall_timeout: self.send_stall_timeout,
                lease: self.connection_lease.as_ref(),
            },
        )
    }
}

impl H2Sender<'_> {
    pub(crate) fn unshaped(&self) -> bool {
        !self.padding.is_enabled() && !self.cover_traffic.is_enabled()
    }

    pub(crate) async fn send_tcp_message(
        &mut self,
        bytes: Bytes,
        fin: bool,
        sample: Option<UploadFrame<'_>>,
    ) -> Result<()> {
        debug_assert!(self.unshaped());
        let result = send_h2_bytes_with_capacity(
            self.stream,
            bytes,
            fin,
            self.stall_timeout,
            self.activity,
            sample,
        )
        .await;
        record_h2_runtime_failure(self.lease, &result);
        result
    }

    pub(crate) async fn wait_for_reset(&mut self) -> Result<()> {
        let result = match poll_fn(|cx| self.stream.poll_reset(cx)).await {
            Ok(reason) => {
                // A Reason converted to h2::Error loses the is_reset marker.
                if let Some(lease) = self.lease {
                    lease.record_runtime_stream_reset();
                }
                Err(h2::Error::from(reason).into())
            }
            Err(error) => Err(error.into()),
        };
        record_h2_runtime_failure(self.lease, &result);
        result
    }

    pub(crate) async fn send_frame(&mut self, frame: Frame, end_stream: bool) -> Result<()> {
        let frames = prepare_outgoing_frames(frame, self.batcher, &self.padding).await;
        self.send_batch(frames, end_stream).await
    }

    pub(crate) async fn send_batch(&mut self, frames: Vec<Frame>, end_stream: bool) -> Result<()> {
        let result = async {
            if let Some(activity) = self.activity {
                activity.mark();
            }
            let last = frames.len().saturating_sub(1);
            for (index, frame) in frames.into_iter().enumerate() {
                if let Some(padding) = self.padding.padding_frame(
                    frame.frame_type,
                    frame.payload.len(),
                    self.max_frame_size,
                ) {
                    send_h2_frame(
                        self.stream,
                        padding,
                        self.max_frame_size,
                        false,
                        self.stall_timeout,
                        self.activity,
                    )
                    .await?;
                }
                for padding in self.cover_traffic.padding_frames(
                    frame.frame_type,
                    frame.payload.len(),
                    self.max_frame_size,
                ) {
                    send_h2_frame(
                        self.stream,
                        padding,
                        self.max_frame_size,
                        false,
                        self.stall_timeout,
                        self.activity,
                    )
                    .await?;
                }
                send_h2_frame(
                    self.stream,
                    frame,
                    self.max_frame_size,
                    end_stream && index == last,
                    self.stall_timeout,
                    self.activity,
                )
                .await?;
            }
            Ok(())
        }
        .await;
        record_h2_runtime_failure(self.lease, &result);
        result
    }
}

impl H2Receiver<'_> {
    pub(crate) async fn read_tcp_batch(
        &mut self,
        flow_id: u64,
        deferred: &mut Option<h2::Error>,
    ) -> Result<Option<maverick_core::grpc::TcpWriteBatch<16>>> {
        let result = maverick_core::grpc::receive_tcp_batch(
            self.recv_stream,
            self.recv_buf,
            flow_id,
            self.max_frame_size,
            deferred,
        )
        .await
        .map_err(Into::into);
        record_h2_runtime_failure(self.lease, &result);
        result
    }

    pub(crate) async fn read_next_frame(&mut self) -> Result<Option<Frame>> {
        let result = read_next_h2_frame(self).await;
        record_h2_runtime_failure(self.lease, &result);
        result
    }

    pub(crate) async fn finish_response(&mut self, allow_legacy_udp_reset: bool) -> Result<()> {
        let result = match timeout(
            self.stall_timeout,
            finish_h2_response(self, allow_legacy_udp_reset),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => Err(anyhow::anyhow!("gRPC response completion timed out")),
        };
        record_h2_runtime_failure(self.lease, &result);
        result
    }
}

pub struct WsClientTunnel {
    pub stream: crate::ws_transport::WsClientStream,
    pub recv_buf: BytesMut,
    pub max_frame_size: usize,
    padding: RuntimePadding,
    cover_traffic: RuntimeCoverTraffic,
    batcher: RuntimeBatcher,
}

impl ClientTunnel {
    pub(crate) fn carrier(&self) -> transport::TransportKind {
        match self {
            Self::H2(_) => transport::TransportKind::H2,
            Self::CloudflareWs(_) => transport::TransportKind::CloudflareWs,
            #[cfg(feature = "experimental-h3")]
            Self::H3(_) => transport::TransportKind::H3,
        }
    }

    pub fn max_frame_size(&self) -> usize {
        match self {
            Self::H2(tunnel) => tunnel.max_frame_size,
            Self::CloudflareWs(tunnel) => tunnel.max_frame_size,
            #[cfg(feature = "experimental-h3")]
            Self::H3(tunnel) => tunnel.max_frame_size(),
        }
    }

    pub async fn send_frame(&mut self, frame: Frame, end_stream: bool) -> Result<()> {
        let max_frame_size = self.max_frame_size();
        match self {
            #[cfg(feature = "experimental-h3")]
            Self::H3(tunnel) => tunnel.send_frame(frame, end_stream).await,
            Self::H2(tunnel) => tunnel.split(None).0.send_frame(frame, end_stream).await,
            Self::CloudflareWs(tunnel) => {
                let frames =
                    prepare_outgoing_frames(frame, &mut tunnel.batcher, &tunnel.padding).await;
                for frame in frames {
                    if let Some(padding) = tunnel.padding.padding_frame(
                        frame.frame_type,
                        frame.payload.len(),
                        max_frame_size,
                    ) {
                        tunnel
                            .stream
                            .send(Message::Binary(padding.encode(max_frame_size)?))
                            .await?;
                    }
                    for cover_frame in tunnel.cover_traffic.padding_frames(
                        frame.frame_type,
                        frame.payload.len(),
                        max_frame_size,
                    ) {
                        tunnel
                            .stream
                            .send(Message::Binary(cover_frame.encode(max_frame_size)?))
                            .await?;
                    }
                    tunnel
                        .stream
                        .send(Message::Binary(frame.encode(max_frame_size)?))
                        .await?;
                }
                Ok(())
            }
        }
    }

    pub async fn read_next_frame(&mut self) -> Result<Option<Frame>> {
        match self {
            Self::H2(tunnel) => tunnel.split(None).1.read_next_frame().await,
            Self::CloudflareWs(tunnel) => read_next_ws_frame(tunnel).await,
            #[cfg(feature = "experimental-h3")]
            Self::H3(tunnel) => tunnel.read_next_frame().await,
        }
    }

    pub(crate) async fn finish_response(&mut self) -> Result<()> {
        self.finish_response_with_legacy_udp_reset(false).await
    }

    pub(crate) async fn finish_response_after_explicit_udp_close(&mut self) -> Result<()> {
        self.finish_response_with_legacy_udp_reset(true).await
    }

    async fn finish_response_with_legacy_udp_reset(
        &mut self,
        allow_legacy_udp_reset: bool,
    ) -> Result<()> {
        match self {
            Self::H2(tunnel) => {
                tunnel
                    .split(None)
                    .1
                    .finish_response(allow_legacy_udp_reset)
                    .await
            }
            Self::CloudflareWs(_) => Ok(()),
            #[cfg(feature = "experimental-h3")]
            Self::H3(tunnel) => tunnel.finish_response().await,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum H2RuntimeFailureKind {
    StreamReset,
    SendStall,
}

fn classify_h2_runtime_failure(error: &anyhow::Error) -> Option<H2RuntimeFailureKind> {
    if error
        .chain()
        .any(|source| source.downcast_ref::<H2SendStalled>().is_some())
    {
        return Some(H2RuntimeFailureKind::SendStall);
    }
    if error.chain().any(|source| {
        source
            .downcast_ref::<h2::Error>()
            .is_some_and(h2::Error::is_reset)
    }) {
        return Some(H2RuntimeFailureKind::StreamReset);
    }
    None
}

fn record_h2_runtime_failure<T>(
    lease: Option<&crate::connection_manager::H2ConnectionLease>,
    result: &Result<T>,
) {
    let Err(error) = result else {
        return;
    };
    let Some(lease) = lease else {
        return;
    };
    match classify_h2_runtime_failure(error) {
        Some(H2RuntimeFailureKind::StreamReset) => lease.record_runtime_stream_reset(),
        Some(H2RuntimeFailureKind::SendStall) => lease.record_runtime_send_stall(),
        None => {}
    }
}

pub async fn open(config: &ClientConfig) -> Result<ClientTunnel> {
    open_connected(config, transport::connect(config).await?).await
}

pub(crate) async fn open_connected(
    config: &ClientConfig,
    carrier: TunnelRequestSender,
) -> Result<ClientTunnel> {
    match carrier {
        #[cfg(feature = "experimental-h3")]
        TunnelRequestSender::H3(connection) => {
            crate::h3::open(config, connection.channel, connection.binding).await
        }
        TunnelRequestSender::H2(sender) => open_h2(config, sender, None).await,
        TunnelRequestSender::CloudflareWs(connection) => open_cloudflare_ws(config, *connection)
            .await
            .context(OpenFailure::Handshake),
    }
}

pub(crate) async fn open_managed_h2(
    config: &ClientConfig,
    managed: crate::connection_manager::ManagedH2TunnelRequestSender,
) -> Result<ClientTunnel> {
    open_h2(config, managed.transport, Some(managed.lease)).await
}

async fn open_h2(
    config: &ClientConfig,
    mut transport: transport::H2TunnelRequestSender,
    connection_lease: Option<crate::connection_manager::H2ConnectionLease>,
) -> Result<ClientTunnel> {
    let req = build_h2_tunnel_request(config)?;
    let channel_binding = transport.channel_binding;
    let (response_fut, mut send_stream) = transport.sender.send_request(req, false)?;
    let hello = ClientHandshake::new(config, channel_binding)?;
    // ClientAdvancedConfig has no separate handshake timeout. Its connect timeout
    // is already the client's tunnel-handshake budget.
    let handshake_stall_timeout = Duration::from_millis(config.advanced.connect_timeout_ms);
    send_h2_frame(
        &mut send_stream,
        Frame::new(FrameType::ClientHello, 0, 0, hello.encode()?),
        DEFAULT_MAX_FRAME_SIZE,
        false,
        handshake_stall_timeout,
        None,
    )
    .await?;

    let response = response_fut.await.context("missing h2 tunnel response")?;
    if !response.status().is_success() {
        bail!("server returned non-success status: {}", response.status());
    }
    let mut tunnel = H2ClientTunnel {
        udp_sessions: false,
        send_stream,
        recv_stream: response.into_body(),
        recv_buf: BytesMut::new(),
        max_frame_size: DEFAULT_MAX_FRAME_SIZE,
        padding: RuntimePadding::from_config(config.mode, &config.advanced.shaping),
        cover_traffic: RuntimeCoverTraffic::from_config(config.mode, &config.advanced.shaping),
        batcher: RuntimeBatcher::from_config(config.mode, &config.advanced.shaping),
        send_stall_timeout: Duration::from_secs(config.advanced.idle_timeout_secs),
        connection_lease,
    };
    let server_frame = read_next_h2_frame(&mut tunnel.split(None).1)
        .await?
        .context("missing ServerHello")?;
    if server_frame.frame_type == FrameType::Error {
        timeout(
            handshake_stall_timeout,
            finish_h2_response(&mut tunnel.split(None).1, false),
        )
        .await
        .map_err(|_| anyhow::anyhow!("gRPC handshake response completion timed out"))??;
        bail!("server rejected handshake");
    }
    if server_frame.frame_type != FrameType::ServerHello {
        bail!("missing ServerHello");
    }
    let (maximum, features) = hello.verify_server_parameters(&server_frame.payload)?;
    tunnel.max_frame_size = validate_negotiated_max_frame_size(maximum)?;
    tunnel.udp_sessions = features & FEATURE_UDP_SESSION != 0;
    Ok(ClientTunnel::H2(Box::new(tunnel)))
}

fn build_h2_tunnel_request(config: &ClientConfig) -> Result<Request<()>> {
    let uri = format!(
        "https://{}{}",
        config.server.server_name, config.server.tunnel_path
    );
    Ok(Request::builder()
        .method("POST")
        .version(http::Version::HTTP_2)
        .uri(uri)
        // Cloudflare gates bidirectional H2 streaming through its gRPC path.
        // The body uses gRPC message envelopes that carry Maverick frames,
        // not protobuf messages.
        .header("content-type", "application/grpc")
        .header("te", "trailers")
        .body(())?)
}

async fn open_cloudflare_ws(
    config: &ClientConfig,
    connection: transport::CloudflareWsTunnel,
) -> Result<ClientTunnel> {
    let hello = ClientHandshake::new(config, connection.channel_binding)?;
    let mut tunnel = WsClientTunnel {
        stream: connection.stream,
        recv_buf: BytesMut::new(),
        max_frame_size: DEFAULT_MAX_FRAME_SIZE,
        padding: RuntimePadding::from_config(config.mode, &config.advanced.shaping),
        cover_traffic: RuntimeCoverTraffic::from_config(config.mode, &config.advanced.shaping),
        batcher: RuntimeBatcher::from_config(config.mode, &config.advanced.shaping),
    };
    tunnel
        .stream
        .send(Message::Binary(
            Frame::new(FrameType::ClientHello, 0, 0, hello.encode()?)
                .encode(DEFAULT_MAX_FRAME_SIZE)?,
        ))
        .await?;

    let server_frame = read_next_ws_frame(&mut tunnel)
        .await?
        .context("missing ServerHello")?;
    if server_frame.frame_type != FrameType::ServerHello {
        bail!("missing ServerHello");
    }
    tunnel.max_frame_size =
        validate_negotiated_max_frame_size(hello.verify_server_hello(&server_frame.payload)?)?;
    Ok(ClientTunnel::CloudflareWs(Box::new(tunnel)))
}

enum ClientHandshakeMessage {
    V1(ClientHello),
    V2(ClientHelloV2),
}

pub(crate) struct ClientHandshake {
    message: ClientHandshakeMessage,
    secret: SecretString,
    channel_binding: Option<TlsChannelBinding>,
    require_binding: bool,
}

impl ClientHandshake {
    pub(crate) fn new(
        config: &ClientConfig,
        channel_binding: Option<TlsChannelBinding>,
    ) -> Result<Self> {
        let credential = select_client_credential_at_unix(
            &config.server,
            &config.auth.rotation,
            current_unix_timestamp()?,
        )?;
        let feature_flags = client_feature_flags(config, channel_binding)?;
        if config.auth.v2.enabled {
            let active_epoch =
                config.auth.rotation.active_epoch.as_deref().context(
                    "auth.rotation.active_epoch is required when auth.v2.enabled is true",
                )?;
            let auth_epoch = parse_auth_epoch(active_epoch)?;
            return Ok(Self {
                message: ClientHandshakeMessage::V2(ClientHelloV2::new_with_channel_binding(
                    ClientHelloV2Params {
                        credential_hint: credential.id.as_bytes().to_vec(),
                        secret: credential.secret,
                        auth_epoch,
                        tunnel_path: &config.server.tunnel_path,
                        mode: config.mode,
                        feature_flags,
                        rotation_flags: 0,
                        channel_binding: selected_channel_binding(feature_flags, channel_binding),
                    },
                )?),
                secret: credential.secret.clone(),
                channel_binding,
                require_binding: config.auth.channel_binding.require,
            });
        }

        Ok(Self {
            message: ClientHandshakeMessage::V1(ClientHello::try_new_with_channel_binding(
                credential.id.to_owned(),
                credential.secret,
                &config.server.tunnel_path,
                config.mode,
                feature_flags,
                selected_channel_binding(feature_flags, channel_binding),
            )?),
            secret: credential.secret.clone(),
            channel_binding,
            require_binding: config.auth.channel_binding.require,
        })
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>> {
        match &self.message {
            ClientHandshakeMessage::V1(hello) => Ok(hello.encode()),
            ClientHandshakeMessage::V2(hello) => Ok(hello.encode()?),
        }
    }

    pub(crate) fn verify_server_hello(&self, payload: &[u8]) -> Result<u32> {
        self.verify_server_parameters(payload)
            .map(|(maximum, _)| maximum)
    }

    pub(crate) fn verify_server_parameters(&self, payload: &[u8]) -> Result<(u32, u64)> {
        match &self.message {
            ClientHandshakeMessage::V1(hello) => {
                let server_hello = ServerHello::decode(payload)?;
                if server_hello.protocol_version_selected != PROTOCOL_VERSION
                    || server_hello.max_concurrent_flows == 0
                    || (self.require_binding
                        && server_hello.feature_flags_selected & FEATURE_TLS_CHANNEL_BINDING == 0)
                    || has_unrequested_feature_flags(
                        server_hello.feature_flags_selected,
                        hello.feature_flags,
                    )
                    || !server_hello.verify_with_channel_binding(
                        &self.secret,
                        &hello.client_nonce,
                        selected_channel_binding(
                            server_hello.feature_flags_selected,
                            self.channel_binding,
                        ),
                    )
                {
                    bail!("invalid ServerHello");
                }
                Ok((
                    server_hello.max_frame_size,
                    server_hello.feature_flags_selected,
                ))
            }
            ClientHandshakeMessage::V2(hello) => {
                let server_hello = ServerHelloV2::decode(payload)?;
                if server_hello.protocol_version_selected != AUTH_V2_PROTOCOL_VERSION
                    || server_hello.selected_epoch != hello.auth_epoch
                    || server_hello.max_concurrent_flows == 0
                    || server_hello.rotation_window_secs == 0
                    || (self.require_binding
                        && server_hello.feature_flags_selected & FEATURE_TLS_CHANNEL_BINDING == 0)
                    || has_unrequested_feature_flags(
                        server_hello.feature_flags_selected,
                        hello.feature_flags,
                    )
                    || !server_hello.verify_with_channel_binding(
                        &self.secret,
                        &hello.client_nonce,
                        selected_channel_binding(
                            server_hello.feature_flags_selected,
                            self.channel_binding,
                        ),
                    )
                {
                    bail!("invalid ServerHello v2");
                }
                Ok((
                    server_hello.max_frame_size,
                    server_hello.feature_flags_selected,
                ))
            }
        }
    }
}

fn client_feature_flags(
    config: &ClientConfig,
    channel_binding: Option<TlsChannelBinding>,
) -> Result<u64> {
    let features = if config.advanced.cloudflare_ws_enabled() {
        0
    } else {
        FEATURE_UDP_SESSION
    };
    if !config.auth.channel_binding.enabled {
        return Ok(features);
    }
    if channel_binding.is_some() {
        return Ok(features | FEATURE_TLS_CHANNEL_BINDING);
    }
    if config.auth.channel_binding.require {
        bail!("auth.channel_binding.require needs a transport with TLS channel binding support");
    }
    Ok(features)
}

fn selected_channel_binding(
    selected: u64,
    channel_binding: Option<TlsChannelBinding>,
) -> Option<TlsChannelBinding> {
    if selected & FEATURE_TLS_CHANNEL_BINDING == 0 {
        return None;
    }
    channel_binding
}

fn has_unrequested_feature_flags(selected: u64, requested: u64) -> bool {
    selected & !requested != 0
}

pub(crate) async fn prepare_outgoing_frames(
    frame: Frame,
    batcher: &mut RuntimeBatcher,
    padding: &RuntimePadding,
) -> Vec<Frame> {
    if !batcher.is_enabled() {
        if let Some(delay) = padding.pacing_delay(frame.frame_type, frame.payload.len()) {
            tokio::time::sleep(delay).await;
        }
        return vec![frame];
    }

    let mut ready = batcher.push(frame);
    if ready.is_empty() {
        if let Some(delay) = batcher.flush_delay() {
            tokio::time::sleep(delay).await;
            ready = batcher.flush_due(delay);
        }
    }
    ready
}

fn current_unix_timestamp() -> Result<i64> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock is before Unix epoch")?;
    let seconds = elapsed
        .as_secs()
        .try_into()
        .context("system timestamp does not fit i64")?;
    Ok(seconds)
}

async fn send_h2_frame(
    stream: &mut h2::SendStream<Bytes>,
    frame: Frame,
    max_frame_size: usize,
    end_stream: bool,
    stall_timeout: Duration,
    activity: Option<&RelayActivity>,
) -> Result<()> {
    send_h2_bytes_with_capacity(
        stream,
        encode_grpc_frame(frame, max_frame_size)?,
        end_stream,
        stall_timeout,
        activity,
        None,
    )
    .await
}

async fn wait_h2_capacity(stream: &mut h2::SendStream<Bytes>, desired: usize) -> Result<usize> {
    stream.reserve_capacity(desired);
    loop {
        let current = stream.capacity();
        if current > 0 {
            return Ok(current.min(desired));
        }
        let assigned = poll_fn(|cx| stream.poll_capacity(cx))
            .await
            .context("h2 send stream closed before capacity was available")??;
        if assigned > 0 {
            return Ok(assigned.min(desired));
        }
    }
}

async fn send_h2_bytes_with_capacity(
    stream: &mut h2::SendStream<Bytes>,
    mut bytes: Bytes,
    end_stream: bool,
    stall_timeout: Duration,
    activity: Option<&RelayActivity>,
    mut sample: Option<UploadFrame<'_>>,
) -> Result<()> {
    if bytes.is_empty() {
        stream.send_data(bytes, end_stream)?;
        return Ok(());
    }

    while !bytes.is_empty() {
        let begin = sample.as_ref().map_or(0, |frame| frame.clock.now());
        let capacity = match timeout(stall_timeout, wait_h2_capacity(stream, bytes.len())).await {
            Ok(result) => result?,
            Err(_) => {
                stream.reserve_capacity(0);
                return Err(H2SendStalled.into());
            }
        };
        if let Some(frame) = &mut sample {
            upload_capacity(frame.row, begin, frame.clock.now());
        }
        let chunk_len = capacity.min(bytes.len());
        let chunk = bytes.split_to(chunk_len);
        stream.send_data(chunk, end_stream && bytes.is_empty())?;
        if let Some(frame) = sample.as_mut().filter(|_| bytes.is_empty()) {
            frame.row[6] = frame.clock.now();
        }
        if let Some(activity) = activity {
            activity.mark();
        }
    }
    Ok(())
}

async fn read_next_h2_frame(tunnel: &mut H2Receiver<'_>) -> Result<Option<Frame>> {
    loop {
        if let Some(frame) = decode_grpc_frame_from(tunnel.recv_buf, tunnel.max_frame_size)? {
            if frame.frame_type == FrameType::Padding {
                continue;
            }
            return Ok(Some(frame));
        }
        match tunnel.recv_stream.data().await {
            Some(Ok(bytes)) => {
                let consumed = bytes.len();
                tunnel
                    .recv_stream
                    .flow_control()
                    .release_capacity(consumed)?;
                if let Some(frame) = maverick_core::grpc::receive_grpc_data(
                    tunnel.recv_buf,
                    bytes,
                    tunnel.max_frame_size,
                )? {
                    if frame.frame_type != FrameType::Padding {
                        return Ok(Some(frame));
                    }
                }
            }
            Some(Err(err)) => return Err(err.into()),
            None if !tunnel.recv_buf.is_empty() => {
                bail!("gRPC response ended with incomplete data");
            }
            None => return Ok(None),
        }
    }
}

async fn finish_h2_response(
    tunnel: &mut H2Receiver<'_>,
    allow_legacy_udp_reset: bool,
) -> Result<()> {
    loop {
        while let Some(frame) = decode_grpc_frame_from(tunnel.recv_buf, tunnel.max_frame_size)? {
            if frame.frame_type != FrameType::Padding {
                bail!("gRPC response contained data after terminal frame");
            }
        }
        match tunnel.recv_stream.data().await {
            Some(Ok(bytes)) => {
                let consumed = bytes.len();
                tunnel
                    .recv_stream
                    .flow_control()
                    .release_capacity(consumed)
                    .context("gRPC response flow control failed")?;
                tunnel.recv_buf.extend_from_slice(&bytes);
            }
            Some(Err(err))
                if allow_legacy_udp_reset
                    && err.is_reset()
                    && err.is_remote()
                    && tunnel.recv_buf.is_empty() =>
            {
                // Alpha.3 dropped its persistent UDP response after receiving
                // an explicit CloseFlow. Limit that compatibility exception to
                // this caller-selected close path.
                return Ok(());
            }
            Some(Err(err)) => {
                return Err(anyhow::Error::new(err).context("gRPC response body failed"));
            }
            None => break,
        }
    }

    if !tunnel.recv_buf.is_empty() {
        bail!("gRPC response ended with incomplete data");
    }

    let Some(trailers) = tunnel
        .recv_stream
        .trailers()
        .await
        .context("gRPC response trailers failed")?
    else {
        // Alpha.3 ended a complete response with DATA END_STREAM and did not
        // send gRPC trailers. Keep that wire behavior compatible.
        return Ok(());
    };

    let mut statuses = trailers.get_all("grpc-status").iter();
    match (statuses.next(), statuses.next()) {
        (Some(status), None) if status.as_bytes() == b"0" => Ok(()),
        (None, _) => bail!("gRPC response trailers missing status"),
        _ => bail!("gRPC response status was not successful"),
    }
}

async fn read_next_ws_frame(tunnel: &mut WsClientTunnel) -> Result<Option<Frame>> {
    loop {
        if let Some(frame) = Frame::decode_from(&mut tunnel.recv_buf, tunnel.max_frame_size)? {
            if frame.frame_type == FrameType::Padding {
                continue;
            }
            return Ok(Some(frame));
        }
        let Some(message) = tunnel.stream.next().await else {
            return Ok(None);
        };
        match message? {
            Message::Binary(bytes) => tunnel.recv_buf.extend_from_slice(&bytes),
            Message::Ping(payload) => {
                tunnel.stream.send(Message::Pong(payload)).await?;
            }
            Message::Close(_) => return Ok(None),
            _ => {}
        }
    }
}

pub(crate) fn validate_negotiated_max_frame_size(value: u32) -> Result<usize> {
    let value = value as usize;
    if value < DEFAULT_MAX_FRAME_SIZE {
        bail!("server negotiated max_frame_size below the client minimum");
    }
    if value > MAX_NEGOTIATED_FRAME_SIZE {
        bail!("server negotiated max_frame_size above the client limit");
    }
    Ok(value)
}

#[cfg(test)]
pub(crate) mod relay_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use http::{HeaderMap, HeaderValue};
    use maverick_core::auth::{ServerHello, ServerHelloV2};
    use maverick_core::config::{
        AuthV2Config, ClientAdvancedConfig, ClientAuthConfig, ClientCredentialRotationConfig,
        ClientServerConfig, LocalConfig, LogConfig, Mode, Socks5Config,
    };

    #[test]
    fn upload_study_keeps_each_payload_and_all_capacity_calls() {
        let mut rows = Vec::new();
        let polls = [2, 1, 1, 0, 11, 12, 14, 16, 16, 19, 4, 11, 12, 14, 16, 1];
        let first = upload_read(&mut rows, 10, 20, 65_000, polls).unwrap();
        upload_capacity(first, 22, 22);
        assert_eq!(&first[..8], &[65_000, 10, 20, 0, 0, 1, 0, 22]);
        upload_capacity(first, 24, 31);
        upload_capacity(first, 38, 45);
        upload_capacity(first, 47, 49);
        assert_eq!(&first[..8], &[65_000, 10, 20, 16, 7, 4, 0, 24]);
        assert_eq!(&first[8..], &polls);
        let next = upload_read(&mut rows, 55, 60, 536, [0; 16]).unwrap();
        assert_eq!(&next[..8], &[65_536, 55, 60, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn upload_study_does_not_overwrite_a_full_trace() {
        let mut rows = vec![[0; 24]; UPLOAD_LIMIT - 1];
        let last = *upload_read(&mut rows, 1, 2, 9, [0; 16]).unwrap();
        assert!(upload_read(&mut rows, 3, 4, 11, [0; 16]).is_none());
        assert_eq!(rows.len(), UPLOAD_LIMIT);
        assert_eq!(rows.last(), Some(&last));
    }

    fn client_config(secret: SecretString) -> ClientConfig {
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
                address: "example.com:443".into(),
                server_name: "example.com".into(),
                tunnel_path: "/assets/upload".into(),
                credential_id: "u_abc123".into(),
                secret,
                ca_cert: None,
                cert_pin: None,
            },
            auth: ClientAuthConfig::default(),
            log: LogConfig::default(),
            advanced: ClientAdvancedConfig::default(),
        }
    }

    #[tokio::test]
    async fn websocket_close_after_data_does_not_complete_tcp() -> Result<()> {
        use rustls::pki_types::PrivatePkcs8KeyDer;
        use tokio::io::AsyncReadExt;

        let identity = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        let tls = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![identity.cert.der().clone()],
                PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der()).into(),
            )?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let ca = tempfile::NamedTempFile::new()?;
        std::fs::write(ca.path(), identity.cert.pem())?;
        let mut config = client_config(SecretString::generate());
        config.server.address = listener.local_addr()?.to_string();
        config.server.server_name = "localhost".into();
        config.server.ca_cert = Some(ca.path().to_owned());
        let peer = async {
            let (socket, _) = listener.accept().await?;
            let stream = tokio_rustls::TlsAcceptor::from(std::sync::Arc::new(tls))
                .accept(socket)
                .await?;
            let mut ws = tokio_tungstenite::accept_async(stream).await?;
            let frame = Frame::new(FrameType::TcpData, 0, 1, Bytes::from_static(b"prefix"));
            ws.send(Message::Binary(frame.encode(DEFAULT_MAX_FRAME_SIZE)?))
                .await?;
            ws.close(None).await?;
            Ok::<_, anyhow::Error>(())
        };
        let client = async {
            let tunnel = ClientTunnel::CloudflareWs(Box::new(WsClientTunnel {
                stream: crate::ws_transport::connect(&config).await?.stream,
                recv_buf: BytesMut::new(),
                max_frame_size: DEFAULT_MAX_FRAME_SIZE,
                padding: RuntimePadding::disabled(),
                cover_traffic: RuntimeCoverTraffic::disabled(),
                batcher: RuntimeBatcher::disabled(),
            }));
            let (local, mut app) = tokio::io::duplex(64);
            let error =
                crate::session::relay_stream_and_tunnel(local, tunnel, Duration::from_secs(2))
                    .await
                    .expect_err("WebSocket close cannot substitute for TCP FIN");
            assert_eq!(
                error.to_string(),
                "WebSocket closed before TCP relay completion"
            );
            let mut delivered = Vec::new();
            app.read_to_end(&mut delivered).await?;
            assert_eq!(delivered, b"prefix");
            Ok::<_, anyhow::Error>(())
        };
        timeout(Duration::from_secs(5), async {
            tokio::try_join!(peer, client)
        })
        .await??;
        Ok(())
    }

    async fn test_h2_tunnel(
        first_message: Bytes,
        trailing_padding: bool,
        end_with_data: bool,
        trailers: Option<HeaderMap>,
        trailer_gate: Option<tokio::sync::oneshot::Receiver<()>>,
    ) -> Result<(
        ClientTunnel,
        tokio::task::JoinHandle<Result<()>>,
        tokio::task::JoinHandle<Result<()>>,
    )> {
        let (client_io, server_io) = tokio::io::duplex(16 * 1024);
        let server = tokio::spawn(async move {
            let mut connection = h2::server::handshake(server_io).await?;
            let (request, mut respond) = connection
                .accept()
                .await
                .context("client closed before sending a request")??;
            let held_request_body = request.into_body();
            let driver = tokio::spawn(async move {
                while let Some(request) = connection.accept().await {
                    request?;
                }
                Result::<()>::Ok(())
            });

            let response = http::Response::builder()
                .header("content-type", "application/grpc")
                .body(())?;
            let mut response_body = respond.send_response(response, false)?;
            response_body.send_data(first_message, end_with_data)?;
            if trailing_padding {
                response_body.send_data(
                    encode_grpc_frame(
                        Frame::new(FrameType::Padding, 0, 0, Bytes::from_static(b"pad")),
                        DEFAULT_MAX_FRAME_SIZE,
                    )?,
                    false,
                )?;
            }
            if let Some(gate) = trailer_gate {
                let _ = gate.await;
            }
            if let Some(trailers) = trailers {
                response_body.send_trailers(trailers)?;
            }

            drop(response_body);
            drop(held_request_body);
            driver.await??;
            Ok(())
        });

        // Force a large test response to consume multiple stream windows.
        let (mut sender, connection) = h2::client::Builder::new()
            .initial_window_size(4096)
            .handshake(client_io)
            .await?;
        let client = tokio::spawn(async move {
            connection.await?;
            Result::<()>::Ok(())
        });
        sender = sender.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, send_stream) = sender.send_request(request, false)?;
        let recv_stream = response.await?.into_body();
        drop(sender);

        let config = client_config(SecretString::generate());
        let tunnel = ClientTunnel::H2(Box::new(H2ClientTunnel {
            udp_sessions: false,
            send_stream,
            recv_stream,
            recv_buf: BytesMut::new(),
            max_frame_size: DEFAULT_MAX_FRAME_SIZE,
            padding: RuntimePadding::from_config(config.mode, &config.advanced.shaping),
            cover_traffic: RuntimeCoverTraffic::from_config(config.mode, &config.advanced.shaping),
            batcher: RuntimeBatcher::from_config(config.mode, &config.advanced.shaping),
            send_stall_timeout: Duration::from_secs(1),
            connection_lease: None,
        }));
        Ok((tunnel, server, client))
    }

    async fn finish_test_h2_tasks(
        tunnel: ClientTunnel,
        server: tokio::task::JoinHandle<Result<()>>,
        client: tokio::task::JoinHandle<Result<()>>,
    ) -> Result<()> {
        drop(tunnel);
        timeout(Duration::from_secs(1), server)
            .await
            .context("test H2 server did not stop")???;
        timeout(Duration::from_secs(1), client)
            .await
            .context("test H2 client did not stop")???;
        Ok(())
    }

    #[tokio::test]
    async fn fragmented_download_returns_credit_before_the_message_is_complete() -> Result<()> {
        use tokio::io::AsyncReadExt;
        let bytes: Vec<u8> = (0..32768).map(|i| (i / 97) as u8).collect();
        let (mut tunnel, server, client) = test_h2_tunnel(
            encode_grpc_frame(
                Frame::new(FrameType::TcpData, 0, 1, bytes.clone()),
                DEFAULT_MAX_FRAME_SIZE,
            )?,
            false,
            true,
            None,
            None,
        )
        .await?;
        let ClientTunnel::H2(ref mut inner) = tunnel else {
            unreachable!()
        };
        let (_, mut receiver) = inner.split(None);
        let idle = Duration::from_secs(2);
        let mut deferred = None;
        let batch = timeout(idle, receiver.read_tcp_batch(1, &mut deferred))
            .await??
            .context("expected a complete fragmented response")?;
        assert!(deferred.is_none());
        let (mut writer, mut reader) = tokio::io::duplex(97);
        let mut received = vec![0; bytes.len()];
        timeout(idle, async {
            tokio::try_join!(
                batch.write_all(&mut writer, idle, "test stalled", None),
                reader.read_exact(&mut received)
            )
        })
        .await??;
        assert_eq!(received, bytes);
        assert!(receiver.read_tcp_batch(1, &mut deferred).await?.is_none());
        finish_test_h2_tasks(tunnel, server, client).await
    }

    #[tokio::test]
    async fn a_truncated_download_is_not_an_empty_successful_response() -> Result<()> {
        let data = Frame::new(FrameType::TcpData, 0, 1, vec![7; 16384]);
        let prefix = encode_grpc_frame(data, DEFAULT_MAX_FRAME_SIZE)?.slice(..8192);
        let (mut tunnel, server, client) = test_h2_tunnel(prefix, false, true, None, None).await?;
        let ClientTunnel::H2(ref mut inner) = tunnel else {
            unreachable!()
        };
        let (_, mut receiver) = inner.split(None);
        let mut deferred = None;
        timeout(Duration::from_secs(2), async {
            assert!(receiver.read_tcp_batch(1, &mut deferred).await?.is_none());
            let error = receiver
                .read_next_frame()
                .await
                .expect_err("incomplete response");
            assert!(error.to_string().contains("incomplete data"));
            Result::<()>::Ok(())
        })
        .await??;
        finish_test_h2_tasks(tunnel, server, client).await
    }

    #[test]
    fn negotiated_frame_size_is_bounded() {
        assert_eq!(
            validate_negotiated_max_frame_size(DEFAULT_MAX_FRAME_SIZE as u32).unwrap(),
            DEFAULT_MAX_FRAME_SIZE
        );
        assert_eq!(
            validate_negotiated_max_frame_size(MAX_NEGOTIATED_FRAME_SIZE as u32).unwrap(),
            MAX_NEGOTIATED_FRAME_SIZE
        );
        assert!(validate_negotiated_max_frame_size((DEFAULT_MAX_FRAME_SIZE - 1) as u32).is_err());
        assert!(
            validate_negotiated_max_frame_size((MAX_NEGOTIATED_FRAME_SIZE + 1) as u32).is_err()
        );
    }

    #[tokio::test]
    async fn h2_runtime_failure_classification_uses_error_types() -> Result<()> {
        let stalled = anyhow::Error::new(H2SendStalled).context("outer operation failed");
        assert_eq!(
            classify_h2_runtime_failure(&stalled),
            Some(H2RuntimeFailureKind::SendStall)
        );
        let misleading_text =
            anyhow::anyhow!("h2 send stalled while waiting for receiver capacity");
        assert_eq!(classify_h2_runtime_failure(&misleading_text), None);

        let (client_io, server_io) = tokio::io::duplex(16 * 1024);
        let (reset_tx, reset_rx) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let mut connection = h2::server::handshake(server_io).await?;
            let (_request, mut respond) = connection
                .accept()
                .await
                .context("client closed before sending a request")??;
            let response = http::Response::builder()
                .header("content-type", "application/grpc")
                .body(())?;
            let mut response_body = respond.send_response(response, false)?;
            let resetter = tokio::spawn(async move {
                let _ = reset_rx.await;
                response_body.send_reset(h2::Reason::CANCEL);
            });
            while let Some(request) = connection.accept().await {
                request?;
            }
            resetter.await?;
            Result::<()>::Ok(())
        });

        let (mut sender, connection) = h2::client::handshake(client_io).await?;
        let client = tokio::spawn(connection);
        sender = sender.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, request_body) = sender.send_request(request, true)?;
        let response = response.await?;
        let config = client_config(SecretString::generate());
        let pool =
            crate::connection_manager::ClientTunnelPool::new(std::sync::Arc::new(config.clone()));
        let mut tunnel = ClientTunnel::H2(Box::new(H2ClientTunnel {
            udp_sessions: false,
            send_stream: request_body,
            recv_stream: response.into_body(),
            recv_buf: BytesMut::new(),
            max_frame_size: DEFAULT_MAX_FRAME_SIZE,
            padding: RuntimePadding::from_config(config.mode, &config.advanced.shaping),
            cover_traffic: RuntimeCoverTraffic::from_config(config.mode, &config.advanced.shaping),
            batcher: RuntimeBatcher::from_config(config.mode, &config.advanced.shaping),
            send_stall_timeout: Duration::from_secs(1),
            connection_lease: Some(pool.test_h2_runtime_metrics_lease()),
        }));
        reset_tx.send(()).expect("reset receiver dropped");
        let reset = timeout(Duration::from_secs(1), tunnel.read_next_frame())
            .await
            .context("remote H2 reset did not arrive")?
            .expect_err("remote H2 stream returned data instead of a reset");
        assert!(reset
            .downcast_ref::<h2::Error>()
            .is_some_and(h2::Error::is_reset));
        assert_eq!(
            classify_h2_runtime_failure(&reset),
            Some(H2RuntimeFailureKind::StreamReset)
        );
        let snapshot = pool.h2_snapshot();
        assert_eq!(snapshot.runtime_stream_resets, 1);
        assert_eq!(snapshot.runtime_send_stalls, 0);

        drop(tunnel);
        drop(sender);
        server.abort();
        client.abort();
        let _ = server.await;
        let _ = client.await;
        Ok(())
    }

    #[test]
    fn h2_tunnel_request_has_https_authority_and_http2_version() -> Result<()> {
        let config = client_config(SecretString::generate());
        let request = build_h2_tunnel_request(&config)?;

        assert_eq!(request.version(), http::Version::HTTP_2);
        assert_eq!(request.uri().scheme_str(), Some("https"));
        assert_eq!(
            request
                .uri()
                .authority()
                .map(|authority| authority.as_str()),
            Some("example.com")
        );
        assert_eq!(request.uri().path(), "/assets/upload");
        assert_eq!(request.headers()["content-type"], "application/grpc");
        assert_eq!(request.headers()["te"], "trailers");
        Ok(())
    }

    #[tokio::test]
    async fn h2_tunnel_request_preserves_https_authority_on_wire() -> Result<()> {
        let (client_io, server_io) = tokio::io::duplex(4096);
        let server = tokio::spawn(async move {
            let mut connection = h2::server::handshake(server_io).await?;
            let (request, mut respond) = connection
                .accept()
                .await
                .context("client closed before sending a request")??;

            assert_eq!(request.version(), http::Version::HTTP_2);
            assert_eq!(request.uri().scheme_str(), Some("https"));
            assert_eq!(
                request
                    .uri()
                    .authority()
                    .map(|authority| authority.as_str()),
                Some("example.com")
            );
            assert_eq!(request.uri().path(), "/assets/upload");

            respond.send_response(http::Response::new(()), true)?;
            while let Some(request) = connection.accept().await {
                request?;
            }
            Result::<()>::Ok(())
        });

        let (mut sender, connection) = h2::client::handshake(client_io).await?;
        let client = tokio::spawn(connection);
        let (response, _body) = sender.send_request(
            build_h2_tunnel_request(&client_config(SecretString::generate()))?,
            true,
        )?;

        assert!(response.await?.status().is_success());
        drop(sender);
        server.abort();
        client.abort();
        let _ = server.await;
        let _ = client.await;
        Ok(())
    }

    #[tokio::test]
    async fn h2_finish_drains_padding_and_waits_for_delayed_ok_trailer() -> Result<()> {
        let mut trailers = HeaderMap::new();
        trailers.insert("grpc-status", HeaderValue::from_static("0"));
        let (release_trailer, wait_for_release) = tokio::sync::oneshot::channel();
        let (mut tunnel, server, client) = test_h2_tunnel(
            encode_grpc_frame(
                Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()),
                DEFAULT_MAX_FRAME_SIZE,
            )?,
            true,
            false,
            Some(trailers),
            Some(wait_for_release),
        )
        .await?;

        let frame = timeout(Duration::from_secs(1), tunnel.read_next_frame())
            .await
            .context("terminal DATA did not arrive before the trailer")??
            .context("terminal DATA was missing")?;
        assert_eq!(frame.frame_type, FrameType::TcpFin);
        release_trailer
            .send(())
            .expect("test trailer receiver dropped");
        tunnel.finish_response().await?;

        finish_test_h2_tasks(tunnel, server, client).await
    }

    #[tokio::test]
    async fn h2_finish_accepts_alpha3_data_end_stream_without_trailer() -> Result<()> {
        let (mut tunnel, server, client) = test_h2_tunnel(
            encode_grpc_frame(
                Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()),
                DEFAULT_MAX_FRAME_SIZE,
            )?,
            false,
            true,
            None,
            None,
        )
        .await?;

        let frame = tunnel
            .read_next_frame()
            .await?
            .context("terminal DATA was missing")?;
        assert_eq!(frame.frame_type, FrameType::TcpFin);
        tunnel.finish_response().await?;

        finish_test_h2_tasks(tunnel, server, client).await
    }

    #[tokio::test]
    async fn h2_finish_rejects_nonzero_grpc_status_without_echoing_it() -> Result<()> {
        let mut trailers = HeaderMap::new();
        trailers.insert("grpc-status", HeaderValue::from_static("7"));
        trailers.insert(
            "grpc-message",
            HeaderValue::from_static("private upstream detail"),
        );
        let (mut tunnel, server, client) = test_h2_tunnel(
            encode_grpc_frame(
                Frame::new(FrameType::Error, 0, 1, Bytes::new()),
                DEFAULT_MAX_FRAME_SIZE,
            )?,
            false,
            false,
            Some(trailers),
            None,
        )
        .await?;

        let frame = tunnel
            .read_next_frame()
            .await?
            .context("terminal DATA was missing")?;
        assert_eq!(frame.frame_type, FrameType::Error);
        let error = tunnel
            .finish_response()
            .await
            .expect_err("nonzero grpc-status must fail");
        assert_eq!(error.to_string(), "gRPC response status was not successful");
        assert!(!error.to_string().contains("private upstream detail"));

        finish_test_h2_tasks(tunnel, server, client).await
    }

    #[tokio::test]
    async fn h2_finish_rejects_trailers_without_grpc_status() -> Result<()> {
        let mut trailers = HeaderMap::new();
        trailers.insert(
            "grpc-message",
            HeaderValue::from_static("private upstream detail"),
        );
        let (mut tunnel, server, client) = test_h2_tunnel(
            encode_grpc_frame(
                Frame::new(FrameType::Error, 0, 1, Bytes::new()),
                DEFAULT_MAX_FRAME_SIZE,
            )?,
            false,
            false,
            Some(trailers),
            None,
        )
        .await?;

        let frame = tunnel
            .read_next_frame()
            .await?
            .context("terminal DATA was missing")?;
        assert_eq!(frame.frame_type, FrameType::Error);
        let error = tunnel
            .finish_response()
            .await
            .expect_err("missing grpc-status must fail");
        assert_eq!(error.to_string(), "gRPC response trailers missing status");
        assert!(!error.to_string().contains("private upstream detail"));

        finish_test_h2_tasks(tunnel, server, client).await
    }

    #[tokio::test]
    async fn h2_send_times_out_when_receiver_never_releases_capacity() -> Result<()> {
        let (client_io, server_io) = tokio::io::duplex(4096);
        let server = tokio::spawn(async move {
            let mut builder = h2::server::Builder::new();
            builder.initial_window_size(0);
            let mut connection = builder.handshake::<_, Bytes>(server_io).await?;
            let (request, mut respond) = connection
                .accept()
                .await
                .context("client closed before sending a request")??;
            respond.send_response(http::Response::new(()), true)?;
            let held_request_body = request.into_body();
            while let Some(request) = connection.accept().await {
                request?;
            }
            drop(held_request_body);
            Result::<()>::Ok(())
        });

        let (mut sender, connection) = h2::client::handshake(client_io).await?;
        let client = tokio::spawn(connection);
        sender = sender.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, request_body) = sender.send_request(request, false)?;
        let response = response.await?;
        assert!(response.status().is_success());
        let config = client_config(SecretString::generate());
        let pool =
            crate::connection_manager::ClientTunnelPool::new(std::sync::Arc::new(config.clone()));
        let mut tunnel = ClientTunnel::H2(Box::new(H2ClientTunnel {
            udp_sessions: false,
            send_stream: request_body,
            recv_stream: response.into_body(),
            recv_buf: BytesMut::new(),
            max_frame_size: DEFAULT_MAX_FRAME_SIZE,
            padding: RuntimePadding::from_config(config.mode, &config.advanced.shaping),
            cover_traffic: RuntimeCoverTraffic::from_config(config.mode, &config.advanced.shaping),
            batcher: RuntimeBatcher::from_config(config.mode, &config.advanced.shaping),
            send_stall_timeout: Duration::from_millis(25),
            connection_lease: Some(pool.test_h2_runtime_metrics_lease()),
        }));

        let result = timeout(
            Duration::from_secs(1),
            tunnel.send_frame(
                Frame::new(
                    FrameType::TcpData,
                    0,
                    1,
                    Bytes::from_static(b"capacity must be granted"),
                ),
                true,
            ),
        )
        .await
        .context("H2 send did not honor its stall timeout")?;
        let error = result.expect_err("a zero receive window must stall the H2 send");
        assert!(error
            .to_string()
            .contains("h2 send stalled while waiting for receiver capacity"));
        assert!(error.downcast_ref::<H2SendStalled>().is_some());
        let snapshot = pool.h2_snapshot();
        assert_eq!(snapshot.runtime_send_stalls, 1);
        assert_eq!(snapshot.runtime_stream_resets, 0);

        drop(tunnel);
        drop(sender);
        server.abort();
        client.abort();
        let _ = server.await;
        let _ = client.await;
        Ok(())
    }

    // The peer and its deadline share a virtual clock. Keep the full payload
    // check and require progress over more than one timeout interval.
    #[tokio::test(start_paused = true)]
    async fn h2_send_timeout_resets_after_each_capacity_progress() -> Result<()> {
        const WINDOW_SIZE: u32 = 256;
        let (client_io, server_io) = tokio::io::duplex(16 * 1024);
        let (received_tx, received_rx) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let mut builder = h2::server::Builder::new();
            builder.initial_window_size(WINDOW_SIZE);
            let mut connection = builder.handshake::<_, Bytes>(server_io).await?;
            let (request, mut respond) = connection
                .accept()
                .await
                .context("client closed before sending a request")??;
            respond.send_response(http::Response::new(()), true)?;
            let mut request_body = request.into_body();
            tokio::spawn(async move {
                let mut received = BytesMut::new();
                while let Some(chunk) = request_body.data().await {
                    let chunk = chunk?;
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    request_body.flow_control().release_capacity(chunk.len())?;
                    received.extend_from_slice(&chunk);
                }
                let _ = received_tx.send(received);
                Result::<()>::Ok(())
            });
            while let Some(request) = connection.accept().await {
                request?;
            }
            Result::<()>::Ok(())
        });

        let (mut sender, connection) = h2::client::handshake(client_io).await?;
        let client = tokio::spawn(connection);
        sender = sender.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, mut request_body) = sender.send_request(request, false)?;
        assert!(response.await?.status().is_success());

        let payload = Bytes::from(vec![0x5a; 8 * 1024]);
        let stall_timeout = Duration::from_millis(150);
        let started = tokio::time::Instant::now();
        timeout(
            Duration::from_secs(3),
            send_h2_frame(
                &mut request_body,
                Frame::new(FrameType::TcpData, 0, 1, payload.clone()),
                DEFAULT_MAX_FRAME_SIZE,
                true,
                stall_timeout,
                None,
            ),
        )
        .await
        .context("H2 send did not finish while capacity kept advancing")??;
        assert!(
            started.elapsed() > stall_timeout,
            "the transfer must outlast one stall window to test progress resets"
        );

        let mut received = timeout(Duration::from_secs(1), received_rx)
            .await
            .context("server did not receive the complete H2 frame")??;
        let frame = decode_grpc_frame_from(&mut received, DEFAULT_MAX_FRAME_SIZE)?
            .context("server did not receive a complete Maverick frame")?;
        assert_eq!(frame.payload, payload);
        assert!(received.is_empty());

        drop(request_body);
        drop(sender);
        server.abort();
        client.abort();
        let _ = server.await;
        let _ = client.await;
        Ok(())
    }

    #[test]
    fn selected_features_must_have_been_requested() {
        assert!(!has_unrequested_feature_flags(0b0101, 0b0111));
        assert!(has_unrequested_feature_flags(0b1000, 0b0111));
    }

    #[test]
    fn client_handshake_rejects_unrequested_server_feature_flags() -> Result<()> {
        let secret = SecretString::generate();
        let config = client_config(secret.clone());
        let hello = ClientHandshake::new(&config, None)?;
        let client_nonce = match &hello.message {
            ClientHandshakeMessage::V1(hello) => hello.client_nonce,
            ClientHandshakeMessage::V2(_) => unreachable!("auth v2 is disabled"),
        };
        let accepted =
            ServerHello::new(&secret, &client_nonce, DEFAULT_MAX_FRAME_SIZE as u32, 1, 0)?;
        assert_eq!(
            hello.verify_server_hello(&accepted.encode())?,
            DEFAULT_MAX_FRAME_SIZE as u32
        );

        let unrequested_feature =
            ServerHello::new(&secret, &client_nonce, DEFAULT_MAX_FRAME_SIZE as u32, 1, 1)?;

        assert!(hello
            .verify_server_hello(&unrequested_feature.encode())
            .is_err());
        Ok(())
    }

    #[test]
    fn auth_v2_client_handshake_rejects_epoch_mismatch() -> Result<()> {
        let secret = SecretString::generate();
        let mut config = client_config(secret.clone());
        config.auth = ClientAuthConfig {
            channel_binding: Default::default(),
            v2: AuthV2Config {
                enabled: true,
                require: false,
                accepted_epochs: Vec::new(),
            },
            rotation: ClientCredentialRotationConfig {
                active_epoch: Some("202607".into()),
                ..ClientCredentialRotationConfig::default()
            },
        };
        let hello = ClientHandshake::new(&config, None)?;
        let client_nonce = match &hello.message {
            ClientHandshakeMessage::V2(hello) => hello.client_nonce,
            ClientHandshakeMessage::V1(_) => unreachable!("auth v2 is enabled"),
        };
        let wrong_epoch = ServerHelloV2::new(
            &secret,
            202608,
            &client_nonce,
            DEFAULT_MAX_FRAME_SIZE as u32,
            1,
            0,
            120,
        )?;

        assert!(hello.verify_server_hello(&wrong_epoch.encode()?).is_err());
        Ok(())
    }
    #[test]
    fn required_binding_rejects_unbound_server_hello() -> Result<()> {
        for v2 in [false, true] {
            for required in [false, true] {
                let secret = SecretString::generate();
                let mut config = client_config(secret.clone());
                config.auth.channel_binding.require = required;
                config.auth.v2.enabled = v2;
                if v2 {
                    config.auth.rotation.active_epoch = Some("202607".into());
                }
                let hello = ClientHandshake::new(&config, Some(TlsChannelBinding::new([7; 32])))?;
                let reply = match &hello.message {
                    ClientHandshakeMessage::V1(client) => ServerHello::new(
                        &secret,
                        &client.client_nonce,
                        DEFAULT_MAX_FRAME_SIZE as u32,
                        1,
                        0,
                    )?
                    .encode(),
                    ClientHandshakeMessage::V2(client) => ServerHelloV2::new(
                        &secret,
                        client.auth_epoch,
                        &client.client_nonce,
                        DEFAULT_MAX_FRAME_SIZE as u32,
                        1,
                        0,
                        120,
                    )?
                    .encode()?,
                };
                assert_eq!(hello.verify_server_hello(&reply).is_err(), required);
            }
        }
        Ok(())
    }
}
