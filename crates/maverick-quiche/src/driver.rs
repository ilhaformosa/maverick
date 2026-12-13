//! One packet loop per QUIC connection. The loop never waits for a slow
//! request while another request can run.
use super::*;
use crate::stream::{Action, Request};
use std::future::poll_fn;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::task::Poll;
use tokio::time::Instant;

const NO_ERROR: u64 = 0x100;
const REJECTED: u64 = 0x10b;
const CANCELLED: u64 = 0x10c;

type Open = oneshot::Sender<Result<Reused>>;

/// A reference to one verified connection. Only its owning client pool
/// retains it. Neither the TLS identity nor the HTTP path can be overridden.
#[derive(Clone)]
pub struct Requester {
    offers: mpsc::Sender<Open>,
    active: Arc<AtomicUsize>,
}

/// The stream is new, even when its underlying connection is reused.
pub struct Reused {
    pub channel: FrameChannel,
    pub binding: TlsChannelBinding,
    pub response_seen: Arc<AtomicBool>,
}

impl Requester {
    pub fn is_closed(&self) -> bool {
        self.offers.is_closed()
    }

    pub fn same_connection(&self, other: &Self) -> bool {
        self.offers.same_channel(&other.offers)
    }

    pub fn active(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }

    /// None means the driver stopped before supplying an application channel.
    pub async fn open(&self) -> Result<Option<Reused>> {
        let (send, recv) = oneshot::channel();
        if self.offers.send(send).await.is_err() {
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
        active: Arc<AtomicUsize>,
    },
    Server {
        accepted: mpsc::Sender<Connected>,
        admission: Arc<Semaphore>,
        binding: TlsChannelBinding,
    },
}

impl Role {
    pub fn client(
        conn: &quiche::Connection,
        authority: &str,
        binding: TlsChannelBinding,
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
        let active = Arc::new(AtomicUsize::new(1));
        (
            Self::Client {
                authority: authority.to_owned(),
                binding,
                opens,
                active: active.clone(),
            },
            Some(Requester { offers, active }),
        )
    }

    async fn next(&mut self) -> Option<Open> {
        match self {
            Self::Client { opens, .. } => opens.recv().await,
            _ => std::future::pending().await,
        }
    }

