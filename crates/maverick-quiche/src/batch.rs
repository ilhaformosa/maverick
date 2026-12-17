//! Reuse bounded scratch storage for already-available datagrams. Never wait
//! for more input to fill a batch. quiche still owns QUIC, HTTP/3 and TLS.
use super::{PacketIo, MAX_UDP};
use anyhow::{ensure, Result};
use quinn_udp::{RecvMeta, Transmit, UdpSocketState};
use std::io::{self, IoSliceMut};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::{io::Interest, net::UdpSocket};

// Linux may merge a whole train of UDP datagrams into one GRO receive.
// Reserve space for the full train, and use its stride to demultiplex it.
const SLOTS: usize = if cfg!(target_os = "linux") { 4 } else { 16 };

const MAX_AGGREGATE: usize = 65_507;

pub(super) struct Receiver {
    state: Arc<UdpSocketState>,
    buffer: Vec<u8>,
    slot: usize,
    meta: [RecvMeta; SLOTS],
    count: usize,
    index: usize,
    offset: usize,
}

impl Receiver {
    pub(super) fn new(sender: &Sender) -> Self {
        let slot = if sender.state.gro_segments() > 1 {
            65536
        } else {
            MAX_UDP + 1
        };
        Self {
            state: sender.state.clone(),
            buffer: vec![0; slot * SLOTS],
            slot,
            meta: [RecvMeta::default(); SLOTS],
            count: 0,
            index: 0,
            offset: 0,
        }
    }

    fn refill(&mut self, socket: &UdpSocket) -> io::Result<()> {
        let mut chunks = self.buffer.chunks_exact_mut(self.slot);
        let mut bufs: [_; SLOTS] = std::array::from_fn(|_| IoSliceMut::new(chunks.next().unwrap()));
        self.count = self.state.recv(socket.into(), &mut bufs, &mut self.meta)?;
        self.index = 0;
        self.offset = 0;
        Ok(())
    }

    fn take(&mut self) -> (SocketAddr, &mut [u8]) {
        let meta = self.meta[self.index];
        let start = self.index * self.slot + self.offset;
        let len = meta.len.min(self.slot);
        let n = meta.stride.min(len - self.offset);
        self.offset += n;
        if self.offset == len || n == 0 {
            self.offset = 0;
            self.index += 1;
        }
        // Never accept a truncated datagram or a fragment of an oversized segment.
        let n = if meta.len >= self.slot || meta.stride > MAX_UDP {
            0
        } else {
            n
        };
        (meta.addr, &mut self.buffer[start..start + n])
    }

    pub(super) async fn next(&mut self, socket: &UdpSocket) -> io::Result<(SocketAddr, &mut [u8])> {
        while self.index == self.count {
            socket
                .async_io(Interest::READABLE, || self.refill(socket))
                .await?;
        }
        Ok(self.take())
    }

    pub(super) fn ready(&mut self, socket: &UdpSocket) -> io::Result<(SocketAddr, &mut [u8])> {
        if self.index == self.count {
            socket.try_io(Interest::READABLE, || self.refill(socket))?;
            if self.count == 0 {
                return Err(io::ErrorKind::WouldBlock.into());
            }
        }
        Ok(self.take())
    }
}

pub(super) struct Sender {
    state: Arc<UdpSocketState>,
    buffer: Vec<u8>,
}

impl Sender {
    pub(super) fn new(socket: &UdpSocket) -> Result<Self> {
        // Make room for bursts on both ends. The operating system can
        // clamp these socket requests. Preserve larger existing buffers.
        let options = socket2::SockRef::from(socket);
        if options.recv_buffer_size()? < 2 * 1024 * 1024 {
            options.set_recv_buffer_size(2 * 1024 * 1024)?;
        }
        if options.send_buffer_size()? < 128 * 1024 {
            options.set_send_buffer_size(128 * 1024)?;
        }
        let state = Arc::new(UdpSocketState::new(socket.into())?);
        let slots = state.max_gso_segments().min(quinn_udp::BATCH_SIZE);
        Ok(Self {
            state,
            buffer: vec![0; (slots * MAX_UDP).min(MAX_AGGREGATE)],
        })
    }

    pub(super) fn can_probe(&self) -> bool {
        !self.state.may_fragment()
    }

