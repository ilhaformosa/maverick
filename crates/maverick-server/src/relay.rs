use anyhow::{bail, Context, Result};
use bytes::{Bytes, BytesMut};
use futures_util::{stream::FuturesUnordered, FutureExt, StreamExt};
use http::{HeaderMap, HeaderValue};
use maverick_core::config::ServerEgressPolicyConfig;
use maverick_core::frame::{ErrorCode, Frame, FrameType, OpenTcpPayload, UdpPacketPayload};
use maverick_core::grpc::{decode_grpc_frame_from, encode_grpc_frame, TcpWriteBatch};
use maverick_core::padding::{RuntimeCoverTraffic, RuntimePadding};
use std::collections::VecDeque;
use std::error::Error as StdError;
use std::fmt;
use std::future::poll_fn;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::{lookup_host, TcpStream, UdpSocket};
use tokio::sync::Mutex;
use tokio::time::{sleep_until, timeout, Duration, Instant};

const TARGET_CONNECT_RACE_DELAY: Duration = Duration::from_millis(250);
pub(crate) const TARGET_OPEN_LATENCY_BUCKETS_MS: [u64; 10] =
    [10, 25, 50, 100, 250, 500, 1_000, 2_500, 5_000, 10_000];
const TARGET_OPEN_LATENCY_BUCKET_COUNT: usize = TARGET_OPEN_LATENCY_BUCKETS_MS.len() + 1;

#[derive(Debug)]
pub struct RateLimiter {
    bytes_per_second: u64,
    next_available: Mutex<Instant>,
    #[cfg(all(feature = "experimental-h3", any(target_os = "linux", test)))]
    notices: Option<ResponseNotices>,
}

#[cfg(all(feature = "experimental-h3", any(target_os = "linux", test)))]
#[derive(Debug)]
struct ResponseNotices {
    timer: Arc<crate::response_timer::ResponseTimer>,
    pending: AtomicU64,
    #[cfg(test)]
    selected: AtomicU64,
}

#[cfg(all(feature = "experimental-h3", any(target_os = "linux", test)))]
struct Reservation<'a>(&'a ResponseNotices);

#[cfg(all(feature = "experimental-h3", any(target_os = "linux", test)))]
impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        // Cancelling a wait releases only the notification slot. The
        // account's reserved byte time is unchanged.
        self.0.pending.fetch_sub(1, Ordering::Relaxed);
    }
}

#[cfg(all(feature = "experimental-h3", any(target_os = "linux", test)))]
impl ResponseNotices {
    // Called while the account's deadline lock is still held. Count every
    // wait, including uploads, datagrams, and other transports.
    fn reserve(&self, eligible: bool) -> (Reservation<'_>, bool) {
        let pending = self.pending.fetch_add(1, Ordering::Relaxed);
        (Reservation(self), eligible && pending == 0)
    }
}

#[derive(Clone)]
pub struct TunnelRelayPolicy {
    pub idle_timeout: Duration,
    pub rate_limiter: Option<Arc<RateLimiter>>,
    pub padding: RuntimePadding,
    pub cover_traffic: RuntimeCoverTraffic,
    pub shaping_metrics: Option<ShapingMetricSinks>,
}

#[derive(Clone)]
pub struct ShapingMetricSinks {
    pub padding_frames: Arc<AtomicU64>,
    pub padding_bytes: Arc<AtomicU64>,
    pub cover_traffic_padding_frames: Arc<AtomicU64>,
    pub cover_traffic_padding_bytes: Arc<AtomicU64>,
}

#[derive(Clone)]
pub(crate) struct TargetOpenMetricSinks {
    pub(crate) resolution_timeouts: Arc<AtomicU64>,
    pub(crate) resolution_failures: Arc<AtomicU64>,
    pub(crate) connect_timeouts: Arc<AtomicU64>,
    pub(crate) connect_failures: Arc<AtomicU64>,
    pub(crate) resolution_latency: CumulativeLatencyMetric,
    pub(crate) connect_latency: CumulativeLatencyMetric,
}

#[derive(Clone, Debug)]
pub(crate) struct CumulativeLatencyMetric {
    count: Arc<AtomicU64>,
    sum_ms: Arc<AtomicU64>,
    cumulative_buckets: Arc<[AtomicU64; TARGET_OPEN_LATENCY_BUCKET_COUNT]>,
}

impl Default for CumulativeLatencyMetric {
    fn default() -> Self {
        Self {
            count: Arc::new(AtomicU64::new(0)),
            sum_ms: Arc::new(AtomicU64::new(0)),
            cumulative_buckets: Arc::new(std::array::from_fn(|_| AtomicU64::new(0))),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CumulativeLatencySnapshot {
    pub(crate) count: u64,
    pub(crate) sum_ms: u64,
    pub(crate) cumulative_buckets: [u64; TARGET_OPEN_LATENCY_BUCKET_COUNT],
}

impl CumulativeLatencyMetric {
    pub(crate) fn record(&self, elapsed: Duration) {
        let elapsed_ms = elapsed.as_millis().min(u64::MAX as u128) as u64;
        self.count.fetch_add(1, Ordering::Relaxed);
        self.sum_ms.fetch_add(elapsed_ms, Ordering::Relaxed);
        for (index, bound_ms) in TARGET_OPEN_LATENCY_BUCKETS_MS.iter().enumerate() {
            if elapsed <= Duration::from_millis(*bound_ms) {
                self.cumulative_buckets[index].fetch_add(1, Ordering::Relaxed);
            }
        }
        self.cumulative_buckets[TARGET_OPEN_LATENCY_BUCKET_COUNT - 1]
            .fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn snapshot(&self) -> CumulativeLatencySnapshot {
        CumulativeLatencySnapshot {
            count: self.count.load(Ordering::Relaxed),
            sum_ms: self.sum_ms.load(Ordering::Relaxed),
            cumulative_buckets: std::array::from_fn(|index| {
                self.cumulative_buckets[index].load(Ordering::Relaxed)
            }),
        }
    }
}

#[derive(Debug)]
pub(crate) struct H2SendStall;

impl fmt::Display for H2SendStall {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("h2 send stalled while waiting for receiver capacity")
    }
}

impl StdError for H2SendStall {}

#[derive(Debug)]
pub(crate) struct H2PeerReset;

impl fmt::Display for H2PeerReset {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("h2 peer reset while receive processing was paused")
    }
}

impl StdError for H2PeerReset {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TargetOpenFailureKind {
    ResolutionTimeout,
    ResolutionFailure,
    EgressPolicyRejected,
    ConnectTimeout,
    ConnectFailure,
}

#[derive(Debug)]
struct TargetOpenFailure {
    kind: TargetOpenFailureKind,
    source: Option<io::Error>,
}

impl TargetOpenFailure {
    fn new(kind: TargetOpenFailureKind) -> Self {
        Self { kind, source: None }
    }

    fn with_source(kind: TargetOpenFailureKind, source: io::Error) -> Self {
        Self {
            kind,
            source: Some(source),
        }
    }
}

impl fmt::Display for TargetOpenFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.kind {
            TargetOpenFailureKind::ResolutionTimeout => "target resolution timed out",
            TargetOpenFailureKind::ResolutionFailure => "target resolution failed",
            TargetOpenFailureKind::EgressPolicyRejected => "egress policy rejected target",
            TargetOpenFailureKind::ConnectTimeout => "target connect timed out",
            TargetOpenFailureKind::ConnectFailure => "target connect failed",
        })
    }
}

