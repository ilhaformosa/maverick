//! Persistent UDP sessions. Selection happens before any application data.
use crate::diagnostics::OpenFailure;
use crate::transport::UdpRoute;
use crate::{connection_manager::ClientTunnelPool, tunnel::ClientTunnel};
use anyhow::{bail, Context, Result};
use bytes::Bytes;
use maverick_core::frame::{
    Frame, FrameType, OpenTcpPayload, TargetAddr, MAX_RELIABLE_UDP_PAYLOAD, RELIABLE_UDP_FLAGS,
};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{timeout_at, Instant};

#[derive(Debug)]
pub struct UdpCapabilityUnsupported;

impl std::fmt::Display for UdpCapabilityUnsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("peer does not support the required UDP session capability")
    }
}
impl std::error::Error for UdpCapabilityUnsupported {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UdpCarrier {
    H2Reliable,
    H3Native,
}

impl UdpCarrier {
    /// The same fixed label used in the CLI report.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::H2Reliable => "h2_reliable",
            Self::H3Native => "h3_native",
        }
    }
}

/// H2 and H3 announce their negotiated payload cap in the same two-byte field.
pub(crate) fn admitted_payload(
    reply: Option<Frame>,
    flags: u8,
    flow_id: u64,
    limit: usize,
) -> Result<usize> {
    let ack = reply
        .context(OpenFailure::Network)
        .context("UDP admission closed")?;
    if ack.frame_type == FrameType::Error {
        return Err(OpenFailure::remote(&ack.payload).into());
    }
    anyhow::ensure!(
        ack.frame_type == FrameType::WindowUpdate
            && ack.flags == flags
            && ack.flow_id == flow_id
            && ack.payload.len() == 2,
        OpenFailure::Protocol
    );
    let maximum = usize::from(u16::from_be_bytes([ack.payload[0], ack.payload[1]]));
    anyhow::ensure!((1..=limit).contains(&maximum), OpenFailure::Protocol);
    Ok(maximum)
}

pub enum DatagramSession {
    Reliable(ReliableUdpAssociation),
    #[cfg(feature = "experimental-h3")]
    Native(Box<crate::h3::NativeUdpAssociation>),
}

impl DatagramSession {
    pub(crate) async fn open(
        pool: &ClientTunnelPool,
        target: TargetAddr,
        port: u16,
    ) -> Result<Self> {
        if pool.config().advanced.udp_policy.is_none() {
            anyhow::ensure!(
                UdpRoute::configured(pool.config()) != UdpRoute::Unsupported,
                OpenFailure::Unsupported
            );
            return Err(anyhow::Error::new(OpenFailure::Config)
                .context("UDP sessions require an explicit udp_policy"));
        }
        Self::open_until(pool, target, port, pool.setup_deadline()).await
    }

    async fn open_until(
        pool: &ClientTunnelPool,
        target: TargetAddr,
        port: u16,
        deadline: Instant,
    ) -> Result<Self> {
        // Each stage uses this same deadline and reports where the wait ended.
        let result = Self::open_inner(pool, target, port, deadline).await;
        pool.stats.udp(result.as_ref().map(Self::carrier));
        result
    }

    pub(crate) async fn open_for_relay(
        pool: &ClientTunnelPool,
        target: TargetAddr,
        port: u16,
        first_size: usize,
    ) -> Result<Self> {
        let deadline = pool.setup_deadline();
        let association = if pool.config().advanced.udp_policy.is_some() {
            Self::open_until(pool, target, port, deadline).await?
        } else {
            #[cfg(feature = "experimental-h3")]
            {
                let native = crate::h3::NativeUdpAssociation::open_pooled_until(
                    pool, target, port, deadline,
                )
                .await?;
                Self::Native(Box::new(native))
            }
            #[cfg(not(feature = "experimental-h3"))]
            bail!("legacy H2 UDP uses its request/response path")
        };
        #[cfg(feature = "experimental-h3")]
        if let Self::Native(native) = &association {
            native.prepare_first(first_size, deadline).await;
        }
        #[cfg(not(feature = "experimental-h3"))]
        let _ = first_size;
        Ok(association)
    }

