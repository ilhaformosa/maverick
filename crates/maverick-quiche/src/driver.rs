//! One packet loop per QUIC connection. The loop never waits for a slow
//! request while another request can run.
use super::*;
use crate::stream::{Action, Request};
use std::future::poll_fn;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::task::Poll;
use tokio::sync::Notify;
use tokio::time::Instant;

const NO_ERROR: u64 = 0x100;
const REJECTED: u64 = 0x10b;
const CANCELLED: u64 = 0x10c;

type Open = (oneshot::Sender<Result<Reused>>, u64);

/// A reference to one verified connection. Only its owning client pool
/// retains it. Neither the TLS identity nor the HTTP path can be overridden.
#[derive(Clone)]
pub struct Requester {
    offers: mpsc::Sender<Open>,
    state: Arc<ConnectionState>,
    stop: Arc<Notify>,
}

pub(super) struct ConnectionState {
    active: AtomicUsize,
    received: AtomicUsize,
    available: AtomicBool,
    capacity: Notify,
}

impl ConnectionState {
    // Only the driver changes this flag. The pool serializes assignment,
    // so at most one waiter needs a permit, including across cancellation.
    fn set_available(&self, available: bool) {
        if self.available.load(Ordering::Relaxed) != available {
            self.available.store(available, Ordering::Release);
            if available {
                self.capacity.notify_one();
            }
        }
    }
}

/// The stream is new, even when its underlying connection is reused.
pub struct Reused {
    pub channel: FrameChannel,
    pub binding: TlsChannelBinding,
    pub received_at_open: usize,
}

impl Requester {
    pub fn is_closed(&self) -> bool {
        self.offers.is_closed()
    }

    pub fn same_connection(&self, other: &Self) -> bool {
        self.offers.same_channel(&other.offers)
    }

    pub fn active(&self) -> usize {
        self.state.active.load(Ordering::Acquire)
    }

    pub fn received(&self) -> usize {
        self.state.received.load(Ordering::Acquire)
    }

    /// A selection hint. Only the driver can allocate a stream.
    pub fn has_capacity(&self) -> bool {
        self.state.available.load(Ordering::Acquire)
    }

    /// Wait for capacity or retirement without submitting an open.
    pub async fn wait_for_capacity(&self) {
        while !self.has_capacity() {
            tokio::select! {
                _ = self.offers.closed() => return,
                _ = self.state.capacity.notified() => {}
            }
        }
    }

    /// Listener shutdown owns the sessions and may stop their packet driver.
    /// An SDK pool instead drops the requester and lets retained sessions drain.
    pub async fn stop(self) {
        self.stop.notify_one();
        self.offers.closed().await;
    }

    /// None means the driver stopped before supplying an application channel.
    pub async fn open(&self) -> Result<Option<Reused>> {
        let (send, recv) = oneshot::channel();
        let at = if h3_channel::study_enabled() {
            h3_channel::sample_us()
        } else {
            0
        };
        if self.offers.send((send, at)).await.is_err() {
            return Ok(None);
        }
        recv.await.ok().transpose()
    }
}

pub(super) enum Role {
    Single {
        server: bool,
    },
    Client {
        authority: String,
        binding: TlsChannelBinding,
        opens: mpsc::Receiver<Open>,
        state: Arc<ConnectionState>,
    },
    Server {
        accepted: mpsc::Sender<Connected>,
        admission: Arc<Semaphore>,
        binding: TlsChannelBinding,
    },
}

impl Role {
    pub fn client(
        conn: &crate::Transport,
        authority: &str,
        binding: TlsChannelBinding,
        stop: Arc<Notify>,
    ) -> (Self, Option<Requester>) {
        // The authenticated transport parameters of pre-pool Maverick peers
        // advertise just one bidirectional stream. Never probe them with a second.
        if !conn
            .peer_transport_params()
            .is_some_and(|p| p.initial_max_streams_bidi > 1)
        {
            return (Self::Single { server: false }, None);
        }
        let (offers, opens) = mpsc::channel(1);
        let state = Arc::new(ConnectionState {
            active: AtomicUsize::new(1),
            received: AtomicUsize::new(0),
            available: AtomicBool::new(conn.peer_streams_left_bidi() > 0),
            capacity: Notify::new(),
        });
        (
            Self::Client {
                authority: authority.to_owned(),
                binding,
                opens,
                state: state.clone(),
            },
            Some(Requester {
                offers,
                state,
                stop,
            }),
        )
    }

    async fn next(&mut self) -> Option<Open> {
        match self {
            Self::Client { opens, .. } => opens.recv().await,
            _ => std::future::pending().await,
        }
    }

    fn active(&self, n: usize) {
        if let Self::Client { state, .. } = self {
            state.active.store(n, Ordering::Release);
        }
    }

    fn incoming(&self, id: u64, peer: SocketAddr) -> Option<Request> {
        let Self::Server {
            accepted,
            admission,
            binding,
        } = self
        else {
            return None;
        };
        let permit = Arc::clone(admission).try_acquire_owned().ok()?;
        let (channel, app) = h3_channel::channel();
        accepted
            .try_send(Connected {
                channel,
                binding: *binding,
                peer,
                peer_certificate_der: None,
                admission: Some(permit),
                requester: None,
            })
            .ok()?;
        Some(Request::new(id, app, true))
    }
}

pub(super) fn request(
    h3: &mut h3::Connection,
    conn: &mut crate::Transport,
    authority: &str,
    path: &str,
) -> h3::Result<u64> {
    h3.send_request(
        conn,
        &[
            Header::new(b":method", b"POST"),
            Header::new(b":scheme", b"https"),
            Header::new(b":authority", authority.as_bytes()),
            Header::new(b":path", path.as_bytes()),
            Header::new(b"content-type", b"application/octet-stream"),
        ],
        false,
    )
}

pub(super) struct Driver {
    pub conn: crate::Transport,
    pub io: PacketIo,
    pub h3: h3::Connection,
    pub role: Role,
    pub path: String,
    pub max_frame_size: usize,
    pub idle_timeout: Duration,
}

fn reset(conn: &mut crate::Transport, id: u64, error: u64) {
    let _ = conn.stream_shutdown(id, quiche::Shutdown::Read, error);
    let _ = conn.stream_shutdown(id, quiche::Shutdown::Write, error);
}

fn valid_headers(headers: &[Header], server: bool, path: &str) -> bool {
    let value = |name: &[u8]| headers.iter().find(|h| h.name() == name).map(|h| h.value());
    if server {
        value(b":method") == Some(b"POST".as_slice()) && value(b":path") == Some(path.as_bytes())
    } else {
        value(b":status") == Some(b"200".as_slice())
    }
}

