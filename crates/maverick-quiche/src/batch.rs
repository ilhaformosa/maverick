//! Reuse bounded scratch storage for already-available datagrams. Never wait
//! for more input to fill a batch. quiche still owns QUIC, HTTP/3 and TLS.
use super::{PacketIo, MAX_UDP};
use anyhow::{ensure, Result};
use quinn_udp::{RecvMeta, Transmit, UdpSocketState};
use std::io::{self, IoSliceMut};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::{io::Interest, net::UdpSocket};

#[cfg(target_os = "macos")]
mod peer;

/// An already-bound server socket. Passing a plain UdpSocket to
/// serve_observed keeps the single-socket behavior for existing callers.
pub struct ServerSocket {
    primary: UdpSocket,
    #[cfg(target_os = "macos")]
    companion: Option<UdpSocket>,
}

impl From<UdpSocket> for ServerSocket {
    fn from(primary: UdpSocket) -> Self {
        Self {
            primary,
            #[cfg(target_os = "macos")]
            companion: None,
        }
    }
}

impl ServerSocket {
    /// Call immediately after an exclusive bind, before publishing readiness.
    /// On macOS IPv4, enable port reuse only while binding one additional
    /// socket to this address. Failure to restore exclusivity aborts startup.
    pub fn prepare(primary: UdpSocket) -> io::Result<Self> {
        Ok(Self {
            #[cfg(target_os = "macos")]
            companion: peer::bind(&primary)?,
            primary,
        })
    }

    pub(super) fn start(self) -> Result<(UdpSocket, Sender, Incoming)> {
        let sender = Sender::new(&self.primary)?;
        #[cfg(target_os = "macos")]
        let (sender, companion) = peer::install(sender, self.companion);
        let incoming = Incoming {
            primary: Receiver::new(&sender),
            #[cfg(target_os = "macos")]
            companion,
        };
        Ok((self.primary, sender, incoming))
    }
}

pub(super) struct Incoming {
    primary: Receiver,
    #[cfg(target_os = "macos")]
    companion: Option<peer::Input>,
}

impl Incoming {
    pub(super) async fn next(
        &mut self,
        socket: &UdpSocket,
    ) -> io::Result<Option<(SocketAddr, &mut [u8])>> {
        #[cfg(target_os = "macos")]
        if let Some(other) = &mut self.companion {
            return other.next(&mut self.primary, socket).await;
        }
        self.primary.next(socket).await.map(Some)
    }
}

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
    #[cfg(target_os = "macos")]
    last_data: Option<(std::time::Instant, usize)>,
    index: usize,
    offset: usize,
}

impl Receiver {
    pub(super) fn new(sender: &Sender) -> Self {
        Self::with_state(sender.state.clone())
    }

    fn with_state(state: Arc<UdpSocketState>) -> Self {
        let slot = if state.gro_segments() > 1 {
            65536
        } else {
            MAX_UDP + 1
        };
        Self {
            state,
            buffer: vec![0; slot * SLOTS],
            slot,
            meta: [RecvMeta::default(); SLOTS],
            count: 0,
            #[cfg(target_os = "macos")]
            last_data: None,
            index: 0,
            offset: 0,
        }
    }

    fn refill(&mut self, socket: &UdpSocket) -> io::Result<()> {
        let mut chunks = self.buffer.chunks_exact_mut(self.slot);
        let mut bufs: [_; SLOTS] = std::array::from_fn(|_| IoSliceMut::new(chunks.next().unwrap()));
        self.count = self.state.recv(socket.into(), &mut bufs, &mut self.meta)?;
        #[cfg(target_os = "macos")]
        if self.count != 0 && self.meta[0].stride >= 1200 {
            self.last_data = Some((std::time::Instant::now(), self.meta[0].stride));
        }
        self.index = 0;
        self.offset = 0;
        Ok(())
    }

