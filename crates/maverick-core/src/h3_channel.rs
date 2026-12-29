//! Bounded frame handoff for the opt-in H3 experiment. The transport owns
//! TLS, HTTP/3 and stream completion. Sessions own policy. Only complete
//! Maverick frames enter the outbound channel.

use crate::frame::FRAME_HEADER_LEN;
use crate::{Error, Frame, FrameType, Result};
use bytes::{Bytes, BytesMut};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, OnceLock,
};
use tokio::sync::{mpsc, watch};

pub use crate::frame::MAX_NATIVE_UDP_PAYLOAD;
pub const DATAGRAM_QUEUE: usize = 64;

/// Back-to-back reads fit in four 16,320-byte datagrams including
/// framing on large paths. If the socket had to wait, allow a complete
/// 64 KiB write to arrive without a second read for a tiny tail. Never
/// delay a ready read or exceed the caller's frame and shaping limits.
pub async fn read_tcp_frame<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut BytesMut,
    flow_id: u64,
    limit: usize,
) -> std::io::Result<Frame> {
    let n = read_block(reader, buf, limit).await?;
    Ok(Frame::new(tcp_kind(n), 0, flow_id, buf.split().freeze()))
}

async fn read_block<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut BytesMut,
    limit: usize,
) -> std::io::Result<usize> {
    use std::future::{poll_fn, Future};
    use std::pin::pin;
    use tokio::io::AsyncReadExt;

    let full = limit.min(64 * 1024);
    buf.reserve(full);
    let mut chunk = full.min(65_000);
    poll_fn(|cx| {
        let mut dst = bytes::BufMut::limit(&mut *buf, chunk);
        chunk = full;
        pin!(reader.read_buf(&mut dst)).poll(cx)
    })
    .await
}

fn tcp_kind(count: usize) -> FrameType {
    if count == 0 {
        FrameType::TcpFin
    } else {
        FrameType::TcpData
    }
}

/// One complete frame. Raw bytes cannot bypass the frame encoder. The
/// transport still checks its own limit before submitting the body.
pub struct WireFrame(Bytes, pub u64, pub Option<Arc<AtomicU64>>);

// Each process has its own monotonic origin. Never subtract samples
// across roles without the request and reply bounds from the driver.
pub fn sample_us() -> u64 {
    static ORIGIN: OnceLock<std::time::Instant> = OnceLock::new();
    ORIGIN
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_micros() as u64
        + 1
}

fn observe(x: Bytes) -> WireFrame {
    let t = if x.len() <= 8192 && study_enabled() {
        sample_us()
    } else {
        0
    };
    WireFrame(x, t, (t != 0).then(|| Arc::new(AtomicU64::new(0))))
}

// This gives an upper bound on the handoff time. A concurrent consumer
// can see the frame before the sender resumes. Zero means unavailable.
fn sent(mark: Option<Arc<AtomicU64>>) {
    if let Some(mark) = mark {
        mark.store(sample_us(), Ordering::Release);
    }
}

impl WireFrame {
    pub fn encode(frame: Frame, max: usize) -> Result<Self> {
        frame.encode(max).map(observe)
    }

    pub fn into_bytes(self, max: usize) -> Result<Bytes> {
        let length = self.0.len() - FRAME_HEADER_LEN;
        if length > max {
            return Err(Error::FrameTooLarge { length, max });
        }
        Ok(self.0)
    }

    pub fn decode(mut self, max: usize) -> Result<Frame> {
        Frame::decode_contiguous(&mut self.0, max)?
            .ok_or(Error::MalformedFrame("incomplete H3 frame"))
    }
}