fn open_request(
    role: &Role,
    conn: &mut crate::Transport,
    h3: &mut h3::Connection,
    path: &str,
    pending: &mut Option<Open>,
    streams: &mut Vec<Request>,
) {
    let Role::Client {
        authority,
        binding,
        state,
        ..
    } = role
    else {
        return;
    };
    let Some((reply, offered)) = pending.take() else {
        return;
    };
    if reply.is_closed() {
        return;
    }
    let id = match request(h3, conn, authority, path) {
        Ok(id) => id,
        Err(h3::Error::StreamBlocked | h3::Error::Done) => {
            *pending = Some((reply, offered));
            return;
        }
        Err(error) => {
            let _ = reply.send(Err(error.into()));
            return;
        }
    };
    let (channel, app) = h3_channel::channel();
    let mut stream = Request::new(id, app, false);
    stream.offered = offered;
    role.active(streams.len() + 1);
    // Publish exhaustion before handing the stream to the next caller.
    state.set_available(streams.len() + 1 < MAX_REQUESTS && conn.peer_streams_left_bidi() > 0);
    if reply
        .send(Ok(Reused {
            channel,
            binding: *binding,
            received_at_open: state.received.load(Ordering::Acquire),
        }))
        .is_err()
    {
        stream.reset = true;
    }
    streams.push(stream);
}

