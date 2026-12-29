use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use boring::ssl::SslFiletype;
use bytes::Bytes;
use maverick_core::config::{ClientAdvancedConfig, ClientServerConfig, LocalConfig, Socks5Config};
use maverick_core::{Frame, FrameType, Mode, SecretString};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tempfile::TempDir;
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, Semaphore};
use tokio::task::JoinHandle;
use tokio::time::{advance, pause, timeout};

#[path = "../../../maverick-tests/tests/support/port_guard.rs"]
mod port_guard;

const MAX_FRAME: usize = 65_536;

#[tokio::test]
async fn udp_capability_fallback_requires_authenticated_absence_before_data() -> Result<()> {
    use crate::connection_manager::ClientTunnelPool;
    use crate::udp_session::{DatagramSession, UdpCapabilityUnsupported};
    use maverick_core::auth::{ClientHello, ServerHello, FEATURE_TLS_CHANNEL_BINDING};
    use maverick_core::config::UdpPolicy;
    use maverick_core::frame::TargetAddr;
    use tokio::net::TcpListener;
    timeout(Duration::from_secs(15), async {
        // 0: authenticated older peer; 1: invalid MAC; 2: malformed admission;
        // 3: authenticated older peer with native-required policy;
        // 4: authenticated peer silent after receiving OpenUdp.
        for fault in 0..5 {
            let (mut peer, h2_trap) = port_guard::with_port_guard(
                async || {
                    let peer = Peer::start().await?;
                    let address = peer.address;
                    Ok((peer, address))
                },
                TcpListener::bind,
                Peer::shutdown,
            ).await?;
            let mut config = peer.config();
            config.advanced.quiche_h3 = false;
            config.advanced.auto_h3 = true;
            config.advanced.udp_policy = Some(if fault == 3 {
                UdpPolicy::NativeRequired
            } else { UdpPolicy::AllowReliable });
            let pool = ClientTunnelPool::new(Arc::new(config.clone()));
            let server = async {
                let mut remote = peer.accepted.recv().await.context("missing accepted peer")?;
                let frame = remote.channel.read(MAX_FRAME).await?.context("missing hello")?;
                let hello = ClientHello::decode(&frame.payload)?;
                let features = if matches!(fault, 2 | 4) { hello.feature_flags }
                    else { hello.feature_flags & FEATURE_TLS_CHANNEL_BINDING };
                let mut response = ServerHello::try_new_with_channel_binding(
                    &config.server.secret, &hello.client_nonce, MAX_FRAME as u32, 4,
                    features, Some(remote.binding))?.encode();
                if fault == 1 { *response.last_mut().unwrap() ^= 1; }
                remote.channel.send(Frame::new(FrameType::ServerHello, 0, 0, response), false, MAX_FRAME).await?;
                if matches!(fault, 2 | 4) {
                    let open = remote.channel.read(MAX_FRAME).await?.context("missing UDP open")?;
                    anyhow::ensure!(open.frame_type == FrameType::OpenUdp && open.flags == 1);
                    if fault == 4 {
                        // Advance only after a real authenticated target request.
                        pause();
                        advance(Duration::from_millis(config.advanced.connect_timeout_ms + 2)).await;
                        tokio::time::resume();
                        return Ok(remote);
                    }
                    // A negotiated capability followed by a malformed response is
                    // a protocol failure, not absence of native UDP capability.
                    remote.channel.send(Frame::new(FrameType::WindowUpdate, 1, 1, Bytes::new()), false, MAX_FRAME).await?;
                }
                Ok::<_, anyhow::Error>(remote)
            };
            let client = async {
                let mut open = Box::pin(DatagramSession::open(&pool,
                    TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST), 9));
                if fault == 0 {
                    tokio::select! {
                        accepted = h2_trap.accept() => { let _ = accepted?; },
                        result = &mut open => anyhow::bail!("capability fallback ended before H2 contact: {}", result.is_ok()),
                    }
                } else {
                    let error = match open.await {
                        Ok(_) => anyhow::bail!("invalid UDP setup was accepted"),
                        Err(error) => error,
                    };
                    anyhow::ensure!((error.downcast_ref::<UdpCapabilityUnsupported>().is_some()) == (fault == 3));
                    if fault == 4 {
                        let stats = pool.connection_snapshot();
                        assert_eq!(OpenFailure::classify(&error), OpenFailure::TargetTimeout);
                        assert_eq!(stats.last_udp_failure, Some(OpenFailure::TargetTimeout));
                        assert_eq!(stats.udp_open_failures, 1);
                        assert_eq!(stats.udp_h2_reliable, 0);
                        assert_eq!(stats.h3_datagrams_sent, 0);
                    }
                    anyhow::ensure!(timeout(Duration::from_millis(80), h2_trap.accept()).await.is_err());
                }
                Ok::<_, anyhow::Error>(())
            };
            let (remote, result) = tokio::join!(server, client);
            let remote = remote?;
            result?;
            drop(remote);
            peer.shutdown().await?;
        }
        Ok::<_, anyhow::Error>(())
    }).await.context("UDP capability classification timed out")?
}