impl StdError for TargetOpenFailure {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.source
            .as_ref()
            .map(|source| source as &(dyn StdError + 'static))
    }
}

impl TargetOpenMetricSinks {
    fn record(&self, kind: TargetOpenFailureKind) {
        let counter = match kind {
            TargetOpenFailureKind::ResolutionTimeout => Some(&self.resolution_timeouts),
            TargetOpenFailureKind::ResolutionFailure => Some(&self.resolution_failures),
            TargetOpenFailureKind::EgressPolicyRejected => None,
            TargetOpenFailureKind::ConnectTimeout => Some(&self.connect_timeouts),
            TargetOpenFailureKind::ConnectFailure => Some(&self.connect_failures),
        };
        if let Some(counter) = counter {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl ShapingMetricSinks {
    fn record_padding(&self, emission: PaddingEmission) {
        let total_frames = emission.padding_frames + emission.cover_traffic_padding_frames;
        let total_bytes = emission.padding_bytes + emission.cover_traffic_padding_bytes;
        if total_frames > 0 {
            self.padding_frames
                .fetch_add(total_frames as u64, Ordering::Relaxed);
        }
        if total_bytes > 0 {
            self.padding_bytes
                .fetch_add(total_bytes as u64, Ordering::Relaxed);
        }
        if emission.cover_traffic_padding_frames > 0 {
            self.cover_traffic_padding_frames.fetch_add(
                emission.cover_traffic_padding_frames as u64,
                Ordering::Relaxed,
            );
        }
        if emission.cover_traffic_padding_bytes > 0 {
            self.cover_traffic_padding_bytes.fetch_add(
                emission.cover_traffic_padding_bytes as u64,
                Ordering::Relaxed,
            );
        }
    }
}

impl TunnelRelayPolicy {
    pub fn record_padding(&self, emission: PaddingEmission) {
        if let Some(metrics) = &self.shaping_metrics {
            metrics.record_padding(emission);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PaddingEmission {
    pub padding_frames: usize,
    pub padding_bytes: usize,
    pub cover_traffic_padding_frames: usize,
    pub cover_traffic_padding_bytes: usize,
}

impl RateLimiter {
    pub fn new(bytes_per_second: u64) -> Self {
        Self {
            bytes_per_second,
            next_available: Mutex::new(Instant::now()),
            #[cfg(all(feature = "experimental-h3", any(target_os = "linux", test)))]
            notices: None,
        }
    }

    #[cfg(all(feature = "experimental-h3", any(target_os = "linux", test)))]
    pub(crate) fn with_response_timer(
        mut self,
        timer: Option<&Arc<crate::response_timer::ResponseTimer>>,
    ) -> Self {
        let delay = self.delay_for(16 * 1024);
        if !delay.is_zero() && delay < Duration::from_millis(1) {
            self.notices = timer.map(|timer| ResponseNotices {
                timer: Arc::clone(timer),
                pending: AtomicU64::new(0),
                #[cfg(test)]
                selected: AtomicU64::new(0),
            });
        }
        self
    }

    #[cfg(all(feature = "experimental-h3", test))]
    pub(crate) fn notice_state(&self) -> (u64, u64, Instant) {
        let notices = self.notices.as_ref().unwrap();
        (
            notices.pending.load(Ordering::Relaxed),
            notices.selected.load(Ordering::Relaxed),
            *self.next_available.try_lock().unwrap(),
        )
    }

    pub fn delay_for(&self, bytes: usize) -> Duration {
        if bytes == 0 {
            return Duration::ZERO;
        }
        Duration::from_secs_f64(bytes as f64 / self.bytes_per_second as f64)
    }

    pub async fn throttle(&self, bytes: usize) {
        self.wait_for(bytes, false).await;
    }

    pub(crate) async fn wait_for(&self, bytes: usize, _response: bool) {
        let delay = self.delay_for(bytes);
        if delay.is_zero() {
            return;
        }
        let mut next_available = self.next_available.lock().await;
        let now = Instant::now();
        let start_at = (*next_available).max(now);
        let wake_at = start_at + delay;
        *next_available = wake_at;
        #[cfg(all(feature = "experimental-h3", any(target_os = "linux", test)))]
        if let Some(notices) = &self.notices {
            let (_reservation, notify) =
                notices.reserve(_response && bytes == 16 * 1024 && start_at == now);
            drop(next_available);
            if notify {
                #[cfg(test)]
                notices.selected.fetch_add(1, Ordering::Relaxed);
                notices.timer.wait(wake_at).await;
            } else {
                sleep_until(wake_at).await;
            }
            return;
        }
        drop(next_available);
        sleep_until(wake_at).await;
    }
}

pub async fn open_target(
    open: &OpenTcpPayload,
    timeout_ms: u64,
    egress: &ServerEgressPolicyConfig,
) -> Result<TcpStream> {
    open_target_inner(open, timeout_ms, egress, None).await
}

pub(crate) async fn open_target_with_metrics(
    open: &OpenTcpPayload,
    timeout_ms: u64,
    egress: &ServerEgressPolicyConfig,
    metrics: &TargetOpenMetricSinks,
) -> Result<TcpStream> {
    open_target_inner(open, timeout_ms, egress, Some(metrics)).await
}

async fn open_target_inner(
    open: &OpenTcpPayload,
    timeout_ms: u64,
    egress: &ServerEgressPolicyConfig,
    metrics: Option<&TargetOpenMetricSinks>,
) -> Result<TcpStream> {
    let authority = open.target.to_authority(open.port);
    let resolution_started = Instant::now();
    let addrs = match resolve_allowed_authority_classified(&authority, timeout_ms, egress).await {
        Ok(addrs) => {
            if let Some(metrics) = metrics {
                metrics
                    .resolution_latency
                    .record(resolution_started.elapsed());
            }
            addrs
        }
        Err(failure) => {
            if let Some(metrics) = metrics {
                metrics.record(failure.kind);
            }
            return Err(anyhow::Error::new(failure).context("resolve target"));
        }
    };
    let connect_started = Instant::now();
    match connect_with_timeout(
        connect_target_addresses(addrs, TARGET_CONNECT_RACE_DELAY, connect_target_tcp),
        Duration::from_millis(timeout_ms).saturating_sub(resolution_started.elapsed()),
    )
    .await
    {
        Ok(target) => {
            if let Some(metrics) = metrics {
                metrics.connect_latency.record(connect_started.elapsed());
            }
            Ok(target)
        }
        Err(failure) => {
            if let Some(metrics) = metrics {
                metrics.record(failure.kind);
            }
            Err(anyhow::Error::new(failure))
        }
    }
}

async fn connect_target_tcp(addr: SocketAddr) -> io::Result<TcpStream> {
    let target = TcpStream::connect(addr).await?;
    target.set_nodelay(true).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("enable TCP_NODELAY on target connection: {error}"),
        )
    })?;
    Ok(target)
}

pub(super) struct TcpFlow {
    pub id: u64,
    pub initial_data: Bytes,
}

impl TcpFlow {
    // The prefix is the first upload on an admitted flow. Return it through
    // the regular relay path so rate limits, backpressure and FIN ordering apply.
    pub async fn next_upload<E>(
        &mut self,
        read_frame: impl Future<Output = Result<Option<Frame>, E>>,
    ) -> Result<Option<Frame>, E> {
        match self.take_initial_frame() {
            Some(frame) => Ok(Some(frame)),
            None => read_frame.await,
        }
    }

    pub fn take_initial_frame(&mut self) -> Option<Frame> {
        (!self.initial_data.is_empty()).then(|| {
            Frame::new(
                FrameType::TcpData,
                0,
                self.id,
                std::mem::take(&mut self.initial_data),
            )
        })
    }
}

pub async fn relay_target_and_tunnel(
    target: TcpStream,
    send_stream: h2::SendStream<Bytes>,
    recv_stream: h2::RecvStream,
    recv_buf: BytesMut,
    max_frame_size: usize,
    flow_id: u64,
    policy: TunnelRelayPolicy,
) -> Result<()> {
    relay_halves_and_tunnel(
        target.into_split(),
        send_stream,
        H2Upload {
            stream: recv_stream,
            buffered: recv_buf,
            demand: None,
        },
        max_frame_size,
        TcpFlow {
            id: flow_id,
            initial_data: Bytes::new(),
        },
        policy,
    )
    .await
}

pub(super) struct H2Upload {
    pub stream: h2::RecvStream,
    pub buffered: BytesMut,
    pub demand: Option<Arc<tokio::sync::Notify>>,
}

pub(super) async fn relay_halves_and_tunnel<R, W>(
    (mut target_read, target_write): (R, W),
    mut send_stream: h2::SendStream<Bytes>,
    upload: H2Upload,
    max_frame_size: usize,
    mut flow: TcpFlow,
    policy: TunnelRelayPolicy,
) -> Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let H2Upload {
        stream: mut recv_stream,
        buffered: mut recv_buf,
        mut demand,
    } = upload;
    // Ordinary requests never need to compete for the extra window.
    let mut until_bulk = 1024 * 1024usize;
    let flow_id = flow.id;
    let mut target_write = Some(target_write);
    // Only one write can own the target at a time. Keep its future in
    // the relay so a partial write survives a turn in the other direction.
    let mut pending_target_write = std::pin::pin!(None);
    let limiter = policy.rate_limiter.as_deref();
    let mut response_delay = std::pin::pin!(None);
    let paced = policy.padding.is_enabled() || policy.rate_limiter.is_some();
    let unshaped = !paced && !policy.cover_traffic.is_enabled();
    let mut deferred = None;
    let chunk_size = if unshaped {
        max_frame_size.min(maverick_core::grpc::H2_RESPONSE_READ)
    } else {
        maverick_core::grpc::tcp_read_size(max_frame_size, paced)
    };
    let full_read = if unshaped {
        max_frame_size.min(64 * 1024)
    } else {
        chunk_size
    };
    let mut target_buf = BytesMut::new();
    let mut client_eof = false;
    let mut target_eof = false;
    let mut response_ended = false;
    let mut pending_send: Option<PendingH2Send> = None;
    let mut send_deadline = None;

    loop {
        if client_eof && response_ended {
            break;
        }
        let desired_capacity = pending_send
            .as_ref()
            .map(|pending| pending.prefix.front().unwrap_or(&pending.data))
            .map_or(0, Bytes::len);
        let sending = pending_send.is_some() && response_delay.is_none();
        let receive_paused = client_eof || pending_target_write.is_some();
        // While response data is waiting for credit, progress on the
        // upload must not renew its deadline. A quiet response with no
        // waiting data still shares the ordinary bidirectional idle timer.
        let idle =
            send_deadline.map_or_else(|| tokio::time::sleep(policy.idle_timeout), sleep_until);
        if sending {
            send_deadline = Some(idle.deadline());
        }
        tokio::select! {
            _ = idle, if sending || (pending_target_write.is_none() && response_delay.is_none()) => {
                if sending {
                    return Err(H2SendStall.into());
                }
                break;
            }

            // Rate waits belong to their direction. Keep a single reservation
            // across other events and watch for resets throughout the wait.
            _ = async {
                response_delay.as_mut().as_pin_mut().expect("pending response delay").await
            }, if response_delay.is_some() => {
                response_delay.set(None);
            }

            written = async {
                pending_target_write.as_mut().as_pin_mut().expect("pending target write").await
            },
                if pending_target_write.is_some() =>
            {
                target_write = Some(written?);
                pending_target_write.set(None);
            }

            capacity = async {
                if sending {
                    wait_h2_capacity(&mut send_stream, desired_capacity).await
                } else {
                    // FIN and target backpressure pause DATA reads, but must
                    // not prevent a peer reset from releasing this relay.
                    let reason = poll_fn(|cx| send_stream.poll_reset(cx)).await?;
                    Err(anyhow::Error::new(h2::Error::from(reason)).context(H2PeerReset))
                }
            }, if sending || receive_paused =>
            {
                let capacity = capacity?;
                if capacity == 0 {
                    continue;
                }
                let pending = pending_send.as_mut().expect("pending H2 send");
                let front = pending.prefix.front_mut().unwrap_or(&mut pending.data);
                // h2 splits at the peer's DATA limit. Peers that advertise
                // larger frames can now receive a whole message at once.
                let chunk = front.split_to(capacity.min(front.len()));
                send_stream.send_data(chunk, false)?;
                send_deadline = None;
                if front.is_empty() && !pending.prefix.is_empty() {
                    pending.prefix.pop_front();
                }
                if pending.data.is_empty() {
                    let completed = pending_send.take().expect("completed H2 send");
                    policy.record_padding(completed.emission);
                    if completed.end_stream {
                        // The Maverick terminal frame is complete. Close the
                        // outer gRPC response with trailers, never DATA
                        // END_STREAM.
                        send_grpc_ok_trailers(&mut send_stream)?;
                        response_ended = true;
                    }
                }
            }

            target_read_result = maverick_core::grpc::read_tcp_block(
                &mut target_read, &mut target_buf, flow_id, chunk_size, full_read
            ),
                if pending_send.is_none() && !target_eof =>
            {
                let (data, n) = target_read_result?;
                if n == 0 {
                    target_eof = true;
                } else if let Some(limiter) = limiter {
                    response_delay.set(Some(limiter.throttle(n)));
                }
                pending_send = Some(prepare_frame_with_padding(
                    data, n, max_frame_size,
                    &policy.padding,
                    &policy.cover_traffic,
                )?);
            }

            tunnel_frame = async {
                match deferred.take() {
                    Some(result) => result,
                    None => flow.next_upload(read_next_frame(&mut recv_stream, &mut recv_buf, max_frame_size)).await,
                }
            },
                if !client_eof && pending_target_write.is_none() =>
            {
                if pending_send.is_some() {
                    send_stream.reserve_capacity(0);
                }
                match tunnel_frame? {
                    Some(frame) if frame.flow_id == flow_id => {
                        match frame.frame_type {
                            FrameType::TcpData => {
                                let mut writer = target_write.take().expect("available target writer");
                                let idle_timeout = policy.idle_timeout;
                                let batch = TcpWriteBatch::collect(
                                    frame,
                                    unshaped && max_frame_size <= 64 * 1024 && writer.is_write_vectored(),
                                    || read_next_frame(&mut recv_stream, &mut recv_buf, max_frame_size).now_or_never(),
                                    &mut deferred,
                                );
                                if demand.is_some() {
                                    until_bulk = until_bulk.saturating_sub(batch.payload_bytes());
                                    if until_bulk == 0 {
                                        if let Some(notify) = demand.take() {
                                            notify.notify_one();
                                        }
                                    }
                                }
                                pending_target_write.set(Some(async move {
                                    if let Some(limiter) = limiter {
                                        limiter.throttle(batch.payload_bytes()).await;
                                    }
                                    batch.write_all(&mut writer, idle_timeout, "target relay write timed out", None).await?;
                                    Ok::<_, io::Error>(writer)
                                }));
                            }
                            FrameType::TcpFin => {
                                target_write.as_mut().expect("available target writer").shutdown().await?;
                                client_eof = true;
                            }
                            FrameType::CloseFlow => {
                                target_write.as_mut().expect("available target writer").shutdown().await?;
                                // Never splice a terminal frame into a possibly
                                // partial DATA message or send trailers twice.
                                if !response_ended && !sending {
                                    let emission = send_frame_with_padding(
                                        &mut send_stream,
                                        Frame::new(FrameType::CloseFlow, 0, flow_id, Bytes::new()),
                                        max_frame_size, false, policy.idle_timeout,
                                        &policy.padding, &policy.cover_traffic,
                                    ).await?;
                                    policy.record_padding(emission);
                                    send_grpc_ok_trailers(&mut send_stream)?;
                                }
                                break;
                            }
                            FrameType::Error | FrameType::TcpReset => {
                                let _ = target_write.as_mut().expect("available target writer").shutdown().await;
                                break;
                            }
                            _ => {}
                        }
                    }
                    Some(_) => {}
                    None => {
                        let _ = target_write.as_mut().expect("available target writer").shutdown().await;
                        // Request EOS without a Maverick FIN/CloseFlow is an
                        // abrupt protocol end. Dropping the still-open response
                        // stream makes h2 send RST_STREAM instead of a false
                        // grpc-status: 0.
                        break;
                    }
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn send_grpc_ok_trailers(stream: &mut h2::SendStream<Bytes>) -> Result<()> {
    let mut trailers = HeaderMap::new();
    trailers.insert("grpc-status", HeaderValue::from_static("0"));
    stream.send_trailers(trailers)?;
    Ok(())
}

// At most two full response reads, including ordinary HTTP/2 framing.
pub(super) const H2_WRITE_BATCH: usize = 128 * 1024;

// A read takes what is ready, even for a short handshake or a control
// frame. Drain the pipe before closing TLS. A blocked peer must not
// outlive the write deadline after the H2 connection finishes.
pub(super) async fn forward_h2_writes(
    mut source: impl AsyncRead + Unpin,
    mut writer: impl AsyncWrite + Unpin,
    idle: Duration,
) -> Result<()> {
    use tokio::io::AsyncReadExt;
    let mut bytes = vec![0; H2_WRITE_BATCH];
    loop {
        let n = source.read(&mut bytes).await?;
        if n == 0 {
            timeout(idle, writer.shutdown())
                .await
                .context("H2 shutdown timed out")??;
            return Ok(());
        }
        write_all_with_idle_timeout(&mut writer, &bytes[..n], idle, "H2 write timed out").await?;
        timeout(idle, writer.flush())
            .await
            .context("H2 flush timed out")??;
    }
}

pub(super) async fn write_all_with_idle_timeout<W>(
    writer: &mut W,
    mut bytes: &[u8],
    idle_timeout: Duration,
    timeout_context: &'static str,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    while !bytes.is_empty() {
        let written = timeout(idle_timeout, writer.write(bytes))
            .await
            .context(timeout_context)??;
        if written == 0 {
            bail!("relay writer closed before the frame was complete");
        }
        bytes = &bytes[written..];
    }
    Ok(())
}

struct PendingH2Send {
    prefix: VecDeque<Bytes>,
    data: Bytes,
    end_stream: bool,
    emission: PaddingEmission,
}

fn prepare_frame_with_padding(
    data: Bytes,
    n: usize,
    max_frame_size: usize,
    padding: &RuntimePadding,
    cover_traffic: &RuntimeCoverTraffic,
) -> Result<PendingH2Send> {
    let end_stream = n == 0;
    let kind = if end_stream {
        FrameType::TcpFin
    } else {
        FrameType::TcpData
    };
    let mut frames = VecDeque::new();
    let mut emission = PaddingEmission::default();
    if let Some(padding_frame) = padding.padding_frame(kind, n, max_frame_size) {
        emission.padding_frames += 1;
        emission.padding_bytes += padding_frame.payload.len();
        frames.push_back(encode_grpc_frame(padding_frame, max_frame_size)?);
    }
    for cover_frame in cover_traffic.padding_frames(kind, n, max_frame_size) {
        emission.cover_traffic_padding_frames += 1;
        emission.cover_traffic_padding_bytes += cover_frame.payload.len();
        frames.push_back(encode_grpc_frame(cover_frame, max_frame_size)?);
    }
    Ok(PendingH2Send {
        prefix: frames,
        data,
        end_stream,
        emission,
    })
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

pub async fn send_frame(
    stream: &mut h2::SendStream<Bytes>,
    frame: Frame,
    max_frame_size: usize,
    end_stream: bool,
    stall_timeout: Duration,
) -> Result<()> {
    send_bytes_with_capacity(
        stream,
        encode_grpc_frame(frame, max_frame_size)?,
        end_stream,
        stall_timeout,
    )
    .await?;
    Ok(())
}

async fn send_bytes_with_capacity(
    stream: &mut h2::SendStream<Bytes>,
    mut bytes: Bytes,
    end_stream: bool,
    stall_timeout: Duration,
) -> Result<()> {
    if bytes.is_empty() {
        stream.send_data(bytes, end_stream)?;
        return Ok(());
    }

    while !bytes.is_empty() {
        let capacity = match timeout(stall_timeout, wait_h2_capacity(stream, bytes.len())).await {
            Ok(result) => result?,
            Err(_) => {
                stream.reserve_capacity(0);
                return Err(H2SendStall.into());
            }
        };
        if capacity == 0 {
            continue;
        }
        let chunk_len = capacity.min(bytes.len());
        let chunk = bytes.split_to(chunk_len);
        stream.send_data(chunk, end_stream && bytes.is_empty())?;
    }
    Ok(())
}

pub async fn send_frame_with_padding(
    stream: &mut h2::SendStream<Bytes>,
    frame: Frame,
    max_frame_size: usize,
    end_stream: bool,
    stall_timeout: Duration,
    padding: &RuntimePadding,
    cover_traffic: &RuntimeCoverTraffic,
) -> Result<PaddingEmission> {
    let mut emission = PaddingEmission::default();
    if let Some(padding_frame) =
        padding.padding_frame(frame.frame_type, frame.payload.len(), max_frame_size)
    {
        emission.padding_frames += 1;
        emission.padding_bytes += padding_frame.payload.len();
        send_frame(stream, padding_frame, max_frame_size, false, stall_timeout).await?;
    }
    for cover_frame in
        cover_traffic.padding_frames(frame.frame_type, frame.payload.len(), max_frame_size)
    {
        emission.cover_traffic_padding_frames += 1;
        emission.cover_traffic_padding_bytes += cover_frame.payload.len();
        send_frame(stream, cover_frame, max_frame_size, false, stall_timeout).await?;
    }
    send_frame(stream, frame, max_frame_size, end_stream, stall_timeout).await?;
    Ok(emission)
}

pub async fn read_next_frame(
    stream: &mut h2::RecvStream,
    buf: &mut BytesMut,
    max_frame_size: usize,
) -> Result<Option<Frame>> {
    read_next_frame_impl(stream, buf, max_frame_size, None, usize::MAX).await
}

pub async fn read_next_frame_capturing(
    stream: &mut h2::RecvStream,
    buf: &mut BytesMut,
    max_frame_size: usize,
    capture: &mut BytesMut,
    max_capture_size: usize,
) -> Result<Option<Frame>> {
    read_next_frame_impl(stream, buf, max_frame_size, Some(capture), max_capture_size).await
}

async fn read_next_frame_impl(
    stream: &mut h2::RecvStream,
    buf: &mut BytesMut,
    max_frame_size: usize,
    mut capture: Option<&mut BytesMut>,
    max_capture_size: usize,
) -> Result<Option<Frame>> {
    loop {
        if let Some(frame) = decode_grpc_frame_from(buf, max_frame_size)? {
            if frame.frame_type == FrameType::Padding {
                continue;
            }
            return Ok(Some(frame));
        }
        match stream.data().await {
            Some(Ok(bytes)) => {
                let consumed = bytes.len();
                if let Some(capture) = capture.as_deref_mut() {
                    if consumed > max_capture_size.saturating_sub(capture.len()) {
                        bail!("captured tunnel request body exceeded size limit");
                    }
                    capture.extend_from_slice(&bytes);
                }
                stream.flow_control().release_capacity(consumed)?;
                if let Some(frame) =
                    maverick_core::grpc::receive_grpc_data(buf, bytes, max_frame_size)?
                {
                    if frame.frame_type != FrameType::Padding {
                        return Ok(Some(frame));
                    }
                }
            }
            Some(Err(err)) => return Err(err.into()),
            None => return Ok(None),
        }
    }
}

pub fn error_frame(flow_id: u64, code: ErrorCode) -> Frame {
    Frame::new(FrameType::Error, 0, flow_id, code.encode())
}

pub async fn relay_dns_query(
    query: &[u8],
    upstream: &str,
    timeout_ms: u64,
    egress: &ServerEgressPolicyConfig,
) -> Result<Bytes> {
    let upstream = first_allowed_addr(upstream, timeout_ms, egress).await?;
    let socket = bind_udp_for_target(upstream).await?;
    socket.connect(upstream).await?;
    socket.send(query).await?;
    let mut buf = vec![0u8; 65_535];
    let len = timeout(Duration::from_millis(timeout_ms), socket.recv(&mut buf))
        .await
        .context("DNS upstream timed out")??;
    buf.truncate(len);
    Ok(Bytes::from(buf))
}

pub async fn relay_udp_packet(
    packet: &UdpPacketPayload,
    timeout_ms: u64,
    egress: &ServerEgressPolicyConfig,
) -> Result<UdpPacketPayload> {
    let authority = packet.target.to_authority(packet.port);
    let target = first_allowed_addr(&authority, timeout_ms, egress).await?;
    let socket = bind_udp_for_target(target).await?;
    socket.connect(target).await?;
    socket.send(&packet.data).await?;
    let mut buf = vec![0u8; 65_535];
    let len = timeout(Duration::from_millis(timeout_ms), socket.recv(&mut buf))
        .await
        .context("UDP target timed out")??;
    buf.truncate(len);
    Ok(UdpPacketPayload::new(
        packet.target.clone(),
        packet.port,
        Bytes::from(buf),
    ))
}

pub(crate) async fn bind_udp_for_target(target: SocketAddr) -> Result<UdpSocket> {
    let bind_addr = match (target.is_ipv4(), target.ip().is_loopback()) {
        (true, true) => "127.0.0.1:0",
        (false, true) => "[::1]:0",
        (true, false) => "0.0.0.0:0",
        (false, false) => "[::]:0",
    };
    UdpSocket::bind(bind_addr)
        .await
        .with_context(|| format!("bind UDP relay socket for {target}"))
}

pub(crate) async fn first_allowed_addr(
    authority: &str,
    timeout_ms: u64,
    egress: &ServerEgressPolicyConfig,
) -> Result<SocketAddr> {
    let addrs = resolve_allowed_authority(authority, timeout_ms, egress).await?;
    addrs
        .into_iter()
        .next()
        .context("allowed address set unexpectedly empty")
}

async fn resolve_allowed_authority(
    authority: &str,
    timeout_ms: u64,
    egress: &ServerEgressPolicyConfig,
) -> Result<Vec<SocketAddr>> {
    resolve_allowed_authority_classified(authority, timeout_ms, egress)
        .await
        .map_err(anyhow::Error::new)
        .with_context(|| format!("resolve target {authority}"))
}

async fn resolve_allowed_authority_classified(
    authority: &str,
    timeout_ms: u64,
    egress: &ServerEgressPolicyConfig,
) -> std::result::Result<Vec<SocketAddr>, TargetOpenFailure> {
    let resolved = async {
        lookup_host(authority)
            .await
            .map(|resolved| resolved.collect::<Vec<_>>())
    };
    resolve_allowed_addresses(resolved, Duration::from_millis(timeout_ms), egress).await
}

async fn resolve_allowed_addresses<F>(
    resolved: F,
    timeout_duration: Duration,
    egress: &ServerEgressPolicyConfig,
) -> std::result::Result<Vec<SocketAddr>, TargetOpenFailure>
where
    F: Future<Output = io::Result<Vec<SocketAddr>>>,
{
    let resolved = match timeout(timeout_duration, resolved).await {
        Ok(Ok(resolved)) if !resolved.is_empty() => resolved,
        Ok(Ok(_)) => {
            return Err(TargetOpenFailure::new(
                TargetOpenFailureKind::ResolutionFailure,
            ))
        }
        Ok(Err(source)) => {
            return Err(TargetOpenFailure::with_source(
                TargetOpenFailureKind::ResolutionFailure,
                source,
            ))
        }
        Err(_) => {
            return Err(TargetOpenFailure::new(
                TargetOpenFailureKind::ResolutionTimeout,
            ))
        }
    };
    let allowed = resolved
        .into_iter()
        .filter(|addr| egress.allows_ip(addr.ip()))
        .collect::<Vec<_>>();
    if allowed.is_empty() {
        return Err(TargetOpenFailure::new(
            TargetOpenFailureKind::EgressPolicyRejected,
        ));
    }
    Ok(allowed)
}

#[derive(Clone, Copy)]
struct ConnectCandidate {
    addr: SocketAddr,
    original_index: usize,
}

async fn connect_target_addresses<T, C, F>(
    addrs: Vec<SocketAddr>,
    race_delay: Duration,
    mut connect: C,
) -> io::Result<T>
where
    C: FnMut(SocketAddr) -> F,
    F: Future<Output = io::Result<T>>,
{
    if addrs.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "target address set is empty",
        ));
    }

    let has_ipv4 = addrs.iter().any(SocketAddr::is_ipv4);
    let has_ipv6 = addrs.iter().any(SocketAddr::is_ipv6);
    if !(has_ipv4 && has_ipv6) {
        let mut last_error = None;
        for addr in addrs {
            match connect(addr).await {
                Ok(connected) => return Ok(connected),
                Err(error) => last_error = Some(error),
            }
        }
        return Err(last_error.expect("non-empty target address set must produce an error"));
    }

    let first_is_ipv4 = addrs[0].is_ipv4();
    let mut first_family = VecDeque::new();
    let mut other_family = VecDeque::new();
    for (original_index, addr) in addrs.iter().copied().enumerate() {
        let candidate = ConnectCandidate {
            addr,
            original_index,
        };
        if addr.is_ipv4() == first_is_ipv4 {
            first_family.push_back(candidate);
        } else {
            other_family.push_back(candidate);
        }
    }

    let mut pending_candidates = VecDeque::with_capacity(addrs.len());
    while !first_family.is_empty() || !other_family.is_empty() {
        if let Some(candidate) = first_family.pop_front() {
            pending_candidates.push_back(candidate);
        }
        if let Some(candidate) = other_family.pop_front() {
            pending_candidates.push_back(candidate);
        }
    }

    let mut errors = (0..addrs.len())
        .map(|_| None)
        .collect::<Vec<Option<io::Error>>>();
    let mut make_attempt = |candidate: ConnectCandidate| {
        let connected = connect(candidate.addr);
        async move { (candidate.original_index, connected.await) }
    };
    let mut in_flight = FuturesUnordered::new();
    let first = pending_candidates
        .pop_front()
        .expect("mixed-family target address set must be non-empty");
    in_flight.push(make_attempt(first));

    loop {
        let completed = if !pending_candidates.is_empty() && in_flight.len() < 2 {
            tokio::select! {
                completed = in_flight.next() => completed,
                _ = tokio::time::sleep(race_delay) => None,
            }
        } else {
            in_flight.next().await
        };

        if let Some((original_index, result)) = completed {
            match result {
                Ok(connected) => return Ok(connected),
                Err(error) => errors[original_index] = Some(error),
            }
            if let Some(candidate) = pending_candidates.pop_front() {
                in_flight.push(make_attempt(candidate));
            }
        } else if let Some(candidate) = pending_candidates.pop_front() {
            in_flight.push(make_attempt(candidate));
        }

        if in_flight.is_empty() && pending_candidates.is_empty() {
            return Err(errors
                .into_iter()
                .last()
                .flatten()
                .expect("all target connection attempts must have an error"));
        }
    }
}

async fn connect_with_timeout<T, F>(
    connected: F,
    timeout_duration: Duration,
) -> std::result::Result<T, TargetOpenFailure>
where
    F: Future<Output = io::Result<T>>,
{
    match timeout(timeout_duration, connected).await {
        Ok(Ok(connected)) => Ok(connected),
        Ok(Err(source)) => Err(TargetOpenFailure::with_source(
            TargetOpenFailureKind::ConnectFailure,
            source,
        )),
        Err(_) => Err(TargetOpenFailure::new(
            TargetOpenFailureKind::ConnectTimeout,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        connect_target_addresses, connect_target_tcp, connect_with_timeout,
        open_target_with_metrics, relay_dns_query, relay_target_and_tunnel, relay_udp_packet,
        resolve_allowed_addresses, send_frame, write_all_with_idle_timeout,
        CumulativeLatencyMetric, H2SendStall, RateLimiter, TargetOpenFailureKind,
        TargetOpenMetricSinks, TunnelRelayPolicy, TARGET_CONNECT_RACE_DELAY,
    };
    use anyhow::Result;
    use bytes::{Bytes, BytesMut};
    use futures_util::poll;
    use maverick_core::config::ServerEgressPolicyConfig;
    use maverick_core::frame::{Frame, FrameType, OpenTcpPayload, TargetAddr, UdpPacketPayload};
    use maverick_core::grpc::{decode_grpc_frame_from, encode_grpc_frame};
    use maverick_core::padding::{RuntimeCoverTraffic, RuntimePadding};
    use std::future::{pending, ready};
    use std::io;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
    use std::pin::Pin;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex as StdMutex};
    use std::task::{Context, Poll};
    use tokio::io::{duplex, AsyncReadExt, AsyncWrite, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream, UdpSocket};
    use tokio::time::{advance, timeout, Duration};

    #[tokio::test]
    async fn h2_writes_flush_short_frames_and_drain_before_shutdown() -> Result<()> {
        let (source, mut sink) = duplex(super::H2_WRITE_BATCH);
        let (output, mut peer) = duplex(257);
        let idle = Duration::from_secs(2);
        let forward = super::forward_h2_writes(source, tokio::io::BufWriter::new(output), idle);
        let send = async {
            sink.write_all(b"ping").await?;
            let mut short = [0; 4];
            peer.read_exact(&mut short).await?;
            assert_eq!(&short, b"ping");
            let data = vec![0x72; super::H2_WRITE_BATCH];
            sink.write_all(&data).await?;
            drop(sink);
            let mut end = Vec::new();
            peer.read_to_end(&mut end).await?;
            assert_eq!(end, data);
            Ok::<_, anyhow::Error>(())
        };
        timeout(idle, async { tokio::try_join!(forward, send) }).await??;
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn h2_stalled_final_write_releases_the_connection() -> Result<()> {
        let (output, _unread) = duplex(1);
        let error = super::forward_h2_writes(&b"stalled"[..], output, Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("H2 write timed out"));
        Ok(())
    }

    async fn assert_grpc_ok_trailers(body: &mut h2::RecvStream) -> Result<()> {
        let trailers = body
            .trailers()
            .await?
            .expect("complete gRPC response must contain trailers");
        assert_eq!(
            trailers
                .get("grpc-status")
                .and_then(|value| value.to_str().ok()),
            Some("0")
        );
        Ok(())
    }

    #[test]
    fn rate_limiter_computes_expected_delay() {
        let limiter = RateLimiter::new(1_000);
        assert_eq!(limiter.delay_for(500), Duration::from_millis(500));
        assert_eq!(limiter.delay_for(0), Duration::ZERO);
    }

    #[cfg(feature = "experimental-h3")]
    #[test]
    fn response_notifications_share_one_timer_but_never_share_pending_accounts() {
        let timer = Arc::new(crate::response_timer::ResponseTimer::default());
        for rate in [8 << 20, 12 << 20, 16_384_000] {
            let limiter = RateLimiter::new(rate).with_response_timer(Some(&timer));
            assert!(limiter.notices.is_none());
        }
        assert!(RateLimiter::new(32 << 20)
            .with_response_timer(None)
            .notices
            .is_none());
        let high = RateLimiter::new(20 << 20).with_response_timer(Some(&timer));
        let other = RateLimiter::new(32 << 20).with_response_timer(Some(&timer));
        let a = high.notices.as_ref().unwrap();
        let b = other.notices.as_ref().unwrap();
        assert!(Arc::ptr_eq(&a.timer, &b.timer));
        let (upload, notice) = a.reserve(false);
        assert!(!notice);
        let (download, notice) = a.reserve(true);
        assert!(!notice);
        assert!(b.reserve(true).1);
        drop(upload);
        assert!(!a.reserve(true).1);
        drop(download);
        assert!(a.reserve(true).1);
        assert_eq!(a.pending.load(Ordering::Relaxed), 0);
        assert_eq!(b.pending.load(Ordering::Relaxed), 0);
    }

    #[cfg(feature = "experimental-h3")]
    #[tokio::test(start_paused = true)]
    async fn cancelling_the_only_eligible_response_keeps_its_original_deadline() {
        let timer = Arc::new(crate::response_timer::ResponseTimer::default());
        let limiter = RateLimiter::new(20 << 20).with_response_timer(Some(&timer));
        let pending = &limiter.notices.as_ref().unwrap().pending;
        let start = tokio::time::Instant::now();
        let block = 16 * 1024;
        let delay = limiter.delay_for(block);
        let mut first = Box::pin(limiter.wait_for(block, true));
        assert!(poll!(first.as_mut()).is_pending());
        assert_eq!(pending.load(Ordering::Relaxed), 1);
        assert_eq!(*limiter.next_available.lock().await, start + delay);
        drop(first);
        assert_eq!(pending.load(Ordering::Relaxed), 0);
        let mut other = Box::pin(limiter.throttle(block));
        assert!(poll!(other.as_mut()).is_pending());
        assert_eq!(*limiter.next_available.lock().await, start + 2 * delay);
        advance(delay).await;
        assert!(poll!(other.as_mut()).is_pending());
        advance(Duration::from_millis(2)).await;
        other.await;
        assert_eq!(pending.load(Ordering::Relaxed), 0);
    }

    #[cfg(feature = "experimental-h3")]
    #[tokio::test(start_paused = true)]
    async fn ordinary_and_response_waits_keep_their_full_charges_after_cancellation() {
        let timer = Arc::new(crate::response_timer::ResponseTimer::default());
        let limiter = RateLimiter::new(32 << 20).with_response_timer(Some(&timer));
        let pending = &limiter.notices.as_ref().unwrap().pending;
        let start = tokio::time::Instant::now();
        let block = 16 * 1024;
        let delay = limiter.delay_for(block);
        // All three waits reserve under the same account lock. Neither
        // kind can use a cancelled predecessor's time again.
        let mut ordinary = Box::pin(limiter.throttle(block));
        let mut response = Box::pin(limiter.wait_for(block, true));
        assert!(poll!(ordinary.as_mut()).is_pending());
        assert!(poll!(response.as_mut()).is_pending());
        assert_eq!(pending.load(Ordering::Relaxed), 2);
        drop(response);
        drop(ordinary);
        assert_eq!(pending.load(Ordering::Relaxed), 0);
        assert_eq!(*limiter.next_available.lock().await, start + 2 * delay);
        let mut next = Box::pin(limiter.wait_for(block, true));
        assert!(poll!(next.as_mut()).is_pending());
        assert_eq!(*limiter.next_available.lock().await, start + 3 * delay);
        advance(2 * delay).await;
        assert!(poll!(next.as_mut()).is_pending());
        advance(Duration::from_millis(2)).await;
        next.await;
        assert_eq!(pending.load(Ordering::Relaxed), 0);
        assert_eq!(*limiter.next_available.lock().await, start + 3 * delay);
    }

    fn target_metric_sinks() -> TargetOpenMetricSinks {
        TargetOpenMetricSinks {
            resolution_timeouts: Arc::new(AtomicU64::new(0)),
            resolution_failures: Arc::new(AtomicU64::new(0)),
            connect_timeouts: Arc::new(AtomicU64::new(0)),
            connect_failures: Arc::new(AtomicU64::new(0)),
            resolution_latency: CumulativeLatencyMetric::default(),
            connect_latency: CumulativeLatencyMetric::default(),
        }
    }

    fn target_metric_values(metrics: &TargetOpenMetricSinks) -> [u64; 4] {
        [
            metrics.resolution_timeouts.load(Ordering::Relaxed),
            metrics.resolution_failures.load(Ordering::Relaxed),
            metrics.connect_timeouts.load(Ordering::Relaxed),
            metrics.connect_failures.load(Ordering::Relaxed),
        ]
    }

    fn loopback_egress_policy() -> ServerEgressPolicyConfig {
        ServerEgressPolicyConfig {
            allow_loopback: true,
            ..ServerEgressPolicyConfig::default()
        }
    }

    #[tokio::test]
    async fn target_tcp_connector_enables_nodelay() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let target = connect_target_tcp(listener.local_addr()?).await?;
        let (_peer, _) = listener.accept().await?;

        assert!(target.nodelay()?);
        Ok(())
    }

    #[test]
    fn target_latency_metric_uses_fixed_cumulative_buckets() {
        let metric = CumulativeLatencyMetric::default();
        metric.record(Duration::from_millis(5));
        metric.record(Duration::from_millis(250));
        metric.record(Duration::from_millis(10_001));

        let snapshot = metric.snapshot();
        assert_eq!(snapshot.count, 3);
        assert_eq!(snapshot.sum_ms, 10_256);
        assert_eq!(
            snapshot.cumulative_buckets,
            [1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 3]
        );
    }

    #[tokio::test]
    async fn successful_target_open_records_resolution_and_connect_latency() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let target_addr = listener.local_addr()?;
        let accepted = tokio::spawn(async move { listener.accept().await });
        let open = OpenTcpPayload::new(TargetAddr::Ipv4(Ipv4Addr::LOCALHOST), target_addr.port());
        let metrics = target_metric_sinks();

        let target =
            open_target_with_metrics(&open, 1_000, &loopback_egress_policy(), &metrics).await?;
        let (_peer, _) = accepted.await??;

        assert_eq!(metrics.resolution_latency.snapshot().count, 1);
        assert_eq!(metrics.connect_latency.snapshot().count, 1);
        assert_eq!(
            metrics.resolution_latency.snapshot().cumulative_buckets[10],
            1
        );
        assert_eq!(metrics.connect_latency.snapshot().cumulative_buckets[10], 1);
        drop(target);
        Ok(())
    }

    struct DropCounter(Arc<AtomicUsize>);

    impl Drop for DropCounter {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[tokio::test]
    async fn target_resolution_timeout_increments_only_its_counter() {
        let failure = resolve_allowed_addresses(
            pending::<io::Result<Vec<SocketAddr>>>(),
            Duration::from_millis(1),
            &loopback_egress_policy(),
        )
        .await
        .expect_err("pending resolver must time out");
        assert_eq!(failure.kind, TargetOpenFailureKind::ResolutionTimeout);

        let metrics = target_metric_sinks();
        metrics.record(failure.kind);
        assert_eq!(target_metric_values(&metrics), [1, 0, 0, 0]);
    }

    #[tokio::test]
    async fn target_resolution_failure_increments_only_its_counter() {
        let failure = resolve_allowed_addresses(
            ready(Err(io::Error::new(
                io::ErrorKind::NotFound,
                "synthetic resolver failure",
            ))),
            Duration::from_secs(1),
            &loopback_egress_policy(),
        )
        .await
        .expect_err("resolver error must fail");
        assert_eq!(failure.kind, TargetOpenFailureKind::ResolutionFailure);

        let metrics = target_metric_sinks();
        metrics.record(failure.kind);
        assert_eq!(target_metric_values(&metrics), [0, 1, 0, 0]);
    }

    #[tokio::test]
    async fn target_connect_timeout_increments_only_its_counter() {
        let failure = connect_with_timeout(pending::<io::Result<()>>(), Duration::from_millis(1))
            .await
            .expect_err("pending connector must time out");
        assert_eq!(failure.kind, TargetOpenFailureKind::ConnectTimeout);

        let metrics = target_metric_sinks();
        metrics.record(failure.kind);
        assert_eq!(target_metric_values(&metrics), [0, 0, 1, 0]);
    }

    #[tokio::test]
    async fn target_connect_failure_increments_only_its_counter() {
        let failure = connect_with_timeout(
            ready(Err::<(), io::Error>(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                "synthetic connector failure",
            ))),
            Duration::from_secs(1),
        )
        .await
        .expect_err("connector error must fail");
        assert_eq!(failure.kind, TargetOpenFailureKind::ConnectFailure);

        let metrics = target_metric_sinks();
        metrics.record(failure.kind);
        assert_eq!(target_metric_values(&metrics), [0, 0, 0, 1]);
    }

    #[tokio::test(start_paused = true)]
    async fn dual_stack_connect_starts_other_family_after_race_delay() {
        let first: SocketAddr = "[::1]:41001".parse().unwrap();
        let second: SocketAddr = "127.0.0.1:41002".parse().unwrap();
        let attempts = Arc::new(StdMutex::new(Vec::new()));
        let recorded_attempts = Arc::clone(&attempts);
        let mut connected = Box::pin(connect_target_addresses(
            vec![first, second],
            TARGET_CONNECT_RACE_DELAY,
            move |addr| {
                let attempts = Arc::clone(&recorded_attempts);
                async move {
                    attempts.lock().unwrap().push(addr);
                    if addr == first {
                        pending::<io::Result<SocketAddr>>().await
                    } else {
                        Ok(addr)
                    }
                }
            },
        ));

        assert!(poll!(connected.as_mut()).is_pending());
        assert_eq!(*attempts.lock().unwrap(), vec![first]);

        advance(TARGET_CONNECT_RACE_DELAY - Duration::from_millis(1)).await;
        assert!(poll!(connected.as_mut()).is_pending());
        assert_eq!(*attempts.lock().unwrap(), vec![first]);

        advance(Duration::from_millis(1)).await;
        assert_eq!(connected.await.unwrap(), second);
        assert_eq!(*attempts.lock().unwrap(), vec![first, second]);
    }

    #[tokio::test(start_paused = true)]
    async fn same_family_connects_remain_sequential() {
        let first: SocketAddr = "127.0.0.1:41003".parse().unwrap();
        let second: SocketAddr = "127.0.0.1:41004".parse().unwrap();
        let attempts = Arc::new(StdMutex::new(Vec::new()));
        let recorded_attempts = Arc::clone(&attempts);
        let mut connected = Box::pin(connect_target_addresses(
            vec![first, second],
            TARGET_CONNECT_RACE_DELAY,
            move |addr| {
                let attempts = Arc::clone(&recorded_attempts);
                async move {
                    attempts.lock().unwrap().push(addr);
                    if addr == first {
                        pending::<io::Result<SocketAddr>>().await
                    } else {
                        Ok(addr)
                    }
                }
            },
        ));

        assert!(poll!(connected.as_mut()).is_pending());
        advance(TARGET_CONNECT_RACE_DELAY * 4).await;
        assert!(poll!(connected.as_mut()).is_pending());
        assert_eq!(*attempts.lock().unwrap(), vec![first]);
    }

    #[tokio::test]
    async fn same_family_failures_preserve_resolver_order_and_last_error() {
        let first: SocketAddr = "127.0.0.1:41023".parse().unwrap();
        let second: SocketAddr = "127.0.0.1:41024".parse().unwrap();
        let last: SocketAddr = "127.0.0.1:41025".parse().unwrap();
        let attempts = Arc::new(StdMutex::new(Vec::new()));
        let recorded_attempts = Arc::clone(&attempts);

        let error = connect_target_addresses(
            vec![first, second, last],
            TARGET_CONNECT_RACE_DELAY,
            move |addr| {
                let attempts = Arc::clone(&recorded_attempts);
                async move {
                    attempts.lock().unwrap().push(addr);
                    Err::<SocketAddr, _>(io::Error::new(
                        io::ErrorKind::ConnectionRefused,
                        format!("synthetic failure for {}", addr.port()),
                    ))
                }
            },
        )
        .await
        .expect_err("all failed same-family connections must fail");

        assert_eq!(*attempts.lock().unwrap(), vec![first, second, last]);
        assert_eq!(
            error.to_string(),
            format!("synthetic failure for {}", last.port())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn failed_preferred_family_starts_alternate_immediately() {
        let first: SocketAddr = "[::1]:41005".parse().unwrap();
        let second: SocketAddr = "127.0.0.1:41006".parse().unwrap();
        let attempts = Arc::new(StdMutex::new(Vec::new()));
        let recorded_attempts = Arc::clone(&attempts);

        let connected = connect_target_addresses(
            vec![first, second],
            TARGET_CONNECT_RACE_DELAY,
            move |addr| {
                let attempts = Arc::clone(&recorded_attempts);
                async move {
                    attempts.lock().unwrap().push(addr);
                    if addr == first {
                        Err(io::Error::new(
                            io::ErrorKind::ConnectionRefused,
                            "synthetic preferred-family failure",
                        ))
                    } else {
                        Ok(addr)
                    }
                }
            },
        )
        .await
        .unwrap();

        assert_eq!(connected, second);
        assert_eq!(*attempts.lock().unwrap(), vec![first, second]);
    }

    #[tokio::test(start_paused = true)]
    async fn dual_stack_connect_never_starts_more_than_two_attempts() {
        let first: SocketAddr = "[::1]:41007".parse().unwrap();
        let second_first_family: SocketAddr = "[::1]:41008".parse().unwrap();
        let first_other_family: SocketAddr = "127.0.0.1:41009".parse().unwrap();
        let second_other_family: SocketAddr = "127.0.0.1:41010".parse().unwrap();
        let attempts = Arc::new(StdMutex::new(Vec::new()));
        let recorded_attempts = Arc::clone(&attempts);
        let mut connected = Box::pin(connect_target_addresses(
            vec![
                first,
                second_first_family,
                first_other_family,
                second_other_family,
            ],
            TARGET_CONNECT_RACE_DELAY,
            move |addr| {
                let attempts = Arc::clone(&recorded_attempts);
                async move {
                    attempts.lock().unwrap().push(addr);
                    pending::<io::Result<SocketAddr>>().await
                }
            },
        ));

        assert!(poll!(connected.as_mut()).is_pending());
        advance(TARGET_CONNECT_RACE_DELAY).await;
        assert!(poll!(connected.as_mut()).is_pending());
        assert_eq!(*attempts.lock().unwrap(), vec![first, first_other_family]);

        advance(TARGET_CONNECT_RACE_DELAY * 10).await;
        assert!(poll!(connected.as_mut()).is_pending());
        assert_eq!(attempts.lock().unwrap().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn dual_stack_winner_cancels_pending_attempt() {
        let first: SocketAddr = "[::1]:41011".parse().unwrap();
        let second: SocketAddr = "127.0.0.1:41012".parse().unwrap();
        let dropped = Arc::new(AtomicUsize::new(0));
        let dropped_attempts = Arc::clone(&dropped);
        let mut connected = Box::pin(connect_target_addresses(
            vec![first, second],
            TARGET_CONNECT_RACE_DELAY,
            move |addr| {
                let dropped = Arc::clone(&dropped_attempts);
                async move {
                    if addr == first {
                        let _drop_counter = DropCounter(dropped);
                        pending::<io::Result<SocketAddr>>().await
                    } else {
                        Ok(addr)
                    }
                }
            },
        ));

        assert!(poll!(connected.as_mut()).is_pending());
        advance(TARGET_CONNECT_RACE_DELAY).await;
        assert_eq!(connected.await.unwrap(), second);
        assert_eq!(dropped.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn dual_stack_all_failures_return_last_resolver_error() {
        let first: SocketAddr = "[::1]:41013".parse().unwrap();
        let second_first_family: SocketAddr = "[::1]:41014".parse().unwrap();
        let last_in_resolver_order: SocketAddr = "127.0.0.1:41015".parse().unwrap();

        let error = connect_target_addresses(
            vec![first, second_first_family, last_in_resolver_order],
            TARGET_CONNECT_RACE_DELAY,
            |addr| async move {
                Err::<SocketAddr, _>(io::Error::new(
                    io::ErrorKind::ConnectionRefused,
                    format!("synthetic failure for {}", addr.port()),
                ))
            },
        )
        .await
        .expect_err("all failed target connections must fail");

        assert_eq!(
            error.to_string(),
            format!("synthetic failure for {}", last_in_resolver_order.port())
        );
    }

    #[tokio::test]
    async fn dual_stack_all_failures_record_one_request_level_failure() {
        let first: SocketAddr = "[::1]:41016".parse().unwrap();
        let second: SocketAddr = "127.0.0.1:41017".parse().unwrap();
        let failure = connect_with_timeout(
            connect_target_addresses(vec![first, second], TARGET_CONNECT_RACE_DELAY, |_| {
                ready(Err::<SocketAddr, _>(io::Error::new(
                    io::ErrorKind::ConnectionRefused,
                    "synthetic target connection failure",
                )))
            }),
            Duration::from_secs(1),
        )
        .await
        .expect_err("failed target connections must fail");
        assert_eq!(failure.kind, TargetOpenFailureKind::ConnectFailure);

        let metrics = target_metric_sinks();
        metrics.record(failure.kind);
        assert_eq!(target_metric_values(&metrics), [0, 0, 0, 1]);
    }

    #[tokio::test(start_paused = true)]
    async fn dual_stack_deadline_records_one_request_level_timeout() {
        let first: SocketAddr = "[::1]:41018".parse().unwrap();
        let second: SocketAddr = "127.0.0.1:41019".parse().unwrap();
        let dropped = Arc::new(AtomicUsize::new(0));
        let dropped_attempts = Arc::clone(&dropped);
        let failure = connect_with_timeout(
            connect_target_addresses(vec![first, second], TARGET_CONNECT_RACE_DELAY, move |_| {
                let dropped = Arc::clone(&dropped_attempts);
                async move {
                    let _drop_counter = DropCounter(dropped);
                    pending::<io::Result<SocketAddr>>().await
                }
            }),
            TARGET_CONNECT_RACE_DELAY + Duration::from_millis(1),
        )
        .await
        .expect_err("pending target connections must time out");
        assert_eq!(failure.kind, TargetOpenFailureKind::ConnectTimeout);
        assert_eq!(dropped.load(Ordering::Relaxed), 2);

        let metrics = target_metric_sinks();
        metrics.record(failure.kind);
        assert_eq!(target_metric_values(&metrics), [0, 0, 1, 0]);
    }

    #[tokio::test]
    async fn egress_filter_runs_before_dual_stack_connect_attempts() {
        let blocked: SocketAddr = "10.0.0.1:41020".parse().unwrap();
        let first_allowed: SocketAddr = "[::1]:41021".parse().unwrap();
        let second_allowed: SocketAddr = "127.0.0.1:41022".parse().unwrap();
        let allowed = resolve_allowed_addresses(
            ready(Ok(vec![blocked, first_allowed, second_allowed])),
            Duration::from_secs(1),
            &loopback_egress_policy(),
        )
        .await
        .expect("loopback targets should remain allowed");
        assert_eq!(allowed, vec![first_allowed, second_allowed]);

        let attempts = Arc::new(StdMutex::new(Vec::new()));
        let recorded_attempts = Arc::clone(&attempts);
        let connected = connect_target_addresses(allowed, TARGET_CONNECT_RACE_DELAY, move |addr| {
            let attempts = Arc::clone(&recorded_attempts);
            async move {
                attempts.lock().unwrap().push(addr);
                if addr == first_allowed {
                    Err(io::Error::new(
                        io::ErrorKind::ConnectionRefused,
                        "synthetic first-family failure",
                    ))
                } else {
                    Ok(addr)
                }
            }
        })
        .await
        .unwrap();

        assert_eq!(connected, second_allowed);
        assert_eq!(
            *attempts.lock().unwrap(),
            vec![first_allowed, second_allowed]
        );
    }

    #[tokio::test]
    async fn egress_policy_rejection_does_not_increment_failure_counters() {
        let loopback: SocketAddr = "127.0.0.1:443".parse().unwrap();
        let failure = resolve_allowed_addresses(
            ready(Ok(vec![loopback])),
            Duration::from_secs(1),
            &ServerEgressPolicyConfig::default(),
        )
        .await
        .expect_err("default policy must reject loopback");
        assert_eq!(failure.kind, TargetOpenFailureKind::EgressPolicyRejected);

        let metrics = target_metric_sinks();
        metrics.record(failure.kind);
        assert_eq!(target_metric_values(&metrics), [0, 0, 0, 0]);
    }

    #[tokio::test]
    async fn relay_write_times_out_after_no_progress() -> Result<()> {
        let (mut writer, _held_reader) = duplex(1);
        let result = timeout(
            Duration::from_secs(1),
            write_all_with_idle_timeout(
                &mut writer,
                b"blocked",
                Duration::from_millis(25),
                "test relay write timed out",
            ),
        )
        .await
        .expect("blocked relay write should remain bounded");

        let error = result.expect_err("blocked relay write should time out");
        assert!(error.to_string().contains("test relay write timed out"));
        Ok(())
    }

    // Both ends are in memory. Advance the reader's 20 ms pauses on the
    // same clock as the write deadline, independent of host scheduling.
    #[tokio::test(start_paused = true)]
    async fn relay_write_timeout_resets_after_each_progress() -> Result<()> {
        let payload = Bytes::from_static(b"steady-progress");
        let (mut writer, mut reader) = duplex(1);
        let expected = payload.clone();
        let reader_task = tokio::spawn(async move {
            let mut received = Vec::with_capacity(expected.len());
            for _ in 0..expected.len() {
                let mut byte = [0u8; 1];
                reader.read_exact(&mut byte).await?;
                received.push(byte[0]);
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Result::<Vec<u8>>::Ok(received)
        });

        let idle_timeout = Duration::from_millis(100);
        let started = tokio::time::Instant::now();
        timeout(
            Duration::from_secs(2),
            write_all_with_idle_timeout(
                &mut writer,
                &payload,
                idle_timeout,
                "test relay write timed out",
            ),
        )
        .await
        .expect("steady write progress should remain bounded")?;
        assert!(
            started.elapsed() > idle_timeout,
            "the transfer should outlive one idle window"
        );
        assert_eq!(reader_task.await??, payload);
        Ok(())
    }

    #[test]
    fn default_egress_policy_blocks_non_public_ranges() {
        let policy = ServerEgressPolicyConfig::default();
        assert!(!policy.allows_ip(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))));
        assert!(!policy.allows_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))));
        assert!(!policy.allows_ip(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1))));
        assert!(!policy.allows_ip(IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))));
        assert!(!policy.allows_ip(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 1))));
        assert!(!policy.allows_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(!policy.allows_ip(IpAddr::V6("fc00::1".parse().unwrap())));
        assert!(!policy.allows_ip(IpAddr::V6("fe80::1".parse().unwrap())));
        assert!(policy.allows_ip(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))));
        assert!(policy.allows_ip(IpAddr::V6("2606:4700:4700::1111".parse().unwrap())));
    }

