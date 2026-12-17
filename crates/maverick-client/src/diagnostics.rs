//! Fixed labels for local diagnostics and embedders. Raw errors stay local.
use crate::transport::TransportKind;
use crate::udp_session::UdpCarrier;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use anyhow::Error;
use maverick_core::frame::ErrorCode;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum OpenFailure {
    Config,
    LocalCapacity,
    Closed,
    Network,
    Tls,
    Handshake,
    ProxyTimeout,
    HandshakeTimeout,
    TargetTimeout,
    RemoteCapacity,
    TargetConnect,
    Protocol,
    Unsupported,
    Other,
}

impl OpenFailure {
    /// Classify a session-open failure without parsing text or copying private values.
    pub fn classify(error: &Error) -> Self {
        if let Some(&failure) = error.downcast_ref::<Self>() {
            return failure;
        }
        if let Some(cause) = error.downcast_ref::<maverick_core::Error>() {
            use maverick_core::Error as Core;
            return match cause {
                Core::Config(_) | Core::InvalidSecret | Core::Yaml(_) => Self::Config,
                Core::Io(_) => Self::Network,
                Core::Auth | Core::Replay(_) => Self::Handshake,
                _ => Self::Protocol,
            };
        }
        if error.is::<tokio::time::error::Elapsed>() {
            return Self::ProxyTimeout;
        }
        if error.is::<crate::udp_session::UdpCapabilityUnsupported>() {
            return Self::Unsupported;
        }
        #[cfg(feature = "experimental-h3")]
        if error.is::<maverick_quiche::NetworkUnavailable>() {
            return Self::Network;
        }
        if error.is::<std::io::Error>() {
            return Self::Network;
        }
        Self::Other
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::LocalCapacity => "local_capacity",
            Self::Closed => "closed",
            Self::Network => "network",
            Self::Tls => "tls",
            Self::Handshake => "handshake",
            Self::ProxyTimeout => "proxy_timeout",
            Self::HandshakeTimeout => "handshake_timeout",
            Self::TargetTimeout => "target_timeout",
            Self::RemoteCapacity => "remote_capacity",
            Self::TargetConnect => "target_connect",
            Self::Protocol => "protocol",
            Self::Unsupported => "unsupported",
            Self::Other => "other",
        }
    }

    pub(crate) fn remote(bytes: &[u8]) -> Self {
        match ErrorCode::decode(bytes) {
            Ok(ErrorCode::TargetConnectFailed) => Self::TargetConnect,
            Ok(ErrorCode::FlowLimitExceeded) => Self::RemoteCapacity,
            Ok(ErrorCode::InternalError) => Self::Other,
            _ => Self::Protocol,
        }
    }
}

impl std::fmt::Display for OpenFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for OpenFailure {}

/// An admitted TCP flow stopped making progress in either direction.
/// This is separate from a setup failure or a blocked write.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TcpIdleTimeout;

impl std::fmt::Display for TcpIdleTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TCP relay idle timeout")
    }
}

impl std::error::Error for TcpIdleTimeout {}

/// Local totals since startup. Last admission and most recent failure are
/// separate historical observations. Neither is a live health check.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub struct ConnectionSnapshot {
    pub tcp_h2: u64,
    pub tcp_h3: u64,
    pub tcp_websocket: u64,
    pub tcp_with_reply: u64,
    pub tcp_idle_timeouts: u64,
    pub tcp_open_failures: u64,
    pub last_tcp_carrier: Option<TransportKind>,
    pub last_tcp_setup: Option<Duration>,
    pub last_tcp_failure: Option<OpenFailure>,
    pub udp_h2_legacy: u64,
    pub udp_h2_reliable: u64,
    pub udp_h3_native: u64,
    pub udp_open_failures: u64,
    pub last_udp_carrier: Option<UdpCarrier>,
    pub last_udp_failure: Option<OpenFailure>,
    pub h3_connections: u64,
    pub h3_streams_reused: u64,
    pub h3_single_stream_peers: u64,
    pub h3_idle_replacements: u64,
    pub h3_unavailable: u64,
    pub h3_cooldown_skips: u64,
    pub h3_udp_unsupported: u64,
    /// QUIC DATAGRAM totals from completed drivers, independent of SOCKS delivery.
    pub h3_datagrams_sent: u64,
    pub h3_datagrams_received: u64,
    pub h3_datagrams_lost: u64,
    pub h3_datagrams_evicted: u64,
    pub h3_datagrams_unread: u64,
    pub h3_inbound_datagram_drops: u64,
    pub h3_outbound_datagram_drops: u64,
    pub socks_udp: SocksUdpSnapshot,
}

/// Local SOCKS datagrams only. A queued packet may still be lost in transit.
/// No endpoints, payloads, credential identifiers or filenames are retained.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub struct SocksUdpSnapshot {
    pub received: u64,
    pub queued: u64,
    pub oversize: u64,
    /// Sum of ingress_queue_full and session_queue_full.
    pub queue_full: u64,
    /// Dropped before the per-target worker could accept the datagram.
    pub ingress_queue_full: u64,
    /// Dropped by an admitted carrier's outbound queue.
    pub session_queue_full: u64,
    pub session_limit: u64,
    pub session_closed: u64,
    pub target_replies: u64,
    pub delivered_to_socket: u64,
    pub reply_oversize: u64,
    pub last_first_reply: Option<Duration>,
}

