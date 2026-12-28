//! One QUIC connection carries independent HTTP/3 requests. No tunnel state,
//! target data, or application authentication is shared across requests.

#![forbid(unsafe_code)]

use anyhow::{bail, ensure, Context, Result};
use boring::ssl::{SslContextBuilder, SslRef, SslVersion};
use bytes::{Bytes, BytesMut};
use maverick_core::auth::{TlsChannelBinding, TLS_CHANNEL_BINDING_EXPORTER_LABEL};
use maverick_core::frame::{Frame, FRAME_HEADER_LEN};
use maverick_core::h3_channel::{self, FrameChannel, TransportChannel};
use quiche::h3::{self, Header, NameValue};
use rand::{rngs::SysRng, TryRng};
use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, watch, Mutex, OwnedSemaphorePermit, Semaphore};
use tokio::task::{JoinHandle, JoinSet};

/// Outgoing HTTP/3 bodies already own the Maverick frame. Let QUIC
/// retain those bytes for retransmission without copying the entire body.
#[derive(Clone, Debug, Default)]
pub struct BodyBuffers;

impl quiche::BufFactory for BodyBuffers {
    type Buf = Bytes;
    type DgramBuf = Vec<u8>;

    fn buf_from_slice(buf: &[u8]) -> Bytes {
        Bytes::copy_from_slice(buf)
    }

    fn dgram_buf_from_slice(buf: &[u8]) -> Vec<u8> {
        buf.to_vec()
    }
}

pub type Transport = quiche::Connection<BodyBuffers>;

mod batch;
pub use batch::ServerSocket;
mod datagram;
mod driver;
mod service;
mod stream;

use driver::{Driver, Role};
pub use driver::{Requester, Reused};

/// Per-connection cap, in addition to global, per-source and per-user limits.
pub const MAX_REQUESTS: usize = 128;

// Leave room for IP and UDP headers on paths that support 16 KiB.
// Ordinary transmissions still start at QUIC's minimum and grow only
// after successful discovery, within the peer's receive limit.
// Linux GSO can submit a whole train in one system call. At 16 KiB
// the native tests measured drops in both kernel queues, even with a
// single worker. Keep the prior Linux packet ceiling.
const MAX_UDP: usize = if cfg!(target_os = "linux") {
    8_192
} else {
    16_320
};
const CONNECTION_ID_LEN: usize = 16;
// Delayed traffic can arrive in bursts larger than one receive turn.
// Two 64 KiB writes can already use nearly 120 slots at 1200 bytes.
// Leave room for concurrent ACKs and datagrams without raising the byte cap.
const SERVER_PACKET_QUEUE: usize = 256;
const QUEUED_BYTES: usize = 1024 * 1024;
const RECEIVE_BATCH: usize = 64;
// One encrypted packet may contain several HTTP datagrams. Give the
// driver a chance to consume them before the 64-entry queue fills.
const DATAGRAM_TURN: usize = h3_channel::DATAGRAM_QUEUE / 4;

/// No peer response was received before a network failure/deadline. Only this
/// typed failure is eligible for optional H2 selection; TLS errors never are.
#[derive(Debug)]
pub struct NetworkUnavailable;

impl std::fmt::Display for NetworkUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("H3 network unavailable before peer response")
    }
}

impl std::error::Error for NetworkUnavailable {}

/// Identify an explicit QUIC TLS error without parsing backend messages.
pub fn is_tls_failure(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<quiche::Error>(),
        Some(quiche::Error::TlsFail)
    )
}

fn network_error(error: anyhow::Error) -> anyhow::Error {
    if error.downcast_ref::<std::io::Error>().is_some_and(|error| {
        matches!(
            error.kind(),
            std::io::ErrorKind::ConnectionRefused
                | std::io::ErrorKind::NetworkUnreachable
                | std::io::ErrorKind::HostUnreachable
                | std::io::ErrorKind::TimedOut
        )
    }) {
        error.context(NetworkUnavailable)
    } else {
        error
    }
}

#[derive(Clone, Copy)]
pub struct Limits {
    pub max_frame_size: usize,
    pub handshake_timeout: Duration,
    pub idle_timeout: Duration,
}

/// A TLS-verified channel. The client checks its configured certificate pin
/// before sending any authentication through `channel`.
pub struct Connected {
    pub channel: FrameChannel,
    pub binding: TlsChannelBinding,
    pub peer: SocketAddr,
    pub peer_certificate_der: Option<Vec<u8>>,
    pub admission: Option<OwnedSemaphorePermit>,
    pub requester: Option<Requester>,
}

