mod diagnostics;
#[cfg(feature = "experimental-h3")]
mod study;

use diagnostics::UdpObservation;
use std::net::{Ipv4Addr, Ipv6Addr};

use crate::diagnostics::LocalFailure;
use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use bytes::{Buf, BufMut, Bytes, BytesMut};
use maverick_core::frame::{TargetAddr, UdpPacketPayload};
use maverick_core::ClientConfig;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::{mpsc, OwnedSemaphorePermit, Semaphore};

use crate::transport::UdpRoute;
use crate::ClientTunnelPool;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SocksRequest {
    pub command: SocksCommand,
    pub target: TargetAddr,
    pub port: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SocksCommand {
    Connect,
    UdpAssociate,
}

pub async fn read_connect_request<S>(stream: &mut S) -> Result<SocksRequest>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let request = read_request(stream).await?;
    if request.command != SocksCommand::Connect {
        bail!("expected SOCKS CONNECT request");
    }
    Ok(request)
}

pub async fn read_request<S>(stream: &mut S) -> Result<SocksRequest>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    negotiate_method(stream).await?;
    read_command(stream).await
}

pub(super) async fn negotiate_method<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
) -> Result<()> {
    let mut header = [0u8; 2];
    stream.read_exact(&mut header).await?;
    if header[0] != 0x05 {
        stream.write_all(&[0x05, 0xFF]).await?;
        bail!("unsupported SOCKS version");
    }
    let mut methods = vec![0u8; header[1] as usize];
    stream.read_exact(&mut methods).await?;
    if !methods.contains(&0x00) {
        stream.write_all(&[0x05, 0xFF]).await?;
        bail!("SOCKS no-auth method not offered");
    }
    stream.write_all(&[0x05, 0x00]).await?;
    Ok(())
}

pub(super) async fn read_command<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
) -> Result<SocksRequest> {
    let mut req = [0u8; 4];
    stream.read_exact(&mut req).await?;
    if req[0] != 0x05 {
        write_reply(stream, 0x01).await?;
        bail!("unsupported SOCKS request version");
    }
    let command = match req[1] {
        0x01 => SocksCommand::Connect,
        0x03 => SocksCommand::UdpAssociate,
        _ => {
            write_reply(stream, 0x07).await?;
            bail!("unsupported SOCKS command");
        }
    };
    if req[2] != 0x00 {
        write_reply(stream, 0x01).await?;
        bail!("malformed SOCKS request");
    }

    let target = match req[3] {
        0x01 => {
            let mut octets = [0u8; 4];
            stream.read_exact(&mut octets).await?;
            TargetAddr::Ipv4(Ipv4Addr::from(octets))
        }
        0x03 => {
            let len = stream.read_u8().await? as usize;
            if len == 0 {
                write_reply(stream, 0x04).await?;
                bail!("empty domain");
            }
            let mut domain = vec![0u8; len];
            stream.read_exact(&mut domain).await?;
            let Ok(name) = String::from_utf8(domain) else {
                write_reply(stream, 0x04).await?;
                bail!("invalid domain");
            };
            TargetAddr::Domain(name)
        }
        0x04 => {
            let mut octets = [0u8; 16];
            stream.read_exact(&mut octets).await?;
            TargetAddr::Ipv6(Ipv6Addr::from(octets))
        }
        _ => {
            write_reply(stream, 0x08).await?;
            bail!("unsupported address type");
        }
    };
    let port = stream.read_u16().await?;
    Ok(SocksRequest {
        command,
        target,
        port,
    })
}

pub async fn write_success<S>(stream: &mut S) -> Result<()>
where
    S: AsyncWrite + Unpin,
{
    write_reply(stream, 0x00).await
}

pub async fn write_udp_associate_success<S>(stream: &mut S, bind_addr: SocketAddr) -> Result<()>
where
    S: AsyncWrite + Unpin,
{
    match bind_addr {
        SocketAddr::V4(addr) => {
            let mut reply = Vec::with_capacity(10);
            reply.extend_from_slice(&[0x05, 0x00, 0x00, 0x01]);
            reply.extend_from_slice(&addr.ip().octets());
            reply.extend_from_slice(&addr.port().to_be_bytes());
            stream.write_all(&reply).await?;
        }
        SocketAddr::V6(addr) => {
            let mut reply = Vec::with_capacity(22);
            reply.extend_from_slice(&[0x05, 0x00, 0x00, 0x04]);
            reply.extend_from_slice(&addr.ip().octets());
            reply.extend_from_slice(&addr.port().to_be_bytes());
            stream.write_all(&reply).await?;
        }
    }
    stream.flush().await?;
    Ok(())
}

pub async fn write_failure<S>(stream: &mut S) -> Result<()>
where
    S: AsyncWrite + Unpin,
{
    write_reply(stream, 0x05).await
}