struct Peer {
    address: SocketAddr,
    ca: PathBuf,
    certificate: Vec<u8>,
    accepted: mpsc::Receiver<maverick_quiche::Connected>,
    admission: Arc<Semaphore>,
    stop: oneshot::Sender<()>,
    task: JoinHandle<Result<()>>,
    _socket_guard: std::net::UdpSocket,
    _directory: TempDir,
}

impl Peer {
    async fn start() -> Result<Self> {
        Self::with_classical_peer(false).await
    }

    async fn with_classical_peer(classical: bool) -> Result<Self> {
        let directory = TempDir::new()?;
        let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        let ca = directory.path().join("certificate.pem");
        let key = directory.path().join("key.pem");
        std::fs::write(&ca, certificate.cert.pem())?;
        std::fs::write(&key, certificate.signing_key.serialize_pem())?;
        let mut tls = SslContext::builder(SslMethod::tls())?;
        tls.set_min_proto_version(Some(SslVersion::TLS1_3))?;
        tls.set_max_proto_version(Some(SslVersion::TLS1_3))?;
        tls.set_certificate_chain_file(&ca)?;
        tls.set_private_key_file(&key, SslFiletype::PEM)?;
        tls.check_private_key()?;
        if classical {
            tls.set_curves_list("X25519")?;
        }
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        let address = socket.local_addr()?;
        let socket = socket.into_std()?;
        let socket_guard = socket.try_clone()?;
        let socket = UdpSocket::from_std(socket)?;
        let (send, accepted) = mpsc::channel(1);
        let (stop, stopped) = oneshot::channel();
        let admission = Arc::new(Semaphore::new(2));
        let task = tokio::spawn(maverick_quiche::serve(
            socket,
            tls,
            maverick_quiche::ServeOptions {
                path: "/candidate-test".into(),
                limits: maverick_quiche::Limits {
                    max_frame_size: MAX_FRAME,
                    handshake_timeout: Duration::from_secs(5),
                    // Keep idle expiry distinct from the client's 5-second auth budget.
                    idle_timeout: Duration::from_secs(30),
                },
                max_connections: 2,
                max_connections_per_source: 2,
                admission: Arc::clone(&admission),
                packet_queue_drops: Arc::default(),
            },
            send,
            stopped,
        ));
        Ok(Self {
            address,
            ca,
            certificate: certificate.cert.der().to_vec(),
            accepted,
            admission,
            stop,
            task,
            _socket_guard: socket_guard,
            _directory: directory,
        })
    }