pub struct ServeOptions {
    pub path: String,
    pub limits: Limits,
    pub max_connections: usize,
    pub max_connections_per_source: usize,
    pub admission: Arc<Semaphore>,
    pub packet_queue_drops: Arc<AtomicU64>,
}

/// Existing established-connection fixtures use the same byte/framing driver
/// as the configured client and server.
pub struct EstablishedEndpoint {
    pub conn: Transport,
    pub socket: UdpSocket,
    pub h3: h3::Connection,
    pub peer: SocketAddr,
    pub server: bool,
    pub path: String,
    pub max_frame_size: usize,
}

pub type RunningEndpoint = (oneshot::Sender<()>, JoinHandle<Result<()>>);

pub fn spawn_established(endpoint: EstablishedEndpoint) -> Result<(FrameChannel, RunningEndpoint)> {
    let io = PacketIo::direct(endpoint.socket, endpoint.peer)?;
    let (channel, app) = h3_channel::channel();
    let (stop, stopped) = oneshot::channel();
    let driver = Driver {
        conn: endpoint.conn,
        io,
        h3: endpoint.h3,
        role: Role::Single {
            server: endpoint.server,
        },
        idle_timeout: Duration::from_secs(10),
        path: endpoint.path,
        max_frame_size: endpoint.max_frame_size,
    };
    Ok((
        channel,
        (
            stop,
            tokio::spawn(driver.run(app, async move {
                let _ = stopped.await;
            })),
        ),
    ))
}

pub async fn connect(
    peer: SocketAddr,
    server_name: &str,
    path: &str,
    tls: SslContextBuilder,
    limits: Limits,
) -> Result<Connected> {
    connect_checked(peer, server_name, path, tls, limits, |_| Ok(())).await
}

/// Check the completed TLS handshake before sending the HTTP/3 request.
pub async fn connect_checked(
    peer: SocketAddr,
    server_name: &str,
    path: &str,
    tls: SslContextBuilder,
    limits: Limits,
    check_tls: impl FnOnce(&SslRef) -> Result<()>,
) -> Result<Connected> {
    connect_observed(peer, server_name, path, tls, limits, None, check_tls).await
}

/// Use the same pre-request verification with a client pool's local counters.
pub async fn connect_observed(
    peer: SocketAddr,
    server_name: &str,
    path: &str,
    tls: SslContextBuilder,
    limits: Limits,
    counters: Option<Arc<TransportCounters>>,
    check_tls: impl FnOnce(&SslRef) -> Result<()>,
) -> Result<Connected> {
    connect_tracked(
        peer,
        server_name,
        path,
        tls,
        limits,
        (counters, None),
        check_tls,
    )
    .await
}

/// Keep the pool's optional lifetime receiver until the packet driver exits.
/// Its value never cancels a connection still serving application streams.
pub async fn connect_tracked(
    peer: SocketAddr,
    server_name: &str,
    path: &str,
    tls: SslContextBuilder,
    limits: Limits,
    (counters, lifetime): (
        Option<Arc<TransportCounters>>,
        Option<watch::Receiver<bool>>,
    ),
    check_tls: impl FnOnce(&SslRef) -> Result<()>,
) -> Result<Connected> {
    let bind_ip = match (peer.is_ipv4(), peer.ip().is_loopback()) {
        (true, true) => IpAddr::V4(Ipv4Addr::LOCALHOST),
        (false, true) => IpAddr::V6(Ipv6Addr::LOCALHOST),
        (true, false) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        (false, false) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    };
    let socket = UdpSocket::bind(SocketAddr::new(bind_ip, 0)).await?;
    socket
        .connect(peer)
        .await
        .map_err(|e| network_error(e.into()))?;
    let mut io = PacketIo::direct(socket, peer)?;
    io.counters = counters;
    let mut config = transport_config(tls, limits, io.sender.lock().await.can_probe())?;
    let id = random_id()?;
    let mut conn = quiche::connect_with_buffer_factory::<BodyBuffers>(
        Some(server_name),
        &quiche::ConnectionId::from_ref(&id),
        io.local,
        peer,
        &mut config,
    )?;
    let ssl: &mut SslRef = conn.as_mut();
    ssl.set_enable_ech_grease(true);
    if let Err(error) = handshake(&mut conn, &mut io, limits.handshake_timeout).await {
        // TLS verification failure queues a QUIC close. Send it before dropping
        // the socket so the peer can release its pre-authentication admission.
        let _ = io.flush(&mut conn).await;
        return Err(error);
    }
    if let Err(error) = check_tls(conn.as_mut()) {
        let _ = conn.close(true, 0x100, b""); // H3_NO_ERROR, no request was opened.
        let _ = io.flush(&mut conn).await;
        return Err(error);
    }
    let binding = binding(&mut conn)?;
    let peer_certificate_der = conn.peer_cert().map(<[u8]>::to_vec);
    let mut h3 = h3_connection(&mut conn)?;
    let stream = driver::request(&mut h3, &mut conn, server_name, path)?;
    let stop = Arc::new(tokio::sync::Notify::new());
    let (role, requester) = Role::client(&conn, server_name, binding, stop.clone());
    ensure!(stream == 0, "unexpected first H3 stream");
    let (channel, app) = h3_channel::channel();
    let driver = Driver {
        conn,
        io,
        h3,
        role,
        idle_timeout: limits.idle_timeout,
        path: path.to_owned(),
        max_frame_size: limits.max_frame_size,
    };
    tokio::spawn(async move {
        let result = driver.run(app, stop.notified_owned()).await;
        drop(lifetime);
        result
    });
    Ok(Connected {
        channel,
        binding,
        peer,
        peer_certificate_der,
        admission: None,
        requester,
    })
}

