use anyhow::{bail, Context, Result};
use bytes::Bytes;
use maverick_core::frame::{Frame, FrameType, OpenUdpPayload, UdpPacketPayload};
use maverick_core::ClientConfig;
use tokio::time::{timeout, timeout_at, Duration, Instant};

use crate::diagnostics::OpenFailure;
use crate::transport::UdpRoute;
use crate::tunnel::{self, ClientTunnel};
use crate::ClientTunnelPool;

const UDP_FLOW_ID: u64 = 1;

pub async fn relay_udp_packet(
    config: &ClientConfig,
    packet: UdpPacketPayload,
) -> Result<UdpPacketPayload> {
    if config.advanced.udp_policy.is_some() {
        let pool = ClientTunnelPool::new(std::sync::Arc::new(config.clone()));
        return crate::udp_session::exchange(&pool, packet).await;
    }
    #[cfg(feature = "experimental-h3")]
    if config.advanced.quiche_h3 || config.advanced.auto_h3 {
        let mut association =
            crate::h3::NativeUdpAssociation::open(config, packet.target.clone(), packet.port)
                .await?;
        anyhow::ensure!(
            association.send(packet.data)?,
            "native UDP payload exceeds capacity or queue is full"
        );
        let data = timeout(
            Duration::from_millis(config.advanced.udp_idle_timeout_ms),
            association.recv(),
        )
        .await??;
        let _ = association.close().await;
        return Ok(UdpPacketPayload::new(packet.target, packet.port, data));
    }
    let mut association = UdpAssociation::open(config).await?;
    let response = association.relay_packet(packet).await?;
    let _ = association.close().await;
    Ok(response)
}

pub struct UdpAssociation {
    tunnel: Option<ClientTunnel>,
    flow_id: u64,
    response_timeout: Duration,
    shutdown_timeout: Duration,
}

impl UdpAssociation {
    fn require_legacy(config: &ClientConfig) -> Result<()> {
        anyhow::ensure!(
            config.advanced.udp_policy.is_none(),
            "explicit UDP policy requires ProxyConnector::open_udp or relay_udp_packet"
        );
        anyhow::ensure!(
            !config.advanced.quiche_h3 && !config.advanced.auto_h3,
            "use NativeUdpAssociation for fixed-target native H3 UDP"
        );
        anyhow::ensure!(
            UdpRoute::configured(config) == UdpRoute::H2Legacy,
            OpenFailure::Unsupported
        );
        Ok(())
    }

    pub async fn open(config: &ClientConfig) -> Result<Self> {
        Self::require_legacy(config)?;
        let deadline = Instant::now() + Duration::from_millis(config.advanced.connect_timeout_ms);
        let tunnel = timeout_at(deadline, tunnel::open(config))
            .await
            .context(OpenFailure::ProxyTimeout)??;
        Self::open_with_tunnel(config, tunnel, deadline).await
    }

    pub(crate) async fn open_with_pool(pool: &ClientTunnelPool) -> Result<Self> {
        Self::require_legacy(pool.config())?;
        let deadline = pool.setup_deadline();
        let tunnel = pool.open_until(deadline, &mut Default::default()).await?;
        Self::open_with_tunnel(pool.config(), tunnel, deadline).await
    }

    async fn open_with_tunnel(
        config: &ClientConfig,
        mut tunnel: ClientTunnel,
        deadline: Instant,
    ) -> Result<Self> {
        // Legacy OpenUdp does not name a target. This is still a proxy wait.
        timeout_at(deadline, async {
            tunnel
                .send_frame(
                    Frame::new(
                        FrameType::OpenUdp,
                        0,
                        UDP_FLOW_ID,
                        OpenUdpPayload::new(config.advanced.udp_idle_timeout_ms).encode(),
                    ),
                    false,
                )
                .await?;
            match tunnel.read_next_frame().await? {
                Some(frame)
                    if frame.frame_type == FrameType::WindowUpdate
                        && frame.flow_id == UDP_FLOW_ID =>
                {
                    Ok(Self {
                        tunnel: Some(tunnel),
                        flow_id: UDP_FLOW_ID,
                        response_timeout: Duration::from_millis(
                            config.advanced.udp_idle_timeout_ms,
                        ),
                        shutdown_timeout: Duration::from_millis(config.advanced.connect_timeout_ms),
                    })
                }
                Some(frame) if frame.frame_type == FrameType::Error => {
                    tunnel.finish_response().await?;
                    Err(OpenFailure::remote(&frame.payload).into())
                }
                _ => bail!("server closed before UDP flow opened"),
            }
        })
        .await
        .context(OpenFailure::ProxyTimeout)?
    }

