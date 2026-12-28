//! HTTP/2 transport scheduling and the bounded byte-stream view used
//! beneath an origin-authenticated inner TLS connection.

use bytes::{Buf, Bytes};
use std::io;
use std::pin::Pin;
use std::task::{ready, Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub const CONTENT_TYPE: &str = "application/octet-stream";

/// A longer path needs more data in flight before the next credit update.
pub const BULK_STREAM_WINDOW: u32 = 6 * 1024 * 1024;
/// Leave credit for a new request when two full streams stop reading.
pub const BULK_CONNECTION_WINDOW: u32 = 2 * BULK_STREAM_WINDOW + 256 * 1024;

// Let the relay tasks consume DATA between bursts on both ends of a
// busy connection. This local scheduling hint leaves HTTP/2 settings alone.
// Four ordinary TCP messages fit in one receive turn. The relay can
// write their validated fragments together without waiting for more.
const READ_TURN: usize = 256 * 1024;

pub struct H2ReadBudget<T> {
    inner: T,
    left: usize,
    blocked_write_turn: usize,
}

impl<T> H2ReadBudget<T> {
    pub fn new(inner: T) -> Self {
        Self {
            inner,
            left: READ_TURN,
            blocked_write_turn: READ_TURN,
        }
    }

    /// Limit the next read burst when a full output pipe needs draining.
    /// Reads can still make progress even if the peer stops reading.
    pub fn with_write_backpressure(mut self, pipe_capacity: usize) -> Self {
        self.blocked_write_turn = pipe_capacity.max(1);
        self
    }

    fn after_write(&mut self, result: Poll<io::Result<usize>>) -> Poll<io::Result<usize>> {
        if result.is_pending() {
            self.left = self.left.min(self.blocked_write_turn);
        }
        result
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for H2ReadBudget<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.left == 0 && buf.remaining() != 0 {
            self.left = READ_TURN;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        let before = buf.filled().len();
        let result = Pin::new(&mut self.inner).poll_read(cx, buf);
        self.left = if result.is_pending() {
            READ_TURN
        } else {
            self.left.saturating_sub(buf.filled().len() - before)
        };
        result
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for H2ReadBudget<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.inner).poll_write(cx, buf);
        self.after_write(result)
    }
    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.inner).poll_write_vectored(cx, bufs);
        self.after_write(result)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

pub struct H2Io {
    recv: h2::RecvStream,
    send: h2::SendStream<Bytes>,
    pending: Bytes,
    ended: bool,
    drain_limit: Option<std::time::Duration>,
    drain_timer: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl H2Io {
    // Dropping a live HTTP response can reset its stream, discarding the
    // final request bytes queued by the client after a remote TCP FIN.
    pub fn drain_on_shutdown(mut self, limit: std::time::Duration) -> Self {
        self.drain_limit = Some(limit);
        self
    }

    pub fn new(recv: h2::RecvStream, send: h2::SendStream<Bytes>) -> Self {
        Self {
            recv,
            send,
            pending: Bytes::new(),
            ended: false,
            drain_limit: None,
            drain_timer: None,
        }
    }
}

impl AsyncRead for H2Io {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        output: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if output.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        while this.pending.is_empty() {
            match ready!(this.recv.poll_data(cx)) {
                Some(Ok(bytes)) => this.pending = bytes,
                Some(Err(err)) => return Poll::Ready(Err(io::Error::other(err))),
                None => return Poll::Ready(Ok(())),
            }
        }
        let count = output.remaining().min(this.pending.len());
        output.put_slice(&this.pending[..count]);
        this.pending.advance(count);
        this.recv
            .flow_control()
            .release_capacity(count)
            .map_err(io::Error::other)?;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for H2Io {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.ended {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        if bytes.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let wanted = bytes.len().min(16 * 1024);
        this.send.reserve_capacity(wanted);
        while this.send.capacity() == 0 {
            match ready!(this.send.poll_capacity(cx)) {
                Some(Ok(_)) => {}
                Some(Err(err)) => return Poll::Ready(Err(io::Error::other(err))),
                None => return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into())),
            }
        }
        let count = wanted.min(this.send.capacity());
        this.send
            .send_data(Bytes::copy_from_slice(&bytes[..count]), false)
            .map_err(io::Error::other)?;
        Poll::Ready(Ok(count))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        // send_data queues bounded bytes for the independently polled H2 driver.
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if !this.ended {
            this.send
                .send_data(Bytes::new(), true)
                .map_err(io::Error::other)?;
            this.ended = true;
        }
        if let Some(budget) = this.drain_limit {
            use std::future::Future;
            let timer = this
                .drain_timer
                .get_or_insert_with(|| Box::pin(tokio::time::sleep(budget)));
            loop {
                if timer.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Err(io::ErrorKind::TimedOut.into()));
                }
                let Some(bytes) = ready!(this.recv.poll_data(cx)) else {
                    break;
                };
                let bytes = bytes.map_err(io::Error::other)?;
                this.recv
                    .flow_control()
                    .release_capacity(bytes.len())
                    .map_err(io::Error::other)?;
            }
        }
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn a_blocked_writer_shortens_one_read_turn_without_stopping_reads() -> std::io::Result<()>
    {
        use super::{H2ReadBudget, READ_TURN};
        use std::io::IoSlice;
        use std::pin::Pin;
        use std::task::{Context, Waker};
        use tokio::io::{duplex, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

        let (socket, mut peer) = duplex(4);
        let mut io = H2ReadBudget::new(socket).with_write_backpressure(4);
        io.write_all(b"full").await?;
        assert_eq!(io.left, READ_TURN);
        let mut cx = Context::from_waker(Waker::noop());
        assert!(Pin::new(&mut io).poll_write(&mut cx, b"next").is_pending());
        assert_eq!(io.left, 4);
        peer.write_all(b"data").await?;
        let mut buf = [0; 4];
        io.read_exact(&mut buf[..2]).await?;
        assert!(Pin::new(&mut io)
            .poll_write_vectored(&mut cx, &[IoSlice::new(b"next")])
            .is_pending());
        assert_eq!(io.left, 2);
        io.read_exact(&mut buf[2..]).await?;
        assert_eq!(&buf, b"data");
        peer.write_all(b"more").await?;
        assert!(Pin::new(&mut io)
            .poll_read(&mut cx, &mut ReadBuf::new(&mut buf))
            .is_pending());
        assert_eq!(io.left, READ_TURN);
        io.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"more");
        assert!(Pin::new(&mut io)
            .poll_write_vectored(&mut cx, &[IoSlice::new(b"next")])
            .is_pending());
        assert_eq!(io.left, 4);
        peer.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"full");
        io.write_all(b"next").await?;
        peer.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"next");
        Ok(())
    }

    #[tokio::test]
    async fn busy_reads_give_way_without_losing_data_or_delaying_writes() -> std::io::Result<()> {
        use super::{H2ReadBudget, READ_TURN};
        use std::pin::Pin;
        use std::task::{Context, Waker};
        use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};
        use tokio::io::{AsyncRead, ReadBuf};
        let (socket, mut peer) = duplex(32);
        let mut reader = H2ReadBudget::new(socket);
        reader.left = 2;
        peer.write_all(b"busy").await?;
        let mut buf = [0; 2];
        reader.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"bu");
        assert!(Pin::new(&mut reader)
            .poll_read(
                &mut Context::from_waker(Waker::noop()),
                &mut ReadBuf::new(&mut buf)
            )
            .is_pending());
        reader.write_all(b"ok").await?;
        peer.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"ok");
        reader.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"sy");
        assert!(Pin::new(&mut reader)
            .poll_read(
                &mut Context::from_waker(Waker::noop()),
                &mut ReadBuf::new(&mut buf)
            )
            .is_pending());
        assert_eq!(reader.left, READ_TURN);
        peer.shutdown().await?;
        assert_eq!(reader.read(&mut buf).await?, 0);
        Ok(())
    }
}
