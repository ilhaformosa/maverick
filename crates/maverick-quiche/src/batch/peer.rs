//! XNU can submit a whole UDP packet list on a connected socket. Keep
//! the original listener for every other peer. Both receive paths feed
//! the same address, connection ID, admission and QUIC checks.
use super::{Receiver, Sender};
use quinn_udp::{Transmit, UdpSocketState};
use socket2::{Domain, Protocol, SockRef, Socket, Type};
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Weak};
use tokio::net::UdpSocket;
use tokio::sync::oneshot;

pub(super) fn bind(primary: &UdpSocket) -> io::Result<Option<UdpSocket>> {
    let local = primary.local_addr()?;
    let primary = SockRef::from(primary);
    if !local.is_ipv4() || primary.reuse_port()? {
        return Ok(None);
    }
    let Ok(other) = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)) else {
        return Ok(None);
    };
    let address = local.into();
    if other.set_nonblocking(true).is_err()
        || other.set_reuse_port(true).is_err()
        || primary.set_reuse_port(true).is_err()
    {
        return Ok(None);
    }
    // Do not await, accept clients or return early while reuse is on.
    // The primary must return to exclusive use even if bind failed.
    let bound = other.bind(&address);
    primary.set_reuse_port(false)?;
    if bound.is_err() || other.set_reuse_port(false).is_err() {
        return Ok(None);
    }
    Ok(UdpSocket::from_std(other.into()).ok())
}

pub(super) struct Output {
    socket: Weak<UdpSocket>,
    state: Arc<UdpSocketState>,
    local: SocketAddr,
    peer: Option<SocketAddr>,
    // Dropping this sender wakes a listener waiting on the retired socket.
    _retire: oneshot::Sender<()>,
}

pub(super) struct Input {
    socket: Option<Arc<UdpSocket>>,
    batches: Receiver,
    retired: oneshot::Receiver<()>,
}

pub(super) fn install(mut sender: Sender, socket: Option<UdpSocket>) -> (Sender, Option<Input>) {
    let input = socket.and_then(|socket| {
        let local = socket.local_addr().ok()?;
        let state = Sender::socket_state(&socket).ok()?;
        let socket = Arc::new(socket);
        let (retire, retired) = oneshot::channel();
        sender.companion = Some(Output {
            socket: Arc::downgrade(&socket),
            state: state.clone(),
            local,
            peer: None,
            _retire: retire,
        });
        Some(Input {
            socket: Some(socket),
            batches: Receiver::with_state(state),
            retired,
        })
    });
    (sender, input)
}

// ICMP errors can arrive asynchronously after a client exits. They do
// not indicate that the listener or the next client's route has failed.
fn peer_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::NetworkUnreachable
            | io::ErrorKind::HostUnreachable
    )
}

impl Input {
    pub(super) async fn next<'a>(
        &'a mut self,
        primary: &'a mut Receiver,
        listener: &UdpSocket,
    ) -> io::Result<Option<(SocketAddr, &'a mut [u8])>> {
        let Some(socket) = &self.socket else {
            return primary.next(listener).await.map(Some);
        };
        tokio::select! {
            packet = primary.next(listener) => return packet.map(Some),
            packet = self.batches.next(socket) => match packet {
                Ok(data) => return Ok(Some(data)),
                Err(e) if peer_error(&e) => return Ok(None),
                Err(_) => {}
            },
            _ = &mut self.retired => {}
        }
        // No strong reference lives on the send side between submissions.
        self.socket = None;
        Ok(None)
    }
}

impl Output {
    fn select(&mut self, socket: &UdpSocket, peer: SocketAddr) -> bool {
        if self.peer == Some(peer) {
            return true;
        }
        // Reconnecting can change the local address on macOS. Never send
        // from a different port or outside an explicit address binding.
        if SockRef::from(socket).connect(&peer.into()).is_err()
            || !socket.local_addr().is_ok_and(|addr| {
                addr.port() == self.local.port()
                    && (self.local.ip().is_unspecified() || addr.ip() == self.local.ip())
            })
        {
            return false;
        }
        self.peer = Some(peer);
        true
    }
}

/// Called under the existing sender lock. Selection and submission stay
/// together. Never hand the connected socket to the blocking pool.
pub(super) fn send(
    output: &mut Option<Output>,
    peer: SocketAddr,
    bytes: &[u8],
    stride: usize,
) -> bool {
    let Some(out) = output else { return false };
    let Some(socket) = out.socket.upgrade() else {
        return false;
    };
    if out.select(&socket, peer) {
        let tx = Transmit {
            destination: peer,
            contents: bytes,
            segment_size: Some(stride),
            ecn: None,
            src_ip: None,
        };
        match out.state.try_send(socket.as_ref().into(), &tx) {
            Ok(()) => return true,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock || peer_error(&e) => return false,
            Err(_) => {}
        }
    }
    // Fall back to the original path, including its MTU handling.
    *output = None;
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ServerSocket;
    use std::time::Duration;

    fn exclusive(addr: SocketAddr) -> io::Result<()> {
        for reuse in [false, true] {
            let another = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
            another.set_reuse_port(reuse)?;
            assert_eq!(
                another.bind(&addr.into()).unwrap_err().kind(),
                io::ErrorKind::AddrInUse
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn same_port_remains_exclusive_and_routes_both_peers() -> anyhow::Result<()> {
        tokio::time::timeout(Duration::from_secs(5), async {
            let listener = UdpSocket::bind("127.0.0.1:0").await?;
            let addr = listener.local_addr()?;
            let prepared = ServerSocket::prepare(listener)?;
            assert!(!SockRef::from(&prepared.primary).reuse_port()?);
            let other = prepared.companion.as_ref().unwrap();
            assert!(!SockRef::from(other).reuse_port()?);
            exclusive(addr)?;
            let (listener, mut sender, mut incoming) = prepared.start()?;
            let clients = [
                UdpSocket::bind("127.0.0.1:0").await?,
                UdpSocket::bind("127.0.0.1:0").await?,
            ];
            for i in [0, 1, 0] {
                let peer = clients[i].local_addr()?;
                let data = [i as u8; 2400];
                assert!(send(&mut sender.companion, peer, &data, 1200));
                let mut buf = [0; 1201];
                for _ in 0..2 {
                    assert_eq!(clients[i].recv_from(&mut buf).await?, (1200, addr));
                    assert_eq!(buf[..1200], data[..1200]);
                }
                exclusive(addr)?;
                for (n, client) in clients.iter().enumerate() {
                    client.send_to(&[n as u8], addr).await?;
                }
                let mut seen = [false; 2];
                for _ in 0..2 {
                    let (from, bytes) = incoming.next(&listener).await?.unwrap();
                    assert_eq!(bytes.len(), 1);
                    let n = usize::from(bytes[0]);
                    assert!(!seen[n]);
                    seen[n] = true;
                    assert_eq!(clients[n].local_addr()?, from);
                }
            }
            // Retiring the optional sender also releases its receive path.
            sender.companion = None;
            assert!(incoming.next(&listener).await?.is_none());
            clients[0].send_to(b"again", addr).await?;
            let (from, bytes) = incoming.next(&listener).await?.unwrap();
            assert_eq!(from, clients[0].local_addr()?);
            assert_eq!(bytes, b"again");
            drop((listener, incoming, sender));
            UdpSocket::bind(addr).await?;
            Ok::<_, anyhow::Error>(())
        })
        .await?
    }
}
