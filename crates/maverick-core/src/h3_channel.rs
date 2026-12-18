//! Bounded frame handoff for the opt-in H3 experiment. The transport owns
//! TLS, HTTP/3, byte framing, and stream completion; sessions own policy.

use crate::{Error, Frame, FrameType, Result};
use bytes::Bytes;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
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
    buf: &mut bytes::BytesMut,
    flow_id: u64,
    limit: usize,
) -> std::io::Result<Frame> {
    use std::future::{poll_fn, Future};
    use std::pin::pin;
    use tokio::io::AsyncReadExt;

    let full = limit.min(64 * 1024);
    buf.reserve(full);
    let mut chunk = full.min(65_000);
    let count = poll_fn(|cx| {
        let mut dst = bytes::BufMut::limit(&mut *buf, chunk);
        chunk = full;
        pin!(reader.read_buf(&mut dst)).poll(cx)
    })
    .await?;
    let kind = if count == 0 {
        FrameType::TcpFin
    } else {
        FrameType::TcpData
    };
    Ok(Frame::new(kind, 0, flow_id, buf.split().freeze()))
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

pub type FrameSender = mpsc::Sender<(Frame, bool)>;
pub type FrameReceiver = mpsc::Receiver<Result<Option<Frame>>>;

pub struct FrameChannel {
    pub outbound: FrameSender,
    pub inbound: FrameReceiver,
    pub datagrams: DatagramChannel,
}

pub struct TransportChannel {
    pub outbound: mpsc::Receiver<(Frame, bool)>,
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
    if frame.payload.len() > max_frame_size {
        return Err(Error::FrameTooLarge {
            length: frame.payload.len(),
            max: max_frame_size,
        });
    }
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