/// Per-listener or per-client-pool aggregate diagnostics. The packet queue high water mark
/// is sampled live. QUIC statistics are collected once per finished driver.
#[derive(Debug, Default)]
pub struct TransportCounters {
    pub peak_queued: AtomicU64,
    pub received: AtomicU64,
    pub sent: AtomicU64,
    pub datagrams_sent: AtomicU64,
    pub datagrams_received: AtomicU64,
    pub datagrams_lost: AtomicU64,
    pub datagrams_evicted: AtomicU64,
    pub datagrams_unread: AtomicU64,
    pub lost: AtomicU64,
    pub retransmitted_bytes: AtomicU64,
    pub inbound_datagram_drops: AtomicU64,
    pub outbound_datagram_drops: AtomicU64,
    pub outbound_datagram_waits: AtomicU64,
}

impl TransportCounters {
    fn finish(&self, conn: &Transport, extracted: usize) {
        let stats = conn.stats();
        // quiche counts every admitted DATAGRAM, including a frame later
        // displaced by a full receive queue. Separate those from shutdown.
        let unread = conn.dgram_recv_queue_len();
        let evicted = stats
            .dgram_recv
            .saturating_sub(extracted)
            .saturating_sub(unread);
        self.datagrams_sent
            .fetch_add(stats.dgram_sent as u64, Ordering::Relaxed);
        self.datagrams_received
            .fetch_add(stats.dgram_recv as u64, Ordering::Relaxed);
        self.datagrams_lost.fetch_add(
            conn.path_stats().map(|p| p.dgram_lost as u64).sum(),
            Ordering::Relaxed,
        );
        self.datagrams_evicted
            .fetch_add(evicted as u64, Ordering::Relaxed);
        self.datagrams_unread
            .fetch_add(unread as u64, Ordering::Relaxed);
        // Publish that at least one finished driver contributed packet totals.
        self.received
            .fetch_add(stats.recv as u64, Ordering::Release);
        self.sent.fetch_add(stats.sent as u64, Ordering::Relaxed);
        self.lost.fetch_add(stats.lost as u64, Ordering::Relaxed);
        self.retransmitted_bytes
            .fetch_add(stats.stream_retrans_bytes, Ordering::Relaxed);
    }
}

struct Route {
    peer: SocketAddr,
    packets: mpsc::Sender<BytesMut>,
    storage: BytesMut,
    queued_bytes: Arc<AtomicUsize>,
    primary: bool,
}

impl Route {
    fn enqueue(&mut self, packet: &[u8], drops: &AtomicU64) -> usize {
        // A busy connection must never block the shared UDP listener.
        match self.packets.try_reserve() {
            Ok(slot) => {
                // Both connection IDs have the same single producer. The
                // receiver can only decrease the total between these calls.
                let size = packet.len();
                if self.queued_bytes.load(Ordering::Relaxed) + size > QUEUED_BYTES {
                    drops.fetch_add(1, Ordering::Relaxed);
                    return QUEUED_BYTES;
                }
                // Keep the remaining space local to this route. A burst of
                // packets can share an allocation but never mutable bytes.
                if self.storage.capacity() < packet.len() {
                    self.storage =
                        BytesMut::with_capacity(if packet.len() < 1200 { 4096 } else { 32 * 1024 });
                }
                self.storage.extend_from_slice(packet);
                let used = self.queued_bytes.fetch_add(size, Ordering::Relaxed) + size;
                slot.send(self.storage.split());
                used
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                drops.fetch_add(1, Ordering::Relaxed);
                QUEUED_BYTES
            }
            Err(mpsc::error::TrySendError::Closed(_)) => 0,
        }
    }
}