/// Only for a TCP direction without padding, batching, rate limiting
/// or cover traffic. Reserve the header before reading the payload.
pub async fn forward_tcp<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
    sender: &FrameSender,
    flow_id: u64,
    max: usize,
    idle: std::time::Duration,
    mark_activity: impl Fn(),
    observation: (u64, bool),
) -> Result<()> {
    let mut buf = BytesMut::new();
    loop {
        buf.clear();
        buf.reserve(FRAME_HEADER_LEN + max.min(64 * 1024));
        buf.resize(FRAME_HEADER_LEN, 0);
        let n = tokio::select! {
            _ = sender.closed() => return Err(Error::Io(std::io::ErrorKind::BrokenPipe.into())),
            n = read_block(reader, &mut buf, max) => n?,
        };
        let sample = if n == 0 && observation.0 != 0 && study_enabled() {
            sample_us()
        } else {
            0
        };
        mark_activity();
        Frame::put_header(
            &mut &mut buf[..FRAME_HEADER_LEN],
            tcp_kind(n),
            0,
            flow_id,
            n,
        );
        let wire = if n < 1024 {
            Bytes::copy_from_slice(&buf)
        } else {
            std::mem::take(&mut buf).freeze()
        };
        let made = observe(wire);
        let stamp = made.1;
        let mark = made.2.clone();
        tokio::time::timeout(idle, sender.send((made, n == 0)))
            .await
            .map_err(|_| Error::Io(std::io::ErrorKind::TimedOut.into()))?
            .map_err(|_| Error::Io(std::io::ErrorKind::BrokenPipe.into()))?;
        sent(mark);
        if n == 0 {
            if sample != 0 {
                let (key, server) = observation;
                let queued = sample_us();
                study_record(key, if server { "s_eof" } else { "c_eof" }, sample);
                study_record(key, if server { "s_produced" } else { "c_produced" }, stamp);
                study_record(key, if server { "s_queued" } else { "c_queued" }, queued);
            }
            return Ok(());
        }
    }
}

pub struct DatagramChannel {
    pub outbound: mpsc::Sender<Bytes>,
    pub inbound: mpsc::Receiver<Bytes>,
    pub available: watch::Receiver<Option<usize>>,
    enabled: Arc<AtomicBool>,
}

impl DatagramChannel {
    pub fn enable(&self) {
        self.enabled.store(true, Ordering::Release);
    }

    pub async fn ready(&mut self) -> Result<usize> {
        loop {
            if let Some(size) = *self.available.borrow_and_update() {
                return Ok(size);
            }
            self.available
                .changed()
                .await
                .map_err(|_| Error::Io(std::io::ErrorKind::BrokenPipe.into()))?;
        }
    }
}

/// Only the first packet of a relay can arrive before path discovery
/// has validated room for it. Keep this wait inside the original setup
/// budget. Do not delay small packets, retry data or enlarge any queue.
pub async fn wait_for_initial_capacity(
    available: &watch::Receiver<Option<usize>>,
    size: usize,
    budget: std::time::Duration,
) {
    if size > MAX_NATIVE_UDP_PAYLOAD || size <= available.borrow().unwrap_or(0) {
        return;
    }
    let mut current = available.clone();
    let _ = tokio::time::timeout(
        budget.min(std::time::Duration::from_secs(2)),
        current.wait_for(|cap| cap.is_some_and(|n| n >= size)),
    )
    .await;
}

pub struct DatagramTransport {
    pub outbound: mpsc::Receiver<Bytes>,
    pub inbound: mpsc::Sender<Bytes>,
    pub available: watch::Sender<Option<usize>>,
    pub enabled: Arc<AtomicBool>,
}

pub type FrameSender = mpsc::Sender<(WireFrame, bool)>;
pub type FrameReceiver = mpsc::Receiver<Result<Option<Frame>>>;

pub struct FrameChannel {
    pub outbound: FrameSender,
    pub inbound: FrameReceiver,
    pub datagrams: DatagramChannel,
}

pub struct TransportChannel {
    pub outbound: mpsc::Receiver<(WireFrame, bool)>,
    pub inbound: mpsc::Sender<Result<Option<Frame>>>,
    pub datagrams: DatagramTransport,
}

pub fn channel() -> (FrameChannel, TransportChannel) {
    let (send, outbound) = mpsc::channel(1);
    let (inbound, recv) = mpsc::channel(1);
    let (dgram_send, dgram_outbound) = mpsc::channel(DATAGRAM_QUEUE);
    // The reader on either endpoint can briefly fall behind a local
    // burst. Leave both sending and QUIC's own queues at DATAGRAM_QUEUE.
    let (dgram_inbound, dgram_recv) = mpsc::channel(crate::frame::NATIVE_UDP_BURST);
    let (available_tx, available_rx) = watch::channel(None);
    let enabled = Arc::new(AtomicBool::new(false));
    (
        FrameChannel {
            outbound: send,
            inbound: recv,
            datagrams: DatagramChannel {
                outbound: dgram_send,
                inbound: dgram_recv,
                available: available_rx,
                enabled: Arc::clone(&enabled),
            },
        },
        TransportChannel {
            outbound,
            inbound,
            datagrams: DatagramTransport {
                outbound: dgram_outbound,
                inbound: dgram_inbound,
                available: available_tx,
                enabled,
            },
        },
    )
}