fn poll_events(
    role: &mut Role,
    server: bool,
    conn: &mut crate::Transport,
    h3: &mut h3::Connection,
    peer: SocketAddr,
    path: &str,
    streams: &mut Vec<Request>,
) -> Result<()> {
    loop {
        let (id, event) = match h3.poll(conn) {
            Ok(event) => event,
            Err(h3::Error::Done) => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        match event {
            h3::Event::GoAway => {
                // RFC 9114 section 5.2. Server IDs are the first rejected
                // request. Client IDs concern pushes, which we never offer.
                if !server {
                    if matches!(role, Role::Single { .. }) && id == 0 {
                        bail!("server rejected H3 request with GOAWAY");
                    }
                    *role = Role::Single { server: false };
                    for stream in streams.iter_mut().filter(|s| s.id >= id) {
                        stream.reset = true;
                    }
                }
                continue;
            }
            h3::Event::PriorityUpdate => {
                ensure!(server, "unexpected server priority update");
                h3.take_last_priority_update(id)?;
                continue;
            }
            _ => {}
        }
        // A peer can cancel a request before its headers arrive. Never
        // allocate application state from DATA, RESET or a priority hint.
        let index = match streams.iter().position(|s| s.id == id) {
            Some(index) => index,
            None => {
                let h3::Event::Headers { ref list, .. } = event else {
                    continue;
                };
                let accepted = server
                    && id != 0
                    && id.is_multiple_of(4)
                    && streams.len() < MAX_REQUESTS
                    && valid_headers(list, true, path);
                let Some(stream) = accepted.then(|| role.incoming(id, peer)).flatten() else {
                    reset(conn, id, REJECTED);
                    continue;
                };
                streams.push(stream);
                streams.len() - 1
            }
        };
        let stream = &mut streams[index];
        match event {
            h3::Event::Headers { list, .. } => {
                stream.on_headers(server, valid_headers(&list, server, path));
            }
            h3::Event::Data => stream.readable = true,
            h3::Event::Finished => stream.peer_fin = true,
            h3::Event::Reset(_) => stream.reset = true,
            _ => bail!("unexpected H3 event"),
        }
    }
}

#[derive(Default)]
struct PollOrder {
    app: usize,
    backlog: usize,
}

impl PollOrder {
    fn take_queued(&mut self, streams: &mut [Request], server: bool) -> Option<(usize, Bytes)> {
        // A backlog pass skips all TCP writers. On the Mac server, sharing
        // its cursor with normal polling repeatedly jumped past the same
        // ready writers, favoring the first streams after the UDP group.
        let cursor = if cfg!(target_os = "macos") && server {
            &mut self.backlog
        } else {
            &mut self.app
        };
        for offset in 0..streams.len() {
            let index = (*cursor + offset) % streams.len();
            if let Some(packet) = streams[index].take_queued_datagram(server) {
                if cfg!(target_os = "macos") && !server && streams[index].counts.is_some() {
                    let len = streams.len();
                    for skipped in 0..offset {
                        streams[(*cursor + skipped) % len].observe_skip(skipped == 0);
                    }
                }
                *cursor = index + 1;
                return Some((index, packet));
            }
        }
        None
    }

    fn rotate(&mut self, streams: &mut [Request], by: usize) {
        streams.rotate_left(by);
        let len = streams.len();
        self.app = (self.app + len - by) % len;
        self.backlog = (self.backlog + len - by) % len;
    }
}

fn next_action(
    streams: &mut [Request],
    cursor: &mut usize,
    server: bool,
    datagram_space: bool,
    cx: &mut std::task::Context<'_>,
) -> Poll<(usize, Action)> {
    for offset in 0..streams.len() {
        let index = (*cursor + offset) % streams.len();
        if let Poll::Ready(action) = streams[index].poll_app(cx, server, datagram_space) {
            *cursor = index + 1;
            return Poll::Ready((index, action));
        }
    }
    Poll::Pending
}

// A stalled receiver can have many large writes ready when it resumes.
// Only restrict them during recent native UDP traffic on a previously
// fast path. No per-packet sleep, retry or extra application queue.
#[derive(Default)]
struct NativeRecovery {
    sent: usize,
    active_until: Option<Instant>,
    next_bulk: Option<Instant>,
}

impl NativeRecovery {
    const INTERVAL: Duration = Duration::from_millis(18);
    // Shared uploads on a busy Mac can already be backing up below
    // 9 ms. Only react on a previously fast path.
    const DELAY: Duration = Duration::from_millis(if cfg!(target_os = "macos") { 3 } else { 9 });

    fn check(&mut self, conn: &crate::Transport, now: Instant) -> Option<Instant> {
        let sent = conn.stats().dgram_sent;
        if sent != self.sent || conn.dgram_send_queue_len() != 0 {
            self.sent = sent;
            self.active_until = Some(now + Self::INTERVAL);
        }
        let delayed = self.active_until.is_some_and(|until| now < until)
            && conn.path_stats().any(|p| {
                p.active
                    && p.min_rtt.is_some_and(|rtt| rtt <= BulkBurst::FAST_FEEDBACK)
                    && p.rtt > Self::DELAY
            });
        self.window(now, delayed)
    }

    // A deadline in the past permits one short turn now. Observing the
    // same delay again cannot push a waiting writer's deadline forward.
    fn window(&mut self, now: Instant, delayed: bool) -> Option<Instant> {
        let next = self.next_bulk.unwrap_or(now);
        if !delayed || next <= now {
            self.next_bulk = Some(now + Self::INTERVAL);
        }
        delayed.then_some(next)
    }
}

// On very fast Linux paths, many native senders can fill the peer's
// socket while it is stalled, even after bulk writers yield. Check for
// ACK progress after one queue of sends, or resume at the deadline. The
// existing per-request queues retain their own bounds and order.
#[derive(Default)]
struct DatagramFeedback {
    acked: u64,
    sent: usize,
    deadline: Option<Instant>,
}

impl DatagramFeedback {
    fn wait_until(&mut self, now: Instant, acked: u64, sent: usize) -> Option<Instant> {
        if acked != self.acked || self.deadline.is_none_or(|at| now >= at) {
            self.acked = acked;
            self.sent = sent;
            self.deadline = Some(now + NativeRecovery::INTERVAL);
        }
        self.deadline
            .filter(|_| sent.saturating_sub(self.sent) >= h3_channel::DATAGRAM_QUEUE)
    }
}

// The QUIC congestion window can grow past the peer's UDP socket capacity on
// a low-latency path. Give incoming packets a turn after a few large writes.
// This is a scheduling hint for bulk bodies only. Connection-wide ACKs also
// include other traffic, so this is deliberately not a count of bytes in flight.
#[derive(Default)]
pub(super) struct BulkBurst {
    bytes: u64,
    acked: u64,
    until: Option<Instant>,
    paused: bool,
    short_burst: bool,
    pub(super) competing: bool,
    macos_upload: bool,
    linux_shared: bool,
}

// Bulk data and native replies can arrive together after a scheduling
// gap. Only the client owns this socket. Keep the ordinary allowance
// for TCP-only traffic and small groups of requests.
#[cfg(target_os = "macos")]
fn reserve_mixed_input(socket: &UdpSocket, pending: &mut bool, streams: usize, native: bool) {
    const MIXED_INPUT: usize = 2560 * 1024;
    if !*pending || !native || streams < 16 {
        return;
    }
    *pending = false;
    let options = socket2::SockRef::from(socket);
    if options
        .recv_buffer_size()
        .is_ok_and(|bytes| bytes < MIXED_INPUT)
    {
        let _ = options.set_recv_buffer_size(MIXED_INPUT);
    }
}

impl BulkBurst {
    const LARGE: usize = 16 * 1024;
    // Allow longer bursts on macOS for large packets without competition.
    // Multiple server connections can share the same UDP socket.
    const LIMIT: u64 = if cfg!(target_os = "macos") { 384 } else { 192 } * 1024;
    const SMALL_LIMIT: u64 = 96 * 1024;
    const SMALL_RESUME: u64 = 24 * 1024;
    // Draining a four-client burst at 1200 bytes can take several ms.
    const SMALL_PAUSE: Duration = Duration::from_millis(12);
    // A fixed allowance already limits a 1 ms test path. Apply it only
    // when the path has actually delivered sub-millisecond feedback.
    const FAST_FEEDBACK: Duration = Duration::from_micros(250);
    // Under macOS scheduling pressure a receiver can need more than
    // 3 ms to return ACKs. Let it drain a bulk burst before offering
    // another one next to native datagrams. ACKs can resume writes sooner.
    const PAUSE: Duration = Duration::from_millis(if cfg!(target_os = "macos") { 6 } else { 3 });

    // Four simultaneous uploads can fill the same UDP receive buffer
    // before the clients start sharing their connections with datagrams.
    fn limit(&self) -> u64 {
        if self.macos_upload {
            320 * 1024
        } else {
            Self::LIMIT
        }
    }

    fn keep_outstanding(&self) -> bool {
        self.macos_upload || self.linux_shared
    }

    // On Linux the shared turn can otherwise admit a whole frame per
    // writer before checking ACKs. Recheck at the current burst boundary.
    // macOS uploads can use two ordinary bursts, or one overdue write.
    fn recheck_feedback(&self, overdue: bool) -> bool {
        if self.paused || self.until.is_none() {
            return false;
        }
        if !self.keep_outstanding() {
            // Only the server takes this path on macOS. Waiting after
            // every short burst halves download service under mixed
            // traffic. Check within a large turn after two full bursts.
            return cfg!(target_os = "macos") && self.competing && self.bytes >= 2 * Self::LIMIT;
        }
        let checkpoint = if self.macos_upload {
            2 * self.limit()
        } else if self.competing {
            Self::SMALL_LIMIT
        } else {
            Self::LIMIT
        };
        overdue || self.bytes >= checkpoint
    }

    fn observe_requests(&mut self, streams: &[Request], shared_socket: bool) {
        // This is a scheduling hint. The datagram path independently checks
        // the admitted stream when sending and receiving.
        self.linux_shared = cfg!(target_os = "linux") && streams.len() > 1;
        self.competing = (cfg!(target_os = "macos") && shared_socket)
            || (cfg!(any(target_os = "macos", target_os = "linux"))
                && streams.len() > 1
                && streams
                    .iter()
                    .any(|s| s.app.datagrams.enabled.load(Ordering::Relaxed)));
    }

    pub(super) fn permits(&self, len: usize) -> bool {
        !self.paused || len < Self::LARGE
    }

    pub(super) fn record(&mut self, written: usize, packet_size: usize) {
        if written < Self::LARGE {
            return;
        }
        let still_full = self.keep_outstanding() && self.bytes >= self.limit();
        self.bytes += written as u64;
        if self.until.is_some() {
            return;
        }
        // Stay with the budget that started a pause until it is over.
        // A previous deadline allowed another write before the receiver
        // caught up. Use the existing short turn until feedback arrives.
        self.short_burst = packet_size <= 1500 || self.competing || still_full;
        let (limit, pause) = if self.short_burst {
            (Self::SMALL_LIMIT, Self::SMALL_PAUSE)
        } else {
            (self.limit(), Self::PAUSE)
        };
        if self.bytes >= limit {
            self.until = Some(Instant::now() + pause);
        }
    }

    fn begin_turn(&mut self, conn: &crate::Transport) -> Option<Instant> {
        self.paused = false;
        self.until?;
        let acked = conn.stats().acked_bytes;
        let local_delay = conn.path_stats().find(|p| p.active).and_then(|p| p.min_rtt);
        self.update(acked, local_delay, Instant::now());
        self.until
    }

    fn update(&mut self, acked: u64, min_rtt: Option<Duration>, now: Instant) {
        self.bytes = self.bytes.saturating_sub(acked.saturating_sub(self.acked));
        self.acked = acked;
        // An expired pause allows progress, but doesn't acknowledge a
        // burst. Otherwise late ACKs could open another full upload burst
        // while several clients are filling the same server socket.
        let expired = self.until.is_none_or(|until| now >= until);
        if min_rtt.is_none_or(|rtt| rtt > Self::FAST_FEEDBACK)
            || (expired && !self.keep_outstanding())
        {
            self.bytes = 0;
        }
        // With small packets, one new body can generate a full receive
        // turn. Wait for most of the previous burst to drain before allowing
        // that body. A single ACK otherwise immediately reopens the gate.
        let full = if self.short_burst {
            self.bytes > Self::SMALL_RESUME
        } else {
            self.bytes >= self.limit()
        };
        self.paused = full && !expired;
        if !self.paused {
            self.until = None;
        }
    }
}

// A study ID is local to this process. No addresses or transport IDs.
static NEXT_STUDY: AtomicUsize = AtomicUsize::new(1);

#[derive(Clone, Copy)]
enum Section {
    Receive,
    Walk,
    Flush,
}

// Only one poll can run at a time. Relaxed slots let the driver and its
// outer poll share the longest section without a lock or a non-Send borrow.
#[derive(Default)]
struct DriverStudy {
    id: usize,
    section: [AtomicU64; 4],
    counts: Option<Arc<[AtomicU64; 5]>>,
}

// Keep the intervals local to one drive future. A gap can include waiting
// for input. Time inside a poll can include time off the CPU.
struct PollSpans {
    previous_end: Option<u64>,
    spans: Vec<[u64; 3]>,
    dropped: u64,
}

impl PollSpans {
    const LIMIT: usize = 512;

    fn new() -> Self {
        Self {
            previous_end: None,
            spans: Vec::with_capacity(Self::LIMIT),
            dropped: 0,
        }
    }

    fn observe(&mut self, first: u64, last: u64) {
        if let Some(end) = self.previous_end.replace(last) {
            self.record(0, end, first);
        }
        self.record(1, first, last);
    }

    fn record(&mut self, kind: u64, start: u64, end: u64) {
        if end.saturating_sub(start) < 5_000 {
            return;
        }
        if self.spans.len() < Self::LIMIT {
            self.spans.push([kind, start, end]);
        } else {
            self.dropped += 1;
        }
    }
}

impl DriverStudy {
    // One writer per connection. Snapshot only during the driver walk.
    // App poll, receive, progress, completed app action, new offer.
    fn note(&self, index: usize) {
        if let Some(counts) = &self.counts {
            counts[index].fetch_add(1, Ordering::Relaxed);
        }
    }

    fn start(&self) -> u64 {
        if self.id == 0 {
            0
        } else {
            h3_channel::sample_us()
        }
    }

    fn record(&self, kind: Section, start: u64) {
        if start == 0 {
            return;
        }
        let end = h3_channel::sample_us();
        let old = self.section[3]
            .load(Ordering::Relaxed)
            .saturating_sub(self.section[0].load(Ordering::Relaxed));
        if end.saturating_sub(start) > old {
            let index = kind as usize;
            for (i, slot) in self.section.iter().enumerate() {
                slot.store(if i <= index { start } else { end }, Ordering::Relaxed);
            }
        }
    }

    // Forward the original context and Poll unchanged. A pending socket or
    // sender lock never contributes the gap before the next poll.
    async fn io<F: Future>(&self, kind: Section, f: F) -> F::Output {
        if self.id == 0 {
            return f.await;
        }
        let mut f = std::pin::pin!(f);
        poll_fn(|cx| {
            let start = h3_channel::sample_us();
            let result = f.as_mut().poll(cx);
            if result.is_ready() || matches!(kind, Section::Flush) {
                self.record(kind, start);
            }
            result
        })
        .await
    }

    async fn measure<F: Future>(&self, f: F) -> F::Output {
        if self.id == 0 {
            return f.await;
        }
        let mut f = std::pin::pin!(f);
        let mut top = [[0u64; 6]; 4];
        let mut polls = PollSpans::new();
        let result = poll_fn(|cx| {
            self.section[3].store(0, Ordering::Relaxed);
            let first = h3_channel::sample_us();
            let poll = f.as_mut().poll(cx);
            let last = h3_channel::sample_us();
            polls.observe(first, last);
            // Elapsed time, including possible descheduling. One poll can
            // span several passes. Only its longest measured section is
            // shown: start, receive end, walk end, flush end.
            if last.saturating_sub(first) > top[0][5] - top[0][0] {
                let [a, b, c, d] = self.section.each_ref().map(|s| s.load(Ordering::Relaxed));
                if first <= a && a < d && d <= last {
                    top[0] = [first, a, b, c, d, last];
                    top.sort_unstable_by_key(|row| row[5] - row[0]);
                }
            }
            poll
        })
        .await;
        for row in top.into_iter().filter(|r| r[0] != 0) {
            h3_channel::study_turn(self.id, row);
        }
        h3_channel::study_polls(self.id, polls.spans, polls.dropped);
        result
    }
}

impl Driver {
    pub(super) async fn run(
        mut self,
        app: TransportChannel,
        stop: impl Future<Output = ()>,
    ) -> Result<()> {
        let mut extracted = 0;
        let study = DriverStudy {
            id: if h3_channel::study_enabled() {
                NEXT_STUDY.fetch_add(1, Ordering::Relaxed)
            } else {
                0
            },
            counts: h3_channel::study_enabled().then(Arc::default),
            ..DriverStudy::default()
        };
        let result = study
            .measure(self.drive(app, stop, &mut extracted, &study))
            .await;
        #[cfg(target_os = "macos")]
        let result = if self.io.sending.is_some() {
            let sender = Arc::clone(&self.io.sender);
            let sent = sender.lock().await.finish(&mut self.io).await;
            result.and(sent)
        } else {
            result
        };
        if let Some(counters) = &self.io.counters {
            counters.finish(&self.conn, extracted);
        }
        result
    }

    async fn drive(
        &mut self,
        app: TransportChannel,
        stop: impl Future<Output = ()>,
        extracted: &mut usize,
        study: &DriverStudy,
    ) -> Result<()> {
        tokio::pin!(stop);
        let server = matches!(
            self.role,
            Role::Server { .. } | Role::Single { server: true }
        );
        let mut streams = vec![Request::new(0, app, server)];
        streams[0].study_conn = study.id;
        streams[0].counts = study.counts.clone();
        let mut order = PollOrder::default();
        let mut pending = None;
        let mut idle_since = None;
        let mut burst = BulkBurst {
            macos_upload: cfg!(target_os = "macos") && !server,
            ..BulkBurst::default()
        };
        let mut recovery = NativeRecovery::default();
        let mut datagram_feedback = DatagramFeedback::default();
        #[cfg(target_os = "macos")]
        let mut pending_reserve = matches!(self.role, Role::Client { .. });
        let mut shared_turns = 0;
        let mut prioritized = false;
        let mut validated = self.conn.pmtu().unwrap_or(1200);
        let peer_idle = self
            .conn
            .peer_transport_params()
            .map(|p| p.max_idle_timeout)
            .filter(|ms| *ms > 0)
            .map(Duration::from_millis)
            .unwrap_or(self.idle_timeout);
        // Retire before the negotiated idle timeout. The server leaves the
        // client room to send its close, even with mismatched local settings.
        let pooled_idle = (peer_idle.min(self.idle_timeout) / 10).min(Duration::from_secs(10));
        loop {
            // Count the listener and this driver as two references. Other
            // socket owners are just a scheduling hint, never an admission
            // decision. Give other busy connections a turn as well as
            // competing requests inside this one.
            let shared_socket = server && Arc::strong_count(&self.io.socket) > 2;
            let shared = streams.len() > 1 || shared_socket;
            if shared && !self.io.backlogged() {
                shared_turns += 1;
                if shared_turns >= 2 {
                    shared_turns = 0;
                    tokio::task::yield_now().await;
                }
            }
            // Include the HTTP events and admission work in the stream
            // walk. A dense datagram batch splits it at the explicit yield.
            let mut walk = study.start();
            let old_len = streams.len();
            poll_events(
                &mut self.role,
                server,
                &mut self.conn,
                &mut self.h3,
                self.io.peer,
                &self.path,
                &mut streams,
            )?;
            let closing = self.conn.is_closed() || self.conn.is_draining();
            if !matches!(self.role, Role::Client { .. }) || closing {
                pending = None;
            } else if pending.is_some() {
                open_request(
                    &self.role,
                    &mut self.conn,
                    &mut self.h3,
                    &self.path,
                    &mut pending,
                    &mut streams,
                );
            }
            if study.id != 0 {
                for stream in &mut streams[old_len..] {
                    stream.study_conn = study.id;
                    stream.counts = study.counts.clone();
                }
            }
            if self.io.recovering_mtu && self.conn.pmtu().is_some() {
                // The search may have converged on a size that only
                // worked before the path shrank. Check it afresh.
                self.conn.revalidate_pmtu();
                self.io.recovering_mtu = false;
            }
            while let Some(event) = self.conn.path_event_next() {
                if let quiche::PathEvent::PmtuUpdated { pmtu, .. } = event {
                    validated = pmtu;
                }
            }
            let before = *extracted;
            if let Err(error) = datagram::update(
                &mut streams,
                &mut self.conn,
                &self.h3,
                if self.io.recovering_mtu {
                    quiche::MIN_CLIENT_INITIAL_LEN
                } else {
                    validated
                },
                extracted,
                self.io.counters.as_deref(),
            ) {
                study.record(Section::Walk, walk);
                study
                    .io(Section::Flush, self.io.flush(&mut self.conn))
                    .await?;
                return Err(error);
            }
            if *extracted - before >= super::DATAGRAM_TURN {
                // Offer the application a turn after a dense batch. Waiting
                // on any particular reader would stall unrelated requests.
                study.record(Section::Walk, walk);
                tokio::task::yield_now().await;
                walk = study.start();
            }
            burst.observe_requests(&streams, shared_socket);
            #[cfg(target_os = "macos")]
            reserve_mixed_input(
                &self.io.socket,
                &mut pending_reserve,
                streams.len(),
                burst.competing,
            );
            let mut resume = burst.begin_turn(&self.conn);
            let mut progress = false;
            let mut allow_datagrams = true;
            if burst.linux_shared && burst.competing && !closing {
                let stats = self.conn.stats();
                let hold = datagram_feedback.wait_until(
                    Instant::now(),
                    stats.acked_bytes,
                    stats.dgram_sent,
                );
                if let Some(at) = hold.filter(|_| {
                    self.conn.path_stats().any(|p| {
                        p.active && p.min_rtt.is_some_and(|r| r <= BulkBurst::FAST_FEEDBACK)
                    })
                }) {
                    allow_datagrams = false;
                    burst.paused = true;
                    resume = Some(resume.map_or(at, |current| current.min(at)));
                }
            }
            // Give one backlogged association a turn before preparing
            // more stream data. On macOS this also protects uploads
            // when the client has little time to drain its local queues.
            // The normal turn still handles ACKs, cancellation and input.
            if allow_datagrams
                && (server || cfg!(target_os = "macos"))
                && burst.competing
                && !closing
                && !self.conn.is_dgram_send_queue_full()
            {
                if let Some((index, packet)) = order.take_queued(&mut streams, server) {
                    datagram::send_ready(
                        &mut self.conn,
                        &mut streams[index],
                        &packet,
                        self.io.counters.as_deref(),
                    )?;
                    progress = true;
                }
            }
            let mut recovering = false;
            if burst.competing && !closing {
                let now = Instant::now();
                if let Some(at) = recovery.check(&self.conn, now) {
                    recovering = true;
                    if at > now && !burst.paused {
                        burst.paused = true;
                        resume = Some(at);
                    }
                }
            }
            let count = streams.len();
            let overdue = recovering
                || (burst.keep_outstanding() && resume.is_none() && burst.bytes >= burst.limit());
            let mut kept = 0;
            let mut next = 0;
            streams.retain_mut(|stream| {
                if !stream.reset {
                    if let Ok(advanced) = stream.pump(
                        &mut self.conn,
                        &mut self.h3,
                        self.max_frame_size,
                        &mut burst,
                    ) {
                        progress |= advanced;
                        let keep = (closing && advanced) || !stream.drained(&mut self.conn, server);
                        kept += usize::from(keep);
                        let short_turn = recovering
                            && !burst.paused
                            && burst.until.is_some()
                            && burst.bytes >= BulkBurst::SMALL_LIMIT;
                        if count > 1 && (burst.recheck_feedback(overdue) || short_turn) {
                            if overdue {
                                burst.paused = true;
                                resume = burst.until;
                            } else {
                                resume = burst.begin_turn(&self.conn);
                            }
                            if burst.paused {
                                next = kept;
                            }
                        }
                        return keep;
                    }
                }
                // A reset, bad application frame or cancelled consumer affects
                // this request only. QUIC and HTTP connection errors propagate.
                reset(&mut self.conn, stream.id, CANCELLED);
                false
            });
            study.record(Section::Walk, walk);
            // The first blocked writer gets the next chance. Keep the
            // next request for each poll across the rotation.
            if next != 0 && next < streams.len() {
                order.rotate(&mut streams, next);
            }
            if streams.len() != count {
                self.role.active(streams.len());
            }
            if closing && streams.is_empty() {
                return Ok(());
            }
            if cfg!(target_os = "linux") && !closing && !streams.is_empty() {
                // Returning the sender lock does not poll this connection's
                // own socket. Between Linux GSO bursts, offer input and ACKs
                // a turn. Keep driving output even if no input is ready.
                progress |= !study
                    .io(Section::Flush, self.io.flush_turn(&mut self.conn))
                    .await?;
            } else {
                study
                    .io(Section::Flush, self.io.flush(&mut self.conn))
                    .await?;
            }
            let mut wait = self.conn.timeout().unwrap_or(Duration::from_secs(1));
            if streams.is_empty() && pending.is_none() {
                let idle = match self.role {
                    Role::Server { .. } => pooled_idle * 2,
                    Role::Client { .. } => pooled_idle,
                    Role::Single { server: true } => Duration::ZERO,
                    // Keep acknowledging retransmitted server FINs when the
                    // final ACK is lost in a burst of concurrent transfers.
                    Role::Single { server: false } => Duration::from_millis(250),
                };
                let elapsed = idle_since.get_or_insert_with(Instant::now).elapsed();
                if elapsed >= idle {
                    break;
                }
                wait = wait.min(idle - elapsed);
            } else {
                idle_since = None;
            }
            let mut protocol_timer = true;
            if let Some(at) = resume {
                let left = at.saturating_duration_since(Instant::now());
                if left < wait {
                    wait = left;
                    protocol_timer = false;
                }
            }
            let can_open = !closing
                && pending.is_none()
                && streams.len() < MAX_REQUESTS
                && self.conn.peer_streams_left_bidi() > 0;
            if can_open {
                if let Role::Client { state, .. } = &self.role {
                    state.set_available(true);
                }
            }
            // The driver is the queue's sole consumer. Take one ready
            // batch under pressure, then always offer a normal turn to
            // timers, cancellation and application data.
            if !closing && !prioritized && self.io.backlogged() {
                study
                    .io(Section::Receive, self.io.recv(&mut self.conn))
                    .await?;
                study.note(1);
                prioritized = true;
                continue;
            }
            prioritized = false;
            // A full QUIC datagram queue is temporary. Keep the next UDP
            // message at its source while still servicing stream events,
            // ACKs, cancellation and other requests.
            let datagram_space = allow_datagrams && !self.conn.is_dgram_send_queue_full();
            tokio::select! {
                _ = &mut stop => break,
                offer = self.role.next(), if can_open => {
                    if let Some(offer) = offer {
                        study.note(4);
                        pending = Some(offer);
                    } else {
                        self.role = Role::Single { server: false };
                    }
                }
                received = study.io(Section::Receive, self.io.recv(&mut self.conn)), if !closing => {
                    received?;
                    study.note(1);
                    if let Role::Client { state, .. } = &self.role {
                        state.received.fetch_add(1, Ordering::Release);
                    }
                }
                _ = tokio::time::sleep(wait) => if protocol_timer {on_timeout(&mut self.conn, &mut self.io, validated)},
                (index, action) = poll_fn(|cx| {
                    study.note(0);
                    next_action(&mut streams, &mut order.app, server, datagram_space, cx)
                }) => {
                    let stream = &mut streams[index];
                    match stream.action(action, server, self.max_frame_size) {
                        Ok(Some(packet)) => datagram::send_ready(&mut self.conn, stream, &packet, self.io.counters.as_deref())?,
                        Err(_) => stream.reset = true,
                        _ => {}
                    }
                    study.note(3);
                }
                _ = std::future::ready(()), if progress => study.note(2)
            }
        }
        let _ = self.conn.close(true, NO_ERROR, b"");
        study
            .io(Section::Flush, self.io.flush(&mut self.conn))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_spans_separate_gaps_from_execution_at_five_ms() {
        let mut polls = PollSpans::new();
        polls.observe(20_000, 24_999);
        polls.observe(29_998, 34_998);
        polls.observe(39_998, 45_998);
        assert_eq!(
            polls.spans,
            [
                [1, 29_998, 34_998],
                [0, 34_998, 39_998],
                [1, 39_998, 45_998]
            ]
        );
        assert_eq!(polls.dropped, 0);
    }

    #[test]
    fn poll_spans_count_each_omitted_interval_after_the_limit() {
        let mut polls = PollSpans::new();
        let mut start = 1;
        for _ in 0..PollSpans::LIMIT {
            polls.observe(start, start + 5_000);
            start += 5_000;
        }
        polls.observe(start + 5_000, start + 10_000);
        polls.observe(start + 10_001, start + 10_002);
        assert_eq!(polls.spans.len(), PollSpans::LIMIT);
        assert_eq!(polls.spans[0], [1, 1, 5_001]);
        assert_eq!(polls.spans[PollSpans::LIMIT - 1], [1, start - 5_000, start]);
        assert_eq!(polls.dropped, 2);
    }

    #[test]
    fn stalled_datagram_burst_waits_only_for_progress_or_its_original_deadline() {
        let start = Instant::now();
        let end = start + NativeRecovery::INTERVAL;
        let mut feedback = DatagramFeedback::default();
        let batch = h3_channel::DATAGRAM_QUEUE;
        assert_eq!(feedback.wait_until(start, 10, 7), None);
        assert_eq!(feedback.wait_until(start, 10, 7 + batch - 1), None);
        assert_eq!(feedback.wait_until(start, 10, 7 + batch), Some(end));
        let almost = end - Duration::from_micros(1);
        assert_eq!(feedback.wait_until(almost, 10, 7 + batch + 3), Some(end));
        assert_eq!(feedback.wait_until(end, 10, 7 + batch + 3), None);
        assert_eq!(
            feedback.wait_until(end, 10, 10 + 2 * batch),
            Some(end + NativeRecovery::INTERVAL)
        );
        assert_eq!(feedback.wait_until(end, 11, 10 + 2 * batch), None);
    }

    #[test]
    fn shared_linux_writers_check_both_directions_at_the_burst_boundary() {
        let mut burst = BulkBurst {
            linux_shared: true,
            competing: true,
            ..BulkBurst::default()
        };
        let block = 64 * 1024;
        let fast = Some(Duration::from_micros(50));
        burst.record(block, 8192);
        assert!(!burst.recheck_feedback(false));
        burst.record(block, 8192);
        assert!(burst.recheck_feedback(false));
        let due = burst.until.unwrap();
        burst.update(0, fast, due - Duration::from_millis(1));
        assert!(!burst.permits(block));
        assert!(burst.permits(1024));
        burst.update(0, fast, due);
        assert!(burst.permits(block));
        assert_eq!(burst.bytes, 2 * block as u64);
        burst.record(block, 8192);
        assert!(burst.recheck_feedback(false));
        burst.update(3 * block as u64, fast, due);
        assert_eq!(burst.bytes, 0);
        assert!(burst.until.is_none());
        burst.record(2 * block, 8192);
        burst.update(3 * block as u64, Some(Duration::from_millis(5)), due);
        assert!(burst.permits(block));
        assert!(!burst.recheck_feedback(false));
    }

    #[test]
    fn native_delay_never_extends_a_wait_and_releases_on_recovery() {
        let start = Instant::now();
        let mut recovery = NativeRecovery::default();
        assert_eq!(recovery.window(start, false), None);
        let due = start + NativeRecovery::INTERVAL;
        for ms in [1, 9, 17] {
            assert_eq!(
                recovery.window(start + Duration::from_millis(ms), true),
                Some(due)
            );
        }
        assert_eq!(recovery.window(due, true), Some(due));
        assert_eq!(
            recovery.window(due + Duration::from_millis(1), true),
            Some(due + NativeRecovery::INTERVAL)
        );
        assert_eq!(recovery.window(due + Duration::from_millis(2), false), None);
    }

    #[test]
    fn small_packets_wait_for_a_useful_amount_of_feedback() {
        for size in [1200, 1280, 1350, 1452, 1500] {
            let mut burst = BulkBurst::default();
            burst.record(65536, size);
            assert!(burst.until.is_none());
            burst.record(65536, size);
            let at = burst.until.unwrap();
            let before = at - Duration::from_millis(1);
            let rtt = Some(Duration::from_micros(75));
            burst.update(65536, rtt, before);
            assert!(!burst.permits(65536));
            assert!(burst.permits(1024));
            burst.update(112 * 1024, rtt, before);
            assert!(burst.permits(65536));
            assert!(burst.until.is_none());
            burst.record(131072, size);
            burst.update(112 * 1024, rtt, burst.until.unwrap());
            assert!(burst.permits(65536));
            burst.record(131072, size);
            burst.update(112 * 1024, Some(Duration::from_millis(1)), before);
            assert!(burst.permits(65536));
        }
    }

    #[test]
    fn bulk_feedback_keeps_small_writes_live_and_never_extends_the_pause() {
        let mut burst = BulkBurst::default();
        let rtt = Some(Duration::from_micros(50));
        for _ in 0..16 {
            burst.record(4096, 8192);
        }
        assert!(burst.until.is_none());
        for _ in 0..(BulkBurst::LIMIT / 65536) {
            burst.record(65536, 8192);
        }
        let until = burst.until.unwrap();
        let before = until - Duration::from_millis(1);
        burst.update(0, rtt, before);
        assert!(!burst.permits(65536));
        assert!(burst.permits(4096));
        burst.record(65536, 8192);
        assert_eq!(burst.until, Some(until));
        burst.update(131072, rtt, before);
        assert!(burst.permits(65536));
        burst.record(65536, 8192);
        burst.update(131072, rtt, before);
        assert!(!burst.permits(65536));
        burst.update(131072, rtt, burst.until.unwrap());
        assert!(burst.permits(65536));
        assert!(burst.until.is_none());
    }

    #[test]
    fn expired_upload_allows_progress_without_crediting_late_acks_twice() {
        let mut burst = BulkBurst {
            macos_upload: true,
            ..BulkBurst::default()
        };
        let rtt = Some(BulkBurst::FAST_FEEDBACK);
        let chunk = 64 * 1024;
        let limit = burst.limit();
        assert_eq!(limit, 5 * chunk);
        for _ in 0..limit / chunk {
            burst.record(chunk as usize, 8192);
        }
        let first = burst.until.unwrap();
        burst.update(0, rtt, first);
        assert!(burst.permits(chunk as usize));
        assert!(burst.until.is_none());

        // Allow progress even without feedback, then give the receiver
        // a short turn. ACKs for the first burst leave the new write due.
        burst.record(chunk as usize, 8192);
        assert!(burst.short_burst);
        let next = burst.until.unwrap();
        let before = next - Duration::from_millis(1);
        burst.update(limit, rtt, before);
        assert!(!burst.permits(chunk as usize));
        assert!(burst.permits(4096));
        assert_eq!(burst.until, Some(next));
        burst.update(limit + chunk, rtt, before);
        assert!(burst.permits(chunk as usize));
        burst.record(chunk as usize, 8192);
        assert!(!burst.short_burst);
        assert!(burst.until.is_none());
    }

    #[test]
    fn concurrent_uploads_recheck_feedback_in_the_same_turn() {
        let mut burst = BulkBurst {
            macos_upload: true,
            competing: true,
            ..BulkBurst::default()
        };
        let chunk = 64 * 1024;
        let rtt = Some(Duration::from_micros(75));
        for _ in 0..9 {
            burst.record(chunk, 8192);
            assert!(!burst.recheck_feedback(false));
        }
        burst.record(chunk, 8192);
        assert!(burst.recheck_feedback(false));
        let until = burst.until.unwrap();
        burst.update(0, rtt, until - Duration::from_millis(1));
        assert!(!burst.recheck_feedback(false));
        assert!(!burst.permits(chunk));
        assert!(burst.permits(1024));

        // Expiry offers one large write, even when no ACK has arrived.
        burst.update(0, rtt, until);
        assert!(burst.permits(chunk));
        assert!(!burst.recheck_feedback(true));
        burst.record(chunk, 8192);
        assert!(burst.recheck_feedback(true));
        burst.update(11 * chunk as u64, rtt, until);
        assert!(burst.permits(chunk));
        assert!(burst.until.is_none());

        // The same backlog on a slower path must not impose a local cap.
        burst.record(10 * chunk, 8192);
        burst.update(11 * chunk as u64, Some(Duration::from_millis(2)), until);
        assert!(!burst.recheck_feedback(false));
        assert!(burst.permits(chunk));
        burst.macos_upload = false;
        burst.record(10 * chunk, 8192);
        assert!(!burst.recheck_feedback(false));
    }

    #[test]
    fn upload_deadlines_still_release_large_writes_without_feedback() {
        let mut burst = BulkBurst {
            macos_upload: true,
            ..BulkBurst::default()
        };
        let rtt = Some(Duration::from_micros(60));
        burst.record(burst.limit() as usize, 8192);
        for _ in 0..3 {
            let until = burst.until.unwrap();
            burst.update(0, rtt, until - Duration::from_millis(1));
            assert!(!burst.permits(65536));
            burst.update(0, rtt, until);
            assert!(burst.permits(65536));
            burst.record(65536, 8192);
        }
        burst.update(0, None, burst.until.unwrap());
        assert!(burst.permits(65536));
        burst.record(65536, 8192);
        assert!(!burst.short_burst);
        assert!(burst.until.is_none());
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn mixed_receive_reserve_only_runs_once_for_many_requests_with_udp() -> Result<()> {
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        let options = socket2::SockRef::from(&socket);
        let original = options.recv_buffer_size()?;
        let mut pending = true;
        reserve_mixed_input(&socket, &mut pending, 16, false);
        reserve_mixed_input(&socket, &mut pending, 15, true);
        assert!(pending);
        assert_eq!(options.recv_buffer_size()?, original);

        // Match this host's actual allowance, including a refused request.
        let reference = UdpSocket::bind("127.0.0.1:0").await?;
        let expected = socket2::SockRef::from(&reference);
        if expected.recv_buffer_size()? < 2560 * 1024 {
            let _ = expected.set_recv_buffer_size(2560 * 1024);
        }
        reserve_mixed_input(&socket, &mut pending, 16, true);
        assert!(!pending);
        assert_eq!(options.recv_buffer_size()?, expected.recv_buffer_size()?);

        // A later turn must not issue another request.
        options.set_recv_buffer_size(128 * 1024)?;
        let reduced = options.recv_buffer_size()?;
        reserve_mixed_input(&socket, &mut pending, 32, true);
        assert_eq!(options.recv_buffer_size()?, reduced);
        Ok(())
    }

    #[test]
    fn mixed_server_downloads_recheck_only_after_two_full_mac_bursts() {
        let mut burst = BulkBurst {
            competing: true,
            ..BulkBurst::default()
        };
        let block = 64 * 1024;
        for _ in 0..2 * BulkBurst::LIMIT as usize / block - 1 {
            burst.record(block, 8192);
            assert!(!burst.recheck_feedback(false));
        }
        burst.record(block, 8192);
        assert_eq!(burst.recheck_feedback(false), cfg!(target_os = "macos"));
        burst.competing = false;
        assert!(!burst.recheck_feedback(false));
        burst.competing = true;
        burst.paused = true;
        assert!(!burst.recheck_feedback(false));
        burst.paused = false;
        burst.update(burst.bytes, Some(Duration::from_micros(50)), Instant::now());
        assert!(!burst.recheck_feedback(false));
        assert!(burst.permits(block));
    }

    #[test]
    fn concurrent_server_connections_use_short_turns_on_macos() {
        let mut burst = BulkBurst::default();
        burst.observe_requests(&[], true);
        assert_eq!(burst.competing, cfg!(target_os = "macos"));
        burst.observe_requests(&[], false);
        assert!(!burst.competing);
    }

    #[test]
    fn extra_udp_turn_preserves_the_next_mac_response_and_rotates_associations() {
        let mut apps = Vec::new();
        let mut streams = Vec::new();
        for id in [0, 4, 8, 12] {
            let (app, transport) = h3_channel::channel();
            // Start with the send side ready, as it would be after headers.
            let mut stream = Request::new(id, transport, false);
            stream.headers = true;
            if id < 8 {
                let frame = Frame::new(maverick_core::FrameType::WindowUpdate, 0, 1, Bytes::new());
                app.outbound
                    .try_send((h3_channel::WireFrame::encode(frame, 1024).unwrap(), false))
                    .unwrap();
            } else {
                app.datagrams.enable();
                stream.datagram_limit = Some(1200);
                for _ in 0..=datagram::READY_BURST {
                    app.datagrams
                        .outbound
                        .try_send(Bytes::from_static(b"queued"))
                        .unwrap();
                }
            }
            streams.push(stream);
            apps.push(app);
        }
        let mut order = PollOrder { app: 1, backlog: 0 };
        let (i, _) = order.take_queued(&mut streams, true).unwrap();
        assert_eq!(streams[i].id, 8);
        order.rotate(&mut streams, 1);
        let (i, _) = order.take_queued(&mut streams, true).unwrap();
        assert_eq!(streams[i].id, 12);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let Poll::Ready((i, Action::Frame(Some(_)))) =
            next_action(&mut streams, &mut order.app, true, true, &mut cx)
        else {
            panic!("expected a waiting response");
        };
        assert_eq!(streams[i].id, if cfg!(target_os = "macos") { 4 } else { 0 });
        drop(apps);
    }

    #[test]
    fn native_udp_shares_a_short_turn_with_concurrent_requests() {
        let (_tcp, tcp) = h3_channel::channel();
        let (udp, transport) = h3_channel::channel();
        let mut streams = vec![
            Request::new(0, tcp, false),
            Request::new(4, transport, false),
        ];
        let mut burst = BulkBurst::default();
        burst.observe_requests(&streams, false);
        assert_eq!(burst.linux_shared, cfg!(target_os = "linux"));
        assert!(!burst.competing);
        udp.datagrams.enable();
        burst.observe_requests(&streams, false);
        burst.record(BulkBurst::SMALL_LIMIT as usize, 8192);
        assert_eq!(
            burst.until.is_some(),
            cfg!(any(target_os = "macos", target_os = "linux"))
        );
        let deadline = burst.until;
        streams.pop();
        burst.observe_requests(&streams, false);
        assert!(!burst.linux_shared);
        assert!(!burst.competing);
        assert_eq!(burst.until, deadline);
        if let Some(until) = deadline {
            burst.update(0, Some(Duration::from_micros(50)), until);
        }
        burst.record(65536, 8192);
        assert!(!burst.short_burst);
        assert!(burst.until.is_none());
    }

    #[test]
    fn unknown_or_delayed_paths_keep_their_growth_window() {
        for rtt in [
            None,
            Some(Duration::from_millis(1)),
            Some(Duration::from_millis(100)),
        ] {
            for macos_upload in [false, true] {
                let mut burst = BulkBurst {
                    macos_upload,
                    ..BulkBurst::default()
                };
                burst.record(burst.limit() as usize, 8192);
                burst.update(0, rtt, burst.until.unwrap() - Duration::from_millis(1));
                assert!(burst.permits(65536));
                assert_eq!(burst.bytes, 0);
                assert!(burst.until.is_none());
            }
        }
    }

    #[tokio::test]
    async fn capacity_wait_can_be_cancelled_and_wakes_on_driver_close() -> Result<()> {
        let (offers, mut opens) = mpsc::channel(1);
        let requester = Requester {
            offers,
            state: Arc::new(ConnectionState {
                active: AtomicUsize::new(MAX_REQUESTS),
                received: AtomicUsize::new(0),
                available: AtomicBool::new(false),
                capacity: Notify::new(),
            }),
            stop: Arc::default(),
        };
        let wait = || {
            let request = requester.clone();
            let (started, ready) = oneshot::channel();
            let task = tokio::spawn(async move {
                // On the current-thread runtime the test resumes only after
                // this task has polled the capacity wait.
                started.send(()).unwrap();
                request.wait_for_capacity().await;
                if request.has_capacity() {
                    assert!(request.open().await.unwrap().is_none());
                } else {
                    assert!(request.is_closed());
                }
            });
            (task, ready)
        };
        let (cancelled, ready) = wait();
        ready.await?;
        assert!(!cancelled.is_finished());
        assert_eq!(requester.offers.capacity(), 1);
        cancelled.abort();
        assert!(cancelled.await.unwrap_err().is_cancelled());

        let (next, ready) = wait();
        ready.await?;
        assert_eq!(requester.offers.capacity(), 1);
        requester.state.set_available(true);
        let budget = Duration::from_secs(1);
        let offer = tokio::time::timeout(budget, opens.recv()).await?.unwrap();
        assert!(!offer.0.is_closed());
        // Only the live waiter submitted an open. Release its reply channel.
        drop(offer);
        tokio::time::timeout(budget, next).await??;

        requester.state.set_available(false);
        let (pending, ready) = wait();
        ready.await?;
        assert!(!pending.is_finished());
        drop(opens);
        tokio::time::timeout(budget, pending).await??;
        Ok(())
    }
}