/// Serve one UDP listener. Each QUIC connection has one bounded packet
/// queue. Each request gets an independent application channel and permit.
/// Normal stop notifies and joins all connection drivers.
pub async fn serve(
    socket: UdpSocket,
    tls: SslContextBuilder,
    options: ServeOptions,
    accepted: mpsc::Sender<Connected>,
    stop: oneshot::Receiver<()>,
) -> Result<()> {
    serve_with_admission(socket, tls, options, accepted, stop, |_| Some(())).await
}

/// Reserve caller-owned shared connection capacity before QUIC/TLS allocation.
/// The reservation lives until the connection driver has finished, including
/// failed handshakes, a blocked acceptance queue and normal shutdown.
pub async fn serve_with_admission<F, G>(
    socket: UdpSocket,
    tls: SslContextBuilder,
    options: ServeOptions,
    accepted: mpsc::Sender<Connected>,
    stop: oneshot::Receiver<()>,
    admit: F,
) -> Result<()>
where
    F: Fn(SocketAddr) -> Option<G>,
    G: Send + 'static,
{
    serve_observed(socket, tls, options, accepted, stop, Arc::default(), admit).await
}

/// As `serve_with_admission`, with counters owned by the caller.
pub async fn serve_observed<F, G>(
    socket: impl Into<ServerSocket>,
    tls: SslContextBuilder,
    options: ServeOptions,
    accepted: mpsc::Sender<Connected>,
    mut stop: oneshot::Receiver<()>,
    counters: Arc<TransportCounters>,
    admit: F,
) -> Result<()>
where
    F: Fn(SocketAddr) -> Option<G>,
    G: Send + 'static,
{
    let (socket, sender, mut receiver) = socket.into().start()?;
    let local = socket.local_addr()?;
    let socket = Arc::new(socket);
    let mut config = transport_config(tls, options.limits, sender.can_probe())?;
    config.set_initial_max_streams_bidi(MAX_REQUESTS as u64);
    let sender = Arc::new(Mutex::new(sender));
    let mut routes: HashMap<Vec<u8>, Route> = HashMap::new();
    let mut tasks = JoinSet::new();
    let (stopping, stopped) = watch::channel(());
    loop {
        tokio::select! {
            _ = &mut stop => break,
            _ = accepted.closed() => break,
            joined = tasks.join_next(), if !tasks.is_empty() => {
                if let Some(Ok((initial, source))) = joined {
                    routes.remove(&initial);
                    routes.remove(&source);
                }
                // Closed senders also cover a cancelled/panicked connection task.
                routes.retain(|_, route| !route.packets.is_closed());
            }
            received = receiver.next(&socket) => {
                let Some((peer, packet)) = received? else { continue };
                // Short headers carry our fixed-length destination ID at byte
                // one. Borrow it for routing instead of allocating a copy on
                // every packet. quiche still parses and authenticates it.
                let mut header = None;
                let destination = if packet.first().is_some_and(|first| first & 0x80 == 0) {
                    let Some(id) = packet.get(1..=CONNECTION_ID_LEN) else { continue };
                    id
                } else {
                    let Ok(parsed) = quiche::Header::from_slice(packet, CONNECTION_ID_LEN) else {
                        continue;
                    };
                    header.insert(parsed).dcid.as_ref()
                };
                if let Some(route) = routes.get_mut(destination) {
                    if route.peer == peer {
                        let bytes = route.enqueue(packet, &options.packet_queue_drops);
                        // A single readiness notification can now supply many
                        // packets. Give the consumer a turn before overflow.
                        let queued = SERVER_PACKET_QUEUE - route.packets.capacity();
                        if queued as u64 > counters.peak_queued.load(Ordering::Relaxed) {
                            counters.peak_queued.fetch_max(queued as u64, Ordering::Relaxed);
                        }
                        if queued >= RECEIVE_BATCH || bytes >= QUEUED_BYTES / 4 {
                            tokio::task::yield_now().await;
                        }
                    }
                    continue;
                }
                let Some(header) = header else { continue };
                if header.ty != quiche::Type::Initial
                    || !quiche::version_is_supported(header.version)
                    || tasks.len() >= options.max_connections
                    || routes.values().filter(|r| r.primary && r.peer.ip() == peer.ip()).count()
                        >= options.max_connections_per_source
                {
                    continue;
                }
                let Some(connection_guard) = admit(peer) else {
                    continue;
                };
                let admission = match Arc::clone(&options.admission).try_acquire_owned() {
                    Ok(permit) => permit,
                    Err(_) => continue,
                };
                let destination = header.dcid.to_vec();
                let source = random_id()?.to_vec();
                if routes.contains_key(&source) { continue; }
                let mut conn = match quiche::accept_with_buf_factory::<BodyBuffers>(
                    &quiche::ConnectionId::from_ref(&source), None, local, peer, &mut config,
                ) {
                    Ok(conn) => conn,
                    Err(_) => continue,
                };
                if conn.recv(packet, quiche::RecvInfo { from: peer, to: local }).is_err() {
                    continue;
                }
                let (send, incoming) = mpsc::channel(SERVER_PACKET_QUEUE);
                let queued_bytes = Arc::new(AtomicUsize::new(0));
                let route = |packets, primary| Route {
                    peer, packets, primary, storage: BytesMut::new(),
                    queued_bytes: Arc::clone(&queued_bytes),
                };
                routes.insert(destination.clone(), route(send.clone(), false));
                routes.insert(source.clone(), route(send, true));
                let mut io = PacketIo {
                    socket: Arc::clone(&socket), local, peer,
                    input: Input::Routed { incoming, queued_bytes, ready: Vec::new() }, connected: false,
                    counters: Some(Arc::clone(&counters)),
                    sender: Arc::clone(&sender), peer_responded: true, recovering_mtu: false, last_probe_acked: None,
                    #[cfg(target_os = "macos")]
                    sending: None,
                };
                let accepted = accepted.clone();
                let request_admission = options.admission.clone();
                let path = options.path.clone();
                let limits = options.limits;
                let mut stopped = stopped.clone();
                tasks.spawn(async move {
                    let _connection_guard = connection_guard;
                    let result: Result<()> = async {
                        // Setup may be waiting on TLS or a full acceptance queue.
                        // A stop must cancel either before a driver is running.
                        let (h3, app, binding) = tokio::select! {
                            _ = stopped.changed() => return Ok(()),
                            result = async {
                                handshake(&mut conn, &mut io, limits.handshake_timeout).await?;
                                let binding = binding(&mut conn)?;
                                let h3 = h3_connection(&mut conn)?;
                                let (channel, app) = h3_channel::channel();
                                let connected = Connected {
                                    channel, binding, peer, peer_certificate_der: None,
                                    admission: Some(admission), requester: None,
                                };
                                accepted.send(connected).await.context("H3 session receiver closed")?;
                                Ok::<_, anyhow::Error>((h3, app, binding))
                            } => result?,
                        };
                        let role = Role::Server { accepted, admission: request_admission, binding };
                        Driver { conn, io, h3, role, path, max_frame_size: limits.max_frame_size, idle_timeout: limits.idle_timeout }
                            .run(app, async move { let _ = stopped.changed().await; }).await
                    }.await;
                    // A failed handshake/session is isolated to its own connection.
                    let _ = result;
                    (destination, source)
                });
            }
        }
    }
    stopping.send_replace(());
    while tasks.join_next().await.is_some() {}
    Ok(())
}