    fn config(&self) -> ClientConfig {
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
                address: self.address.to_string(),
                server_name: "localhost".into(),
                tunnel_path: "/candidate-test".into(),
                credential_id: "candidate-test".into(),
                secret: SecretString::generate(),
                ca_cert: Some(self.ca.clone()),
                cert_pin: Some(format!(
                    "sha256/{}",
                    URL_SAFE_NO_PAD.encode(Sha256::digest(&self.certificate))
                )),
            },
            auth: Default::default(),
            log: Default::default(),
            advanced: ClientAdvancedConfig {
                quiche_h3: true,
                connect_timeout_ms: 5_000,
                ..Default::default()
            },
        }
    }

    async fn shutdown(self) -> Result<()> {
        let _ = self.stop.send(());
        self.task.await?
    }
}

#[tokio::test]
async fn retired_requester_keeps_the_driver_tracked_until_socket_release() -> Result<()> {
    timeout(Duration::from_secs(15), async {
        let mut peer = Peer::start().await?;
        let config = peer.config();
        let (shutdown, lifetime) = watch::channel(false);
        let counters = Arc::new(TransportCounters::default());
        let mut connected = connect_with_budget(
            &config,
            peer.address,
            Duration::from_secs(5),
            Some(&counters),
            Some(lifetime),
        )
        .await?;
        let remote = peer
            .accepted
            .recv()
            .await
            .context("H3 peer was not accepted")?;
        // Pool shutdown retires the requester without stopping the active stream.
        drop(
            connected
                .requester
                .take()
                .context("expected a pooled H3 peer")?,
        );
        shutdown.send(true)?;
        assert!(timeout(Duration::from_millis(10), shutdown.closed())
            .await
            .is_err());
        let data = Bytes::from_static(b"after retirement");
        remote
            .channel
            .send(
                Frame::new(FrameType::TcpData, 0, 1, data.clone()),
                false,
                MAX_FRAME,
            )
            .await?;
        let reply = connected
            .channel
            .read(MAX_FRAME)
            .await?
            .context("missing retained stream data")?;
        assert_eq!(reply.payload, data);
        drop(connected);
        shutdown.closed().await;
        assert!(counters.received.load(std::sync::atomic::Ordering::Acquire) > 0);
        let _rebound = std::net::UdpSocket::bind(remote.peer)?;
        drop(remote);
        peer.shutdown().await
    })
    .await
    .context("retired H3 driver did not finish")?
}

#[tokio::test]
async fn listener_shutdown_drains_queued_upload_after_response_fin() -> Result<()> {
    use maverick_core::auth::{ClientHello, ServerHello};
    use maverick_core::frame::TargetAddr;

    timeout(Duration::from_secs(15), async {
        let mut peer = Peer::start().await?;
        let config = peer.config();
        let client = crate::start_client(config.clone()).await?;
        let address = peer.address;
        let server = async {
            let mut stream = peer.accepted.recv().await.context("missing peer")?;
            let channel = &mut stream.channel;
            let frame = channel.read(MAX_FRAME).await?.context("missing hello")?;
            let hello = ClientHello::decode(&frame.payload)?;
            let response = ServerHello::try_new_with_channel_binding(
                &config.server.secret,
                &hello.client_nonce,
                MAX_FRAME as u32,
                4,
                hello.feature_flags,
                Some(stream.binding),
            )?;
            channel
                .send(
                    Frame::new(FrameType::ServerHello, 0, 0, response.encode()),
                    false,
                    MAX_FRAME,
                )
                .await?;
            let open = channel.read(MAX_FRAME).await?.context("missing open")?;
            assert_eq!(open.frame_type, FrameType::OpenTcp);
            for (kind, end) in [(FrameType::WindowUpdate, false), (FrameType::TcpFin, true)] {
                channel
                    .send(
                        Frame::new(kind, 0, open.flow_id, Bytes::new()),
                        end,
                        MAX_FRAME,
                    )
                    .await?;
            }
            let data = channel.read(MAX_FRAME).await?.context("missing upload")?;
            assert_eq!(data.frame_type, FrameType::TcpData);
            assert_eq!(data.flow_id, open.flow_id);
            assert_eq!(data.payload.len(), MAX_FRAME);
            assert!(data.payload.iter().all(|&b| b == 37));
            let fin = channel
                .read(MAX_FRAME)
                .await?
                .context("missing request FIN")?;
            assert_eq!(fin.frame_type, FrameType::TcpFin);
            assert_eq!(fin.flow_id, open.flow_id);
            assert!(channel.read(MAX_FRAME).await?.is_none());
            Ok::<_, anyhow::Error>(())
        };
        let application = async {
            let pool = &client.tunnel_pool;
            let deadline = pool.setup_deadline();
            let tunnel = pool.open_until(deadline, &mut Default::default()).await?;
            let mut tunnel = crate::session::open_tcp_on_tunnel(
                tunnel,
                TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST),
                address.port(),
                deadline,
            )
            .await?;
            let reply = tunnel
                .read_next_frame()
                .await?
                .context("missing early FIN")?;
            assert_eq!(reply.frame_type, FrameType::TcpFin);
            assert!(tunnel.read_next_frame().await?.is_none());
            // The last send returns when the frame enters the local queue.
            // Stop immediately, before observing any receipt at the peer.
            let bytes = Bytes::from(vec![37; MAX_FRAME]);
            tunnel
                .send_frame(Frame::new(FrameType::TcpData, 0, 1, bytes), false)
                .await?;
            tunnel
                .send_frame(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()), true)
                .await?;
            drop(tunnel);
            client.shutdown().await
        };
        tokio::try_join!(server, application)?;
        peer.shutdown().await
    })
    .await
    .context("listener shutdown left the final upload unfinished")?
}