    // On a busy download the connected Apple socket can
    // wake for each element of a single peer sendmsg_x. Give other ready
    // work a bounded turn before collecting packets already arriving.
    // A cancelled select has consumed no bytes. Never sleep to fill a batch.
    #[cfg(target_os = "macos")]
    pub(super) async fn share_turn(&self, socket: &UdpSocket) -> io::Result<()> {
        use std::time::{Duration, Instant};
        let Some((last, stride)) = self.last_data else {
            return Ok(());
        };
        if self.index != self.count || last.elapsed() >= Duration::from_micros(300) {
            return Ok(());
        }
        socket.readable().await?;
        let start = Instant::now();
        if start.duration_since(last) < Duration::from_micros(300) {
            // A large datagram already carries much more data per wake.
            let turns = if stride <= 1500 { 12 } else { 3 };
            for _ in 0..turns {
                tokio::task::yield_now().await;
                if start.elapsed() >= Duration::from_micros(75) {
                    break;
                }
            }
        }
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

#[cfg(target_os = "macos")]
type SentBatch = (Vec<u8>, io::Result<()>);

#[cfg(target_os = "macos")]
pub(super) struct Submission {
    task: tokio::task::JoinHandle<SentBatch>,
    ready: Option<Result<SentBatch>>,
    len: usize,
    stride: usize,
}

#[cfg(target_os = "macos")]
impl Submission {
    // A select may cancel this wait. Keep ownership of the handle until
    // it is ready, then defer all fallible socket work to finish().
    pub(super) async fn complete(&mut self) {
        self.ready = Some((&mut self.task).await.map_err(Into::into));
    }
}

pub(super) struct Sender {
    // This spare buffer also acts as the listener's single submission
    // slot. Other connections can still send synchronously.
    #[cfg(target_os = "macos")]
    spare: Option<Vec<u8>>,
    #[cfg(target_os = "macos")]
    companion: Option<peer::Output>,
    state: Arc<UdpSocketState>,
    buffer: Vec<u8>,
}

impl Sender {
    fn socket_state(socket: &UdpSocket) -> Result<Arc<UdpSocketState>> {
        // Make room for bursts on both ends. The operating system can
        // clamp these socket requests. Preserve larger existing buffers.
        let options = socket2::SockRef::from(socket);
        if options.recv_buffer_size()? < 2 * 1024 * 1024 {
            options.set_recv_buffer_size(2 * 1024 * 1024)?;
        }
        if options.send_buffer_size()? < 128 * 1024 {
            options.set_send_buffer_size(128 * 1024)?;
        }
        Ok(Arc::new(UdpSocketState::new(socket.into())?))
    }

    pub(super) fn new(socket: &UdpSocket) -> Result<Self> {
        let state = Self::socket_state(socket)?;
        let slots = state.max_gso_segments().min(quinn_udp::BATCH_SIZE);
        Ok(Self {
            state,
            buffer: vec![0; (slots * MAX_UDP).min(MAX_AGGREGATE)],
            #[cfg(target_os = "macos")]
            spare: Some(Vec::new()),
            #[cfg(target_os = "macos")]
            companion: None,
        })
    }

    // Only already encrypted bytes move to the blocking pool. The
    // connection driver retains all QUIC state and ordering decisions.
    #[cfg(target_os = "macos")]
    fn submit(&mut self, io: &mut PacketIo, len: usize, stride: usize) -> bool {
        let Some(mut data) = self.spare.take() else {
            return false;
        };
        data.resize(self.buffer.len(), 0);
        std::mem::swap(&mut data, &mut self.buffer);
        let socket = Arc::clone(&io.socket);
        let peer = io.peer;
        let state = Arc::clone(&self.state);
        let task = tokio::task::spawn_blocking(move || {
            let tx = Transmit {
                destination: peer,
                contents: &data[..len],
                segment_size: Some(stride),
                ecn: None,
                src_ip: None,
            };
            let result = state.try_send(socket.as_ref().into(), &tx);
            (data, result)
        });
        io.sending = Some(Submission {
            task,
            len,
            stride,
            ready: None,
        });
        true
    }

    #[cfg(target_os = "macos")]
    pub(super) async fn finish(&mut self, io: &mut PacketIo) -> Result<()> {
        let Some(batch) = io.sending.take() else {
            return Ok(());
        };
        let (data, result) = match batch.ready {
            Some(result) => result?,
            None => batch.task.await?,
        };
        let bytes = &data[..batch.len];
        let sent = match result {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                self.transmit(io, bytes, batch.stride).await
            }
            Err(error) => self.split_or_fail(io, bytes, batch.stride, error).await,
        };
        self.spare = Some(data);
        sent
    }

    async fn transmit(&self, io: &PacketIo, bytes: &[u8], stride: usize) -> Result<()> {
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
            self.split_or_fail(io, bytes, stride, error).await?;
        }
        Ok(())
    }