fn random_id() -> Result<[u8; CONNECTION_ID_LEN]> {
    let mut id = [0; CONNECTION_ID_LEN];
    SysRng
        .try_fill_bytes(&mut id)
        .context("generate QUIC connection ID")?;
    Ok(id)
}

fn transport_config(
    tls: SslContextBuilder,
    limits: Limits,
    can_probe: bool,
) -> Result<quiche::Config> {
    let mut config = quiche::Config::with_boring_ssl_ctx_builder(quiche::PROTOCOL_VERSION, tls)?;
    config.set_application_protos(h3::APPLICATION_PROTOCOL)?;
    config.set_max_idle_timeout(limits.idle_timeout.as_millis().min(u128::from(u64::MAX)) as u64);
    config.set_max_recv_udp_payload_size(MAX_UDP);
    config.set_max_send_udp_payload_size(if can_probe { MAX_UDP } else { 1350 });
    config.discover_pmtu(can_probe);
    config.set_pmtud_max_probes(2);
    config.enable_dgram(true, h3_channel::DATAGRAM_QUEUE, h3_channel::DATAGRAM_QUEUE);
    // Keep the initial credit small. Let quiche grow it on active streams:
    // a fixed 64 KiB cap stalls bulk transfers on delayed paths.
    config.set_initial_max_data(131_072);
    config.set_initial_max_stream_data_bidi_local(65_536);
    config.set_initial_max_stream_data_bidi_remote(65_536);
    config.set_initial_max_stream_data_uni(4_096);
    config.set_max_connection_window(32 * 1024 * 1024);
    config.set_max_stream_window(16 * 1024 * 1024);
    config.set_initial_max_streams_bidi(1);
    config.set_initial_max_streams_uni(3);
    config.set_disable_active_migration(true);
    // The driver does not yet schedule quiche SendInfo pacing deadlines.
    config.enable_pacing(false);
    Ok(config)
}