    // Return false at a batch boundary so another connection can use
    // the shared sender. Never interrupt an already generated datagram.
    pub(super) async fn flush_turn(
        &mut self,
        io: &PacketIo,
        conn: &mut quiche::Connection,
    ) -> Result<bool> {
        // quiche 0.30 can request an exploratory probe above a legacy peer's
        // advertised ceiling. Constrain the output buffer even during discovery.
        let limit = conn.peer_transport_params().map_or(MAX_UDP, |p| {
            p.max_udp_payload_size.min(MAX_UDP as u64) as usize
        });
        // When several connections share the listener's sender, shorten
        // each turn. A single connection can drain two full 64 KiB reads.
        let turn_bytes = if cfg!(target_os = "linux") {
            // Limit work across all GSO submissions in a turn to the
            // existing maximum aggregate UDP payload.
            MAX_AGGREGATE
        } else if Arc::strong_count(&io.socket) > 2 {
            64 * 1024
        } else {
            128 * 1024
        };
        let mut packets = 0;
        let mut total = 0;
        let mut burst_full = false;
        loop {
            let slots = self.state.max_gso_segments().min(quinn_udp::BATCH_SIZE);
            let mut used = 0;
            let mut done = false;
            let mut stride = limit;
            for i in 0..slots.min(super::RECEIVE_BATCH - packets) {
                // Check before generating a packet. A post-send check can
                // overshoot the budget by almost a full additional batch.
                if cfg!(target_os = "linux") && total + used + stride > turn_bytes {
                    burst_full = true;
                    break;
                }
                if self.buffer.len() - used < stride {
                    break;
                }
                match conn.send(&mut self.buffer[used..used + stride]) {
                    Ok((len, info)) => {
                        ensure!(info.to == io.peer, "unexpected QUIC peer");
                        used += len;
                        packets += 1;
                        // GSO requires equal lengths except for the last packet.
                        // A short first ACK must not constrain later data/probes.
                        if i == 0 && len >= 1200 {
                            stride = len;
                        } else if len < stride {
                            break;
                        }
                    }
                    Err(quiche::Error::Done) => {
                        done = true;
                        break;
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            let bytes = &self.buffer[..used];
            if used > stride {
                let tx = Transmit {
                    destination: io.peer,
                    contents: bytes,
                    segment_size: Some(stride),
                    ecn: None,
                    src_ip: None,
                };
                let socket = io.socket.as_ref();
                let result = socket
                    .async_io(Interest::WRITABLE, || {
                        self.state.try_send(socket.into(), &tx)
                    })
                    .await;
                if let Err(error) = result {
                    // Unsupported segmentation is disabled by quinn-udp on
                    // EIO/EINVAL. An over-MTU probe can also share a batch.
                    if self.state.max_gso_segments() > 1 && !oversize(&error) {
                        return Err(error.into());
                    }
                    for packet in bytes.chunks(stride) {
                        io.send_one(packet).await?;
                    }
                }
            } else if used != 0 {
                io.send_one(bytes).await?;
            }
            if done {
                return Ok(true);
            }
            total += used;
            if burst_full || packets >= super::RECEIVE_BATCH || total >= turn_bytes {
                return Ok(false);
            }
        }
    }
}

pub(super) fn oversize(error: &io::Error) -> bool {
    error.raw_os_error() == Some(libc::EMSGSIZE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn receive_preserves_gro_boundaries_and_rejects_truncation() -> Result<()> {
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        let sender = Sender::new(&socket)?;
        let mut rx = Receiver::new(&sender);
        rx.count = 2;
        rx.meta[0].len = 9;
        rx.meta[0].stride = 4;
        rx.buffer[..9].copy_from_slice(b"aaaabbbbc");
        rx.meta[1].len = 1;
        rx.meta[1].stride = 1;
        rx.buffer[rx.slot] = b'd';
        for expected in [b"aaaa".as_slice(), b"bbbb", b"c", b"d"] {
            assert_eq!(rx.ready(&socket)?.1, expected);
        }
        assert_eq!(rx.count, rx.index);

        for len in [MAX_UDP + 1, rx.slot, rx.slot + 1] {
            rx.count = 1;
            rx.index = 0;
            rx.meta[0].len = len;
            rx.meta[0].stride = len;
            assert!(rx.take().1.is_empty());
        }
        Ok(())
    }

    #[test]
    fn only_size_errors_are_probe_losses() {
        assert!(oversize(&io::Error::from_raw_os_error(libc::EMSGSIZE)));
        assert!(!oversize(&io::ErrorKind::PermissionDenied.into()));
        assert!(!oversize(&io::ErrorKind::ConnectionRefused.into()));
    }
}