    async fn split_or_fail(
        &self,
        io: &PacketIo,
        bytes: &[u8],
        stride: usize,
        error: io::Error,
    ) -> Result<()> {
        // Unsupported segmentation is disabled by quinn-udp on
        // EIO/EINVAL. An over-MTU probe can also share a batch.
        if self.state.max_gso_segments() > 1 && !oversize(&error) {
            return Err(error.into());
        }
        for packet in bytes.chunks(stride) {
            io.send_one(packet).await?;
        }
        Ok(())
    }

    pub(super) fn can_probe(&self) -> bool {
        !self.state.may_fragment()
    }

    // Return false at a batch boundary so another connection can use
    // the shared sender. Never interrupt an already generated datagram.
    pub(super) async fn flush_turn(
        &mut self,
        io: &mut PacketIo,
        conn: &mut crate::Transport,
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
        let mut probe_turn = false;
        loop {
            let slots = self.state.max_gso_segments().min(quinn_udp::BATCH_SIZE);
            let mut used = 0;
            let mut done = false;
            let mut stride = if io.recovering_mtu && !probe_turn {
                quiche::MIN_CLIENT_INITIAL_LEN
            } else {
                limit
            };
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
                        if probe_turn {
                            done = true;
                            break;
                        }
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
            #[cfg(target_os = "macos")]
            if used != 0 || io.sending.as_ref().is_some_and(|b| b.ready.is_some()) {
                // Finish before any following send, including close or
                // control. An idle driver also reaps completed work.
                self.finish(io).await?;
            }
            #[cfg(target_os = "macos")]
            let sent = used > stride
                && conn.is_established()
                && !conn.is_draining()
                && !conn.is_closed()
                && peer::send(&mut self.companion, io.peer, &self.buffer[..used], stride);
            #[cfg(target_os = "macos")]
            let submitted = sent
                || (1200..=1500).contains(&stride)
                && used >= 8 * stride
                && matches!(io.input, super::Input::Routed { .. })
                && conn.is_established()
                && !conn.is_draining()
                && !conn.is_closed()
                // Overlapping sends helped at 4 ms but made bursts on
                // 20 and 100 ms paths slower. Require short-path evidence.
                && short_path(conn.path_stats().find(|p| p.active).and_then(|p| p.min_rtt))
                && !frequent_small_replies(&conn.stats())
                && self.submit(io, used, stride);
            #[cfg(not(target_os = "macos"))]
            let submitted = false;
            if !submitted {
                let bytes = &self.buffer[..used];
                if used > stride {
                    self.transmit(io, bytes, stride).await?;
                } else if used != 0 {
                    io.send_one(bytes).await?;
                }
            }
            if done {
                if !io.recovering_mtu || probe_turn {
                    return Ok(true);
                }
                // After minimum-sized packets drain, offer one normal
                // buffer so a pending size probe can still go out.
                probe_turn = true;
            }
            total += used;
            if burst_full || packets >= super::RECEIVE_BATCH || total >= turn_bytes {
                return Ok(false);
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn short_path(min_rtt: Option<std::time::Duration>) -> bool {
    min_rtt.is_some_and(|rtt| rtt <= std::time::Duration::from_millis(8))
}

// With a peer answering roughly every fourth packet, overlapping
// sendmsg_x with ACK processing increased CPU without improving throughput.
// Use observed traffic, allowing for startup and bidirectional transfers.
#[cfg(target_os = "macos")]
fn frequent_small_replies(stats: &quiche::Stats) -> bool {
    stats.sent >= 128 && stats.recv > stats.sent / 8 && stats.recv_bytes / (stats.recv as u64) < 256
}

pub(super) fn oversize(error: &io::Error) -> bool {
    error.raw_os_error() == Some(libc::EMSGSIZE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn distinguish_frequent_small_replies_from_upload_data() {
        let mut stats = quiche::Stats::default();
        assert!(!frequent_small_replies(&stats));
        stats.sent = 1024;
        stats.recv = 256;
        stats.recv_bytes = 256 * 64;
        assert!(frequent_small_replies(&stats));
        stats.recv_bytes = 256 * 1200;
        assert!(!frequent_small_replies(&stats));
        stats.recv = 32;
        stats.recv_bytes = 32 * 64;
        assert!(!frequent_small_replies(&stats));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sends_stay_inline_until_short_rtt_is_measured() {
        use std::time::Duration;
        assert!(!short_path(None));
        for ms in [1, 4, 8] {
            assert!(short_path(Some(Duration::from_millis(ms))));
        }
        for ms in [9, 20, 100] {
            assert!(!short_path(Some(Duration::from_millis(ms))));
        }
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn small_batches_have_one_slot_and_finish_before_control() -> Result<()> {
        let peer = UdpSocket::bind("127.0.0.1:0").await?;
        let mut io = PacketIo::direct(UdpSocket::bind("127.0.0.1:0").await?, peer.local_addr()?)?;
        let sender = Arc::clone(&io.sender);
        let mut tx = sender.lock().await;
        for round in 0..2 {
            for (i, packet) in tx.buffer[..9600].chunks_mut(1200).enumerate() {
                packet.fill(i as u8 + round * 8);
            }
            assert!(tx.submit(&mut io, 9600, 1200));
            assert!(!tx.submit(&mut io, 9600, 1200));
            tx.buffer[..9600].fill(255);
            if round == 0 {
                io.sending.as_mut().unwrap().complete().await;
            }
            tx.finish(&mut io).await?;
            assert!(io.sending.is_none());
            io.send_one(b"control").await?;
            let mut packet = [0; 1201];
            for i in 0..=8 {
                let n =
                    tokio::time::timeout(std::time::Duration::from_secs(2), peer.recv(&mut packet))
                        .await??;
                if i == 8 {
                    assert_eq!(&packet[..n], b"control");
                } else {
                    assert_eq!(&packet[..n], &[i + round * 8; 1200]);
                }
            }
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn unsent_batches_retry_only_on_backpressure_or_size_errors() -> Result<()> {
        let peer = UdpSocket::bind("127.0.0.1:0").await?;
        let mut io = PacketIo::direct(UdpSocket::bind("127.0.0.1:0").await?, peer.local_addr()?)?;
        let sender = Arc::clone(&io.sender);
        let mut tx = sender.lock().await;
        for error in [
            io::Error::from(io::ErrorKind::WouldBlock),
            io::Error::from_raw_os_error(libc::EMSGSIZE),
            io::Error::from(io::ErrorKind::PermissionDenied),
        ] {
            let failed = error.kind() == io::ErrorKind::PermissionDenied;
            io.sending = Some(Submission {
                task: tokio::spawn(async move { (vec![42; 2400], Err(error)) }),
                ready: None,
                len: 2400,
                stride: 1200,
            });
            assert_eq!(tx.finish(&mut io).await.is_err(), failed);
            assert!(io.sending.is_none());
            assert!(tx.spare.is_some());
            if !failed {
                let mut buf = [0; 1201];
                for _ in 0..2 {
                    let n = tokio::time::timeout(
                        std::time::Duration::from_secs(2),
                        peer.recv(&mut buf),
                    )
                    .await??;
                    assert_eq!(&buf[..n], &[42; 1200]);
                }
            }
        }
        io.send_one(b"end").await?;
        let mut buf = [0; 1201];
        let n =
            tokio::time::timeout(std::time::Duration::from_secs(2), peer.recv(&mut buf)).await??;
        assert_eq!(&buf[..n], b"end");
        Ok(())
    }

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