impl FrameChannel {
    pub async fn send(&self, frame: Frame, end_stream: bool, max_frame_size: usize) -> Result<()> {
        send_frame(&self.outbound, frame, end_stream, max_frame_size).await
    }

    pub async fn read(&mut self, max_frame_size: usize) -> Result<Option<Frame>> {
        read_frame(&mut self.inbound, max_frame_size).await
    }
}

pub async fn send_frame(
    sender: &FrameSender,
    frame: Frame,
    end_stream: bool,
    max_frame_size: usize,
) -> Result<()> {
    let frame = WireFrame::encode(frame, max_frame_size)?;
    let mark = frame.2.clone();
    sender
        .send((frame, end_stream))
        .await
        .map_err(|_| Error::Io(std::io::ErrorKind::BrokenPipe.into()))?;
    sent(mark);
    Ok(())
}

pub async fn read_frame(
    receiver: &mut FrameReceiver,
    max_frame_size: usize,
) -> Result<Option<Frame>> {
    loop {
        let frame = receiver
            .recv()
            .await
            .ok_or_else(|| Error::Io(std::io::ErrorKind::UnexpectedEof.into()))??;
        let Some(frame) = frame else { return Ok(None) };
        if frame.payload.len() > max_frame_size {
            return Err(Error::FrameTooLarge {
                length: frame.payload.len(),
                max: max_frame_size,
            });
        }
        if frame.frame_type != FrameType::Padding {
            return Ok(Some(frame));
        }
    }
}

// Only the explicit client/server experiment initializes this process-local
// collector. The driver still needs the same synthetic key in control runs.
pub fn study_key(port: u16) -> u64 {
    use std::hash::Hasher;
    let mut tag = std::collections::hash_map::DefaultHasher::new();
    tag.write_u16(port);
    (tag.finish() & 0xffff_ffff_ffff) + 1
}

pub fn study_target(bytes: &[u8]) -> u64 {
    if !study_enabled() {
        return 0;
    }
    let Ok(x) = crate::OpenTcpPayload::decode(bytes) else {
        return 0;
    };
    if x.target == crate::TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST) {
        study_key(x.port)
    } else {
        0
    }
}

type Mark = (
    u64,
    bool,
    u64,
    usize,
    u64,
    u64,
    u64,
    Vec<[u64; 18]>,
    Vec<[u64; 3]>,
    bool,
);