    async fn open_inner(
        pool: &ClientTunnelPool,
        target: TargetAddr,
        port: u16,
        deadline: Instant,
    ) -> Result<Self> {
        let config = pool.config();
        let route = UdpRoute::configured(config);
        #[cfg(feature = "experimental-h3")]
        if matches!(route, UdpRoute::H3Native | UdpRoute::PreferNative) {
            let tunnel = pool
                .h3
                .open(
                    pool,
                    deadline,
                    config.advanced.auto_h3,
                    &mut Default::default(),
                )
                .await?;
            let native = match tunnel {
                Some(tunnel) => {
                    crate::h3::NativeUdpAssociation::from_tunnel(
                        tunnel,
                        target.clone(),
                        port,
                        true,
                        deadline,
                    )
                    .await
                }
                None => Err(maverick_quiche::NetworkUnavailable.into()),
            };
            match native {
                Ok(session) => return Ok(Self::Native(Box::new(session))),
                Err(error)
                    if route == UdpRoute::PreferNative
                        && (error
                            .downcast_ref::<maverick_quiche::NetworkUnavailable>()
                            .is_some()
                            || error.downcast_ref::<UdpCapabilityUnsupported>().is_some()) =>
                {
                    if error.is::<UdpCapabilityUnsupported>() {
                        let mut counts = pool.stats.counters();
                        counts.h3_udp_unsupported += 1;
                        counts.activity.h3_udp_unsupported = Some(counts.activity.stamp());
                    }
                }
                Err(error) => return Err(error),
            }
        }
        anyhow::ensure!(
            matches!(route, UdpRoute::H2Reliable | UdpRoute::PreferNative),
            "native UDP cannot use H2"
        );
        Ok(Self::Reliable(
            ReliableUdpAssociation::open(pool, target, port, deadline).await?,
        ))
    }

    // Only the SOCKS relay waits for queue capacity. SDK sends remain
    // nonblocking and use the same size and admission checks as before.
    pub(crate) fn relay_outbound(&self) -> mpsc::Sender<Bytes> {
        match self {
            Self::Reliable(session) => session.outgoing.clone(),
            #[cfg(feature = "experimental-h3")]
            Self::Native(session) => session.relay_outbound(),
        }
    }

    pub fn carrier(&self) -> UdpCarrier {
        match self {
            Self::Reliable(_) => UdpCarrier::H2Reliable,
            #[cfg(feature = "experimental-h3")]
            Self::Native(_) => UdpCarrier::H3Native,
        }
    }
    pub fn max_payload(&self) -> usize {
        match self {
            Self::Reliable(session) => session.max_payload(),
            #[cfg(feature = "experimental-h3")]
            Self::Native(session) => session.max_payload(),
        }
    }
    pub fn send(&self, packet: Bytes) -> Result<bool> {
        match self {
            Self::Reliable(session) => session.send(packet),
            #[cfg(feature = "experimental-h3")]
            Self::Native(session) => session.send(packet),
        }
    }
    pub async fn recv(&mut self) -> Result<Bytes> {
        match self {
            Self::Reliable(session) => session.recv().await,
            #[cfg(feature = "experimental-h3")]
            Self::Native(session) => session.recv().await,
        }
    }
    pub async fn close(self) -> Result<()> {
        match self {
            Self::Reliable(session) => session.close().await,
            #[cfg(feature = "experimental-h3")]
            Self::Native(session) => session.close().await,
        }
    }
}

pub struct ReliableUdpAssociation {
    outgoing: mpsc::Sender<Bytes>,
    incoming: mpsc::Receiver<Result<Bytes>>,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<Result<()>>>,
    maximum: usize,
    shutdown_timeout: std::time::Duration,
}

impl ReliableUdpAssociation {
    pub(crate) async fn open(
        pool: &ClientTunnelPool,
        target: TargetAddr,
        port: u16,
        deadline: Instant,
    ) -> Result<Self> {
        let tunnel = pool.open_h2(deadline, &mut Default::default()).await?;
        let shutdown_timeout =
            std::time::Duration::from_millis(pool.config().advanced.connect_timeout_ms);
        Self::from_tunnel(tunnel, target, port, deadline, shutdown_timeout).await
    }