    #[test]
    fn egress_policy_allows_explicit_loopback() {
        let policy = ServerEgressPolicyConfig {
            allow_loopback: true,
            ..ServerEgressPolicyConfig::default()
        };
        assert!(policy.allows_ip(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))));
        assert!(policy.allows_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
    }

    #[tokio::test]
    async fn udp_relay_roundtrip_supports_ipv6_loopback() -> Result<()> {
        let Some(echo_addr) = spawn_ipv6_udp_echo().await? else {
            return Ok(());
        };
        let policy = ServerEgressPolicyConfig {
            allow_loopback: true,
            ..ServerEgressPolicyConfig::default()
        };
        let packet = UdpPacketPayload::new(
            TargetAddr::Ipv6(Ipv6Addr::LOCALHOST),
            echo_addr.port(),
            Bytes::from_static(b"ipv6-udp"),
        );

        let response = timeout(
            Duration::from_secs(2),
            relay_udp_packet(&packet, 1_000, &policy),
        )
        .await??;

        assert_eq!(response.data, Bytes::from_static(b"ipv6-udp"));
        Ok(())
    }

    #[tokio::test]
    async fn dns_relay_roundtrip_supports_ipv6_upstream() -> Result<()> {
        let Some(echo_addr) = spawn_ipv6_udp_echo().await? else {
            return Ok(());
        };
        let policy = ServerEgressPolicyConfig {
            allow_loopback: true,
            ..ServerEgressPolicyConfig::default()
        };
        let upstream = format!("[::1]:{}", echo_addr.port());

        let response = timeout(
            Duration::from_secs(2),
            relay_dns_query(b"ipv6-dns", &upstream, 1_000, &policy),
        )
        .await??;

        assert_eq!(response, Bytes::from_static(b"ipv6-dns"));
        Ok(())
    }

    #[tokio::test]
    async fn h2_relay_exits_after_idle_timeout_when_target_silent_after_client_eof() -> Result<()> {
        let target_listener = TcpListener::bind("127.0.0.1:0").await?;
        let target = TcpStream::connect(target_listener.local_addr()?).await?;
        let (_held_target, _) = target_listener.accept().await?;
        let (client_io, server_io) = duplex(16 * 1024);
        let (relay_completed_tx, relay_completed_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let mut h2 = h2::server::handshake(server_io).await.unwrap();
            if let Some(Ok((request, mut respond))) = h2.accept().await {
                let response = http::Response::builder().status(200).body(()).unwrap();
                let send_stream = respond.send_response(response, false).unwrap();
                tokio::spawn(async move {
                    let result = relay_target_and_tunnel(
                        target,
                        send_stream,
                        request.into_body(),
                        BytesMut::new(),
                        65_536,
                        1,
                        test_relay_policy(),
                    )
                    .await;
                    let _ = relay_completed_tx.send(result);
                });
            }
            while h2.accept().await.is_some() {}
        });
        let (client, connection) = h2::client::handshake(client_io).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut client = client.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, mut body) = client.send_request(request, false)?;
        let mut response_body = response.await?.into_body();
        body.send_data(
            encode_grpc_frame(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()), 65_536)?,
            true,
        )?;

        timeout(Duration::from_secs(1), relay_completed_rx)
            .await
            .expect("relay task should exit after idle timeout")??;
        let response_end = timeout(Duration::from_secs(1), response_body.data())
            .await
            .expect("timed-out relay response should reset promptly");
        assert!(
            matches!(response_end, Some(Err(_))),
            "relay timeout must reset instead of sending grpc-status: 0"
        );
        Ok(())
    }

    #[tokio::test]
    async fn h2_server_send_waits_for_receiver_capacity() -> Result<()> {
        let (client_io, server_io) = duplex(16 * 1024);
        let (send_started_tx, send_started_rx) = tokio::sync::oneshot::channel();
        let (send_completed_tx, mut send_completed_rx) = tokio::sync::oneshot::channel();

        tokio::spawn(async move {
            let mut h2 = h2::server::handshake(server_io).await.unwrap();
            if let Some(Ok((_request, mut respond))) = h2.accept().await {
                let response = http::Response::builder().status(200).body(()).unwrap();
                let mut send_stream = respond.send_response(response, false).unwrap();
                tokio::spawn(async move {
                    let payload = Bytes::from(vec![0x5a; 128 * 1024]);
                    let _ = send_started_tx.send(());
                    let result = send_frame(
                        &mut send_stream,
                        Frame::new(FrameType::TcpData, 0, 1, payload),
                        256 * 1024,
                        true,
                        Duration::from_secs(2),
                    )
                    .await;
                    let _ = send_completed_tx.send(result);
                });
            }
            while h2.accept().await.is_some() {}
        });

        let mut builder = h2::client::Builder::new();
        builder
            .initial_window_size(1_024)
            .initial_connection_window_size(1_024);
        let (client, connection) = builder.handshake::<_, Bytes>(client_io).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut client = client.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, _request_body) = client.send_request(request, true)?;
        let mut response_body = response.await?.into_body();
        send_started_rx.await?;

        assert!(
            timeout(Duration::from_millis(50), &mut send_completed_rx)
                .await
                .is_err(),
            "server send completed before the receiver released H2 capacity"
        );

        let mut received = BytesMut::new();
        while let Some(chunk) = response_body.data().await {
            let chunk = chunk?;
            received.extend_from_slice(&chunk);
            response_body.flow_control().release_capacity(chunk.len())?;
        }
        timeout(Duration::from_secs(2), send_completed_rx).await???;
        let frame = decode_grpc_frame_from(&mut received, 256 * 1024)?
            .expect("complete flow-controlled frame");
        assert_eq!(frame.frame_type, FrameType::TcpData);
        assert_eq!(frame.payload, Bytes::from(vec![0x5a; 128 * 1024]));
        assert!(received.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn h2_server_send_times_out_when_receiver_grants_no_capacity() -> Result<()> {
        let (client_io, server_io) = duplex(16 * 1024);
        let (send_completed_tx, send_completed_rx) = tokio::sync::oneshot::channel();

        tokio::spawn(async move {
            let mut h2 = h2::server::handshake(server_io).await.unwrap();
            if let Some(Ok((_request, mut respond))) = h2.accept().await {
                let response = http::Response::builder().status(200).body(()).unwrap();
                let mut send_stream = respond.send_response(response, false).unwrap();
                tokio::spawn(async move {
                    let result = send_frame(
                        &mut send_stream,
                        Frame::new(FrameType::TcpData, 0, 1, Bytes::from_static(b"no-capacity")),
                        65_536,
                        true,
                        Duration::from_millis(25),
                    )
                    .await;
                    let _ = send_completed_tx.send(result);
                });
            }
            while h2.accept().await.is_some() {}
        });

        let mut builder = h2::client::Builder::new();
        builder.initial_window_size(0);
        let (client, connection) = builder.handshake::<_, Bytes>(client_io).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut client = client.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, _request_body) = client.send_request(request, true)?;
        let _response_body = response.await?.into_body();

        let result = timeout(Duration::from_secs(1), send_completed_rx)
            .await
            .expect("zero-window H2 send should remain bounded")
            .expect("server send task should report its result");
        let error = result.expect_err("zero-window H2 send should time out");
        assert!(error.downcast_ref::<H2SendStall>().is_some());
        assert!(error
            .to_string()
            .contains("h2 send stalled while waiting for receiver capacity"));
        let metrics = crate::runtime_metrics::ServerRuntimeMetrics::default();
        metrics.record_h2_request_error(&error);
        assert!(metrics.json_snapshot().contains("\"h2_send_stalls\":1"));
        assert!(metrics.json_snapshot().contains("\"h2_stream_resets\":0"));
        Ok(())
    }

    #[tokio::test]
    async fn h2_bulk_relay_zero_window_records_one_send_stall() -> Result<()> {
        let target_listener = TcpListener::bind("127.0.0.1:0").await?;
        let target = TcpStream::connect(target_listener.local_addr()?).await?;
        let (mut target_peer, _) = target_listener.accept().await?;
        let (client_io, server_io) = duplex(16 * 1024);
        let (relay_completed_tx, relay_completed_rx) = tokio::sync::oneshot::channel();

        tokio::spawn(async move {
            let mut h2 = h2::server::handshake(server_io).await.unwrap();
            if let Some(Ok((request, mut respond))) = h2.accept().await {
                let response = http::Response::builder().status(200).body(()).unwrap();
                let send_stream = respond.send_response(response, false).unwrap();
                tokio::spawn(async move {
                    let result = relay_target_and_tunnel(
                        target,
                        send_stream,
                        request.into_body(),
                        BytesMut::new(),
                        65_536,
                        1,
                        TunnelRelayPolicy {
                            idle_timeout: Duration::from_millis(25),
                            rate_limiter: None,
                            padding: RuntimePadding::disabled(),
                            cover_traffic: RuntimeCoverTraffic::disabled(),
                            shaping_metrics: None,
                        },
                    )
                    .await;
                    let _ = relay_completed_tx.send(result);
                });
            }
            while h2.accept().await.is_some() {}
        });

        let mut builder = h2::client::Builder::new();
        builder.initial_window_size(0);
        let (client, connection) = builder.handshake::<_, Bytes>(client_io).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut client = client.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, _request_body) = client.send_request(request, false)?;
        let _response_body = response.await?.into_body();

        target_peer.write_all(b"blocked bulk response").await?;
        let relay_error = timeout(Duration::from_secs(1), relay_completed_rx)
            .await
            .expect("zero-window bulk relay must remain bounded")
            .expect("relay task must report its result")
            .expect_err("zero-window bulk relay must report a send stall");
        assert!(relay_error.downcast_ref::<H2SendStall>().is_some());

        let metrics = crate::runtime_metrics::ServerRuntimeMetrics::default();
        metrics.record_h2_request_error(&relay_error);
        let snapshot = metrics.json_snapshot();
        assert!(snapshot.contains("\"h2_send_stalls\":1"));
        assert!(snapshot.contains("\"h2_stream_resets\":0"));
        Ok(())
    }

    #[tokio::test]
    async fn h2_backpressure_preserves_upload_direction() -> Result<()> {
        let target_listener = TcpListener::bind("127.0.0.1:0").await?;
        let target = TcpStream::connect(target_listener.local_addr()?).await?;
        let (target_peer, _) = target_listener.accept().await?;
        let (mut target_peer_read, mut target_peer_write) = target_peer.into_split();

        let (client_io, server_io) = duplex(16 * 1024);
        let (relay_completed_tx, relay_completed_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let mut h2 = h2::server::handshake(server_io).await.unwrap();
            if let Some(Ok((request, mut respond))) = h2.accept().await {
                let response = http::Response::builder().status(200).body(()).unwrap();
                let send_stream = respond.send_response(response, false).unwrap();
                tokio::spawn(async move {
                    let result = relay_target_and_tunnel(
                        target,
                        send_stream,
                        request.into_body(),
                        BytesMut::new(),
                        256 * 1024,
                        1,
                        TunnelRelayPolicy {
                            idle_timeout: Duration::from_secs(2),
                            rate_limiter: None,
                            padding: RuntimePadding::disabled(),
                            cover_traffic: RuntimeCoverTraffic::disabled(),
                            shaping_metrics: None,
                        },
                    )
                    .await;
                    let _ = relay_completed_tx.send(result);
                });
            }
            while h2.accept().await.is_some() {}
        });

        let mut builder = h2::client::Builder::new();
        builder.initial_window_size(1_024);
        let (client, connection) = builder.handshake::<_, Bytes>(client_io).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut client = client.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, mut request_body) = client.send_request(request, false)?;
        let mut response_body = response.await?.into_body();

        let target_payload = vec![0x42; 128 * 1024];
        let target_writer = tokio::spawn(async move {
            target_peer_write.write_all(&target_payload).await?;
            target_peer_write.shutdown().await?;
            Result::<()>::Ok(())
        });

        let first_chunk = timeout(Duration::from_secs(2), response_body.data())
            .await
            .expect("server should start the response")
            .expect("response should contain data")?;

        let marker = Bytes::from_static(b"upload-still-moves");
        request_body.send_data(
            encode_grpc_frame(
                Frame::new(FrameType::TcpData, 0, 1, marker.clone()),
                256 * 1024,
            )?,
            false,
        )?;
        let mut received_marker = vec![0u8; marker.len()];
        timeout(
            Duration::from_secs(2),
            target_peer_read.read_exact(&mut received_marker),
        )
        .await
        .expect("upload must continue while the response window is full")?;
        assert_eq!(received_marker, marker);

        request_body.send_data(
            encode_grpc_frame(
                Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()),
                256 * 1024,
            )?,
            true,
        )?;

        let mut response_bytes = BytesMut::new();
        response_bytes.extend_from_slice(&first_chunk);
        response_body
            .flow_control()
            .release_capacity(first_chunk.len())?;
        while let Some(chunk) = response_body.data().await {
            let chunk = chunk?;
            response_bytes.extend_from_slice(&chunk);
            response_body.flow_control().release_capacity(chunk.len())?;
        }
        assert_grpc_ok_trailers(&mut response_body).await?;

        let mut relayed_bytes = 0usize;
        let mut saw_fin = false;
        while let Some(frame) = decode_grpc_frame_from(&mut response_bytes, 256 * 1024)? {
            match frame.frame_type {
                FrameType::TcpData => relayed_bytes += frame.payload.len(),
                FrameType::TcpFin => saw_fin = true,
                _ => {}
            }
        }
        assert_eq!(relayed_bytes, 128 * 1024);
        assert!(saw_fin);
        assert!(response_bytes.is_empty());

        target_writer.await??;
        timeout(Duration::from_secs(2), relay_completed_rx).await???;
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn h2_target_backpressure_preserves_download_direction() -> Result<()> {
        let (target, mut target_peer) = duplex(1);
        let (client_io, server_io) = duplex(16 * 1024);
        let (relay_completed_tx, relay_completed_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let mut h2 = h2::server::handshake(server_io).await.unwrap();
            if let Some(Ok((request, mut respond))) = h2.accept().await {
                let response = http::Response::builder().status(200).body(()).unwrap();
                let send_stream = respond.send_response(response, false).unwrap();
                tokio::spawn(async move {
                    let result = super::relay_halves_and_tunnel(
                        tokio::io::split(target),
                        send_stream,
                        super::H2Upload {
                            stream: request.into_body(),
                            buffered: BytesMut::new(),
                            demand: None,
                        },
                        65_536,
                        super::TcpFlow {
                            id: 1,
                            initial_data: Bytes::new(),
                        },
                        TunnelRelayPolicy {
                            idle_timeout: Duration::from_secs(5),
                            rate_limiter: None,
                            padding: RuntimePadding::disabled(),
                            cover_traffic: RuntimeCoverTraffic::disabled(),
                            shaping_metrics: None,
                        },
                    )
                    .await;
                    let _ = relay_completed_tx.send(result);
                });
            }
            while h2.accept().await.is_some() {}
        });

        let (client, connection) = h2::client::handshake(client_io).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut client = client.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, mut request_body) = client.send_request(request, false)?;
        let mut response_body = response.await?.into_body();
        request_body.send_data(
            encode_grpc_frame(
                Frame::new(FrameType::TcpData, 0, 1, Bytes::from_static(b"abc")),
                65_536,
            )?,
            false,
        )?;

        let first_upload_byte = timeout(Duration::from_secs(1), target_peer.read_u8()).await??;
        assert_eq!(first_upload_byte, b'a');
        // Two bytes remain, but this target's unread upload capacity is one.
        // The upload cannot finish until we read again after the download check.
        target_peer.write_all(b"d").await?;
        let mut response_bytes = BytesMut::new();
        let downloaded = timeout(
            Duration::from_secs(1),
            super::read_next_frame(&mut response_body, &mut response_bytes, 65_536),
        )
        .await
        .expect("download must continue while the target upload is blocked")?
        .expect("complete download frame");
        assert_eq!(downloaded.frame_type, FrameType::TcpData);
        assert_eq!(downloaded.payload, Bytes::from_static(b"d"));

        let mut rest = [0; 2];
        target_peer.read_exact(&mut rest).await?;
        assert_eq!(&rest, b"bc");
        request_body.send_data(
            encode_grpc_frame(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()), 65_536)?,
            true,
        )?;
        let mut extra = Vec::new();
        target_peer.read_to_end(&mut extra).await?;
        assert!(extra.is_empty());
        target_peer.shutdown().await?;
        let fin = super::read_next_frame(&mut response_body, &mut response_bytes, 65_536)
            .await?
            .expect("download FIN");
        assert_eq!(fin.frame_type, FrameType::TcpFin);
        assert!(
            super::read_next_frame(&mut response_body, &mut response_bytes, 65_536)
                .await?
                .is_none()
        );
        assert_grpc_ok_trailers(&mut response_body).await?;
        assert!(response_bytes.is_empty());
        timeout(Duration::from_secs(1), relay_completed_rx).await???;
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn h2_response_stall_times_out_despite_upload_progress() -> Result<()> {
        h2_partial_response(ResponseCase::ActiveUpload).await
    }

    #[tokio::test(start_paused = true)]
    async fn h2_full_close_cannot_complete_a_partial_response() -> Result<()> {
        h2_partial_response(ResponseCase::Close).await
    }

    #[tokio::test(start_paused = true)]
    async fn h2_rate_waits_do_not_hide_response_stalls_or_peer_resets() -> Result<()> {
        h2_partial_response(ResponseCase::ThrottledUpload).await?;
        h2_partial_response(ResponseCase::ThrottledDownload).await
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ResponseCase {
        ActiveUpload,
        Close,
        ThrottledUpload,
        ThrottledDownload,
    }

    async fn h2_partial_response(case: ResponseCase) -> Result<()> {
        let limiter = match case {
            ResponseCase::ThrottledUpload => Some(Arc::new(RateLimiter::new(1024))),
            ResponseCase::ThrottledDownload => Some(Arc::new(RateLimiter::new(1))),
            _ => None,
        };
        let (target, mut peer) = duplex(64);
        let (client_io, server_io) = duplex(16 * 1024);
        let (accepted, stream) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let mut h2 = h2::server::handshake(server_io).await.unwrap();
            let (request, mut respond) = h2.accept().await.unwrap().unwrap();
            let send = respond
                .send_response(http::Response::new(()), false)
                .unwrap();
            // The connection driver outlives each request. Do not keep
            // another stream handle alive after the relay drops its half.
            drop(respond);
            let _ = accepted.send((request.into_body(), send));
            while h2.accept().await.is_some() {}
        });
        let (client, driver) = h2::client::Builder::new()
            .initial_window_size(1)
            .handshake::<_, Bytes>(client_io)
            .await?;
        tokio::spawn(driver);
        let (response, mut request) = client
            .ready()
            .await?
            .send_request(http::Request::post("/").body(())?, false)?;
        let (stream, send) = stream.await?;
        let mut response = response.await?.into_body();
        let task = tokio::spawn(super::relay_halves_and_tunnel(
            tokio::io::split(target),
            send,
            super::H2Upload {
                stream,
                buffered: BytesMut::new(),
                demand: None,
            },
            65_536,
            super::TcpFlow {
                id: 1,
                initial_data: Bytes::new(),
            },
            TunnelRelayPolicy {
                idle_timeout: Duration::from_secs(5),
                rate_limiter: limiter.clone(),
                padding: RuntimePadding::disabled(),
                cover_traffic: RuntimeCoverTraffic::disabled(),
                shaping_metrics: None,
            },
        ));
        peer.write_all(b"response").await?;
        if case == ResponseCase::ThrottledDownload {
            // The response takes eight seconds of shared credit. Stop the
            // request once the rate wait has actually started.
            tokio::time::sleep(Duration::from_millis(10)).await;
            let rate = limiter.unwrap();
            assert!(*rate.next_available.lock().await > tokio::time::Instant::now());
            request.send_reset(h2::Reason::CANCEL);
            let error = timeout(Duration::from_millis(10), task)
                .await??
                .expect_err("reset must interrupt response rate wait");
            let metrics = crate::runtime_metrics::ServerRuntimeMetrics::default();
            metrics.record_h2_request_error(&error);
            assert!(metrics.json_snapshot().contains("\"h2_stream_resets\":1"));
            return Ok(());
        }
        // Never return this single byte of response credit.
        assert_eq!(
            timeout(Duration::from_secs(1), response.data())
                .await?
                .expect("first response byte")?
                .len(),
            1
        );
        if case == ResponseCase::Close {
            request.send_data(
                encode_grpc_frame(Frame::new(FrameType::CloseFlow, 0, 1, Bytes::new()), 65_536)?,
                true,
            )?;
            timeout(Duration::from_secs(1), task)
                .await
                .expect("CloseFlow must stop a partially sent response")??;
            assert!(matches!(
                timeout(Duration::from_secs(1), response.data())
                    .await
                    .expect("the peer must observe a reset after a partial response"),
                Some(Err(_))
            ));
            return Ok(());
        }
        if case == ResponseCase::ThrottledUpload {
            request.send_data(
                encode_grpc_frame(
                    Frame::new(FrameType::TcpData, 0, 1, Bytes::from(vec![0; 8192])),
                    65_536,
                )?,
                false,
            )?;
            // Response credit has been exhausted. The five-second stall
            // deadline must cut off the eight-second upload rate wait.
            let error = timeout(Duration::from_millis(5_100), task)
                .await??
                .expect_err("rate wait must not extend the response deadline");
            assert!(error.is::<H2SendStall>());
            let rate = limiter.unwrap();
            assert!(*rate.next_available.lock().await > tokio::time::Instant::now());
            return Ok(());
        }
        // The upload must keep moving without renewing the stalled
        // response's original deadline.
        for _ in 0..5 {
            request.send_data(
                encode_grpc_frame(
                    Frame::new(FrameType::TcpData, 0, 1, Bytes::from_static(b"x")),
                    65_536,
                )?,
                false,
            )?;
            assert_eq!(
                timeout(Duration::from_secs(1), peer.read_u8()).await??,
                b'x'
            );
            advance(Duration::from_secs(1)).await;
        }
        let error = timeout(Duration::from_millis(10), task)
            .await
            .expect("upload must not renew a blocked response's deadline")?
            .expect_err("exhausted response credit must report a stall");
        assert!(error.is::<H2SendStall>());
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn h2_target_write_stall_times_out_despite_download_progress() -> Result<()> {
        h2_target_write_stall(false).await
    }

    #[tokio::test(start_paused = true)]
    async fn h2_request_reset_during_target_write_releases_relay_without_idle_wait() -> Result<()> {
        h2_target_write_stall(true).await
    }

    async fn h2_target_write_stall(reset: bool) -> Result<()> {
        struct BlockedWriter(Option<tokio::sync::oneshot::Sender<()>>);

        impl AsyncWrite for BlockedWriter {
            fn poll_write(
                mut self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
                _bytes: &[u8],
            ) -> Poll<io::Result<usize>> {
                if let Some(blocked) = self.0.take() {
                    let _ = blocked.send(());
                }
                Poll::Pending
            }

            fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
                Poll::Ready(Ok(()))
            }

            fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
                Poll::Ready(Ok(()))
            }
        }

        let (target_read, mut target_peer) = duplex(1);
        let (client_io, server_io) = duplex(16 * 1024);
        let (blocked_tx, blocked_rx) = tokio::sync::oneshot::channel();
        let (relay_completed_tx, mut relay_completed_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let mut h2 = h2::server::handshake(server_io).await.unwrap();
            if let Some(Ok((request, mut respond))) = h2.accept().await {
                let response = http::Response::builder().status(200).body(()).unwrap();
                let send_stream = respond.send_response(response, false).unwrap();
                tokio::spawn(async move {
                    let result = super::relay_halves_and_tunnel(
                        (target_read, BlockedWriter(Some(blocked_tx))),
                        send_stream,
                        super::H2Upload {
                            stream: request.into_body(),
                            buffered: BytesMut::new(),
                            demand: None,
                        },
                        65_536,
                        super::TcpFlow {
                            id: 1,
                            initial_data: Bytes::new(),
                        },
                        TunnelRelayPolicy {
                            idle_timeout: Duration::from_secs(5),
                            rate_limiter: None,
                            padding: RuntimePadding::disabled(),
                            cover_traffic: RuntimeCoverTraffic::disabled(),
                            shaping_metrics: None,
                        },
                    )
                    .await;
                    let _ = relay_completed_tx.send(result);
                });
            }
            while h2.accept().await.is_some() {}
        });

        let (client, connection) = h2::client::handshake(client_io).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut client = client.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, mut request_body) = client.send_request(request, false)?;
        let mut response_body = response.await?.into_body();
        request_body.send_data(
            encode_grpc_frame(
                Frame::new(FrameType::TcpData, 0, 1, Bytes::from_static(b"blocked")),
                65_536,
            )?,
            false,
        )?;
        blocked_rx.await?;
        if reset {
            request_body.send_reset(h2::Reason::CANCEL);
            timeout(Duration::from_secs(1), relay_completed_rx)
                .await
                .expect("H2 reset must cancel a blocked target write before its idle deadline")?
                .expect_err("reset must terminate the relay");
            return Ok(());
        }

        let mut response_bytes = BytesMut::new();
        for _ in 0..5 {
            target_peer.write_all(b"d").await?;
            let frame = timeout(
                Duration::from_secs(1),
                super::read_next_frame(&mut response_body, &mut response_bytes, 65_536),
            )
            .await??
            .expect("download continues during the target write stall");
            assert_eq!(frame.frame_type, FrameType::TcpData);
            assert_eq!(frame.payload, Bytes::from_static(b"d"));
            assert!(matches!(
                relay_completed_rx.try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            ));
            advance(Duration::from_secs(1)).await;
        }
        let error = timeout(Duration::from_millis(1), relay_completed_rx)
            .await
            .expect("download activity must not restart the blocked target write deadline")?
            .expect_err("the target write must time out");
        assert!(error.to_string().contains("target relay write timed out"));
        assert!(error.downcast_ref::<H2SendStall>().is_none());
        Ok(())
    }

    #[tokio::test]
    async fn h2_tcp_reset_releases_target_without_waiting_for_idle_timeout() -> Result<()> {
        h2_tcp_terminal(FrameType::TcpReset).await
    }

    #[tokio::test]
    async fn h2_close_and_error_end_both_tcp_directions() -> Result<()> {
        h2_tcp_terminal(FrameType::CloseFlow).await?;
        h2_tcp_terminal(FrameType::Error).await
    }

    async fn h2_tcp_terminal(kind: FrameType) -> Result<()> {
        let target_listener = TcpListener::bind("127.0.0.1:0").await?;
        let target = TcpStream::connect(target_listener.local_addr()?).await?;
        let (_held_target_peer, _) = target_listener.accept().await?;
        let (client_io, server_io) = duplex(16 * 1024);
        let (relay_completed_tx, relay_completed_rx) = tokio::sync::oneshot::channel();

        tokio::spawn(async move {
            let mut h2 = h2::server::handshake(server_io).await.unwrap();
            if let Some(Ok((request, mut respond))) = h2.accept().await {
                let response = http::Response::builder().status(200).body(()).unwrap();
                let send_stream = respond.send_response(response, false).unwrap();
                tokio::spawn(async move {
                    let result = relay_target_and_tunnel(
                        target,
                        send_stream,
                        request.into_body(),
                        BytesMut::new(),
                        65_536,
                        1,
                        TunnelRelayPolicy {
                            idle_timeout: Duration::from_secs(5),
                            rate_limiter: None,
                            padding: RuntimePadding::disabled(),
                            cover_traffic: RuntimeCoverTraffic::disabled(),
                            shaping_metrics: None,
                        },
                    )
                    .await;
                    let _ = relay_completed_tx.send(result);
                });
            }
            while h2.accept().await.is_some() {}
        });

        let (client, connection) = h2::client::handshake(client_io).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut client = client.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, mut request_body) = client.send_request(request, false)?;
        let mut response_body = response.await?.into_body();
        request_body.send_data(
            encode_grpc_frame(Frame::new(kind, 0, 1, Bytes::new()), 65_536)?,
            true,
        )?;

        timeout(Duration::from_secs(1), relay_completed_rx)
            .await
            .expect("a terminal request must release the relay promptly")??;
        if kind == FrameType::CloseFlow {
            let mut buf = BytesMut::new();
            let frame = timeout(
                Duration::from_secs(1),
                super::read_next_frame(&mut response_body, &mut buf, 65_536),
            )
            .await??
            .expect("missing close acknowledgement");
            assert_eq!(frame.frame_type, FrameType::CloseFlow);
            assert_eq!(frame.flow_id, 1);
            assert!(buf.is_empty());
            return timeout(
                Duration::from_secs(1),
                assert_grpc_ok_trailers(&mut response_body),
            )
            .await?;
        }
        let response_end = timeout(Duration::from_secs(1), response_body.data())
            .await
            .expect("TCP reset response should end promptly");
        assert!(
            matches!(response_end, Some(Err(_))),
            "TCP reset must remain RST_STREAM instead of grpc-status: 0"
        );
        Ok(())
    }

    #[tokio::test]
    async fn h2_request_stream_reset_releases_target_without_idle_wait() -> Result<()> {
        h2_request_reset_releases_target(false).await
    }

    #[tokio::test]
    async fn h2_request_reset_after_upload_fin_releases_target_without_idle_wait() -> Result<()> {
        h2_request_reset_releases_target(true).await
    }

    async fn h2_request_reset_releases_target(after_fin: bool) -> Result<()> {
        let target_listener = TcpListener::bind("127.0.0.1:0").await?;
        let target = TcpStream::connect(target_listener.local_addr()?).await?;
        let (mut target_peer, _) = target_listener.accept().await?;
        let (client_io, server_io) = duplex(16 * 1024);
        let (relay_completed_tx, relay_completed_rx) = tokio::sync::oneshot::channel();

        tokio::spawn(async move {
            let mut h2 = h2::server::handshake(server_io).await.unwrap();
            if let Some(Ok((request, mut respond))) = h2.accept().await {
                let response = http::Response::builder().status(200).body(()).unwrap();
                let send_stream = respond.send_response(response, false).unwrap();
                tokio::spawn(async move {
                    let result = relay_target_and_tunnel(
                        target,
                        send_stream,
                        request.into_body(),
                        BytesMut::new(),
                        65_536,
                        1,
                        TunnelRelayPolicy {
                            idle_timeout: Duration::from_secs(5),
                            rate_limiter: None,
                            padding: RuntimePadding::disabled(),
                            cover_traffic: RuntimeCoverTraffic::disabled(),
                            shaping_metrics: None,
                        },
                    )
                    .await;
                    let _ = relay_completed_tx.send(result);
                });
            }
            while h2.accept().await.is_some() {}
        });

        let (client, connection) = h2::client::handshake(client_io).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut client = client.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, mut request_body) = client.send_request(request, false)?;
        let response_body = response.await?.into_body();
        if after_fin {
            request_body.send_data(
                encode_grpc_frame(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()), 65_536)?,
                true,
            )?;
            // Establish that the relay processed FIN before resetting H2.
            assert_eq!(
                timeout(Duration::from_secs(1), target_peer.read(&mut [0])).await??,
                0
            );
        }
        request_body.send_reset(h2::Reason::CANCEL);

        let relay_result = timeout(Duration::from_secs(1), relay_completed_rx)
            .await
            .expect("H2 request reset must release the relay promptly")
            .expect("relay task should report its result");
        let relay_error =
            relay_result.expect_err("an H2 request reset should terminate the relay with an error");
        let metrics = crate::runtime_metrics::ServerRuntimeMetrics::default();
        metrics.record_h2_request_error(&relay_error);
        assert!(metrics.json_snapshot().contains("\"h2_stream_resets\":1"));
        assert!(metrics.json_snapshot().contains("\"h2_send_stalls\":0"));
        drop(response_body);
        Ok(())
    }

    #[tokio::test]
    async fn h2_client_fin_still_receives_delayed_target_response() -> Result<()> {
        let target_listener = TcpListener::bind("127.0.0.1:0").await?;
        let target = TcpStream::connect(target_listener.local_addr()?).await?;
        let (mut target_peer, _) = target_listener.accept().await?;
        let target_task = tokio::spawn(async move {
            let mut request = Vec::new();
            target_peer.read_to_end(&mut request).await?;
            target_peer.write_all(b"response-after-fin").await?;
            target_peer.shutdown().await?;
            Result::<Vec<u8>>::Ok(request)
        });

        let (client_io, server_io) = duplex(16 * 1024);
        let (relay_completed_tx, relay_completed_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let mut h2 = h2::server::handshake(server_io).await.unwrap();
            if let Some(Ok((request, mut respond))) = h2.accept().await {
                let response = http::Response::builder().status(200).body(()).unwrap();
                let send_stream = respond.send_response(response, false).unwrap();
                tokio::spawn(async move {
                    let result = relay_target_and_tunnel(
                        target,
                        send_stream,
                        request.into_body(),
                        BytesMut::new(),
                        65_536,
                        1,
                        TunnelRelayPolicy {
                            idle_timeout: Duration::from_secs(2),
                            rate_limiter: None,
                            padding: RuntimePadding::disabled(),
                            cover_traffic: RuntimeCoverTraffic::disabled(),
                            shaping_metrics: None,
                        },
                    )
                    .await;
                    let _ = relay_completed_tx.send(result);
                });
            }
            while h2.accept().await.is_some() {}
        });

        let (client, connection) = h2::client::handshake(client_io).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut client = client.ready().await?;
        let request = http::Request::builder().method("POST").uri("/").body(())?;
        let (response, mut request_body) = client.send_request(request, false)?;
        request_body.send_data(
            encode_grpc_frame(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()), 65_536)?,
            true,
        )?;

        let mut response_body = response.await?.into_body();
        let mut response_bytes = BytesMut::new();
        while let Some(chunk) = response_body.data().await {
            let chunk = chunk?;
            response_bytes.extend_from_slice(&chunk);
            response_body.flow_control().release_capacity(chunk.len())?;
        }
        assert_grpc_ok_trailers(&mut response_body).await?;

        let mut payload = BytesMut::new();
        let mut saw_fin = false;
        while let Some(frame) = decode_grpc_frame_from(&mut response_bytes, 65_536)? {
            match frame.frame_type {
                FrameType::TcpData => payload.extend_from_slice(&frame.payload),
                FrameType::TcpFin => saw_fin = true,
                _ => {}
            }
        }
        assert_eq!(&payload[..], b"response-after-fin");
        assert!(saw_fin);
        assert!(response_bytes.is_empty());
        assert!(target_task.await??.is_empty());
        timeout(Duration::from_secs(2), relay_completed_rx).await???;
        Ok(())
    }

    #[tokio::test]
    async fn h2_slow_bulk_stream_does_not_starve_tiny_stream() -> Result<()> {
        let (client_io, server_io) = duplex(16 * 1024);
        let (bulk_started_tx, bulk_started_rx) = tokio::sync::oneshot::channel();
        let (bulk_completed_tx, bulk_completed_rx) = tokio::sync::oneshot::channel();
        let (tiny_completed_tx, tiny_completed_rx) = tokio::sync::oneshot::channel();

        tokio::spawn(async move {
            let mut bulk_started_tx = Some(bulk_started_tx);
            let mut bulk_completed_tx = Some(bulk_completed_tx);
            let mut tiny_completed_tx = Some(tiny_completed_tx);
            let mut h2 = h2::server::handshake(server_io).await.unwrap();
            while let Some(Ok((request, mut respond))) = h2.accept().await {
                let path = request.uri().path().to_owned();
                let response = http::Response::builder().status(200).body(()).unwrap();
                let mut send_stream = respond.send_response(response, false).unwrap();
                if path == "/bulk" {
                    let started = bulk_started_tx.take().expect("one bulk stream");
                    let completed = bulk_completed_tx.take().expect("one bulk stream");
                    tokio::spawn(async move {
                        let _ = started.send(());
                        let result = send_frame(
                            &mut send_stream,
                            Frame::new(
                                FrameType::TcpData,
                                0,
                                1,
                                Bytes::from(vec![0x7a; 128 * 1024]),
                            ),
                            256 * 1024,
                            true,
                            Duration::from_secs(2),
                        )
                        .await;
                        let _ = completed.send(result);
                    });
                } else {
                    let completed = tiny_completed_tx.take().expect("one tiny stream");
                    tokio::spawn(async move {
                        let result = send_frame(
                            &mut send_stream,
                            Frame::new(FrameType::TcpData, 0, 2, Bytes::from_static(b"tiny")),
                            256 * 1024,
                            true,
                            Duration::from_secs(2),
                        )
                        .await;
                        let _ = completed.send(result);
                    });
                }
            }
        });

        let mut builder = h2::client::Builder::new();
        builder.initial_window_size(1_024);
        let (client, connection) = builder.handshake::<_, Bytes>(client_io).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut client = client.ready().await?;

        let bulk_request = http::Request::builder()
            .method("POST")
            .uri("/bulk")
            .body(())?;
        let (bulk_response, _bulk_request_body) = client.send_request(bulk_request, true)?;
        let mut bulk_body = bulk_response.await?.into_body();
        bulk_started_rx.await?;
        let first_bulk_chunk = timeout(Duration::from_secs(1), bulk_body.data())
            .await
            .expect("bulk response should start")
            .expect("bulk response should contain data")?;

        client = client.ready().await?;
        let tiny_request = http::Request::builder()
            .method("POST")
            .uri("/tiny")
            .body(())?;
        let (tiny_response, _tiny_request_body) = client.send_request(tiny_request, true)?;
        let mut tiny_body = tiny_response.await?.into_body();
        let tiny_chunk = timeout(Duration::from_secs(2), tiny_body.data())
            .await
            .expect("tiny stream must not wait for the stalled bulk stream")
            .expect("tiny response should contain data")?;
        tiny_body
            .flow_control()
            .release_capacity(tiny_chunk.len())?;
        assert!(
            tiny_body.data().await.is_none(),
            "tiny response should end promptly"
        );
        timeout(Duration::from_secs(2), tiny_completed_rx).await???;
        let mut tiny_bytes = BytesMut::from(&tiny_chunk[..]);
        let tiny_frame =
            decode_grpc_frame_from(&mut tiny_bytes, 256 * 1024)?.expect("complete tiny frame");
        assert_eq!(tiny_frame.payload, Bytes::from_static(b"tiny"));
        assert!(tiny_bytes.is_empty());

        let mut bulk_bytes = BytesMut::from(&first_bulk_chunk[..]);
        bulk_body
            .flow_control()
            .release_capacity(first_bulk_chunk.len())?;
        while let Some(chunk) = bulk_body.data().await {
            let chunk = chunk?;
            bulk_bytes.extend_from_slice(&chunk);
            bulk_body.flow_control().release_capacity(chunk.len())?;
        }
        timeout(Duration::from_secs(2), bulk_completed_rx).await???;
        let bulk_frame =
            decode_grpc_frame_from(&mut bulk_bytes, 256 * 1024)?.expect("complete bulk frame");
        assert_eq!(bulk_frame.payload.len(), 128 * 1024);
        assert!(bulk_bytes.is_empty());
        Ok(())
    }

    fn test_relay_policy() -> TunnelRelayPolicy {
        TunnelRelayPolicy {
            idle_timeout: Duration::from_millis(50),
            rate_limiter: None,
            padding: RuntimePadding::disabled(),
            cover_traffic: RuntimeCoverTraffic::disabled(),
            shaping_metrics: None,
        }
    }

    async fn spawn_ipv6_udp_echo() -> Result<Option<SocketAddr>> {
        let socket = match UdpSocket::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, 0))).await {
            Ok(socket) => socket,
            Err(err) if err.kind() == std::io::ErrorKind::AddrNotAvailable => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let addr = socket.local_addr()?;
        tokio::spawn(async move {
            let mut buf = [0u8; 1024];
            if let Ok((len, peer)) = socket.recv_from(&mut buf).await {
                let _ = socket.send_to(&buf[..len], peer).await;
            }
        });
        Ok(Some(addr))
    }
}