pub(crate) async fn write_reply<S>(stream: &mut S, code: u8) -> Result<()>
where
    S: AsyncWrite + Unpin,
{
    stream
        .write_all(&[0x05, code, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
        .await?;
    stream.flush().await?;
    Ok(())
}

pub async fn serve_udp_associate(
    control: TcpStream,
    config: Arc<ClientConfig>,
    flow_permit: OwnedSemaphorePermit,
    control_peer: Option<SocketAddr>,
) -> Result<()> {
    crate::reject_retired_v1_h3(&config)?;
    let tunnel_pool = Arc::new(ClientTunnelPool::new(config));
    let result =
        serve_udp_associate_with_pool(control, Arc::clone(&tunnel_pool), flow_permit, control_peer)
            .await;
    tunnel_pool.shutdown();
    result
}

pub(crate) async fn serve_udp_associate_with_pool(
    mut control: TcpStream,
    tunnel_pool: Arc<ClientTunnelPool>,
    _flow_permit: OwnedSemaphorePermit,
    control_peer: Option<SocketAddr>,
) -> Result<()> {
    crate::reject_retired_v1_h3(tunnel_pool.config())?;
    let route = UdpRoute::configured(tunnel_pool.config());
    if route == UdpRoute::Unsupported {
        return write_reply(&mut control, 0x07).await;
    }
    let socket = UdpSocket::bind(udp_relay_bind_addr(control.local_addr()?)).await?;
    if route != UdpRoute::H2Legacy {
        return serve_session_udp_associate(
            control,
            socket,
            tunnel_pool,
            _flow_permit,
            control_peer,
            route,
        )
        .await;
    }
    let bind_addr = socket.local_addr()?;
    write_udp_associate_success(&mut control, bind_addr).await?;
    let mut association: Option<(crate::udp::UdpAssociation, UdpObservation)> = None;
    // Only closure ends the association. Stray bytes on the control stream
    // must not cancel a pending exchange and leave a reply for the next packet.
    let closed = async {
        let mut control_buf = [0; 32];
        while control.read(&mut control_buf).await? != 0 {}
        Ok::<_, std::io::Error>(())
    };
    tokio::pin!(closed);
    let mut udp_buf = vec![0u8; 65_535];
    let mut associated_udp_peer = None;

    loop {
        tokio::select! {
            biased;
            result = &mut closed => {
                result?;
                break;
            }
            // The server may expire the legacy stream before our idle limit.
            // Handle an already readable close before taking the next datagram.
            _ = async { association.as_mut().unwrap().0.wait_for_idle_end().await },
                if association.is_some() => {
                association = None;
            }
            datagram = socket.recv_from(&mut udp_buf) => {
                let (len, peer) = datagram.inspect_err(|_| tunnel_pool.stats.local_failure(LocalFailure::UdpReceive))?;
                let mut accepted = associated_udp_peer;
                if !accept_udp_peer(&mut accepted, peer, control_peer) { continue; }
                let packet = match decode_udp_request(&udp_buf[..len]) {
                    Ok(packet) => packet,
                    Err(err) => {
                        tunnel_pool.stats.local_failure(LocalFailure::UdpRequest);
                        tracing::debug!(error = %err, "dropping malformed SOCKS UDP packet");
                        continue;
                    }
                };
                associated_udp_peer = accepted;
                tunnel_pool.stats.counters().socks_udp.received += 1;
                if association.is_none() {
                    let mut observation = UdpObservation::opening(tunnel_pool.config());
                    let opening = crate::udp::UdpAssociation::open_with_pool(&tunnel_pool);
                    let opened = tokio::select! {
                        biased;
                        result = &mut closed => {
                            result?;
                            break;
                        }
                        result = opening => result,
                    };
                    match opened {
                        Ok(opened) => {
                            tunnel_pool.stats.legacy_udp();
                            observation.admitted("h2_legacy");
                            association = Some((opened, observation));
                        }
                        Err(err) => {
                            tunnel_pool.stats.udp(Err(&err));
                            observation.open_failed();
                            tracing::debug!(error = %err, "SOCKS UDP association open failed");
                            continue;
                        }
                    }
                }
                let (opened, observation) = association.as_mut().unwrap();
                let relay = opened.relay_packet(packet);
                let response = tokio::select! {
                    biased;
                    result = &mut closed => {
                        // An in-flight request no longer has a receiver. Drop its
                        // stream rather than waiting for a response to close.
                        result?;
                        return Ok(());
                    }
                    response = relay => match response {
                        Ok(response) => response,
                        Err(err) => {
                            tracing::debug!(error = %err, "SOCKS UDP relay failed");
                            association = None;
                            continue;
                        }
                    },
                };
                observation.received_reply(&tunnel_pool.stats);
                if let Ok(encoded) = encode_udp_response(&response) {
                    if encoded.len() > maverick_core::frame::MAX_RELIABLE_UDP_PAYLOAD {
                        tunnel_pool.stats.counters().socks_udp.reply_oversize += 1;
                    } else {
                        let sent = tokio::select! {
                            biased;
                            result = &mut closed => {
                                result?;
                                return Ok(());
                            }
                            sent = socket.send_to(&encoded, peer) => sent,
                        };
                        if matches!(sent, Ok(n) if n == encoded.len()) {
                            observation.delivered(&tunnel_pool.stats);
                        } else {
                            tunnel_pool.stats.local_failure(LocalFailure::UdpSend);
                        }
                    }
                } else {
                    tunnel_pool.stats.local_failure(LocalFailure::UdpSend);
                }
            }
        }
    }
    if let Some((association, _observation)) = association {
        let _ = association.close().await;
    }
    Ok(())
}

fn udp_relay_bind_addr(control: SocketAddr) -> SocketAddr {
    if control.is_ipv6() {
        SocketAddr::from((Ipv6Addr::LOCALHOST, 0))
    } else {
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0))
    }
}

fn accept_udp_peer(
    associated_peer: &mut Option<SocketAddr>,
    peer: SocketAddr,
    control_peer: Option<SocketAddr>,
) -> bool {
    if let Some(control_peer) = control_peer {
        if peer.ip() != control_peer.ip() {
            return false;
        }
    }
    match *associated_peer {
        Some(allowed) => allowed == peer,
        None => {
            *associated_peer = Some(peer);
            true
        }
    }
}