#[derive(serde::Serialize)]
#[serde(untagged)]
enum StudyRow {
    Event(&'static str, u8, u64, &'static str, u64),
    Flow(
        &'static str,
        u8,
        u64,
        bool,
        u64,
        usize,
        u64,
        u64,
        u64,
        Vec<[u64; 18]>,
        Vec<[u64; 3]>,
        bool,
    ),
    Turn(&'static str, u8, usize, [u64; 6]),
    Polls(&'static str, u8, usize, Vec<[u64; 3]>, u64),
    Datagram(&'static str, u8, u8, Vec<[u64; 2]>, Vec<[u64; 4]>, u64),
}

struct Study {
    role: u8,
    rows: Vec<StudyRow>,
    failure: Option<&'static str>,
}

static STUDY: OnceLock<Mutex<Study>> = OnceLock::new();

pub fn start_study(server: bool) -> bool {
    if std::env::var_os("MAVERICK_EARLY_CAPTURE").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return false;
    }
    STUDY.get_or_init(|| {
        Mutex::new(Study {
            role: if server { 2 } else { 1 },
            rows: Vec::new(),
            failure: None,
        })
    });
    true
}

pub fn study_enabled() -> bool {
    STUDY.get().is_some()
}

fn record(make: impl FnOnce(u8) -> StudyRow) {
    let Some(store) = STUDY.get() else { return };
    let mut study = store.lock().expect("early trace lock");
    if study.failure.is_some() {
        return;
    }
    if study.rows.len() >= 8192 {
        study.failure = Some("early trace record limit exceeded");
        return;
    }
    let row = make(study.role);
    if matches!(&row, StudyRow::Flow(.., outgoing, incoming, _) if outgoing.len() > 8 || incoming.len() > 8)
    {
        study.failure = Some("early trace frame limit exceeded");
        return;
    }
    study.rows.push(row);
}

pub fn study_record(key: u64, name: &'static str, t: u64) {
    if key != 0 {
        record(|role| StudyRow::Event("e", role, key, name, t));
    }
}

pub fn study_event(key: u64, name: &'static str) {
    if key != 0 && study_enabled() {
        study_record(key, name, sample_us());
    }
}

pub fn study_flow((key, side, stream, conn, offer, born, now, outgoing, incoming, reset): Mark) {
    if key != 0 {
        record(|role| {
            StudyRow::Flow(
                "q", role, key, side, stream, conn, offer, born, now, outgoing, incoming, reset,
            )
        });
    }
}

pub fn study_polls(conn: usize, spans: Vec<[u64; 3]>, dropped: u64) {
    record(|role| StudyRow::Polls("p", role, conn, spans, dropped));
}

pub fn study_udp(reads: Vec<[u64; 2]>, sizes: Vec<[u64; 4]>, skipped: u64) {
    record(|role| StudyRow::Datagram("u", role, 1, reads, sizes, skipped));
}

pub fn study_turn(conn: usize, times: [u64; 6]) {
    record(|role| StudyRow::Turn("t", role, conn, times));
}

// Reject the entire observation on overflow or an unrecognized label. Check
// names at shutdown to avoid adding a string search to each timed event.
pub fn finish_study() -> Result<impl serde::Serialize> {
    const EVENTS: &[&str] = &[
        "c_open",
        "c_pool",
        "c_gate",
        "c_reuse",
        "c_reused",
        "c_connect",
        "c_auth",
        "c_authenticated",
        "c_replacement",
        "c_target",
        "c_admitted",
        "c_socks_write",
        "c_socks_ok",
        "c_fin",
        "c_shutdown",
        "c_shutdown_done",
        "c_eof",
        "c_produced",
        "c_queued",
        "s_auth_start",
        "s_auth_end",
        "s_hello_queued",
        "s_open_received",
        "s_target_start",
        "s_target_open",
        "s_target_error",
        "s_approved",
        "s_up_fin",
        "s_shutdown_start",
        "s_shutdown_end",
        "s_shutdown_error",
        "s_eof",
        "s_produced",
        "s_queued",
    ];
    let store = STUDY
        .get()
        .ok_or_else(|| Error::Config("early trace is disabled".into()))?;
    let mut study = store.lock().expect("early trace lock");
    if let Some(reason) = study.failure {
        return Err(Error::Config(reason.into()));
    }
    for row in &study.rows {
        if matches!(row, StudyRow::Event(_, _, _, name, _) if !EVENTS.contains(name)) {
            return Err(Error::Config("unknown early trace event".into()));
        }
    }
    Ok(std::mem::take(&mut study.rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn handoff_stamp_is_published_only_after_a_successful_send() {
        let (tx, mut rx) = mpsc::channel(1);
        let ready = Arc::new(AtomicU64::new(0));
        tx.send(1).await.unwrap();
        let next = async {
            tx.send(2).await.unwrap();
            sent(Some(ready.clone()));
        };
        tokio::pin!(next);
        std::future::poll_fn(|cx| {
            use std::future::Future;
            assert!(next.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        assert_eq!(ready.load(Ordering::Acquire), 0);
        assert_eq!(rx.recv().await, Some(1));
        next.await;
        assert_eq!(rx.recv().await, Some(2));
        assert_ne!(ready.load(Ordering::Acquire), 0);
    }

    #[test]
    fn native_receivers_keep_one_bounded_burst_per_request() {
        let (mut app, transport) = channel();
        let (other, peer) = channel();
        assert_eq!(app.datagrams.outbound.capacity(), 64);
        assert_eq!(other.datagrams.outbound.capacity(), 64);
        assert!(!transport.datagrams.enabled.load(Ordering::Acquire));
        app.datagrams.enable();
        assert!(transport.datagrams.enabled.load(Ordering::Acquire));
        assert!(!peer.datagrams.enabled.load(Ordering::Acquire));
        let inbound = &transport.datagrams.inbound;
        for id in 0..192u8 {
            inbound
                .try_send(Bytes::from(vec![id; MAX_NATIVE_UDP_PAYLOAD]))
                .unwrap();
        }
        assert!(matches!(
            inbound.try_send(Bytes::new()),
            Err(mpsc::error::TrySendError::Full(_))
        ));
        assert_eq!(peer.datagrams.inbound.capacity(), 192);
        assert_eq!(app.datagrams.outbound.capacity(), 64);
        for id in 0..192u8 {
            assert_eq!(
                app.datagrams.inbound.try_recv().unwrap().as_ref(),
                &[id; MAX_NATIVE_UDP_PAYLOAD]
            );
        }
        assert_eq!(inbound.capacity(), 192);
    }

    #[tokio::test]
    async fn direct_tcp_writes_match_the_frame_encoder_through_fin() -> Result<()> {
        let source: Vec<_> = (0..=u16::MAX).map(|n| n as u8).collect();
        for max in [768, 65_536] {
            let mut read = source.as_slice();
            let (app, mut transport) = channel();
            let check = async {
                for chunk in source.chunks(max.min(65_000)) {
                    let (wire, end) = transport.outbound.recv().await.unwrap();
                    assert!(!end);
                    let frame = Frame::new(FrameType::TcpData, 0, 7, Bytes::copy_from_slice(chunk));
                    assert_eq!(wire.into_bytes(max)?, frame.encode(max)?);
                }
                let (fin, end) = transport.outbound.recv().await.unwrap();
                assert!(end);
                assert_eq!(
                    fin.decode(max)?,
                    Frame::new(FrameType::TcpFin, 0, 7, Bytes::new())
                );
                Ok::<_, Error>(())
            };
            tokio::try_join!(
                forward_tcp(
                    &mut read,
                    &app.outbound,
                    7,
                    max,
                    std::time::Duration::from_secs(1),
                    || {},
                    (0, false)
                ),
                check
            )?;
            assert!(read.is_empty());
        }
        Ok(())
    }

    #[test]
    fn outbound_frames_obey_both_size_limits() {
        let frame = Frame::new(FrameType::TcpData, 0, 1, Bytes::from_static(b"four"));
        assert!(matches!(
            WireFrame::encode(frame.clone(), 3),
            Err(Error::FrameTooLarge { length: 4, max: 3 })
        ));
        assert!(matches!(
            WireFrame::encode(frame, 4).unwrap().into_bytes(3),
            Err(Error::FrameTooLarge { length: 4, max: 3 })
        ));
    }

    #[tokio::test]
    async fn busy_reads_keep_order_and_respect_small_limits() -> std::io::Result<()> {
        let mut buf = bytes::BytesMut::new();
        let source = vec![7; 64 * 1024];
        let mut input = source.as_slice();
        let first = read_tcp_frame(&mut input, &mut buf, 3, 65536).await?;
        assert_eq!(first.frame_type, FrameType::TcpData);
        assert_eq!(first.flow_id, 3);
        assert_eq!(first.payload.len(), 65_000);
        let next = read_tcp_frame(&mut input, &mut buf, 3, 256).await?;
        assert_eq!(next.payload.len(), 256);
        let tail = read_tcp_frame(&mut input, &mut buf, 3, 65536).await?;
        assert_eq!(tail.payload.len(), 280);
        assert_eq!([first.payload, next.payload, tail.payload].concat(), source);
        let fin = read_tcp_frame(&mut input, &mut buf, 3, 65536).await?;
        assert_eq!(fin.frame_type, FrameType::TcpFin);
        assert!(fin.payload.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn a_waiting_reader_accepts_one_full_write() -> std::io::Result<()> {
        let mut buf = bytes::BytesMut::new();
        let (mut write, mut read) = tokio::io::duplex(65536);
        let data = vec![9; 65536];
        // Start the read on an empty socket, before the writer runs.
        let (frame, ()) = tokio::try_join!(biased;
            read_tcp_frame(&mut read,&mut buf,3,65536),
            write.write_all(&data)
        )?;
        assert_eq!(frame.payload.as_ref(), data);
        Ok(())
    }
}
