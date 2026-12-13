//! Explicit, single-request HTTP/3 transport for Maverick sessions.
//! Authentication and target policy remain in the client/server session layers.

#![forbid(unsafe_code)]

use anyhow::{bail, ensure, Context, Result};
use boring::ssl::{SslContextBuilder, SslRef, SslVersion};
use bytes::{Buf, Bytes, BytesMut};
use maverick_core::auth::{TlsChannelBinding, TLS_CHANNEL_BINDING_EXPORTER_LABEL};
use maverick_core::frame::{Frame, FRAME_HEADER_LEN};
use maverick_core::h3_channel::{self, FrameChannel, TransportChannel};
use quiche::h3::{self, Header, NameValue};
use rand::{rngs::SysRng, TryRng};
use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, watch, Mutex, OwnedSemaphorePermit, Semaphore};
use tokio::task::{JoinHandle, JoinSet};

mod batch;

const MAX_UDP: usize = 8_192;
const CONNECTION_ID_LEN: usize = 16;
// Delayed traffic can arrive in bursts larger than one receive turn.
// Even jumbo packets occupy at most 1 MiB of queued payload per connection.
const SERVER_PACKET_QUEUE: usize = 128;
const RECEIVE_BATCH: usize = 64;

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
    pub conn: quiche::Connection,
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
        app,
        server: endpoint.server,
        path: endpoint.path,
        max_frame_size: endpoint.max_frame_size,
    };
    Ok((
        channel,
        (
            stop,
            tokio::spawn(driver.run(async move {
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
    let mut config = transport_config(tls, limits, io.sender.lock().await.can_probe())?;
    let id = random_id()?;
    let mut conn = quiche::connect(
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
    let stream = h3.send_request(
        &mut conn,
        &[
            Header::new(b":method", b"POST"),
            Header::new(b":scheme", b"https"),
            Header::new(b":authority", server_name.as_bytes()),
            Header::new(b":path", path.as_bytes()),
            Header::new(b"content-type", b"application/octet-stream"),
        ],
        false,
    )?;
    ensure!(stream == 0, "unexpected first H3 stream");
    let (channel, app) = h3_channel::channel();
    tokio::spawn(
        Driver {
            conn,
            io,
            h3,
            app,
            server: false,
            path: path.to_owned(),
            max_frame_size: limits.max_frame_size,
        }
        .run(std::future::pending()),
    );
    Ok(Connected {
        channel,
        binding,
        peer,
        peer_certificate_der,
        admission: None,
    })
}

struct Route {
    peer: SocketAddr,
    packets: mpsc::Sender<Vec<u8>>,
    primary: bool,
}

impl Route {
    fn enqueue(&self, packet: &[u8], drops: &AtomicU64) {
        // A busy connection must never block the shared UDP listener.
        match self.packets.try_reserve() {
            Ok(slot) => slot.send(packet.to_vec()),
            Err(mpsc::error::TrySendError::Full(_)) => {
                drops.fetch_add(1, Ordering::Relaxed);
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {}
        }
    }
}

/// Serve one UDP listener. Each connection owns one request/session and one
/// bounded packet queue. Normal stop notifies and joins its drivers; dropping
/// this task aborts them.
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
    mut stop: oneshot::Receiver<()>,
    admit: F,
) -> Result<()>
where
    F: Fn(SocketAddr) -> Option<G>,
    G: Send + 'static,
{
    let local = socket.local_addr()?;
    let socket = Arc::new(socket);
    let sender = batch::Sender::new(&socket)?;
    let mut config = transport_config(tls, options.limits, sender.can_probe())?;
    let mut receiver = batch::Receiver::new(&sender);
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
                let (peer, packet) = received?;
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
                if let Some(route) = routes.get(destination) {
                    if route.peer == peer {
                        route.enqueue(packet, &options.packet_queue_drops);
                        // A single readiness notification can now supply many
                        // packets. Give the consumer a turn before overflow.
                        if route.packets.capacity() <= SERVER_PACKET_QUEUE - RECEIVE_BATCH {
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
                let mut conn = match quiche::accept(
                    &quiche::ConnectionId::from_ref(&source), None, local, peer, &mut config,
                ) {
                    Ok(conn) => conn,
                    Err(_) => continue,
                };
                if conn.recv(packet, quiche::RecvInfo { from: peer, to: local }).is_err() {
                    continue;
                }
                let (send, incoming) = mpsc::channel(SERVER_PACKET_QUEUE);
                routes.insert(destination.clone(), Route { peer, packets: send.clone(), primary: false });
                routes.insert(source.clone(), Route { peer, packets: send, primary: true });
                let mut io = PacketIo {
                    socket: Arc::clone(&socket), local, peer,
                    input: Input::Routed(incoming), connected: false,
                    sender: Arc::clone(&sender), peer_responded: true,
                };
                let accepted = accepted.clone();
                let path = options.path.clone();
                let limits = options.limits;
                let mut stopped = stopped.clone();
                tasks.spawn(async move {
                    let _connection_guard = connection_guard;
                    let result: Result<()> = async {
                        // Setup may be waiting on TLS or a full acceptance queue.
                        // A stop must cancel either before a driver is running.
                        let (h3, app) = tokio::select! {
                            _ = stopped.changed() => return Ok(()),
                            result = async {
                                handshake(&mut conn, &mut io, limits.handshake_timeout).await?;
                                let binding = binding(&mut conn)?;
                                let h3 = h3_connection(&mut conn)?;
                                let (channel, app) = h3_channel::channel();
                                let connected = Connected {
                                    channel, binding, peer, peer_certificate_der: None,
                                    admission: Some(admission),
                                };
                                accepted.send(connected).await.context("H3 session receiver closed")?;
                                Ok::<_, anyhow::Error>((h3, app))
                            } => result?,
                        };
                        Driver { conn, io, h3, app, server: true, path, max_frame_size: limits.max_frame_size }
                            .run(async move { let _ = stopped.changed().await; }).await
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

fn h3_connection(conn: &mut quiche::Connection) -> Result<h3::Connection> {
    let mut config = h3::Config::new()?;
    config.set_max_field_section_size(4_096);
    Ok(h3::Connection::with_transport(conn, &config)?)
}

fn binding(conn: &mut quiche::Connection) -> Result<TlsChannelBinding> {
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
    Routed(mpsc::Receiver<Vec<u8>>),
}

struct PacketIo {
    socket: Arc<UdpSocket>,
    local: SocketAddr,
    peer: SocketAddr,
    input: Input,
    connected: bool,
    sender: Arc<Mutex<batch::Sender>>,
    peer_responded: bool,
}

impl PacketIo {
    fn direct(socket: UdpSocket, peer: SocketAddr) -> Result<Self> {
        let sender = batch::Sender::new(&socket)?;
        Ok(Self {
            local: socket.local_addr()?,
            connected: socket.peer_addr().is_ok(),
            input: Input::Direct(Box::new(batch::Receiver::new(&sender))),
            socket: Arc::new(socket),
            sender: Arc::new(Mutex::new(sender)),
            peer_responded: false,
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

    async fn flush(&self, conn: &mut quiche::Connection) -> Result<()> {
        // Serialize each flush to avoid contention on the shared socket.
        self.sender.lock().await.flush(self, conn).await
    }

    // The only await precedes the first consumed datagram. It is safe to
    // cancel this future in select!, including while the TLS deadline expires.
    async fn recv(&mut self, conn: &mut quiche::Connection) -> Result<()> {
        // Give the handshake a turn as soon as TLS completes. A peer
        // rejecting our pin may send Finished and CONNECTION_CLOSE in
        // the same receive batch. No request may cross that boundary.
        let batch_size = if conn.is_established() {
            RECEIVE_BATCH
        } else {
            1
        };
        let mut receive = |packet: &mut [u8]| -> Result<()> {
            self.peer_responded = true;
            match conn.recv(
                packet,
                quiche::RecvInfo {
                    from: self.peer,
                    to: self.local,
                },
            ) {
                Ok(_) | Err(quiche::Error::Done | quiche::Error::InvalidPacket) => Ok(()),
                Err(error) => Err(error.into()),
            }
        };
        match &mut self.input {
            Input::Direct(rx) => {
                for i in 0..batch_size {
                    let (addr, bytes) = if i == 0 {
                        rx.next(&self.socket).await?
                    } else {
                        match rx.ready(&self.socket) {
                            Ok(data) => data,
                            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                            Err(error) => return Err(error.into()),
                        }
                    };
                    if addr == self.peer && !bytes.is_empty() {
                        receive(bytes)?;
                    }
                }
            }
            Input::Routed(incoming) => {
                let mut packet = incoming.recv().await.context("H3 UDP listener closed")?;
                receive(&mut packet)?;
                for _ in 1..batch_size {
                    let Ok(mut packet) = incoming.try_recv() else {
                        break;
                    };
                    receive(&mut packet)?;
                }
            }
        }
        Ok(())
    }
}

async fn handshake(
    conn: &mut quiche::Connection,
    io: &mut PacketIo,
    deadline: Duration,
) -> Result<()> {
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

// Only a probe timeout, not an ACK timer, is evidence that a previously
// usable large packet might be black-holed. Revalidation immediately
// returns normal sends to the QUIC minimum while quiche probes again.
fn on_timeout(conn: &mut quiche::Connection) {
    let pto = |c: &quiche::Connection| c.path_stats().find(|p| p.active).map(|p| p.total_pto_count);
    let before = pto(conn);
    conn.on_timeout();
    if conn.pmtu().is_some_and(|mtu| mtu > 1200) && pto(conn) > before {
        conn.revalidate_pmtu();
    }
}

struct Driver {
    conn: quiche::Connection,
    io: PacketIo,
    h3: h3::Connection,
    app: TransportChannel,
    server: bool,
    path: String,
    max_frame_size: usize,
}

impl Driver {
    async fn run(mut self, stop: impl Future<Output = ()>) -> Result<()> {
        tokio::pin!(stop);
        let mut wire_in = BytesMut::new();
        let mut pending_in = None;
        let mut wire_out = Bytes::new();
        let mut end_out = false;
        let mut fin_sent = false;
        let mut app_finished = false;
        let mut client_done = None;
        let mut end_in = false;
        let mut end_delivered = false;
        let mut body_readable = false;
        let mut headers = false;
        let mut response_pending = false;
        let mut can_send = !self.server;
        let mut datagrams_open = true;
        let mut validated = self.conn.pmtu().unwrap_or(1200);
        let inbound = self.app.inbound.clone();
        loop {
            loop {
                let (stream, event) = match self.h3.poll(&mut self.conn) {
                    Ok(event) => event,
                    Err(h3::Error::Done) => break,
                    Err(error) => return Err(error.into()),
                };
                if matches!(event, h3::Event::GoAway) {
                    // RFC 9114 section 5.2: server IDs at/below our sole request
                    // reject it. A higher ID lets stream 0 finish; client IDs
                    // refer only to pushes, which this carrier never creates.
                    ensure!(
                        self.server || stream > 0,
                        "server rejected H3 request with GOAWAY"
                    );
                    continue;
                }
                ensure!(stream == 0, "unexpected H3 stream");
                match event {
                    h3::Event::Headers { list, .. } => {
                        ensure!(!headers, "unexpected extra H3 headers");
                        let value =
                            |name: &[u8]| list.iter().find(|h| h.name() == name).map(|h| h.value());
                        if self.server {
                            if value(b":method") != Some(b"POST".as_slice())
                                || value(b":path") != Some(self.path.as_bytes())
                            {
                                // No application frames have been delivered. This
                                // connection carries only the rejected request.
                                let _ = self.conn.close(true, 0x10b, b""); // H3_REQUEST_REJECTED
                                self.io.flush(&mut self.conn).await?;
                                bail!("unknown H3 request");
                            }
                            response_pending = true;
                        } else {
                            ensure!(
                                value(b":status") == Some(b"200".as_slice()),
                                "H3 request rejected"
                            );
                        }
                        headers = true;
                    }
                    h3::Event::PriorityUpdate => {
                        ensure!(self.server, "unexpected server priority update");
                        // There is only one request to schedule. Consume the hint
                        // without treating it as a Maverick frame or authorization.
                        self.h3.take_last_priority_update(stream)?;
                    }
                    h3::Event::Data => body_readable = true,
                    h3::Event::Finished => end_in = true,
                    h3::Event::Reset(_) => return Ok(()),
                    _ => bail!("unexpected H3 event"),
                }
            }
            if response_pending {
                match self.h3.send_response(
                    &mut self.conn,
                    0,
                    &[Header::new(b":status", b"200")],
                    false,
                ) {
                    Ok(()) => {
                        response_pending = false;
                        can_send = true;
                    }
                    Err(h3::Error::StreamBlocked | h3::Error::Done) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            while let Some(event) = self.conn.path_event_next() {
                if let quiche::PathEvent::PmtuUpdated { pmtu, .. } = event {
                    validated = pmtu;
                }
            }
            if self.h3.dgram_enabled_by_peer(&self.conn) {
                let capacity = self
                    .conn
                    .dgram_max_writable_len()
                    // A probe changes quiche's send ceiling before its ACK. Leave
                    // room for the QUIC header, AEAD tag and DATAGRAM framing.
                    .map(|n| {
                        n.saturating_sub(1)
                            .min(validated.saturating_sub(64))
                            .min(h3_channel::MAX_NATIVE_UDP_PAYLOAD)
                    });
                self.app.datagrams.available.send_if_modified(|current| {
                    if *current == capacity {
                        false
                    } else {
                        *current = capacity;
                        true
                    }
                });
            }
            // Unreliable traffic cannot block reliable control or grow a queue.
            // The session enables delivery only after authentication/target approval.
            for _ in 0..h3_channel::DATAGRAM_QUEUE {
                match self.conn.dgram_recv_buf() {
                    Ok(packet) => {
                        if self
                            .app
                            .datagrams
                            .enabled
                            .load(std::sync::atomic::Ordering::Acquire)
                        {
                            if let Some(payload) = http_datagram_payload(&packet) {
                                let offset = packet.len() - payload.len();
                                let _ = self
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
            if can_send && !wire_out.is_empty() {
                match self.h3.send_body(&mut self.conn, 0, &wire_out, end_out) {
                    Ok(written) => {
                        wire_out.advance(written);
                        if wire_out.is_empty() && end_out {
                            fin_sent = true;
                            self.app.outbound.close();
                        }
                    }
                    Err(h3::Error::Done | h3::Error::StreamBlocked) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            if pending_in.is_none() && !end_delivered {
                if let Some(frame) = Frame::decode_from(&mut wire_in, self.max_frame_size)? {
                    pending_in = Some(Some(frame));
                } else if headers && body_readable {
                    let capacity =
                        (64 * 1024).min(self.max_frame_size + FRAME_HEADER_LEN - wire_in.len());
                    let buf = bytes::BufMut::limit(&mut wire_in, capacity);
                    match self.h3.recv_body_buf(&mut self.conn, 0, buf) {
                        Ok(0) | Err(h3::Error::Done) => {
                            body_readable = false;
                            continue;
                        }
                        Ok(_) => continue,
                        Err(error) => return Err(error.into()),
                    }
                } else if end_in {
                    ensure!(wire_in.is_empty(), "truncated Maverick frame");
                    pending_in = Some(None);
                }
            }
            // A peer close can arrive while application delivery is backpressured.
            // Drain complete buffered frames and the HTTP EOF before dropping them.
            if (self.conn.is_closed() || self.conn.is_draining())
                && pending_in.is_none()
                && !body_readable
            {
                ensure!(
                    wire_in.is_empty(),
                    "H3 transport closed with an incomplete frame"
                );
                return Ok(());
            }
            self.io.flush(&mut self.conn).await?;
            // quiche 0.30 collects an opened bidirectional stream only after its
            // receive FIN is consumed and all sent bytes are ACKed. Merely
            // stream_closed()/send_body(fin=true) does not establish delivery.
            // Put FIN on the final nonempty DATA write so its last byte and FIN
            // are acknowledged together, then use the public collected-state API.
            if fin_sent
                && app_finished
                && matches!(
                    self.conn.stream_capacity(0),
                    Err(quiche::Error::InvalidStreamState(0))
                )
            {
                // The last ACK can be lost during concurrent transfers. Keep
                // the client able to ACK the server's retransmitted FIN until
                // its close arrives or a bounded grace period elapses.
                let now = tokio::time::Instant::now();
                if self.server
                    || *client_done.get_or_insert(now + Duration::from_millis(250)) <= now
                {
                    let _ = self.conn.close(true, 0x100, b"");
                    self.io.flush(&mut self.conn).await?;
                    return Ok(());
                }
            }
            let mut wait = self.conn.timeout().unwrap_or(Duration::from_secs(1));
            if let Some(deadline) = client_done {
                wait = wait.min(deadline.saturating_duration_since(tokio::time::Instant::now()));
            }
            tokio::select! {
                _ = &mut stop => {
                    let _ = self.conn.close(true, 0x100, b"");
                    self.io.flush(&mut self.conn).await?;
                    return Ok(());
                }
                _ = inbound.closed(), if !app_finished && (!self.server || fin_sent) => {
                    // The client normally consumes HTTP EOF before dropping its
                    // receiver. Earlier closure cancels a download, including
                    // after upload FIN has disabled outbound.recv(None).
                    if !self.server && !end_in {
                        let _ = self.conn.close(true, 0x10c, b"");
                        self.io.flush(&mut self.conn).await?;
                        return Ok(());
                    }
                    app_finished = true;
                }
                received = self.io.recv(&mut self.conn) => received?,
                _ = tokio::time::sleep(wait) => on_timeout(&mut self.conn),
                frame = self.app.outbound.recv(), if wire_out.is_empty() && !end_out => {
                    match frame {
                        Some((frame, end)) => { wire_out = frame.encode(self.max_frame_size)?; end_out = end; }
                        None => {
                            let _ = self.conn.close(true, 0x10c, b"");
                            self.io.flush(&mut self.conn).await?;
                            return Ok(());
                        }
                    }
                }
                packet = self.app.datagrams.outbound.recv(), if datagrams_open && can_send => {
                    match packet {
                        Some(packet) if packet.len() <= h3_channel::MAX_NATIVE_UDP_PAYLOAD
                            && self.app.datagrams.enabled.load(std::sync::atomic::Ordering::Acquire)
                            && self.h3.dgram_enabled_by_peer(&self.conn) => {
                            let mut wire = Vec::with_capacity(packet.len() + 1);
                            wire.push(0); // RFC 9297 Quarter Stream ID for request 0.
                            wire.extend_from_slice(&packet);
                            match self.conn.dgram_send_buf(wire) {
                                Ok(()) | Err(quiche::Error::Done | quiche::Error::BufferTooShort) => {}
                                Err(error) => return Err(error.into()),
                            }
                        }
                        Some(_) => {}
                        None => datagrams_open = false,
                    }
                }
                permit = inbound.reserve(), if pending_in.is_some() => {
                    match permit {
                        Ok(permit) => {
                            let frame = pending_in.take().expect("pending frame");
                            end_delivered = frame.is_none();
                            permit.send(Ok(frame));
                        }
                        Err(_) => { pending_in = None; end_delivered = true; }
                    }
                }
            }
        }
    }
}

fn http_datagram_payload(packet: &[u8]) -> Option<&[u8]> {
    let first = *packet.first()?;
    let length = 1usize << (first >> 6);
    if first & 0x3f != 0 || packet.len() < length || packet[1..length].iter().any(|b| *b != 0) {
        return None;
    }
    let payload = &packet[length..];
    (payload.len() <= h3_channel::MAX_NATIVE_UDP_PAYLOAD).then_some(payload)
}

#[cfg(test)]
mod datagram_tests {
    use super::*;

    #[test]
    fn queue_drops_count_overflow_but_exclude_closed_routes() {
        let (packets, mut incoming) = mpsc::channel(1);
        let route = Route {
            peer: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            packets,
            primary: true,
        };
        let drops = AtomicU64::new(0);
        route.enqueue(b"first", &drops);
        assert_eq!(drops.load(Ordering::Relaxed), 0);
        route.enqueue(b"overflow", &drops);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert_eq!(incoming.try_recv().unwrap(), b"first");
        route.enqueue(b"next", &drops);
        assert_eq!(incoming.try_recv().unwrap(), b"next");
        drop(incoming);
        route.enqueue(b"late", &drops);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn only_request_zero_datagrams_fit_the_native_envelope() {
        assert_eq!(http_datagram_payload(&[0]), Some(&[][..]));
        for prefix in [
            vec![0],
            vec![0x40, 0],
            vec![0x80, 0, 0, 0],
            vec![0xc0, 0, 0, 0, 0, 0, 0, 0],
        ] {
            let mut wire = prefix;
            wire.extend_from_slice(&[5; h3_channel::MAX_NATIVE_UDP_PAYLOAD]);
            assert_eq!(
                http_datagram_payload(&wire).unwrap().len(),
                h3_channel::MAX_NATIVE_UDP_PAYLOAD
            );
            wire.push(5);
            assert!(http_datagram_payload(&wire).is_none());
        }
        for invalid in [
            &[][..],
            &[1, 9],
            &[0x40],
            &[0x40, 1],
            &[0x80, 0, 0],
            &[0xc0, 0, 0, 0, 0, 0, 0, 1],
        ] {
            assert!(http_datagram_payload(invalid).is_none());
        }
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
