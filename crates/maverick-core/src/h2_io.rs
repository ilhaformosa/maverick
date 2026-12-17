//! HTTP/2 transport scheduling and the bounded byte-stream view used
//! beneath an origin-authenticated inner TLS connection.

use bytes::{Buf, Bytes};
use std::io;
use std::pin::Pin;
use std::task::{ready, Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub const CONTENT_TYPE: &str = "application/octet-stream";

// A busy TLS connection can supply several MiB before the socket needs
// to wait. Give the ready relay tasks a turn so they can consume DATA
// while it is hot. Keep the peer-visible HTTP/2 settings unchanged.
const READ_TURN: usize = 512 * 1024;

pub struct H2ReadBudget<T> {
    inner: T,
    turn: usize,
    left: usize,
}

impl<T> H2ReadBudget<T> {
    pub fn server(inner: T) -> Self {
        Self {
            inner,
            left: READ_TURN,
            turn: READ_TURN,
        }
    }
    pub fn client(inner: T) -> Self {
        // Keep the socket driver from monopolizing a busy bidirectional pool.
        let turn = 128 * 1024;
        Self {
            inner,
            left: turn,
            turn,
        }
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for H2ReadBudget<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.left == 0 && buf.remaining() != 0 {
            self.left = self.turn;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        let before = buf.filled().len();
        let result = Pin::new(&mut self.inner).poll_read(cx, buf);
        self.left = if result.is_pending() {
            self.turn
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
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }
    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write_vectored(cx, bufs)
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
}

impl H2Io {
    pub fn new(recv: h2::RecvStream, send: h2::SendStream<Bytes>) -> Self {
        Self {
            recv,
            send,
            pending: Bytes::new(),
            ended: false,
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

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if !this.ended {
            this.send
                .send_data(Bytes::new(), true)
                .map_err(io::Error::other)?;
            this.ended = true;
        }
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn busy_reads_give_way_without_losing_data_or_delaying_writes() -> std::io::Result<()> {
        use super::{H2ReadBudget, READ_TURN};
        use std::pin::Pin;
        use std::task::{Context, Waker};
        use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};
        use tokio::io::{AsyncRead, ReadBuf};
        let (socket, mut peer) = duplex(32);
        let mut reader = H2ReadBudget {
            inner: socket,
            left: 2,
            turn: READ_TURN,
        };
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