    /// Between exchanges there is no outstanding reply. A peer close, error
    /// or unsolicited frame makes this stream ineligible for the next packet.
    pub(crate) async fn wait_for_idle_end(&mut self) {
        if let Some(tunnel) = &mut self.tunnel {
            let _ = tunnel.read_next_frame().await;
        }
    }

    /// Only completed exchanges can reuse this request/reply stream. If a
    /// pending exchange is cancelled or fails, open a new association.
    pub async fn relay_packet(&mut self, packet: UdpPacketPayload) -> Result<UdpPacketPayload> {
        let payload = packet.encode()?;
        // A partial write cannot be followed by CloseFlow. Even a fully sent
        // request could leave an unclaimed reply for a subsequent datagram.
        let mut tunnel = self.tunnel.take().context(OpenFailure::Closed)?;
        let reply = timeout(self.response_timeout, async {
            tunnel
                .send_frame(
                    Frame::new(FrameType::UdpPacket, 0, self.flow_id, payload),
                    false,
                )
                .await?;

            loop {
                match tunnel.read_next_frame().await? {
                    Some(frame) => {
                        if frame.frame_type == FrameType::CloseFlow {
                            tunnel.finish_response().await?;
                        }
                        if let Some(packet) = udp_response_from_frame(frame, self.flow_id)? {
                            return Ok(packet);
                        }
                    }
                    None => bail!("server closed before UDP response"),
                }
            }
        })
        .await
        .map_err(|_| anyhow::anyhow!("UDP relay response timed out"))??;
        self.tunnel = Some(tunnel);
        Ok(reply)
    }

    pub async fn close(self) -> Result<()> {
        let mut tunnel = self.tunnel.context(OpenFailure::Closed)?;
        timeout(self.shutdown_timeout, async {
            tunnel
                .send_frame(
                    Frame::new(FrameType::CloseFlow, 0, self.flow_id, Bytes::new()),
                    true,
                )
                .await?;
            tunnel.finish_response_after_explicit_udp_close().await
        })
        .await
        .context("legacy UDP close timed out")?
    }
}