fn h3_connection(conn: &mut Transport) -> Result<h3::Connection> {
    let mut config = h3::Config::new()?;
    config.set_max_field_section_size(4_096);
    Ok(h3::Connection::with_transport(conn, &config)?)
}

fn binding(conn: &mut Transport) -> Result<TlsChannelBinding> {
    ensure!(conn.application_proto() == b"h3", "expected H3 ALPN");
    let ssl: &mut SslRef = conn.as_mut();
    ensure!(
        ssl.version2() == Some(SslVersion::TLS1_3),
        "expected TLS 1.3"
    );
    let mut bytes = [0; 32];
    ssl.export_keying_material(
        &mut bytes,
        std::str::from_utf8(TLS_CHANNEL_BINDING_EXPORTER_LABEL)?,
        None,
    )?;
    Ok(TlsChannelBinding::new(bytes))
}

enum Input {
    Direct(Box<batch::Receiver>),
    Routed {
        incoming: mpsc::Receiver<BytesMut>,
        queued_bytes: Arc<AtomicUsize>,
        ready: Vec<BytesMut>,
    },
}

struct PacketIo {
    socket: Arc<UdpSocket>,
    local: SocketAddr,
    peer: SocketAddr,
    input: Input,
    counters: Option<Arc<TransportCounters>>,
    connected: bool,
    sender: Arc<Mutex<batch::Sender>>,
    #[cfg(target_os = "macos")]
    sending: Option<batch::Submission>,
    peer_responded: bool,
    // A previously working packet size failed before discovery settled.
    recovering_mtu: bool,
    last_probe_acked: Option<u64>,
}

impl PacketIo {
    fn direct(socket: UdpSocket, peer: SocketAddr) -> Result<Self> {
        let sender = batch::Sender::new(&socket)?;
        Ok(Self {
            local: socket.local_addr()?,
            connected: socket.peer_addr().is_ok(),
            counters: None,
            input: Input::Direct(Box::new(batch::Receiver::new(&sender))),
            socket: Arc::new(socket),
            sender: Arc::new(Mutex::new(sender)),
            #[cfg(target_os = "macos")]
            sending: None,
            peer_responded: false,
            recovering_mtu: false,
            last_probe_acked: None,
            peer,
        })
    }

    async fn send_one(&self, packet: &[u8]) -> Result<()> {
        let sent = if self.connected {
            self.socket.send(packet).await
        } else {
            self.socket.send_to(packet, self.peer).await
        };
        match sent {
            // An unsendable discovery probe is a loss, not a TLS failure.
            Err(error) if batch::oversize(&error) && packet.len() > 1200 => Ok(()),
            other => other.map(|_| ()).map_err(Into::into),
        }
    }

    fn backlogged(&self) -> bool {
        // One full-size TCP read on a large path is about four packets.
        matches!(&self.input, Input::Routed { incoming, .. } if incoming.len() >= 4)
    }

    async fn flush_turn(&mut self, conn: &mut Transport) -> Result<bool> {
        let sender = Arc::clone(&self.sender);
        let drained = sender.lock().await.flush_turn(self, conn).await?;
        if !drained {
            // Don't hold the socket scratch buffer across a scheduling turn.
            tokio::task::yield_now().await;
        }
        Ok(drained)
    }

    async fn flush(&mut self, conn: &mut Transport) -> Result<()> {
        while !self.flush_turn(conn).await? {}
        Ok(())
    }

