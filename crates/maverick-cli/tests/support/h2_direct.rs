//! Same three loopback pairs and Tokio copy sizes as the plain control.
//! Observe the read side of the application-facing forwarder only.
use super::*;
use maverick_core::grpc::{ReadProbe, StudyClock};
use std::io::{self, IoSlice};
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const LIMIT: usize = 4096;

struct Reader {
    socket: TcpStream,
    clock: StudyClock,
    probe: ReadProbe,
    bytes: u64,
    blocks: Vec<[u64; 24]>,
    incomplete: bool,
}

impl AsyncRead for Reader {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let result = this.probe.poll_read(Pin::new(&mut this.socket), cx, buf);
        if let Poll::Ready(Ok(())) = result {
            let count = buf.filled().len() - before;
            if count > 0 {
                let probe = std::mem::replace(&mut this.probe, ReadProbe::new(this.clock));
                this.bytes += count as u64;
                if let Some(timing) = probe.finish().filter(|_| this.blocks.len() < LIMIT) {
                    let mut row = [0; 24];
                    row[0] = this.bytes;
                    row[8..].copy_from_slice(&timing);
                    // Mirror first and last read timestamps. A plain copy
                    // has no H2 capacity calls or enqueue (columns 3..8).
                    row[1] = row[12];
                    row[2] = row[17];
                    this.blocks.push(row);
                } else {
                    this.incomplete = true;
                }
            }
        }
        result
    }
}

impl AsyncWrite for Reader {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.socket).poll_write(cx, buf)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        bufs: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.socket).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.socket.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_shutdown(cx)
    }
}

pub(super) struct Record {
    start: u64,
    end: u64,
    error: u64,
    drift: u64,
    blocks: Vec<[u64; 24]>,
}

impl Record {
    pub(super) fn json(self) -> Value {
        json!([self.start, self.end, self.error, self.drift, self.blocks])
    }
}

pub(super) async fn observed(
    socket: TcpStream,
    mut middle: TcpStream,
    clock: StudyClock,
) -> Result<Record> {
    let start = clock.now();
    let mut local = Reader {
        socket,
        clock,
        probe: ReadProbe::new(clock),
        bytes: 0,
        blocks: Vec::with_capacity(128),
        incomplete: false,
    };
    let (copied, _) =
        tokio::io::copy_bidirectional_with_sizes(&mut local, &mut middle, BLOCK, BLOCK).await?;
    let [_, end, error, drift] = clock.finish();
    ensure!(!local.incomplete && local.bytes == copied && !local.blocks.is_empty());
    Ok(Record {
        start,
        end,
        error,
        drift,
        blocks: local.blocks,
    })
}
