//! Bounded frame handoff for the opt-in H3 experiment. The transport owns
//! TLS, HTTP/3 and stream completion. Sessions own policy. Only complete
//! Maverick frames enter the outbound channel.

use crate::frame::FRAME_HEADER_LEN;
use crate::{Error, Frame, FrameType, Result};
use bytes::{Bytes, BytesMut};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, OnceLock,
};
use std::time::Instant;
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
    let (n, _) = read_block(reader, buf, limit).await?;
    Ok(Frame::new(tcp_kind(n), 0, flow_id, buf.split().freeze()))
}

async fn read_block<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut BytesMut,
    limit: usize,
) -> std::io::Result<(usize, bool)> {
    use std::future::{poll_fn, Future};
    use std::pin::pin;
    use tokio::io::AsyncReadExt;

    let full = limit.min(64 * 1024);
    buf.reserve(full);
    let mut chunk = full.min(65_000);
    let mut pending = false;
    let n = poll_fn(|cx| {
        let mut dst = bytes::BufMut::limit(&mut *buf, chunk);
        chunk = full;
        let result = pin!(reader.read_buf(&mut dst)).poll(cx);
        // Ready ends this read, so any Pending includes the first poll.
        pending |= result.is_pending();
        result
    })
    .await?;
    Ok((n, pending))
}

fn tcp_kind(count: usize) -> FrameType {
    if count == 0 {
        FrameType::TcpFin
    } else {
        FrameType::TcpData
    }
}

/// The fixture sets this before starting a fresh CLI process.
pub fn count_service() -> bool {
    static ACTIVE: OnceLock<bool> = OnceLock::new();
    *ACTIVE.get_or_init(|| std::env::var("MAVERICK_COUNT_SERVICE").is_ok_and(|s| s == "1"))
}

/// A single monotonic origin for this process only. Zero denotes no stamp.
pub fn source_ns() -> u64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_nanos() as u64 + 1
}

/// Private observation of a nonempty direct source read and its one send.
/// A receiver can make progress before the sender records a successful return.
pub struct SourceTiming {
    read: [u64; 2],
    sending: AtomicU64,
    sent: AtomicU64,
}

impl SourceTiming {
    pub fn stamps(&self) -> [u64; 4] {
        let sent = self.sent.load(Ordering::Acquire);
        [
            self.read[0],
            self.read[1],
            self.sending.load(Ordering::Relaxed),
            sent,
        ]
    }

    fn returned(&self) {
        self.sent.store(source_ns(), Ordering::Release);
    }
}

/// One complete frame. Raw bytes cannot bypass the frame encoder. The
/// transport still checks its own limit before submitting the body.
pub struct WireFrame(Bytes, Option<bool>, Option<Arc<SourceTiming>>);

impl WireFrame {
    pub fn encode(frame: Frame, max: usize) -> Result<Self> {
        frame.encode(max).map(|wire| Self(wire, None, None))
    }

    fn direct(wire: Bytes, pending: bool, read: [u64; 2]) -> Self {
        let timing = (read[1] != 0).then(|| {
            Arc::new(SourceTiming {
                read,
                sending: AtomicU64::new(0),
                sent: AtomicU64::new(0),
            })
        });
        Self(wire, Some(pending), timing)
    }

    fn sending(&self) -> Option<Arc<SourceTiming>> {
        let mark = self.2.clone()?;
        mark.sending.store(source_ns(), Ordering::Relaxed);
        Some(mark)
    }

    pub fn take_source_timing(&mut self) -> Option<Arc<SourceTiming>> {
        self.2.take()
    }