    async fn from_tunnel(
        tunnel: ClientTunnel,
        target: TargetAddr,
        port: u16,
        deadline: Instant,
        shutdown_timeout: std::time::Duration,
    ) -> Result<Self> {
        let ClientTunnel::H2(mut tunnel) = tunnel else {
            bail!("reliable UDP requires H2");
        };
        anyhow::ensure!(tunnel.udp_sessions, UdpCapabilityUnsupported);
        let payload = OpenTcpPayload {
            target,
            port,
            initial_data: Bytes::new(),
        }
        .encode()?;
        let ack = timeout_at(deadline, async {
            let (mut writer, mut reader) = tunnel.split(None);
            writer
                .send_frame(
                    Frame::new(FrameType::OpenUdp, RELIABLE_UDP_FLAGS, 1, payload),
                    false,
                )
                .await?;
            reader.read_next_frame().await
        })
        .await
        .context(OpenFailure::TargetTimeout)??;
        let maximum = admitted_payload(
            ack,
            RELIABLE_UDP_FLAGS,
            1,
            MAX_RELIABLE_UDP_PAYLOAD.min(tunnel.max_frame_size),
        )?;
        let (outgoing, mut packets) = mpsc::channel::<Bytes>(32);
        let (received, incoming) = mpsc::channel(32);
        let (stop, mut stopped) = oneshot::channel();
        let task = tokio::spawn(async move {
            let (mut writer, mut reader) = tunnel.split(None);
            let upload = async {
                loop {
                    let packet = tokio::select! {
                        biased;
                        _ = &mut stopped => None,
                        packet = packets.recv() => packet,
                    };
                    let Some(packet) = packet else {
                        break;
                    };
                    writer
                        .send_frame(
                            Frame::new(FrameType::UdpPacket, RELIABLE_UDP_FLAGS, 1, packet),
                            false,
                        )
                        .await?;
                }
                writer
                    .send_frame(Frame::new(FrameType::CloseFlow, 0, 1, Bytes::new()), true)
                    .await
            };
            let download = async {
                loop {
                    let frame = reader
                        .read_next_frame()
                        .await?
                        .context("reliable UDP transport closed")?;
                    if frame.frame_type == FrameType::Padding {
                        continue;
                    }
                    anyhow::ensure!(frame.flow_id == 1, "UDP response flow ID mismatch");
                    if frame.frame_type == FrameType::CloseFlow {
                        anyhow::ensure!(
                            frame.flags == 0 && frame.payload.is_empty(),
                            "invalid UDP close"
                        );
                        reader.finish_response(false).await?;
                        return Ok::<_, anyhow::Error>(());
                    }
                    anyhow::ensure!(
                        frame.frame_type == FrameType::UdpPacket
                            && frame.flags == RELIABLE_UDP_FLAGS
                            && frame.payload.len() <= maximum,
                        "invalid reliable UDP response"
                    );
                    // Explicit close discards queued application replies while the
                    // reliable response is drained to its completion/trailers.
                    let _ = received.send(Ok(frame.payload)).await;
                }
            };
            let result = {
                tokio::pin!(upload, download);
                tokio::select! {
                    result = &mut upload => match result {
                        Ok(()) => download.await,
                        Err(error) => Err(error),
                    },
                    result = &mut download => result,
                }
            };
            if let Err(error) = &result {
                let _ = received.try_send(Err(anyhow::anyhow!(error.to_string())));
            }
            result
        });
        Ok(Self {
            outgoing,
            incoming,
            stop: Some(stop),
            task: Some(task),
            maximum,
            shutdown_timeout,
        })
    }

    pub fn max_payload(&self) -> usize {
        self.maximum
    }

    /// Queued is not delivered. Oversize/full queues drop without replay.
    pub fn send(&self, packet: Bytes) -> Result<bool> {
        if packet.len() > self.maximum {
            return Ok(false);
        }
        match self.outgoing.try_send(packet) {
            Ok(()) => Ok(true),
            Err(mpsc::error::TrySendError::Full(_)) => Ok(false),
            Err(mpsc::error::TrySendError::Closed(_)) => bail!("reliable UDP session closed"),
        }
    }

    pub async fn recv(&mut self) -> Result<Bytes> {
        self.incoming
            .recv()
            .await
            .context("reliable UDP session closed")?
    }

    pub async fn close(mut self) -> Result<()> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        // Do not let queued responses hold graceful shutdown behind the caller.
        self.incoming.close();
        // Keep ownership in self so canceling close still runs Drop's abort.
        if let Some(task) = self.task.as_mut() {
            match tokio::time::timeout(self.shutdown_timeout, &mut *task).await {
                Ok(result) => result??,
                Err(_) => {
                    task.abort();
                    let _ = task.await;
                    bail!("reliable UDP close timed out");
                }
            }
        }
        Ok(())
    }
}