    // All awaits precede the first consumed datagram. It is safe to
    // cancel this future in select!, including while the TLS deadline expires.
    async fn recv(&mut self, conn: &mut Transport) -> Result<()> {
        // Give the handshake a turn as soon as TLS completes. A peer
        // rejecting our pin may send Finished and CONNECTION_CLOSE in
        // the same receive batch. No request may cross that boundary.
        let batch_size = if conn.is_established() {
            RECEIVE_BATCH
        } else {
            1
        };
        let mut receive = |packet: &mut [u8]| -> Result<bool> {
            self.peer_responded = true;
            match conn.recv(
                packet,
                quiche::RecvInfo {
                    from: self.peer,
                    to: self.local,
                },
            ) {
                Ok(_) | Err(quiche::Error::Done | quiche::Error::InvalidPacket) => {
                    Ok(conn.dgram_recv_queue_len() >= DATAGRAM_TURN)
                }
                Err(error) => Err(error.into()),
            }
        };
        match &mut self.input {
            Input::Direct(rx) => {
                for i in 0..batch_size {
                    let (addr, bytes) = if i == 0 {
                        #[cfg(target_os = "macos")]
                        if batch_size > 1 && self.connected {
                            rx.share_turn(&self.socket).await?;
                        }
                        rx.next(&self.socket).await?
                    } else {
                        match rx.ready(&self.socket) {
                            Ok(data) => data,
                            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                            Err(error) => return Err(error.into()),
                        }
                    };
                    if addr == self.peer && !bytes.is_empty() && receive(bytes)? {
                        break;
                    }
                }
            }
            Input::Routed {
                incoming,
                queued_bytes,
                ready,
            } => {
                if ready.is_empty() {
                    // Release queue capacity before spending time decrypting
                    // the batch. recv_many waits only for the first datagram.
                    // Reap an otherwise idle server's last submission without
                    // making an active listener wait for the sender.
                    #[cfg(target_os = "macos")]
                    let count = if let Some(submission) = &mut self.sending {
                        tokio::select! {
                            biased;
                            n = incoming.recv_many(ready, batch_size) => n,
                            _ = submission.complete() => return Ok(()),
                        }
                    } else {
                        incoming.recv_many(ready, batch_size).await
                    };
                    #[cfg(not(target_os = "macos"))]
                    let count = incoming.recv_many(ready, batch_size).await;
                    ensure!(count > 0, "H3 UDP listener closed");
                    let size = ready.iter().map(BytesMut::len).sum();
                    queued_bytes.fetch_sub(size, Ordering::Relaxed);
                }
                receive_routed(ready, receive)?;
            }
        }
        Ok(())
    }
}

// Packets already removed by recv_many belong to this batch. Keep the
// untouched suffix in wire order and consume it before polling the channel
// again. Only a fresh batch releases queue capacity.
fn receive_routed(
    ready: &mut Vec<BytesMut>,
    mut receive: impl FnMut(&mut [u8]) -> Result<bool>,
) -> Result<()> {
    for (index, packet) in ready.iter_mut().enumerate() {
        if receive(packet)? {
            ready.drain(..=index);
            return Ok(());
        }
    }
    ready.clear();
    Ok(())
}

async fn handshake(conn: &mut Transport, io: &mut PacketIo, deadline: Duration) -> Result<()> {
    let result = tokio::time::timeout(deadline, async {
        loop {
            io.flush(conn).await?;
            ensure!(
                !conn.is_closed() && !conn.is_draining(),
                "QUIC handshake closed"
            );
            if conn.is_established() {
                return Ok(());
            }
            let wait = conn.timeout().unwrap_or(Duration::from_secs(1));
            tokio::select! {
                received = io.recv(conn) => received?,
                _ = tokio::time::sleep(wait) => conn.on_timeout(),
            }
        }
    })
    .await;
    match result {
        Ok(Err(error)) if !io.peer_responded => Err(network_error(error)),
        Err(_) if !io.peer_responded => Err(NetworkUnavailable.into()),
        Ok(result) => result,
        Err(error) => Err(error).context("QUIC handshake timed out after peer response"),
    }
}