fn decode_udp_request(input: &[u8]) -> Result<UdpPacketPayload> {
    let mut buf = input;
    if buf.remaining() < 4 {
        bail!("SOCKS UDP packet too short");
    }
    let reserved = buf.get_u16();
    let frag = buf.get_u8();
    if reserved != 0 || frag != 0 {
        bail!("fragmented SOCKS UDP packets are not supported");
    }
    let target = match buf.get_u8() {
        0x01 => {
            if buf.remaining() < 4 {
                bail!("truncated UDP IPv4 address");
            }
            let mut octets = [0u8; 4];
            buf.copy_to_slice(&mut octets);
            TargetAddr::Ipv4(Ipv4Addr::from(octets))
        }
        0x03 => {
            if !buf.has_remaining() {
                bail!("missing UDP domain length");
            }
            let len = buf.get_u8() as usize;
            if len == 0 || buf.remaining() < len {
                bail!("truncated UDP domain");
            }
            let domain = buf.copy_to_bytes(len);
            TargetAddr::Domain(String::from_utf8(domain.to_vec()).context("invalid UDP domain")?)
        }
        0x04 => {
            if buf.remaining() < 16 {
                bail!("truncated UDP IPv6 address");
            }
            let mut octets = [0u8; 16];
            buf.copy_to_slice(&mut octets);
            TargetAddr::Ipv6(Ipv6Addr::from(octets))
        }
        _ => bail!("unsupported UDP address type"),
    };
    if buf.remaining() < 2 {
        bail!("missing UDP port");
    }
    let port = buf.get_u16();
    Ok(UdpPacketPayload::new(
        target,
        port,
        Bytes::copy_from_slice(buf),
    ))
}

fn encode_udp_response(packet: &UdpPacketPayload) -> Result<Bytes> {
    let mut out = BytesMut::new();
    out.put_u16(0);
    out.put_u8(0);
    match &packet.target {
        TargetAddr::Ipv4(addr) => {
            out.put_u8(0x01);
            out.extend_from_slice(&addr.octets());
        }
        TargetAddr::Domain(domain) => {
            if domain.len() > u8::MAX as usize {
                bail!("UDP domain too long");
            }
            out.put_u8(0x03);
            out.put_u8(domain.len() as u8);
            out.extend_from_slice(domain.as_bytes());
        }
        TargetAddr::Ipv6(addr) => {
            out.put_u8(0x04);
            out.extend_from_slice(&addr.octets());
        }
    }
    out.put_u16(packet.port);
    out.extend_from_slice(&packet.data);
    Ok(out.freeze())
}

// A paused sender can expose over 160 small packets in one socket drain.
// Keep the reliable path's byte budget when H2 fallback is possible.
type PendingPacket = (Bytes, OwnedSemaphorePermit);

struct TargetQueue {
    sender: mpsc::Sender<PendingPacket>,
    bytes: Arc<Semaphore>,
}

impl TargetQueue {
    fn new(route: UdpRoute) -> (Self, mpsc::Receiver<PendingPacket>) {
        // A target can still be opening after the first 200 messages of
        // a burst. Bound both the packet descriptors and payload bytes.
        const NATIVE_SLOTS: usize = 256;
        const RELIABLE_BYTES: usize = 32 * maverick_core::frame::MAX_RELIABLE_UDP_PAYLOAD;
        let (slots, limit) = match route {
            // 128 full-sized native messages or 256 from the mixed
            // workload. The transport's inbound handoff is separate.
            UdpRoute::H3Native => (NATIVE_SLOTS, 150 * 1024),
            UdpRoute::PreferNative => (NATIVE_SLOTS, RELIABLE_BYTES),
            _ => (64, RELIABLE_BYTES),
        };
        let (sender, incoming) = mpsc::channel(slots);
        let bytes = Arc::new(Semaphore::new(limit));
        (Self { sender, bytes }, incoming)
    }

    fn enqueue(&self, data: Bytes, stats: &crate::diagnostics::Observations) {
        let byte_limit =
            if let Ok(permit) = Arc::clone(&self.bytes).try_acquire_many_owned(data.len() as u32) {
                match self.sender.try_send((data, permit)) {
                    Ok(()) => return,
                    Err(mpsc::error::TrySendError::Closed(_)) => {
                        stats.counters().socks_udp.session_closed += 1;
                        return;
                    }
                    Err(mpsc::error::TrySendError::Full(_)) => false,
                }
            } else {
                true
            };
        let mut stats = stats.counters();
        if byte_limit {
            stats.socks_udp.ingress_bytes_full += 1;
        } else {
            stats.socks_udp.ingress_slots_full += 1;
        }
        stats.socks_udp.ingress_queue_full += 1;
        stats.socks_udp.queue_full += 1;
    }
}

// The first packets can arrive before the task runs at all, so the
// number of targets is not yet available. A successful startup reserve
// also covers the eight-target step. Never shrink it at that threshold.
#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn initial_udp_input(
    route: UdpRoute,
    mut reserve: impl FnMut(usize) -> std::io::Result<()>,
) -> std::io::Result<usize> {
    if cfg!(target_os = "macos")
        && matches!(route, UdpRoute::H3Native | UdpRoute::PreferNative)
        && reserve(320 * 1024).is_ok()
    {
        return Ok(8);
    }
    reserve(128 * 1024)?;
    Ok(0)
}