impl Drop for ReliableUdpAssociation {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// Compatibility convenience operation; target silence never triggers a retry.
pub(crate) async fn exchange(
    pool: &ClientTunnelPool,
    packet: maverick_core::frame::UdpPacketPayload,
) -> Result<maverick_core::frame::UdpPacketPayload> {
    let mut session = DatagramSession::open_for_relay(
        pool,
        packet.target.clone(),
        packet.port,
        packet.data.len(),
    )
    .await?;
    anyhow::ensure!(
        session.send(packet.data)?,
        "UDP packet exceeds capacity or queue is full"
    );
    let reply = tokio::time::timeout(
        std::time::Duration::from_millis(pool.config().advanced.udp_idle_timeout_ms),
        session.recv(),
    )
    .await;
    let _ = session.close().await;
    Ok(maverick_core::frame::UdpPacketPayload::new(
        packet.target,
        packet.port,
        reply.context("UDP response timed out")??,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maverick_core::frame::ErrorCode;

    #[tokio::test(start_paused = true)]
    async fn silent_reliable_target_exhausts_only_remaining_admission_budget() -> Result<()> {
        use crate::tunnel::relay_tests::{h2_pair, request_frame};
        use std::time::Duration;
        let idle = Duration::from_secs(10);
        let (mut tunnel, mut request, _response, _drivers) = h2_pair(65_535, idle).await?;
        let ClientTunnel::H2(inner) = &mut tunnel else {
            unreachable!()
        };
        inner.udp_sessions = true;
        let start = Instant::now();
        let deadline = start + Duration::from_millis(100);
        tokio::time::advance(Duration::from_millis(65)).await;
        let opening = ReliableUdpAssociation::from_tunnel(
            tunnel,
            TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST),
            9,
            deadline,
            idle,
        );
        let peer = async {
            let frame = request_frame(&mut request, &mut bytes::BytesMut::new()).await?;
            assert_eq!(frame.frame_type, FrameType::OpenUdp);
            assert_eq!(frame.flags, RELIABLE_UDP_FLAGS);
            Ok::<_, anyhow::Error>(())
        };
        let (result, observed) = tokio::time::timeout(Duration::from_secs(1), async {
            tokio::join!(opening, peer)
        })
        .await?;
        observed?;
        let error = result
            .err()
            .context("silent target admitted reliable UDP")?;
        assert_eq!(OpenFailure::classify(&error), OpenFailure::TargetTimeout);
        assert!(
            (Duration::from_millis(100)..=Duration::from_millis(102)).contains(&start.elapsed())
        );
        assert!(!matches!(
            tokio::time::timeout(Duration::from_millis(10), request.data()).await?,
            Some(Ok(_))
        ));
        Ok(())
    }

    #[test]
    fn admission_reports_negotiated_limits_and_typed_rejections() -> Result<()> {
        for flags in [1, RELIABLE_UDP_FLAGS] {
            let valid = Frame::new(
                FrameType::WindowUpdate,
                flags,
                1,
                1200_u16.to_be_bytes().to_vec(),
            );
            ensure_limit(&valid, flags)?;
            for invalid in [
                Frame {
                    flags: 0,
                    ..valid.clone()
                },
                Frame {
                    flow_id: 9,
                    ..valid.clone()
                },
                Frame {
                    frame_type: FrameType::Padding,
                    ..valid.clone()
                },
                Frame {
                    payload: Bytes::new(),
                    ..valid.clone()
                },
                Frame {
                    payload: Bytes::from_static(&[0, 0]),
                    ..valid.clone()
                },
            ] {
                let err = admitted_payload(Some(invalid), flags, 1, 1200).unwrap_err();
                assert_eq!(OpenFailure::classify(&err), OpenFailure::Protocol);
            }
            let failure = Frame::new(
                FrameType::Error,
                0,
                1,
                ErrorCode::FlowLimitExceeded.encode(),
            );
            let err = admitted_payload(Some(failure), flags, 1, 1200).unwrap_err();
            assert_eq!(OpenFailure::classify(&err), OpenFailure::RemoteCapacity);
            let err = admitted_payload(None, flags, 1, 1200).unwrap_err();
            assert_eq!(OpenFailure::classify(&err), OpenFailure::Network);
        }
        Ok(())
    }

    fn ensure_limit(frame: &Frame, flags: u8) -> Result<()> {
        assert_eq!(admitted_payload(Some(frame.clone()), flags, 1, 1200)?, 1200);
        let err = admitted_payload(Some(frame.clone()), flags, 1, 1199).unwrap_err();
        assert_eq!(OpenFailure::classify(&err), OpenFailure::Protocol);
        Ok(())
    }
}