#[tokio::test]
async fn listener_shutdown_notifies_established_peer() -> Result<()> {
    timeout(Duration::from_secs(15), async {
        let mut peer = Peer::start().await?;
        // Retain the bound port after serve exits so a later client datagram
        // cannot turn an ICMP port-unreachable error into a false close signal.
        let socket_guard = peer._socket_guard.try_clone()?;
        let config = peer.config();
        let mut connected = connect_to(&config, peer.address).await?;
        let remote = peer
            .accepted
            .recv()
            .await
            .context("H3 peer was not accepted")?;
        remote
            .channel
            .send(
                Frame::new(FrameType::TcpData, 0, 1, Bytes::from_static(b"ready")),
                false,
                MAX_FRAME,
            )
            .await?;
        let ready = connected
            .channel
            .read(MAX_FRAME)
            .await?
            .context("missing response before listener shutdown")?;
        assert_eq!(ready.payload, Bytes::from_static(b"ready"));
        peer.shutdown().await?;
        assert!(
            timeout(Duration::from_secs(5), connected.channel.read(MAX_FRAME))
                .await
                .context("listener shutdown did not notify the established H3 peer")?
                .is_err(),
            "listener shutdown did not close the H3 transport"
        );
        // Both application channels stayed alive until the listener's close
        // reached the client; dropping them must not cause the notification.
        drop(remote);
        drop(connected);
        drop(socket_guard);
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("H3 listener shutdown notification test timed out")?
}

#[tokio::test]
async fn listener_shutdown_cancels_pending_handshake() -> Result<()> {
    timeout(Duration::from_secs(15), async {
        let peer = Peer::start().await?;
        let admission = Arc::clone(&peer.admission);
        let spy = UdpSocket::bind("127.0.0.1:0").await?;
        let config = peer.config();
        let mut attempt = Box::pin(connect_to(&config, spy.local_addr()?));
        let mut packet = [0; 1350];
        let (len, client_address) = tokio::select! {
            result = &mut attempt => {
                anyhow::bail!("handshake ended before its first datagram: {}", result.is_ok());
            }
            received = spy.recv_from(&mut packet) => received?,
        };
        spy.send_to(&packet[..len], peer.address).await?;
        loop {
            let (len, source) = tokio::select! {
                result = &mut attempt => {
                    anyhow::bail!("handshake ended before the server flight: {}", result.is_ok());
                }
                received = spy.recv_from(&mut packet) => received?,
            };
            if source == peer.address {
                assert!(len > 0);
                break;
            }
            assert_eq!(source, client_address);
        }
        // The server has replied to Initial, but its flight never reaches the
        // client, so the admitted handshake cannot have completed.
        assert_eq!(admission.available_permits(), 1);
        timeout(Duration::from_secs(2), peer.shutdown())
            .await
            .context("listener shutdown waited for the 5-second handshake timeout")??;
        assert_eq!(admission.available_permits(), 2);
        drop(attempt);
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("H3 pending-handshake shutdown test timed out")?
}

#[tokio::test]
async fn listener_shutdown_cancels_unconsumed_accepts() -> Result<()> {
    timeout(Duration::from_secs(15), async {
        let peer = Peer::start().await?;
        let admission = Arc::clone(&peer.admission);
        let config = peer.config();
        let first = connect_to(&config, peer.address).await?;
        while peer.accepted.len() != 1 {
            tokio::task::yield_now().await;
        }
        let second = connect_to(&config, peer.address).await?;
        assert_eq!(peer.accepted.len(), 1);
        assert_eq!(admission.available_permits(), 0);
        // Keep the full accepted queue alive while stopping. This covers
        // unconsumed accepts without relying on the second task's exact stage.
        let _ = peer.stop.send(());
        timeout(Duration::from_secs(2), peer.task)
            .await
            .context("listener shutdown was held by unconsumed accepts")???;
        // The queued Connected owns its admission permit outside the driver.
        drop(peer.accepted);
        assert_eq!(admission.available_permits(), 2);
        drop(first);
        drop(second);
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("H3 unconsumed-accepts shutdown test timed out")?
}

#[tokio::test]
async fn failed_first_address_reaches_next_verified_h3_peer() -> Result<()> {
    timeout(Duration::from_secs(15), async {
        let mut peer = Peer::start().await?;
        let refused = UdpSocket::bind("127.0.0.1:0").await?;
        let addresses = [refused.local_addr()?, peer.address];
        // A closed ephemeral UDP port gives the connected client an I/O failure.
        drop(refused);
        let config = peer.config();
        let mut connected = connect_to(&config, addresses.as_slice()).await?;
        assert_eq!(connected.peer, peer.address);
        let mut remote = peer
            .accepted
            .recv()
            .await
            .context("H3 peer was not accepted")?;
        connected
            .channel
            .send(
                Frame::new(FrameType::TcpData, 0, 1, Bytes::from_static(b"upload")),
                false,
                MAX_FRAME,
            )
            .await?;
        let upload = remote
            .channel
            .read(MAX_FRAME)
            .await?
            .context("missing upload")?;
        assert_eq!(upload.payload, Bytes::from_static(b"upload"));
        remote
            .channel
            .send(
                Frame::new(FrameType::TcpData, 0, 1, Bytes::from_static(b"download")),
                false,
                MAX_FRAME,
            )
            .await?;
        let download = connected
            .channel
            .read(MAX_FRAME)
            .await?
            .context("missing download")?;
        assert_eq!(download.payload, Bytes::from_static(b"download"));
        drop(connected);
        drop(remote);
        peer.shutdown().await
    })
    .await
    .context("H3 candidate forwarding test timed out")?
}

#[tokio::test]
async fn mismatched_request_path_is_rejected_without_an_authentication_timeout() -> Result<()> {
    timeout(Duration::from_secs(15), async {
        let peer = Peer::start().await?;
        let mut config = peer.config();
        config.server.tunnel_path = "/wrong-path".into();
        let connected = connect_to(&config, peer.address).await?;
        let result = crate::h3::open(&config, connected.channel, connected.binding).await;
        peer.shutdown().await?;
        let error = result
            .err()
            .context("mismatched H3 request path was accepted")?;
        assert!(
            !error
                .chain()
                .any(|cause| cause.to_string().contains("H3 authentication timed out")),
            "the rejected request waited for the client's authentication timeout"
        );
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("H3 request-path rejection test timed out")?
}

#[tokio::test]
async fn pin_mismatch_stops_before_the_next_address_or_application_frame() -> Result<()> {
    timeout(Duration::from_secs(15), async {
        let mut peer = Peer::start().await?;
        let later = UdpSocket::bind("127.0.0.1:0").await?;
        let addresses = [peer.address, later.local_addr()?];
        let mut config = peer.config();
        let mut wrong_pin = Sha256::digest(&peer.certificate);
        wrong_pin[0] ^= 0xff;
        config.server.cert_pin = Some(format!("sha256/{}", URL_SAFE_NO_PAD.encode(wrong_pin)));
        let result = connect_to(&config, addresses.as_slice()).await;
        let error = result.err().context("incorrect pin was accepted")?;
        assert!(error
            .to_string()
            .contains("H3 server certificate pin mismatch"));
        let mut remote = peer
            .accepted
            .recv()
            .await
            .context("H3 peer was not accepted")?;
        assert!(
            !matches!(remote.channel.inbound.recv().await, Some(Ok(Some(_)))),
            "pin mismatch sent an application frame"
        );
        let mut packet = [0; 1350];
        assert_eq!(
            later.try_recv(&mut packet).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        drop(remote);
        peer.shutdown().await
    })
    .await
    .context("H3 pin rejection test timed out")?
}

#[tokio::test]
async fn tls_identity_failure_does_not_try_a_later_unreachable_address() -> Result<()> {
    timeout(Duration::from_secs(10), async {
        let peer = Peer::start().await?;
        let later = UdpSocket::bind("127.0.0.1:0").await?;
        let mut config = peer.config();
        config.server.server_name = "wrong.localhost".into();
        let addresses = [peer.address, later.local_addr()?];
        let error = connect_to(&config, addresses.as_slice())
            .await
            .err()
            .context("wrong hostname accepted")?;
        assert!(error
            .downcast_ref::<maverick_quiche::NetworkUnavailable>()
            .is_none());
        assert_eq!(
            later.try_recv(&mut [0; 1350]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        peer.shutdown().await
    })
    .await?
}

#[tokio::test]
async fn silent_first_address_keeps_the_original_total_budget() -> Result<()> {
    let peer = Peer::start().await?;
    let silent = UdpSocket::bind("127.0.0.1:0").await?;
    let later = UdpSocket::bind("127.0.0.1:0").await?;
    let addresses = [silent.local_addr()?, later.local_addr()?];
    let config = peer.config();
    let attempt = connect_to(&config, addresses.as_slice());
    tokio::pin!(attempt);
    let mut packet = [0; 1350];
    let (_, client_address) = tokio::select! {
        result = &mut attempt => {
            anyhow::bail!("silent peer connection ended before its first datagram: {}", result.is_ok());
        }
        packet = silent.recv_from(&mut packet) => packet?,
    };
    pause();
    advance(Duration::from_millis(config.advanced.connect_timeout_ms)).await;
    let result = timeout(Duration::from_millis(1), &mut attempt)
        .await
        .context("each address received a fresh connection timeout")?;
    let error = result.err().context("silent peer unexpectedly connected")?;
    assert!(error
        .downcast_ref::<maverick_quiche::NetworkUnavailable>()
        .is_some());
    assert_eq!(
        later.try_recv(&mut packet).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    // Cancellation of the timed-out handshake releases its client UDP socket.
    let _rebound = std::net::UdpSocket::bind(client_address)?;
    peer.shutdown().await
}

#[tokio::test]
async fn classical_h3_peer_fails_strict_without_network_fallback() -> Result<()> {
    let mut peer = Peer::with_classical_peer(true).await?;
    let mut config = peer.config();
    config.advanced.tls_key_exchange = maverick_core::config::TlsKeyExchange::RequireHybrid;
    let error = connect_to(&config, peer.address)
        .await
        .err()
        .context("classical H3 peer accepted")?;
    assert!(
        error
            .downcast_ref::<maverick_quiche::NetworkUnavailable>()
            .is_none(),
        "{error:#}"
    );
    assert!(peer.accepted.try_recv().is_err());
    peer.shutdown().await
}