// More destinations can share one socket during a longer stall.
#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn reserve_shared_udp_input(
    route: UdpRoute,
    targets: usize,
    highest_attempt: &mut usize,
    mut reserve: impl FnMut(usize) -> std::io::Result<()>,
) {
    if targets <= *highest_attempt || !matches!(route, UdpRoute::H3Native | UdpRoute::PreferNative)
    {
        return;
    }
    // A threshold crossing is remembered even if the OS declines. Avoid
    // repeating socket options as targets leave and return.
    match targets {
        8 => {
            let _ = reserve(208 * 1024);
        }
        #[cfg(target_os = "macos")]
        16 => {
            // A late burst for 16 targets can fill 768 KiB before the next read.
            // Keep both smaller requests for hosts that refuse a larger one.
            if reserve(1024 * 1024).is_err() && reserve(768 * 1024).is_err() {
                let _ = reserve(320 * 1024);
            }
        }
        _ => return,
    }
    *highest_attempt = targets;
}

struct UdpTarget {
    key: (TargetAddr, u16),
    peer: SocketAddr,
    extra: Option<OwnedSemaphorePermit>,
    incoming: mpsc::Receiver<PendingPacket>,
}

async fn serve_session_udp_associate(
    mut control: TcpStream,
    socket: UdpSocket,
    pool: Arc<ClientTunnelPool>,
    flow_permit: OwnedSemaphorePermit,
    control_peer: Option<SocketAddr>,
    route: UdpRoute,
) -> Result<()> {
    use std::collections::HashMap;
    const TARGET_LIMIT: usize = 64;
    // Reject impossible native packets before claiming a target slot. When
    // H2 is still eligible, the session determines the actual limit.
    let packet_limit = if route == UdpRoute::H3Native {
        maverick_core::frame::MAX_NATIVE_UDP_PAYLOAD
    } else {
        maverick_core::frame::MAX_RELIABLE_UDP_PAYLOAD
    };
    let budget = Arc::clone(flow_permit.semaphore());
    let socket = Arc::new(socket);
    let options = socket2::SockRef::from(socket.as_ref());
    options.set_send_buffer_size(131_072)?;
    #[cfg(feature = "experimental-h3")]
    let mut capture = study::Capture::open(route);
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let mut highest_attempt = initial_udp_input(route, |size| {
        #[cfg(feature = "experimental-h3")]
        if let Some(trace) = &mut capture {
            trace.request(size);
        }
        options.set_recv_buffer_size(size)
    })?;
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        #[cfg(feature = "experimental-h3")]
        if let Some(trace) = &mut capture {
            trace.request(131_072);
        }
        options.set_recv_buffer_size(131_072)?;
    }
    #[cfg(feature = "experimental-h3")]
    if let Some(trace) = &mut capture {
        trace.capacity(0, &options);
    }
    write_udp_associate_success(&mut control, socket.local_addr()?).await?;
    let mut children: HashMap<(TargetAddr, u16), TargetQueue> = HashMap::new();
    let mut tasks = tokio::task::JoinSet::<(UdpTarget, bool)>::new();
    let mut base_slot_free = true;
    let mut control_buf = [0];
    let mut buffer = [0; 65_535];
    let mut associated_peer = None;
    loop {
        let (mut target, first_size, mut first) = tokio::select! {
            count = control.read(&mut control_buf) => {
                if count? == 0 { break; }
                continue;
            }
            joined = tasks.join_next(), if !tasks.is_empty() => {
                let Some(joined) = joined else { continue };
                let (mut target, idle) = joined?;
                // Only this loop can enqueue. Decide whether to retire or
                // reopen here, after the old session has finished closing.
                if !idle || target.incoming.is_empty() {
                    pool.stats.counters().socks_udp.session_closed += target.incoming.len() as u64;
                    children.remove(&target.key);
                    if target.extra.is_none() { base_slot_free = true; }
                    continue;
                }
                // Only packets still in the ingress queue are eligible. Keep
                // the first packet's slot and byte permit through admission.
                let packet = target.incoming.try_recv()?;
                let slot = children[&target.key].sender.clone().try_reserve_owned()?;
                (target, packet.0.len(), Some((packet, slot)))
            }
            received = socket.recv_from(&mut buffer) => {
                let (size, peer) = received.inspect_err(|_| pool.stats.local_failure(LocalFailure::UdpReceive))?;
                #[cfg(feature = "experimental-h3")]
                if let Some(trace) = &mut capture {
                    trace.read(peer, &buffer[..size]);
                }
                // Count only this association's sender. An invalid first
                // packet must not bind the association to its source port.
                let mut accepted = associated_peer;
                if !accept_udp_peer(&mut accepted, peer, control_peer) { continue; }
                let Ok(packet) = decode_udp_request(&buffer[..size]) else {
                    pool.stats.local_failure(LocalFailure::UdpRequest);
                    continue;
                };
                if packet.data.len() > packet_limit {
                    let mut stats = pool.stats.counters();
                    stats.socks_udp.received += 1;
                    stats.socks_udp.oversize += 1;
                    continue;
                }
                associated_peer = accepted;
                pool.stats.counters().socks_udp.received += 1;
                let key = (packet.target, packet.port);
                if let Some(queue) = children.get(&key) {
                    queue.enqueue(packet.data, &pool.stats);
                    // Offer the target worker a turn during a late burst.
                    if queue.sender.max_capacity() - queue.sender.capacity() >= 48 {
                        tokio::task::yield_now().await;
                    }
                    continue;
                }
                if children.len() >= TARGET_LIMIT {
                    pool.stats.counters().socks_udp.session_limit += 1;
                    continue;
                }
                let extra = if base_slot_free {
                    base_slot_free = false;
                    None
                } else {
                    let Ok(permit) = Arc::clone(&budget).try_acquire_owned() else {
                        pool.stats.counters().socks_udp.session_limit += 1;
                        continue;
                    };
                    Some(permit)
                };
                let (queue, incoming) = TargetQueue::new(route);
                let first_size = packet.data.len();
                queue.enqueue(packet.data, &pool.stats);
                children.insert(key.clone(), queue);
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                reserve_shared_udp_input(route, children.len(), &mut highest_attempt, |size| {
                    #[cfg(feature = "experimental-h3")]
                    if let Some(trace) = &mut capture {
                        trace.request(size);
                    }
                    options.set_recv_buffer_size(size)
                });
                #[cfg(feature = "experimental-h3")]
                if let Some(trace) = &mut capture {
                    trace.capacity(children.len(), &options);
                }
                (UdpTarget { key, peer, extra, incoming }, first_size, None)
            }
        };
        let child_pool = Arc::clone(&pool);
        let local = Arc::clone(&socket);
        // The connection can be cancelled before it joins this task.
        let worker = pool.socks_udp_workers.subscribe();
        tasks.spawn(async move {
            let _worker = worker;
            let config = child_pool.config();
            let mut observation = UdpObservation::opening(config);
            let result = async {
                let mut association = crate::udp_session::DatagramSession::open_for_relay(
                    &child_pool, target.key.0.clone(), target.key.1, first_size,
                )
                .await
                .inspect_err(|_| observation.open_failed())?;
                let carrier = association.carrier();
                observation.admitted(carrier.as_str());
                let outbound = association.relay_outbound();
                loop {
                    tokio::select! {
                        packet = async {
                            // Each target has a single producer. Leave packets in its
                            // bounded queue until the transport can take one. Replies,
                            // cancellation and idle expiry can still interrupt the wait.
                            if outbound.capacity() == 0 {
                                drop(outbound.reserve().await);
                            }
                            match first.take() {
                                Some((packet, _slot)) => Some(packet),
                                None => target.incoming.recv().await,
                            }
                        } => {
                            let Some((packet, _space)) = packet else { break };
                            // Draining a late burst all at once can overflow the
                            // peer's native datagram queue. Let the transport run
                            // between sends only while this target is backlogged.
                            if carrier == crate::udp_session::UdpCarrier::H3Native && target.incoming.len() >= 32 {
                                tokio::task::yield_now().await;
                            }
                            let size = packet.len();
                            match association.send(packet) {
                                Ok(true) => child_pool.stats.counters().socks_udp.queued += 1,
                                Ok(false) if size > association.max_payload() => child_pool.stats.counters().socks_udp.oversize += 1,
                                Ok(false) => {
                                    let mut stats = child_pool.stats.counters();
                                    stats.socks_udp.session_queue_full += 1;
                                    stats.socks_udp.queue_full += 1;
                                }
                                Err(error) => {
                                    child_pool.stats.counters().socks_udp.session_closed += 1;
                                    return Err(error);
                                }
                            }
                        }
                        received = tokio::time::timeout(
                            std::time::Duration::from_millis(config.advanced.udp_idle_timeout_ms), association.recv()) => {
                            match received {
                                Ok(Ok(data)) => {
                                    observation.received_reply(&child_pool.stats);
                                    let response = UdpPacketPayload::new(target.key.0.clone(), target.key.1, data);
                                    let encoded = encode_udp_response(&response).inspect_err(|_| child_pool.stats.local_failure(LocalFailure::UdpSend))?;
                                    // The local UDP packet includes the SOCKS header.
                                    if encoded.len() > maverick_core::frame::MAX_RELIABLE_UDP_PAYLOAD {
                                        child_pool.stats.counters().socks_udp.reply_oversize += 1;
                                        continue;
                                    }
                                    local.send_to(&encoded, target.peer).await.inspect_err(|_| child_pool.stats.local_failure(LocalFailure::UdpSend))?;
                                    observation.delivered(&child_pool.stats);
                                }
                                Ok(Err(error)) => return Err(error),
                                Err(_) => break,
                            }
                        }
                    }
                }
                association.close().await
            }.await;
            if let Err(error) = &result {
                tracing::debug!(error = %error, "UDP association ended");
                if first.is_some() {
                    child_pool.stats.counters().socks_udp.session_closed += 1;
                }
            }
            (target, result.is_ok())
        });
    }
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use maverick_core::config::{
        ClientAdvancedConfig, ClientServerConfig, LocalConfig, LogConfig, Socks5Config,
    };
    use maverick_core::{Mode, SecretString};
    use std::net::SocketAddr;
    use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn delivery_follows_the_first_successful_local_send_in_each_association() {
        let stats = crate::diagnostics::Observations::default();
        let mut cfg = retired_h3_config();
        cfg.advanced.experimental_h3 = false;
        let mut first = UdpObservation::opening(&cfg);
        let mut second = UdpObservation::opening(&cfg);
        first.received_reply(&stats);
        assert!(stats.counters().activity.udp_first_delivery.is_none());
        first.delivered(&stats);
        let first_send = stats.counters().activity.udp_first_delivery.unwrap();

        // The second target replied, but that payload could not be delivered.
        second.received_reply(&stats);
        let target = stats.counters().activity.udp_first_reply.unwrap();
        assert!(target.sequence > first_send.sequence);
        assert_eq!(
            stats.counters().activity.udp_first_delivery,
            Some(first_send)
        );
        first.received_reply(&stats);
        first.delivered(&stats);
        assert_eq!(
            stats.counters().activity.udp_first_delivery,
            Some(first_send)
        );

        second.received_reply(&stats);
        second.delivered(&stats);
        let result = stats.counters();
        assert!(result.activity.udp_first_delivery.unwrap().sequence > target.sequence);
        assert_eq!(result.activity.udp_first_reply, Some(target));
        assert_eq!(result.socks_udp.target_replies, 4);
        assert_eq!(result.socks_udp.delivered_to_socket, 3);
    }

    #[test]
    fn startup_input_preserves_small_routes_and_never_shrinks_a_native_reserve() {
        for route in [
            UdpRoute::H3Native,
            UdpRoute::PreferNative,
            UdpRoute::H2Reliable,
            UdpRoute::H2Legacy,
            UdpRoute::Unsupported,
        ] {
            let native = matches!(route, UdpRoute::H3Native | UdpRoute::PreferNative);
            let mut kib = Vec::new();
            let mut record = |size| {
                kib.push(size / 1024);
                Ok(())
            };
            let mut highest = initial_udp_input(route, &mut record).unwrap();
            for n in [1, 8, 8, 16, 8] {
                reserve_shared_udp_input(route, n, &mut highest, &mut record);
            }
            if cfg!(target_os = "macos") && native {
                assert_eq!(kib, [320, 1024]);
            } else if native {
                assert_eq!(kib, [128, 208]);
            } else {
                assert_eq!(kib, [128]);
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn failed_startup_reserve_keeps_the_previous_fallback() {
        let mut sizes = Vec::new();
        let mut reserve = |n| {
            sizes.push(n / 1024);
            if n > 208 * 1024 {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        };
        let mut highest = initial_udp_input(UdpRoute::H3Native, &mut reserve).unwrap();
        reserve_shared_udp_input(UdpRoute::H3Native, 8, &mut highest, &mut reserve);
        assert_eq!(sizes, [320, 128, 208]);
        assert!(initial_udp_input(UdpRoute::PreferNative, |_| {
            Err(std::io::ErrorKind::PermissionDenied.into())
        })
        .is_err());
    }

    #[test]
    fn shared_input_reserve_only_requests_each_size_once() {
        for route in [
            UdpRoute::H3Native,
            UdpRoute::PreferNative,
            UdpRoute::H2Reliable,
            UdpRoute::H2Legacy,
            UdpRoute::Unsupported,
        ] {
            let mut highest_attempt = 0;
            let mut requests = Vec::new();
            for targets in [1, 7, 8, 9, 7, 8, 15, 16, 17, 7, 8, 15, 16] {
                reserve_shared_udp_input(route, targets, &mut highest_attempt, |size| {
                    requests.push((targets, size));
                    Err(std::io::ErrorKind::PermissionDenied.into())
                });
            }
            if matches!(route, UdpRoute::H3Native | UdpRoute::PreferNative) {
                #[cfg(target_os = "macos")]
                assert_eq!(
                    requests,
                    [
                        (8, 208 * 1024),
                        (16, 1024 * 1024),
                        (16, 768 * 1024),
                        (16, 320 * 1024)
                    ]
                );
                #[cfg(not(target_os = "macos"))]
                assert_eq!(requests, [(8, 208 * 1024)]);
            } else {
                assert!(requests.is_empty());
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn shared_input_reserve_stops_at_the_first_accepted_size() {
        for (maximum_kib, expected_kib) in [
            (1024, &[208usize, 1024][..]),
            (768, &[208, 1024, 768]),
            (320, &[208, 1024, 768, 320]),
        ] {
            let mut highest = 0;
            let mut requests = Vec::new();
            for targets in [7, 8, 15, 16, 17, 8, 16, 64] {
                reserve_shared_udp_input(UdpRoute::H3Native, targets, &mut highest, |size| {
                    assert_eq!(size % 1024, 0);
                    requests.push(size / 1024);
                    if size > maximum_kib * 1024 {
                        return Err(std::io::ErrorKind::PermissionDenied.into());
                    }
                    Ok(())
                });
            }
            assert_eq!(requests, expected_kib);
        }
    }

    #[test]
    fn udp_target_queue_bounds_payload_bytes_and_releases_capacity() {
        use maverick_core::frame::{MAX_NATIVE_UDP_PAYLOAD, MAX_RELIABLE_UDP_PAYLOAD};
        for (route, size, bytes) in [
            (
                UdpRoute::H2Reliable,
                MAX_RELIABLE_UDP_PAYLOAD,
                32 * MAX_RELIABLE_UDP_PAYLOAD,
            ),
            (
                UdpRoute::PreferNative,
                MAX_RELIABLE_UDP_PAYLOAD,
                32 * MAX_RELIABLE_UDP_PAYLOAD,
            ),
            (
                UdpRoute::H3Native,
                MAX_NATIVE_UDP_PAYLOAD,
                128 * MAX_NATIVE_UDP_PAYLOAD,
            ),
        ] {
            let (queue, mut pending) = TargetQueue::new(route);
            let stats = crate::diagnostics::Observations::default();
            let large = Bytes::from(vec![0; size]);
            for _ in 0..bytes / size {
                queue.enqueue(large.clone(), &stats);
            }
            queue.enqueue(Bytes::from(vec![0; bytes % size + 1]), &stats);
            assert_eq!(pending.len(), bytes / size);
            assert_eq!(stats.counters().socks_udp.ingress_queue_full, 1);
            assert_eq!(stats.counters().socks_udp.ingress_bytes_full, 1);
            assert_eq!(stats.counters().socks_udp.ingress_slots_full, 0);
            drop(pending.try_recv().unwrap());
            queue.enqueue(large, &stats);
            assert_eq!(pending.len(), bytes / size);
            assert_eq!(stats.counters().socks_udp.queue_full, 1);
            drop(pending);
            queue.enqueue(Bytes::new(), &stats);
            assert_eq!(stats.counters().socks_udp.session_closed, 1);
        }
    }

    #[test]
    fn native_target_accepts_a_catch_up_burst_without_an_active_reader() {
        let slots = 256;
        for route in [UdpRoute::H3Native, UdpRoute::PreferNative] {
            let (queue, mut pending) = TargetQueue::new(route);
            let stats = crate::diagnostics::Observations::default();
            // Use the same four sizes as the installed-package burst.
            let packet = |i: usize| Bytes::from(vec![i as u8; [4, 256, 1024, 1100][i % 4]]);
            for i in 0..slots {
                queue.enqueue(packet(i), &stats);
            }
            assert_eq!(stats.counters().socks_udp.queue_full, 0);
            queue.enqueue(packet(slots), &stats);
            assert_eq!(stats.counters().socks_udp.ingress_queue_full, 1);
            assert_eq!(stats.counters().socks_udp.ingress_slots_full, 1);
            assert_eq!(stats.counters().socks_udp.ingress_bytes_full, 0);
            for i in 0..slots {
                assert_eq!(pending.try_recv().unwrap().0, packet(i));
            }
            queue.enqueue(packet(slots + 1), &stats);
            assert_eq!(pending.try_recv().unwrap().0, packet(slots + 1));
            assert_eq!(stats.counters().socks_udp.queue_full, 1);
        }
    }

    // Retain the original twentieth burst. At the twenty-sixth burst,
    // the reader must free at least four positions to avoid rejection.
    #[test]
    fn native_target_first_drain_at_a_burst_boundary() {
        for route in [UdpRoute::H3Native, UdpRoute::PreferNative] {
            for (offer, drained, rejected) in [
                (200, 0, 0),
                (200, 7, 0),
                (200, 8, 0),
                (260, 0, 4),
                (260, 3, 1),
                (260, 4, 0),
            ] {
                let (queue, mut pending) = TargetQueue::new(route);
                let stats = crate::diagnostics::Observations::default();
                let packet = |i: usize| Bytes::from(vec![i as u8; [4, 256, 1024, 1100][i % 4]]);
                let initial_bytes = queue.bytes.available_permits();
                for burst in 0..offer / 10 {
                    if burst == offer / 10 - 1 {
                        assert_eq!(pending.len(), offer - 10);
                        for i in 0..drained {
                            assert_eq!(pending.try_recv().unwrap().0, packet(i));
                        }
                    }
                    for i in 0..10 {
                        queue.enqueue(packet(burst * 10 + i), &stats);
                    }
                }
                assert_eq!(pending.len(), offer - drained - rejected);
                let used: usize = (drained..offer - rejected).map(|i| packet(i).len()).sum();
                assert_eq!(queue.bytes.available_permits(), initial_bytes - used);
                assert_eq!(
                    stats.counters().socks_udp.ingress_queue_full,
                    rejected as u64
                );
                assert_eq!(stats.counters().socks_udp.session_queue_full, 0);
                for i in drained..offer - rejected {
                    assert_eq!(pending.try_recv().unwrap().0, packet(i));
                }
                assert_eq!(queue.bytes.available_permits(), initial_bytes);
                queue.enqueue(packet(offer), &stats);
                assert_eq!(pending.try_recv().unwrap().0, packet(offer));
                assert_eq!(stats.counters().socks_udp.queue_full, rejected as u64);
            }
        }
    }

    fn retired_h3_config() -> ClientConfig {
        ClientConfig {
            version: 1,
            mode: Mode::Auto,
            local: LocalConfig {
                socks5: Socks5Config {
                    listen: "127.0.0.1:0".parse().unwrap(),
                },
                dns: None,
                http_connect: None,
            },
            server: ClientServerConfig {
                address: "127.0.0.1:1".into(),
                server_name: "localhost".into(),
                tunnel_path: "/assets/upload".into(),
                credential_id: "u_udp".into(),
                secret: SecretString::generate(),
                ca_cert: None,
                cert_pin: None,
            },
            auth: Default::default(),
            log: LogConfig::default(),
            advanced: ClientAdvancedConfig {
                experimental_h3: true,
                ..ClientAdvancedConfig::default()
            },
        }
    }

    #[tokio::test]
    async fn handshake_success_domain_connect() {
        let (mut client, mut server) = duplex(1024);
        let server_task = tokio::spawn(async move { read_connect_request(&mut server).await });
        client.write_all(&[0x05, 1, 0x00]).await.unwrap();
        let mut method_reply = [0u8; 2];
        client.read_exact(&mut method_reply).await.unwrap();
        assert_eq!(method_reply, [0x05, 0x00]);
        client
            .write_all(&[
                0x05, 0x01, 0x00, 0x03, 11, b'e', b'x', b'a', b'm', b'p', b'l', b'e', b'.', b'c',
                b'o', b'm', 0x01, 0xbb,
            ])
            .await
            .unwrap();
        let req = server_task.await.unwrap().unwrap();
        assert_eq!(req.command, SocksCommand::Connect);
        assert_eq!(req.target, TargetAddr::Domain("example.com".into()));
        assert_eq!(req.port, 443);
    }

    #[tokio::test]
    async fn legacy_control_eof_releases_capacity_during_silent_open() -> Result<()> {
        use std::time::Duration;
        use tokio::time::timeout;

        timeout(Duration::from_secs(8), async {
            let proxy = TcpListener::bind("127.0.0.1:0").await?;
            let mut config = retired_h3_config();
            config.advanced.experimental_h3 = false;
            config.advanced.connect_timeout_ms = 20_000;
            config.advanced.stealth.tls_fingerprint =
                maverick_core::config::TlsFingerprintMode::RustlsDefault;
            config.server.address = proxy.local_addr()?.to_string();
            let pool = Arc::new(ClientTunnelPool::new(Arc::new(config)));
            let limit = Arc::new(Semaphore::new(1));
            let permit = Arc::clone(&limit).acquire_owned().await?;

            let listener = TcpListener::bind("127.0.0.1:0").await?;
            let mut app = TcpStream::connect(listener.local_addr()?).await?;
            let (control, peer) = listener.accept().await?;
            let relay =
                serve_udp_associate_with_pool(control, Arc::clone(&pool), permit, Some(peer));
            let exercise = async {
                let mut reply = [0; 10];
                app.read_exact(&mut reply).await?;
                assert_eq!(&reply[..4], &[5, 0, 0, 1]);
                let port = u16::from_be_bytes([reply[8], reply[9]]);
                let udp = UdpSocket::bind("127.0.0.1:0").await?;
                let packet = encode_udp_response(&UdpPacketPayload::new(
                    TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
                    udp.local_addr()?.port(),
                    Bytes::from_static(b"first"),
                ))?;
                udp.send_to(&packet, (Ipv4Addr::LOCALHOST, port)).await?;
                let (silent, _) = proxy.accept().await?;
                assert_eq!(limit.available_permits(), 0);
                app.shutdown().await?;
                let _next = timeout(Duration::from_secs(2), limit.acquire()).await??;
                // The proxy is still silent. Cancellation did not count as a failed admission.
                let stats = pool.connection_snapshot();
                assert_eq!(stats.socks_udp.received, 1);
                assert_eq!(stats.udp_open_failures, 0);
                assert_eq!(stats.udp_h2_legacy, 0);
                drop(silent);
                Ok::<_, anyhow::Error>(())
            };
            tokio::try_join!(relay, exercise)?;
            pool.shutdown();
            Ok::<_, anyhow::Error>(())
        })
        .await?
    }

    #[tokio::test]
    async fn public_udp_helper_rejects_retired_h3_before_bind_or_control_eof() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let peer = TcpStream::connect(addr).await?;
        let (control, _) = listener.accept().await?;
        drop(peer);
        let permit = Arc::new(tokio::sync::Semaphore::new(1))
            .acquire_owned()
            .await?;

        let error = serve_udp_associate(control, Arc::new(retired_h3_config()), permit, None)
            .await
            .unwrap_err();

        assert_eq!(
            error.to_string(),
            "configuration error: advanced.experimental_h3=true is retired for config version 1"
        );
        Ok(())
    }

    #[tokio::test]
    async fn unsupported_method_rejected() {
        let (mut client, mut server) = duplex(1024);
        let server_task = tokio::spawn(async move { read_connect_request(&mut server).await });
        client.write_all(&[0x05, 1, 0x02]).await.unwrap();
        let mut reply = [0u8; 2];
        client.read_exact(&mut reply).await.unwrap();
        assert_eq!(reply, [0x05, 0xFF]);
        assert!(server_task.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn unsupported_command_rejected() {
        let (mut client, mut server) = duplex(1024);
        let server_task = tokio::spawn(async move { read_connect_request(&mut server).await });
        client.write_all(&[0x05, 1, 0x00]).await.unwrap();
        let mut method_reply = [0u8; 2];
        client.read_exact(&mut method_reply).await.unwrap();
        client
            .write_all(&[0x05, 0x02, 0x00, 0x01, 127, 0, 0, 1, 0, 53])
            .await
            .unwrap();
        let mut reply = [0u8; 10];
        client.read_exact(&mut reply).await.unwrap();
        assert_eq!(reply[1], 0x07);
        assert!(server_task.await.unwrap().is_err());
    }

    #[test]
    fn socks_udp_packet_roundtrip() {
        let packet = UdpPacketPayload::new(
            TargetAddr::Domain("example.com".into()),
            53,
            Bytes::from_static(b"payload"),
        );
        let encoded = encode_udp_response(&packet).unwrap();
        let decoded = decode_udp_request(&encoded).unwrap();
        assert_eq!(packet, decoded);
    }

    #[test]
    fn udp_relay_binds_loopback_in_the_control_connection_address_family() {
        for (control, expected) in [
            ("127.0.0.1:1080", "127.0.0.1:0"),
            ("[::1]:1080", "[::1]:0"),
            ("[2001:db8::1]:1080", "[::1]:0"),
        ] {
            assert_eq!(
                udp_relay_bind_addr(control.parse().unwrap()),
                expected.parse().unwrap()
            );
        }
    }

    #[test]
    fn socks_udp_associate_pins_first_valid_udp_peer() {
        let first: SocketAddr = "127.0.0.1:30000".parse().unwrap();
        let second: SocketAddr = "127.0.0.1:30001".parse().unwrap();
        let mut associated = None;

        assert!(accept_udp_peer(&mut associated, first, None));
        assert_eq!(associated, Some(first));
        assert!(accept_udp_peer(&mut associated, first, None));
        assert!(!accept_udp_peer(&mut associated, second, None));
        assert_eq!(associated, Some(first));
    }

    #[test]
    fn socks_udp_associate_rejects_peer_from_different_control_ip() {
        let control_peer: SocketAddr = "127.0.0.1:25000".parse().unwrap();
        let udp_peer: SocketAddr = "127.0.0.2:30000".parse().unwrap();
        let mut associated = None;

        assert!(!accept_udp_peer(
            &mut associated,
            udp_peer,
            Some(control_peer)
        ));
        assert_eq!(associated, None);
    }
}