    /// Whether the first poll of this frame's source read returned Pending.
    /// Only `forward_tcp` observes the read. This marker stays off the wire.
    pub fn source_pending(&self) -> Option<bool> {
        self.1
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
) -> Result<()> {
    let mut buf = BytesMut::new();
    let observe = count_service();
    loop {
        buf.clear();
        buf.reserve(FRAME_HEADER_LEN + max.min(64 * 1024));
        buf.resize(FRAME_HEADER_LEN, 0);
        let requested = if observe { source_ns() } else { 0 };
        let (n, pending) = tokio::select! {
            _ = sender.closed() => return Err(Error::Io(std::io::ErrorKind::BrokenPipe.into())),
            n = read_block(reader, &mut buf, max) => n?,
        };
        let ready = if observe && n != 0 { source_ns() } else { 0 };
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
        let frame = WireFrame::direct(wire, pending, [requested, ready]);
        let mark = frame.sending();
        tokio::time::timeout(idle, sender.send((frame, n == 0)))
            .await
            .map_err(|_| Error::Io(std::io::ErrorKind::TimedOut.into()))?
            .map_err(|_| Error::Io(std::io::ErrorKind::BrokenPipe.into()))?;
        if let Some(mark) = mark {
            mark.returned();
        }
        if n == 0 {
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
    sender
        .send((frame, end_stream))
        .await
        .map_err(|_| Error::Io(std::io::ErrorKind::BrokenPipe.into()))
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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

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
    async fn source_return_can_be_observed_after_an_unchanged_frame_is_taken() -> Result<()> {
        let data = Frame::new(FrameType::TcpData, 0, 7, Bytes::from_static(b"payload"));
        let bytes = data.encode(1024)?;
        let mut plain = WireFrame::direct(bytes.clone(), true, [0, 0]);
        assert!(plain.sending().is_none() && plain.take_source_timing().is_none());

        let (app, mut transport) = channel();
        let read = [source_ns(), source_ns()];
        let wire = WireFrame::direct(bytes.clone(), true, read);
        let sender = wire.sending().unwrap();
        assert!(app.outbound.send((wire, false)).await.is_ok());
        let (mut received, end) = transport.outbound.recv().await.unwrap();
        assert!(!end);
        assert_eq!(received.source_pending(), Some(true));
        let timing = received.take_source_timing().unwrap();
        assert_eq!(received.into_bytes(1024)?, bytes);
        let [start, ready, sending, sent] = timing.stamps();
        assert_eq!([start, ready], read);
        assert!(start > 0 && start <= ready && ready <= sending);
        assert_eq!(sent, 0);
        sender.returned();
        assert!(timing.stamps()[3] >= sending);
        Ok(())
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
                    assert_eq!(wire.source_pending(), Some(false));
                    let frame = Frame::new(FrameType::TcpData, 0, 7, Bytes::copy_from_slice(chunk));
                    assert_eq!(wire.into_bytes(max)?, frame.encode(max)?);
                }
                let (mut fin, end) = transport.outbound.recv().await.unwrap();
                assert!(end);
                assert_eq!(fin.source_pending(), Some(false));
                assert!(fin.take_source_timing().is_none());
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
                    || {}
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
        let wire = WireFrame::encode(frame, 4).unwrap();
        assert_eq!(wire.source_pending(), None);
        assert!(matches!(
            wire.into_bytes(3),
            Err(Error::FrameTooLarge { length: 4, max: 3 })
        ));
    }

    #[tokio::test]
    async fn pending_source_marks_both_a_short_read_and_a_full_block() -> Result<()> {
        let max = 65_536;
        for size in [536, max] {
            let (mut write, mut read) = tokio::io::duplex(max);
            let (app, mut transport) = channel();
            let check = async {
                let data = vec![9; size];
                write.write_all(&data).await?;
                write.shutdown().await?;
                let (wire, end) = transport.outbound.recv().await.unwrap();
                assert!(!end);
                assert_eq!(wire.source_pending(), Some(true));
                let frame = Frame::new(FrameType::TcpData, 0, 7, data);
                assert_eq!(wire.into_bytes(max)?, frame.encode(max)?);
                let (fin, end) = transport.outbound.recv().await.unwrap();
                assert!(end);
                assert_eq!(fin.source_pending(), Some(false));
                Ok::<_, Error>(())
            };
            // Poll the empty reader before the writer supplies the entire block.
            tokio::try_join!(biased;
                forward_tcp(&mut read, &app.outbound, 7, max, std::time::Duration::from_secs(1), || {}),
                check
            )?;
        }
        Ok(())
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