fn udp_response_from_frame(frame: Frame, flow_id: u64) -> Result<Option<UdpPacketPayload>> {
    if frame.frame_type == FrameType::UdpPacket && frame.flow_id == flow_id {
        return UdpPacketPayload::decode(&frame.payload)
            .map(Some)
            .map_err(Into::into);
    }
    if frame.frame_type == FrameType::Error {
        bail!("UDP relay failed");
    }
    if matches!(frame.frame_type, FrameType::CloseFlow | FrameType::TcpFin) {
        bail!("UDP flow closed");
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use maverick_core::frame::TargetAddr;

    fn legacy_config(address: std::net::SocketAddr) -> maverick_core::Result<ClientConfig> {
        let secret = maverick_core::SecretString::generate();
        ClientConfig::from_yaml_str(&format!(
            "version: 1\nlocal:\n  socks5:\n    listen: '127.0.0.1:0'\nserver:\n  address: '{}'\n  server_name: localhost\n  tunnel_path: /udp-test\n  credential_id: test\n  secret: '{}'\n",
            address, secret.expose_secret()))
    }

    #[tokio::test(start_paused = true)]
    async fn legacy_admission_uses_remaining_proxy_budget() -> Result<()> {
        use crate::tunnel::relay_tests::{h2_pair, request_frame};
        let config = legacy_config("127.0.0.1:1".parse()?)?;
        let (tunnel, mut request, _response, _drivers) =
            h2_pair(65_535, Duration::from_secs(10)).await?;
        let start = Instant::now();
        let deadline = start + Duration::from_millis(100);
        tokio::time::advance(Duration::from_millis(65)).await;
        let opening = UdpAssociation::open_with_tunnel(&config, tunnel, deadline);
        let peer = async {
            let frame = request_frame(&mut request, &mut bytes::BytesMut::new()).await?;
            assert_eq!(frame.frame_type, FrameType::OpenUdp);
            assert_eq!(frame.flags, 0);
            Ok::<_, anyhow::Error>(())
        };
        let (result, observed) = timeout(Duration::from_secs(1), async {
            tokio::join!(opening, peer)
        })
        .await?;
        observed?;
        let error = result.err().context("silent proxy admitted legacy UDP")?;
        assert_eq!(OpenFailure::classify(&error), OpenFailure::ProxyTimeout);
        assert!(
            (Duration::from_millis(100)..=Duration::from_millis(102)).contains(&start.elapsed())
        );
        Ok(())
    }

    fn admitted_session(tunnel: ClientTunnel) -> UdpAssociation {
        UdpAssociation {
            tunnel: Some(tunnel),
            flow_id: UDP_FLOW_ID,
            response_timeout: Duration::from_millis(100),
            shutdown_timeout: Duration::from_millis(200),
        }
    }

    fn packet(data: &'static [u8]) -> UdpPacketPayload {
        UdpPacketPayload::new(
            TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST),
            9,
            Bytes::from_static(data),
        )
    }

    #[tokio::test(start_paused = true)]
    async fn interrupted_legacy_write_never_appends_another_frame() -> Result<()> {
        use crate::tunnel::relay_tests::h2_pair;
        for cancel in [false, true] {
            let (tunnel, mut request, _response, _drivers) =
                h2_pair(1, Duration::from_secs(10)).await?;
            let mut session = admitted_session(tunnel);
            {
                let mut first = Box::pin(session.relay_packet(packet(b"first")));
                tokio::select! {
                    result = &mut first => bail!("exchange ended before first byte: {}", result.is_ok()),
                    data = request.data() => assert_eq!(data.context("missing prefix")??.len(), 1),
                }
                // Leave the only byte of credit consumed. Drop the pending
                // future or let the exchange's response deadline elapse.
                if !cancel {
                    first.await.unwrap_err();
                }
            }
            request.flow_control().release_capacity(1)?;
            let next = session.relay_packet(packet(b"second")).await.unwrap_err();
            assert_eq!(OpenFailure::classify(&next), OpenFailure::Closed);
            let close = session.close().await.unwrap_err();
            assert_eq!(OpenFailure::classify(&close), OpenFailure::Closed);
            assert!(!matches!(
                timeout(Duration::from_millis(10), request.data()).await?,
                Some(Ok(_))
            ));
        }
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn legacy_stream_reuses_only_after_complete_exchanges() -> Result<()> {
        use crate::tunnel::relay_tests::{h2_pair, request_frame};
        let (tunnel, mut request, mut response, _drivers) =
            h2_pair(65_535, Duration::from_secs(10)).await?;
        let mut session = admitted_session(tunnel);
        let mut buf = bytes::BytesMut::new();
        for body in [b"one", b"two", b"end"] {
            let mut exchange = Box::pin(session.relay_packet(packet(body)));
            let frame = tokio::select! {
                result = &mut exchange => bail!("exchange ended before request: {}", result.is_ok()),
                frame = request_frame(&mut request, &mut buf) => frame?,
            };
            assert_eq!(frame.frame_type, FrameType::UdpPacket);
            assert_eq!(UdpPacketPayload::decode(&frame.payload)?, packet(body));
            response.send_data(
                maverick_core::grpc::encode_grpc_frame(frame, 65_536)?,
                false,
            )?;
            if body == b"end" {
                // A reply is already on its way when the caller cancels.
                drop(exchange);
                break;
            }
            assert_eq!(exchange.await?, packet(body));
        }
        let next = session.relay_packet(packet(b"new")).await.unwrap_err();
        assert_eq!(OpenFailure::classify(&next), OpenFailure::Closed);
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn legacy_udp_blocked_writes_respect_packet_and_close_budgets() -> Result<()> {
        use crate::tunnel::relay_tests::h2_pair;
        for close in [false, true] {
            let (tunnel, _request, _response, _drivers) =
                h2_pair(0, Duration::from_secs(10)).await?;
            let mut session = admitted_session(tunnel);
            let start = Instant::now();
            let expected = if close {
                session.close().await.unwrap_err();
                Duration::from_millis(200)
            } else {
                session.relay_packet(packet(b"data")).await.unwrap_err();
                Duration::from_millis(100)
            };
            assert!((expected..=expected + Duration::from_millis(2)).contains(&start.elapsed()));
        }
        Ok(())
    }

    #[tokio::test]
    async fn legacy_websocket_rejects_udp_before_opening() -> Result<()> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let mut config = legacy_config(listener.local_addr()?)?;
        config.auth.channel_binding.enabled = false;
        config.auth.channel_binding.require = false;
        config.advanced.stealth.tls_fingerprint =
            maverick_core::config::TlsFingerprintMode::RustlsDefault;
        let front = &mut config.advanced.stealth.cdn_fronting;
        front.enabled = true;
        front.carrier = maverick_core::config::CdnFrontingCarrier::WebSocket;
        front.trusted_tls_terminating_provider = true;
        config.validate()?;
        let pool = ClientTunnelPool::new(std::sync::Arc::new(config.clone()));
        let attempts = async {
            for result in [
                UdpAssociation::open(&config).await,
                UdpAssociation::open_with_pool(&pool).await,
            ] {
                let error = result.err().context("WebSocket admitted UDP")?;
                assert_eq!(OpenFailure::classify(&error), OpenFailure::Unsupported);
            }
            Ok::<_, anyhow::Error>(())
        };
        tokio::select! {
            result = attempts => result?,
            _ = listener.accept() => bail!("WebSocket contacted for UDP"),
            _ = tokio::time::sleep(Duration::from_secs(2)) => bail!("unsupported UDP open stalled"),
        }
        Ok(())
    }

    #[tokio::test]
    async fn legacy_udp_api_rejects_explicit_session_policy_before_connecting() -> Result<()> {
        use maverick_core::config::UdpPolicy;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let mut config = legacy_config(listener.local_addr()?)?;
        for policy in [UdpPolicy::NativeRequired, UdpPolicy::AllowReliable] {
            // Public struct construction must not bypass the configured policy.
            config.advanced.udp_policy = Some(policy);
            let open = UdpAssociation::open(&config);
            tokio::pin!(open);
            tokio::select! {
                result = &mut open => assert!(result.is_err()),
                _ = listener.accept() => anyhow::bail!("legacy UDP contacted H2 despite explicit session policy"),
                _ = tokio::time::sleep(Duration::from_secs(2)) => anyhow::bail!("legacy policy rejection stalled"),
            }
            let pool = ClientTunnelPool::new(std::sync::Arc::new(config.clone()));
            let open = UdpAssociation::open_with_pool(&pool);
            tokio::pin!(open);
            tokio::select! {
                result = &mut open => assert!(result.is_err()),
                _ = listener.accept() => anyhow::bail!("legacy pooled UDP ignored session policy"),
                _ = tokio::time::sleep(Duration::from_secs(2)) => anyhow::bail!("legacy pooled policy rejection stalled"),
            }
        }
        Ok(())
    }

    #[test]
    fn udp_response_decodes_matching_packet() -> Result<()> {
        let packet = UdpPacketPayload::new(
            TargetAddr::Domain("example.com".into()),
            53,
            Bytes::from_static(b"query"),
        );
        let frame = Frame::new(FrameType::UdpPacket, 0, UDP_FLOW_ID, packet.encode()?);

        let decoded = udp_response_from_frame(frame, UDP_FLOW_ID)?.unwrap();

        assert_eq!(decoded, packet);
        Ok(())
    }

    #[test]
    fn udp_response_ignores_unrelated_packet_flow() -> Result<()> {
        let packet = UdpPacketPayload::new(
            TargetAddr::Domain("example.com".into()),
            53,
            Bytes::from_static(b"query"),
        );
        let frame = Frame::new(FrameType::UdpPacket, 0, UDP_FLOW_ID + 1, packet.encode()?);

        assert!(udp_response_from_frame(frame, UDP_FLOW_ID)?.is_none());
        Ok(())
    }

    #[test]
    fn udp_response_errors_on_remote_failure_frames() {
        let err = udp_response_from_frame(
            Frame::new(FrameType::Error, 0, UDP_FLOW_ID, Bytes::new()),
            UDP_FLOW_ID,
        )
        .unwrap_err();
        assert!(err.to_string().contains("UDP relay failed"));

        let err = udp_response_from_frame(
            Frame::new(FrameType::CloseFlow, 0, UDP_FLOW_ID, Bytes::new()),
            UDP_FLOW_ID,
        )
        .unwrap_err();
        assert!(err.to_string().contains("UDP flow closed"));
    }
}
