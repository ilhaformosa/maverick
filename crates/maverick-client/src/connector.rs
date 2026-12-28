//! Listener-free embedding API. The caller owns I/O, task scheduling and cancellation.
use std::sync::Arc;
use std::time::Duration;

pub use crate::udp_session::{UdpCapabilityUnsupported, UdpCarrier};
use anyhow::{Context, Result};
pub use bytes::Bytes;
pub use maverick_core::frame::{TargetAddr, UdpPacketPayload};
use maverick_core::ClientConfig;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::connection_manager::{ClientTunnelPool, H2ConnectionPoolSnapshot};
use crate::diagnostics::{ConnectionSnapshot, Observations, OpenFailure};
use crate::transport::UdpRoute;
use crate::tunnel::ClientTunnel;

/// A reusable client pool without SOCKS, HTTP, DNS or TUN listeners.
/// Construction validates configuration but does not contact the remote server.
pub struct ProxyConnector {
    pool: ClientTunnelPool,
    flows: Arc<Semaphore>,
}

// The permit bounds concurrency. The receiver keeps shutdown aware of
// the open or returned session even if the peer has already disconnected.
type FlowPermit = (OwnedSemaphorePermit, tokio::sync::watch::Receiver<bool>);

impl ProxyConnector {
    pub fn new(config: ClientConfig) -> Result<Self> {
        config.validate()?;
        tokio::runtime::Handle::try_current()
            .context(OpenFailure::Config)
            .context("ProxyConnector requires a Tokio runtime")?;
        if config.advanced.experimental_tun {
            return Err(anyhow::Error::new(OpenFailure::Unsupported)
                .context("ProxyConnector does not start TUN"));
        }
        crate::check_runtime_support(&config).context(OpenFailure::Unsupported)?;
        Ok(Self {
            flows: Arc::new(Semaphore::new(
                config.advanced.max_concurrent_flows as usize,
            )),
            pool: ClientTunnelPool::new(Arc::new(config)),
        })
    }

    fn permit(&self) -> Result<FlowPermit> {
        use tokio::sync::TryAcquireError;
        // Subscribe before admission. Once close() stops admissions, no
        // previously admitted open can still be missing from the wait.
        let lifetime = self.pool.lifetime();
        Arc::clone(&self.flows)
            .try_acquire_owned()
            .map(|permit| (permit, lifetime))
            .map_err(|e| match e {
                TryAcquireError::Closed => {
                    anyhow::Error::new(OpenFailure::Closed).context("connector closed")
                }
                TryAcquireError::NoPermits => anyhow::Error::new(OpenFailure::LocalCapacity)
                    .context("connector flow limit reached"),
            })
    }

    /// Verifies TLS/authentication and waits for remote target admission before returning.
    /// Dropping this future cancels opening; dropping the session releases its flow slot.
    pub async fn connect_tcp(&self, target: TargetAddr, port: u16) -> Result<TcpSession> {
        let permit = self.permit()?;
        let config = self.pool.config();
        let tunnel = crate::session::open_tcp_tunnel(&self.pool, target, port).await?;
        Ok(TcpSession {
            stats: Arc::clone(&self.pool.stats),
            tunnel,
            _permit: permit,
            idle_timeout: Duration::from_secs(config.advanced.idle_timeout_secs),
        })
    }

    /// One request/response exchange, honoring an explicit UDP session policy.
    /// With omitted policy, H2 retains legacy exchanges and H3/auto stays native.
    /// WebSocket returns [OpenFailure::Unsupported] without opening a connection.
    /// Use open_udp for independent, persistent bidirectional traffic.
    pub async fn exchange_udp(&self, packet: UdpPacketPayload) -> Result<UdpPacketPayload> {
        let _permit = self.permit()?;
        let reply = match UdpRoute::configured(self.pool.config()) {
            UdpRoute::Unsupported => return Err(OpenFailure::Unsupported.into()),
            UdpRoute::H2Legacy => {
                let mut association = crate::udp::UdpAssociation::open_with_pool(&self.pool)
                    .await
                    .inspect_err(|e| self.pool.stats.udp(Err(e)))?;
                self.pool.stats.legacy_udp();
                let reply = association.relay_packet(packet).await?;
                let _ = association.close().await;
                reply
            }
            UdpRoute::H2Reliable | UdpRoute::H3Native | UdpRoute::PreferNative => {
                crate::udp_session::exchange(&self.pool, packet).await?
            }
        };
        self.pool.stats.udp_reply();
        Ok(reply)
    }

    /// Opens a fixed-target native datagram session over H3 or automatic transport.
    /// H2 and WebSocket return [OpenFailure::Unsupported] before a remote attempt.
    #[cfg(feature = "experimental-h3")]
    pub async fn open_native_udp(&self, target: TargetAddr, port: u16) -> Result<NativeUdpSession> {
        let permit = self.permit()?;
        let inner = crate::h3::NativeUdpAssociation::open_pooled_until(
            &self.pool,
            target,
            port,
            self.pool.setup_deadline(),
        )
        .await?;
        Ok(NativeUdpSession {
            inner,
            first_reply: Some(Arc::clone(&self.pool.stats)),
            _permit: permit,
        })
    }