// A probe timeout can signal a smaller path. ACK timers alone cannot.
fn on_timeout(conn: &mut Transport, io: &mut PacketIo, validated: usize) {
    let pto = |c: &Transport| c.path_stats().find(|p| p.active).map(|p| p.total_pto_count);
    let before = pto(conn);
    conn.on_timeout();
    if pto(conn) > before {
        match conn.pmtu() {
            Some(mtu) if mtu > quiche::MIN_CLIENT_INITIAL_LEN => conn.revalidate_pmtu(),
            // quiche 0.30 can use an intermediate successful size for
            // data while pmtu() is None. Revalidation is a no-op then.
            None if validated > quiche::MIN_CLIENT_INITIAL_LEN => {
                // A lost exploratory probe is common on a working path.
                // Wait for another probe timeout with no ACK progress.
                let acked = conn.stats().acked_bytes;
                io.recovering_mtu |= io.last_probe_acked.replace(acked) == Some(acked);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod transport_tests {
    use super::*;

    #[test]
    fn datagram_pressure_keeps_unprocessed_packets_in_order() -> Result<()> {
        let mut ready: Vec<_> = (0..6u8).map(|i| BytesMut::from(&[i][..])).collect();
        let mut delivered = Vec::new();
        for remaining in [4, 2, 0] {
            receive_routed(&mut ready, |packet| {
                delivered.push(packet[0]);
                // QUIC can modify a received packet in place.
                packet[0] = 255;
                Ok(delivered.len() == 2 || delivered.len() == 4)
            })?;
            assert_eq!(ready.len(), remaining);
        }
        assert_eq!(delivered, [0, 1, 2, 3, 4, 5]);
        Ok(())
    }

    #[test]
    fn queue_drops_count_overflow_but_exclude_closed_routes() {
        let (packets, mut incoming) = mpsc::channel(1);
        let mut route = Route {
            storage: BytesMut::new(),
            queued_bytes: Arc::default(),
            peer: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            packets,
            primary: true,
        };
        let drops = AtomicU64::new(0);
        route.enqueue(b"first", &drops);
        assert_eq!(drops.load(Ordering::Relaxed), 0);
        route.enqueue(b"overflow", &drops);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert_eq!(incoming.try_recv().unwrap().as_ref(), b"first");
        route.enqueue(b"next", &drops);
        assert_eq!(incoming.try_recv().unwrap().as_ref(), b"next");
        drop(incoming);
        route.enqueue(b"late", &drops);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn byte_budget_bounds_large_packets_before_slot_limit() {
        // Leave an extra slot even when a platform's largest packets
        // exactly fill both production limits at the same time.
        let (packets, mut incoming) = mpsc::channel(QUEUED_BYTES / MAX_UDP + 1);
        let mut route = Route {
            peer: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            packets,
            storage: BytesMut::new(),
            queued_bytes: Arc::default(),
            primary: true,
        };
        let drops = AtomicU64::new(0);
        let packet = vec![0; MAX_UDP];
        for _ in 0..QUEUED_BYTES / MAX_UDP {
            route.enqueue(&packet, &drops);
        }
        assert!(route.packets.capacity() > 0);
        route.enqueue(&packet, &drops);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        let bytes = incoming.try_recv().unwrap().len();
        route.queued_bytes.fetch_sub(bytes, Ordering::Relaxed);
        route.enqueue(&packet, &drops);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert!(route.queued_bytes.load(Ordering::Relaxed) <= QUEUED_BYTES);
    }

    #[test]
    fn routed_packets_do_not_alias_when_decrypted_or_reused() {
        let (packets, mut incoming) = mpsc::channel(SERVER_PACKET_QUEUE);
        let mut route = Route {
            peer: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            packets,
            storage: BytesMut::new(),
            queued_bytes: Arc::default(),
            primary: true,
        };
        let drops = AtomicU64::new(0);
        let sizes = [64, 1350, MAX_UDP, 1200, 1280, 1452];
        for i in 0..SERVER_PACKET_QUEUE {
            route.enqueue(&vec![i as u8; sizes[i % sizes.len()]], &drops);
        }
        route.enqueue(b"overflow", &drops);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        let mut first = incoming.try_recv().unwrap();
        first.fill(0xff);
        route.enqueue(b"last", &drops);
        for i in 1..SERVER_PACKET_QUEUE {
            let packet = incoming.try_recv().unwrap();
            assert_eq!(packet.len(), sizes[i % sizes.len()]);
            assert!(packet.iter().all(|&byte| byte == i as u8));
        }
        assert_eq!(incoming.try_recv().unwrap().as_ref(), b"last");
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn protocol_errors_are_not_network_unavailability() {
        for error in [quiche::Error::TlsFail, quiche::Error::InvalidTransportParam] {
            assert!(network_error(error.into())
                .downcast_ref::<NetworkUnavailable>()
                .is_none());
        }
        assert!(
            network_error(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into())
                .downcast_ref::<NetworkUnavailable>()
                .is_some()
        );
    }
}