#[derive(Default)]
pub(crate) struct Observations(Mutex<ConnectionSnapshot>);

impl Observations {
    pub(crate) fn counters(&self) -> MutexGuard<'_, ConnectionSnapshot> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn tcp(&self, result: Result<TransportKind, &Error>, elapsed: Duration) {
        match result {
            Ok(carrier) => {
                tracing::debug!(target: "maverick::tcp_open",
                    "TCP stage=admitted carrier={} setup_ms={}", carrier.as_str(), elapsed.as_millis());
                let mut stats = self.counters();
                match carrier {
                    TransportKind::H2 => stats.tcp_h2 += 1,
                    TransportKind::H3 => stats.tcp_h3 += 1,
                    TransportKind::CloudflareWs => stats.tcp_websocket += 1,
                }
                stats.last_tcp_carrier = Some(carrier);
                stats.last_tcp_setup = Some(elapsed);
            }
            Err(error) => {
                let failure = OpenFailure::classify(error);
                tracing::debug!(target: "maverick::tcp_open",
                    "TCP stage=open_failed reason={} setup_ms={}", failure.as_str(), elapsed.as_millis());
                let mut stats = self.counters();
                stats.tcp_open_failures += 1;
                stats.last_tcp_failure = Some(failure);
            }
        }
    }

    pub(crate) fn udp(&self, result: Result<UdpCarrier, &Error>) {
        let mut stats = self.counters();
        match result {
            Ok(carrier) => {
                match carrier {
                    UdpCarrier::H2Reliable => stats.udp_h2_reliable += 1,
                    UdpCarrier::H3Native => stats.udp_h3_native += 1,
                }
                stats.last_udp_carrier = Some(carrier);
            }
            Err(error) => {
                stats.udp_open_failures += 1;
                stats.last_udp_failure = Some(OpenFailure::classify(error));
            }
        }
    }

    /// Wrap only the data relay, after any local SOCKS/HTTP success reply.
    pub(crate) fn observe_reply<S: AsyncRead + AsyncWrite + Unpin>(
        self: &Arc<Self>,
        stream: S,
    ) -> impl AsyncRead + AsyncWrite + Unpin {
        FirstReply {
            stream,
            pending: Some(Arc::clone(self)),
        }
    }
}

struct FirstReply<S> {
    stream: S,
    pending: Option<Arc<Observations>>,
}

impl<S: AsyncRead + Unpin> AsyncRead for FirstReply<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl<S> FirstReply<S> {
    fn observe(&mut self, result: Poll<std::io::Result<usize>>) -> Poll<std::io::Result<usize>> {
        if let Poll::Ready(Ok(1..)) = result {
            if let Some(stats) = self.pending.take() {
                stats.counters().tcp_with_reply += 1;
            }
        }
        result
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for FirstReply<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, buf);
        self.observe(result)
    }
    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }
    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[std::io::IoSlice<'_>],
    ) -> Poll<std::io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write_vectored(cx, bufs);
        self.observe(result)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn first_reply_counts_only_the_first_positive_vectored_write() -> std::io::Result<()> {
        use std::io::IoSlice;
        use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};
        let counts = Arc::new(Observations::default());
        let (local, mut peer) = duplex(5);
        let mut stream = counts.observe_reply(local);
        assert!(stream.is_write_vectored());
        assert_eq!(stream.write_vectored(&[IoSlice::new(&[])]).await?, 0);
        assert_eq!(counts.counters().tcp_with_reply, 0);
        let parts = [IoSlice::new(b"hi"), IoSlice::new(b"1234")];
        assert_eq!(stream.write_vectored(&parts).await?, 5);
        let mut buf = [0; 5];
        peer.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"hi123");
        assert_eq!(counts.counters().tcp_with_reply, 1);
        stream.write_all(b"4").await?;
        assert_eq!(counts.counters().tcp_with_reply, 1);
        Ok(())
    }

    #[test]
    fn failures_use_only_typed_causes_and_remote_codes() {
        let misleading = anyhow::anyhow!("tls proxy_timeout private-value");
        assert_eq!(OpenFailure::classify(&misleading), OpenFailure::Other);
        let failure = Error::new(OpenFailure::TargetTimeout).context("private context");
        assert_eq!(OpenFailure::classify(&failure).as_str(), "target_timeout");
        assert_eq!(
            OpenFailure::remote(&ErrorCode::FlowLimitExceeded.encode()),
            OpenFailure::RemoteCapacity
        );
        assert_eq!(
            OpenFailure::remote(&ErrorCode::TargetConnectFailed.encode()),
            OpenFailure::TargetConnect
        );
        assert_eq!(OpenFailure::remote(&[0]), OpenFailure::Protocol);
    }
}