    /// Counts completed remote admission attempts and first TCP replies.
    pub fn connection_snapshot(&self) -> ConnectionSnapshot {
        self.pool.connection_snapshot()
    }

    pub fn h2_pool_snapshot(&self) -> H2ConnectionPoolSnapshot {
        self.pool.h2_snapshot()
    }

    /// Opens a persistent fixed-target UDP session using an explicit policy.
    /// WebSocket returns [OpenFailure::Unsupported] locally.
    /// Carrier choice is complete before this returns; sends are never replayed.
    pub async fn open_udp(&self, target: TargetAddr, port: u16) -> Result<UdpSession> {
        let permit = self.permit()?;
        let inner = crate::udp_session::DatagramSession::open(&self.pool, target, port).await?;
        Ok(UdpSession {
            inner,
            first_reply: Some(Arc::clone(&self.pool.stats)),
            _permit: permit,
        })
    }

    /// Stops new opens and releases idle H2 and H3 connections. Already returned
    /// sessions remain owned by the caller; drop them or cancel their relay futures.
    pub fn close(&self) {
        self.flows.close();
        self.pool.shutdown();
    }

    /// Calls [Self::close] and waits up to `timeout` for this connector's
    /// opens, caller-owned sessions and local pool drivers to finish.
    ///
    /// Finish or drop sessions and pending opens first, or arrange for
    /// another task to do so. Keep the Tokio runtime running while waiting.
    /// This never forces an active session to end. A timeout returns
    /// [tokio::time::error::Elapsed] with context. After timeout or
    /// cancellation the connector stays closed and the wait can be repeated.
    /// Drivers can exit with an error. This waits for local work to stop,
    /// without confirming delivery or remote capacity release. Check relay
    /// results and any required application acknowledgements separately.
    pub async fn close_and_wait(&self, timeout: Duration) -> Result<()> {
        self.close();
        tokio::time::timeout(timeout, self.pool.wait_closed())
            .await
            .context("timed out waiting for local connector shutdown")
    }
}

pub struct UdpSession {
    first_reply: Option<Arc<Observations>>,
    inner: crate::udp_session::DatagramSession,
    _permit: FlowPermit,
}

impl UdpSession {
    pub fn carrier(&self) -> UdpCarrier {
        self.inner.carrier()
    }
    pub fn max_payload(&self) -> usize {
        self.inner.max_payload()
    }
    /// Returns true when queued. An oversized packet or full queue returns false.
    /// Wait for an application reply if delivery matters, even on reliable H2.
    pub fn send(&self, packet: Bytes) -> Result<bool> {
        self.inner.send(packet)
    }
    pub async fn recv(&mut self) -> Result<Bytes> {
        let payload = self.inner.recv().await?;
        if let Some(stats) = self.first_reply.take() {
            stats.udp_reply();
        }
        Ok(payload)
    }
    /// Releases the session. Pending sends can be discarded during shutdown.
    /// Success does not guarantee that the destination received queued packets.
    pub async fn close(self) -> Result<()> {
        self.inner.close().await
    }
}

impl Drop for ProxyConnector {
    fn drop(&mut self) {
        self.close();
    }
}

pub struct TcpSession {
    stats: Arc<Observations>,
    tunnel: ClientTunnel,
    _permit: FlowPermit,
    idle_timeout: Duration,
}

impl TcpSession {
    pub fn carrier(&self) -> crate::transport::TransportKind {
        self.tunnel.carrier()
    }

    /// Forwards caller-owned I/O, including TCP half-close in either direction.
    /// Cancellation is ordinary Rust future cancellation: dropping this future
    /// drops the local I/O and tunnel. Runtime errors are returned to the caller.
    /// A local idle expiration returns [crate::diagnostics::TcpIdleTimeout].
    pub async fn relay<S>(self, stream: S) -> Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let Self {
            stats,
            tunnel,
            _permit,
            idle_timeout,
        } = self;
        let result = crate::session::relay_observed(
            &stats,
            stream,
            tunnel,
            idle_timeout,
            None,
            Bytes::new(),
        )
        .await?;
        anyhow::ensure!(
            result != crate::session::RelayClose::Reset,
            "remote TCP flow reset"
        );
        Ok(())
    }
}

#[cfg(feature = "experimental-h3")]
pub struct NativeUdpSession {
    first_reply: Option<Arc<Observations>>,
    inner: crate::h3::NativeUdpAssociation,
    _permit: FlowPermit,
}

#[cfg(feature = "experimental-h3")]
impl NativeUdpSession {
    pub fn max_payload(&self) -> usize {
        self.inner.max_payload()
    }
    /// true means queued, not delivered; false means oversize or queue-full drop.
    pub fn send(&self, payload: Bytes) -> Result<bool> {
        self.inner.send(payload)
    }
    pub async fn recv(&mut self) -> Result<Bytes> {
        let payload = self.inner.recv().await?;
        if let Some(stats) = self.first_reply.take() {
            stats.udp_reply();
        }
        Ok(payload)
    }
    pub async fn close(self) -> Result<()> {
        self.inner.close().await
    }
}