    fn active(&self, n: usize) {
        if let Self::Client { active, .. } = self {
            active.store(n, Ordering::Release);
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
    conn: &mut quiche::Connection,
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
    pub conn: quiche::Connection,
    pub io: PacketIo,
    pub h3: h3::Connection,
    pub app: TransportChannel,
    pub role: Role,
    pub path: String,
    pub max_frame_size: usize,
    pub idle_timeout: Duration,
}

fn reset(conn: &mut quiche::Connection, id: u64, error: u64) {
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
    conn: &mut quiche::Connection,
    h3: &mut h3::Connection,
    path: &str,
    pending: &mut Option<Open>,
    streams: &mut Vec<Request>,
) {
    let Role::Client {
        authority, binding, ..
    } = role
    else {
        return;
    };
    let Some(reply) = pending.take() else { return };
    if reply.is_closed() {
        return;
    }
    let id = match request(h3, conn, authority, path) {
        Ok(id) => id,
        Err(h3::Error::StreamBlocked | h3::Error::Done) => {
            *pending = Some(reply);
            return;
        }
        Err(error) => {
            let _ = reply.send(Err(error.into()));
            return;
        }
    };
    let (channel, app) = h3_channel::channel();
    let response_seen = Arc::new(AtomicBool::new(false));
    let mut stream = Request::new(id, app, false);
    stream.responded = Some(response_seen.clone());
    role.active(streams.len() + 1);
    if reply
        .send(Ok(Reused {
            channel,
            binding: *binding,
            response_seen,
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
    conn: &mut quiche::Connection,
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
                    && id % 4 == 0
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
        if let Some(signal) = stream.responded.take() {
            signal.store(true, Ordering::Release);
        }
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

fn next_action(
    streams: &mut [Request],
    cursor: &mut usize,
    server: bool,
    cx: &mut std::task::Context<'_>,
) -> Poll<(usize, Action)> {
    for offset in 0..streams.len() {
        let index = (*cursor + offset) % streams.len();
        if let Poll::Ready(action) = streams[index].poll_app(cx, server) {
            *cursor = index + 1;
            return Poll::Ready((index, action));
        }
    }
    Poll::Pending
}

// Native datagrams remain associated with the original request until the
// session layer opts into pooled datagram routing.
fn datagrams(
    streams: &mut [Request],
    conn: &mut quiche::Connection,
    h3: &h3::Connection,
    validated: usize,
) -> Result<()> {
    let Some(stream) = streams.iter_mut().find(|r| r.id == 0) else {
        return Ok(());
    };
    if h3.dgram_enabled_by_peer(conn) {
        let capacity = conn.dgram_max_writable_len().map(|n| {
            n.saturating_sub(1)
                .min(validated.saturating_sub(64))
                .min(h3_channel::MAX_NATIVE_UDP_PAYLOAD)
        });
        stream.app.datagrams.available.send_if_modified(|previous| {
            if *previous == capacity {
                return false;
            }
            *previous = capacity;
            true
        });
    }
    for _ in 0..h3_channel::DATAGRAM_QUEUE {
        match conn.dgram_recv_buf() {
            Ok(packet) => {
                if !stream.peer_fin && stream.app.datagrams.enabled.load(Ordering::Acquire) {
                    if let Some(payload) = http_datagram_payload(&packet) {
                        let offset = packet.len() - payload.len();
                        let _ = stream
                            .app
                            .datagrams
                            .inbound
                            .try_send(Bytes::from(packet).slice(offset..));
                    }
                }
            }
            Err(quiche::Error::Done) => break,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

impl Driver {
    pub(super) async fn run(mut self, stop: impl Future<Output = ()>) -> Result<()> {
        tokio::pin!(stop);
        let server = matches!(
            self.role,
            Role::Server { .. } | Role::Single { server: true }
        );
        let mut streams = vec![Request::new(0, self.app, server)];
        let mut cursor = 0;
        let mut pending = None;
        let mut idle_since = None;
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
            while let Some(event) = self.conn.path_event_next() {
                if let quiche::PathEvent::PmtuUpdated { pmtu, .. } = event {
                    validated = pmtu;
                }
            }
            datagrams(&mut streams, &mut self.conn, &self.h3, validated)?;
            let mut progress = false;
            let count = streams.len();
            streams.retain_mut(|stream| {
                if !stream.reset {
                    if let Ok(advanced) =
                        stream.pump(&mut self.conn, &mut self.h3, self.max_frame_size)
                    {
                        progress |= advanced;
                        return (closing && advanced) || !stream.drained(&mut self.conn);
                    }
                }
                // A reset, bad application frame or cancelled consumer affects
                // this request only. QUIC and HTTP connection errors propagate.
                reset(&mut self.conn, stream.id, CANCELLED);
                false
            });
            if streams.len() != count {
                self.role.active(streams.len());
            }
            if closing && streams.is_empty() {
                return Ok(());
            }
            self.io.flush(&mut self.conn).await?;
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
            let can_open = !closing
                && pending.is_none()
                && streams.len() < MAX_REQUESTS
                && self.conn.peer_streams_left_bidi() > 0;
            tokio::select! {
                _ = &mut stop => break,
                offer = self.role.next(), if can_open => {
                    if let Some(offer) = offer {
                        pending = Some(offer);
                    } else {
                        self.role = Role::Single { server: false };
                    }
                }
                received = self.io.recv(&mut self.conn), if !closing => received?,
                _ = tokio::time::sleep(wait) => on_timeout(&mut self.conn),
                (index, action) = poll_fn(|cx| next_action(&mut streams, &mut cursor, server, cx)) => {
                    let stream = &mut streams[index];
                    match stream.action(action, server, self.max_frame_size) {
                        Ok(Some(packet)) if stream.id == 0 && self.h3.dgram_enabled_by_peer(&self.conn) => {
                            let mut wire = Vec::with_capacity(packet.len() + 1);
                            wire.push(0);
                            wire.extend_from_slice(&packet);
                            match self.conn.dgram_send_buf(wire) {
                                Ok(()) | Err(quiche::Error::Done | quiche::Error::BufferTooShort) => {}
                                Err(error) => return Err(error.into()),
                            }
                        }
                        Err(_) => stream.reset = true,
                        _ => {}
                    }
                }
                _ = std::future::ready(()), if progress => {}
            }
        }
        let _ = self.conn.close(true, NO_ERROR, b"");
        self.io.flush(&mut self.conn).await
    }
}
