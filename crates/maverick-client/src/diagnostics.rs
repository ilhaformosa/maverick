//! Fixed labels for local diagnostics and embedders. Raw errors stay local.
use crate::session::{ConnectReply, RelayClose};
use crate::transport::TransportKind;
use crate::udp_session::UdpCarrier;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use anyhow::Error;
use maverick_core::frame::ErrorCode;

/// Why a local client could not start. Does not classify remote connections.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum StartFailure {
    Config,
    Unsupported,
    AddressInUse,
    Permission,
    LocalIo,
    Internal,
}

impl StartFailure {
    pub fn classify(err: &Error) -> Self {
        if let Some(&kind) = err.downcast_ref::<Self>() {
            return kind;
        }
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            return match io.kind() {
                std::io::ErrorKind::AddrInUse => Self::AddressInUse,
                std::io::ErrorKind::PermissionDenied => Self::Permission,
                _ => Self::LocalIo,
            };
        }
        if OpenFailure::classify(err) == OpenFailure::Config {
            return Self::Config;
        }
        Self::Internal
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::Unsupported => "unsupported",
            Self::AddressInUse => "address_in_use",
            Self::Permission => "permission",
            Self::LocalIo => "local_io",
            Self::Internal => "internal",
        }
    }
}

impl std::fmt::Display for StartFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for StartFailure {}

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

/// An event on this pool's monotonic clock. Compare sequence numbers within
/// one pool, even when several events occur in the same clock tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObservationTime {
    pub sequence: u64,
    pub at: Instant,
}

/// One bounded record per kind. Concurrent opens can finish in any order.
/// A reply can belong to an earlier admission. No endpoint identifiers are kept.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub struct ConnectionActivity {
    sequence: u64,
    pub local_accepted: Option<ObservationTime>,
    pub local_failed: Option<ObservationTime>,
    pub dns_reply: Option<ObservationTime>,
    pub tcp_requested: Option<ObservationTime>,
    pub tcp_admitted: Option<ObservationTime>,
    pub tcp_failed: Option<ObservationTime>,
    pub tcp_first_reply: Option<ObservationTime>,
    /// Explicit remote reset or error frame on a running relay.
    pub tcp_reset: Option<ObservationTime>,
    /// A relay returned an I/O, protocol or transport error.
    pub tcp_interrupted: Option<ObservationTime>,
    pub tcp_idle_timeout: Option<ObservationTime>,
    pub udp_admitted: Option<ObservationTime>,
    pub udp_failed: Option<ObservationTime>,
    /// First target reply per association, which can precede local encoding or delivery.
    pub udp_first_reply: Option<ObservationTime>,
    /// First successful SOCKS UDP socket send per association. This cannot
    /// establish that an application read the reply. SDK-only sessions omit it.
    pub udp_first_delivery: Option<ObservationTime>,
    pub h3_unavailable: Option<ObservationTime>,
    pub h3_cooldown_skip: Option<ObservationTime>,
    pub h3_udp_unsupported: Option<ObservationTime>,
}

impl ConnectionActivity {
    pub(crate) fn stamp(&mut self) -> ObservationTime {
        self.sequence += 1;
        ObservationTime {
            sequence: self.sequence,
            at: Instant::now(),
        }
    }
}

/// Local totals since startup. Last admission and most recent failure are
/// separate historical observations. Neither is a live health check.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub struct ConnectionSnapshot {
    pub activity: ConnectionActivity,
    pub local: LocalSnapshot,
    pub tcp_requests: u64,
    /// TCP relays currently forwarding or waiting for data. Excludes pending
    /// opens and SDK sessions that have not started relay().
    pub active_tcp_relays: u64,
    pub tcp_h2: u64,
    pub tcp_h3: u64,
    pub tcp_websocket: u64,
    pub tcp_with_reply: u64,
    pub tcp_idle_timeouts: u64,
    /// Ends of started relay futures. Unused sessions never enter this count.
    pub tcp_relay_ends: TcpRelayEnds,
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
    /// Some completed H3 driver has contributed received packets. Live
    /// drivers can still have unreported traffic, including after close().
    pub h3_finished_traffic: bool,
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

/// Counts at this process's listeners. They do not identify an application.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub struct LocalSnapshot {
    /// Parsed TCP CONNECT requests. UDP associations are counted separately.
    pub socks_tcp: ListenerTcpSnapshot,
    pub http_tcp: ListenerTcpSnapshot,
    pub socks_accepted: u64,
    pub http_accepted: u64,
    pub socks_invalid: u64,
    pub http_invalid: u64,
    pub handshake_timeouts: u64,
    pub capacity: u64,
    pub udp_invalid: u64,
    pub udp_receive_errors: u64,
    pub udp_send_errors: u64,
    pub dns_requests: u64,
    pub dns_replies: u64,
    pub dns_failures: u64,
    pub last_failure: Option<LocalFailure>,
}

/// Last automatic selection decision reached by a local TCP open.
/// The decision alone says nothing about admission or a target reply.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum AutomaticTcpPath {
    H3Pool,
    H3Connect,
    H3Reuse,
    /// Another checkout after a silent reuse. It can share a replacement.
    H3Replacement,
    H2Fallback,
    H2Cooldown,
}

impl AutomaticTcpPath {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::H3Pool => "h3_pool",
            Self::H3Connect => "h3_connect",
            Self::H3Reuse => "h3_reuse",
            Self::H3Replacement => "h3_replacement",
            Self::H2Fallback => "h2_fallback",
            Self::H2Cooldown => "h2_cooldown",
        }
    }
}

/// State of the highest-numbered CONNECT request on one listener.
/// A reply means a positive local write. It can precede any relay ending.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ListenerTcpState {
    Opening,
    Admitted,
    OpenFailed,
    LocalWriteError,
    Replied,
    Graceful,
    IdleTimeout,
    Reset,
    Interrupted,
    Cancelled,
}

impl ListenerTcpState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Opening => "opening",
            Self::Admitted => "admitted",
            Self::OpenFailed => "open_failed",
            Self::LocalWriteError => "local_write_error",
            Self::Replied => "replied",
            Self::Graceful => "graceful",
            Self::IdleTimeout => "idle_timeout",
            Self::Reset => "reset",
            Self::Interrupted => "interrupted",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Bounded TCP observations for one local listener in this client run.
/// Each valid request increments `requests`. The `newest_*_request`
/// values are the greatest request numbers to reach those outcomes, or zero.
/// Comparing them with an earlier `requests` count excludes late completions
/// of older requests, even when requests finish out of order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub struct ListenerTcpSnapshot {
    pub requests: u64,
    /// Always belongs to `requests`. After the relay ends, a nonzero
    /// `newest_replied_request == requests` identifies a reply on that relay.
    pub latest_request_state: Option<ListenerTcpState>,
    pub admitted: u64,
    pub flows_with_reply: u64,
    pub open_failures: u64,
    pub active_relays: u64,
    pub newest_admitted_request: u64,
    /// Bound to the corresponding request number. Fixed routes have no selection.
    pub newest_admitted_path: Option<AutomaticTcpPath>,
    pub newest_failure_path: Option<AutomaticTcpPath>,
    pub newest_replied_request: u64,
    pub newest_failed_request: u64,
    /// The reason for `newest_failed_request`, not the last failure by time.
    pub newest_failure_reason: Option<OpenFailure>,
    /// Highest request number with a reset or interruption, even after a reply.
    pub newest_interrupted_request: u64,
    /// The destination was admitted but writing the local success status failed.
    pub newest_local_write_error_request: u64,
    /// Highest unresolved open failure, status write failure, reset or interruption. Only a later
    /// first reply on a higher-numbered request on this listener clears it.
    pub unresolved_failure_request: u64,
    pub relay_ends: TcpRelayEnds,
    handshake_cutoff: Option<u64>,
}

impl ListenerTcpSnapshot {
    /// An invalid or timed-out handshake has no request number. Only a request begun on
    /// this listener after the warning can demonstrate a fresh local reply.
    pub fn handshake_recovery_pending(&self) -> bool {
        self.handshake_cutoff.is_some()
    }

    fn update(&mut self, number: u64, state: ListenerTcpState) {
        if number == self.requests {
            self.latest_request_state = Some(state);
        }
    }
}

/// One outcome per started TCP relay once it finishes or is dropped.
/// An orderly protocol close cannot confirm consumption by the application.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub struct TcpRelayEnds {
    pub graceful: u64,
    /// Explicit remote reset or error frames.
    pub reset: u64,
    /// Other relay failures, including local I/O and transport interruptions.
    pub interrupted: u64,
    pub idle_timeouts: u64,
    /// Dropped futures, including client shutdown.
    pub cancelled: u64,
    /// Subset of reset and interrupted relays with a positive local write.
    pub failures_after_reply: u64,
}

#[derive(Clone, Copy)]
enum RelayEnd {
    Graceful,
    Reset,
    Interrupted,
    Idle,
    Cancelled,
}

impl TcpRelayEnds {
    fn record(&mut self, end: RelayEnd, replied: bool) {
        match end {
            RelayEnd::Graceful => self.graceful += 1,
            RelayEnd::Reset => self.reset += 1,
            RelayEnd::Interrupted => self.interrupted += 1,
            RelayEnd::Idle => self.idle_timeouts += 1,
            RelayEnd::Cancelled => self.cancelled += 1,
        }
        if replied && matches!(end, RelayEnd::Reset | RelayEnd::Interrupted) {
            self.failures_after_reply += 1;
        }
    }
}

impl LocalSnapshot {
    fn listener_tcp(&mut self, listener: ConnectReply) -> &mut ListenerTcpSnapshot {
        match listener {
            ConnectReply::Socks5 => &mut self.socks_tcp,
            ConnectReply::HttpConnect => &mut self.http_tcp,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LocalTcpRequest {
    listener: ConnectReply,
    number: u64,
    pub(crate) path: Option<AutomaticTcpPath>,
}

// Reuse the listener's request number so concurrent automatic opens can be
// followed independently. No target, address, user or raw error is recorded.
#[derive(Clone, Copy, Default)]
pub(crate) struct TcpSetupTrace {
    logging: Option<(LocalTcpRequest, tokio::time::Instant)>,
    pub(crate) path: Option<AutomaticTcpPath>,
    #[cfg(feature = "experimental-h3")]
    pub(crate) study_key: u64,
    #[cfg(feature = "experimental-h3")]
    study_seen: u16,
}

impl TcpSetupTrace {
    pub(crate) fn automatic(
        request: Option<LocalTcpRequest>,
        start: tokio::time::Instant,
        enabled: bool,
    ) -> Self {
        Self {
            path: None,
            #[cfg(feature = "experimental-h3")]
            study_key: 0,
            #[cfg(feature = "experimental-h3")]
            study_seen: 0,
            logging: request
                .filter(|_| {
                    enabled
                        && tracing::enabled!(target: "maverick::tcp_open", tracing::Level::DEBUG)
                })
                .map(|r| (r, start)),
        }
    }

    #[cfg(feature = "experimental-h3")]
    pub(crate) fn study(&mut self, step: &'static str) {
        if self.study_key == 0 {
            return;
        }
        // A replacement can revisit checkout, reuse and authentication.
        // Keep the first observation of each and mark replacements separately.
        let (index, label) = match step {
            "open" => (0, "c_open"),
            "h3_pool" => (1, "c_pool"),
            "h3_gate" => (2, "c_gate"),
            "h3_reuse" => (3, "c_reuse"),
            "h3_reused" => (4, "c_reused"),
            "h3_connect" => (5, "c_connect"),
            "h3_authentication" => (6, "c_auth"),
            "h3_authenticated" => (7, "c_authenticated"),
            "h3_replacement" => (8, "c_replacement"),
            "target_admission" => (9, "c_target"),
            "h3" => (10, "c_admitted"),
            "socks_write" => (11, "c_socks_write"),
            "local_success" => (12, "c_socks_ok"),
            _ => return,
        };
        let bit = 1u16 << index;
        if self.study_seen & bit == 0 {
            self.study_seen |= bit;
            maverick_core::h3_channel::study_event(self.study_key, label);
        }
    }

    pub(crate) fn stage(&mut self, step: &'static str) {
        #[cfg(feature = "experimental-h3")]
        self.study(step);
        if let Some((request, start)) = self.logging {
            let listener = match request.listener {
                ConnectReply::Socks5 => "socks5",
                ConnectReply::HttpConnect => "http_connect",
            };
            tracing::debug!(target: "maverick::tcp_open",
                "TCP listener={} request={} step={} elapsed_us={}",
                listener, request.number, step, start.elapsed().as_micros());
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum LocalFailure {
    SocksRequest,
    HttpRequest,
    HandshakeTimeout,
    Capacity,
    UdpRequest,
    UdpReceive,
    UdpSend,
    DnsRelay,
    DnsCapacity,
}

impl LocalFailure {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SocksRequest => "socks_request",
            Self::HttpRequest => "http_request",
            Self::HandshakeTimeout => "handshake_timeout",
            Self::Capacity | Self::DnsCapacity => "capacity",
            Self::UdpRequest => "udp_request",
            Self::UdpReceive => "udp_receive",
            Self::UdpSend => "udp_send",
            Self::DnsRelay => "dns_relay",
        }
    }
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
    /// First rejected by the per-target payload byte limit.
    pub ingress_bytes_full: u64,
    /// Had enough payload space but no free message slot.
    pub ingress_slots_full: u64,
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

    pub(crate) fn accepted(&self, reply: ConnectReply) {
        let mut stats = self.counters();
        match reply {
            ConnectReply::Socks5 => stats.local.socks_accepted += 1,
            ConnectReply::HttpConnect => stats.local.http_accepted += 1,
        }
        stats.activity.local_accepted = Some(stats.activity.stamp());
    }

    pub(crate) fn local_failure(&self, reason: LocalFailure) {
        let handshake = match reason {
            LocalFailure::SocksRequest => Some(ConnectReply::Socks5),
            LocalFailure::HttpRequest => Some(ConnectReply::HttpConnect),
            _ => None,
        };
        self.record_local_failure(reason, handshake);
    }

    pub(crate) fn handshake_timeout(&self, listener: ConnectReply) {
        self.record_local_failure(LocalFailure::HandshakeTimeout, Some(listener));
    }

    fn record_local_failure(&self, reason: LocalFailure, handshake: Option<ConnectReply>) {
        use LocalFailure::*;
        let mut stats = self.counters();
        let local = &mut stats.local;
        if let Some(listener) = handshake {
            let tcp = local.listener_tcp(listener);
            tcp.handshake_cutoff = Some(tcp.requests);
        }
        match reason {
            SocksRequest => local.socks_invalid += 1,
            HttpRequest => local.http_invalid += 1,
            HandshakeTimeout => local.handshake_timeouts += 1,
            Capacity => local.capacity += 1,
            UdpRequest => local.udp_invalid += 1,
            UdpReceive => local.udp_receive_errors += 1,
            UdpSend => local.udp_send_errors += 1,
            DnsRelay => local.dns_failures += 1,
            DnsCapacity => {
                local.capacity += 1;
                local.dns_failures += 1;
            }
        }
        local.last_failure = Some(reason);
        stats.activity.local_failed = Some(stats.activity.stamp());
    }

    pub(crate) fn tcp_requested(&self, listener: Option<ConnectReply>) -> Option<LocalTcpRequest> {
        let mut stats = self.counters();
        stats.tcp_requests += 1;
        stats.activity.tcp_requested = Some(stats.activity.stamp());
        listener.map(|listener| {
            let tcp = stats.local.listener_tcp(listener);
            tcp.requests += 1;
            tcp.latest_request_state = Some(ListenerTcpState::Opening);
            LocalTcpRequest {
                listener,
                number: tcp.requests,
                path: None,
            }
        })
    }

    pub(crate) fn tcp(
        &self,
        result: Result<TransportKind, &Error>,
        elapsed: Duration,
        request: Option<LocalTcpRequest>,
    ) {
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
                stats.activity.tcp_admitted = Some(stats.activity.stamp());
                if let Some(request) = request {
                    let tcp = stats.local.listener_tcp(request.listener);
                    tcp.admitted += 1;
                    tcp.update(request.number, ListenerTcpState::Admitted);
                    if request.number > tcp.newest_admitted_request {
                        tcp.newest_admitted_request = request.number;
                        tcp.newest_admitted_path = request.path;
                    }
                }
            }
            Err(error) => {
                let failure = OpenFailure::classify(error);
                tracing::debug!(target: "maverick::tcp_open",
                    "TCP stage=open_failed reason={} setup_ms={}", failure.as_str(), elapsed.as_millis());
                let mut stats = self.counters();
                stats.tcp_open_failures += 1;
                stats.last_tcp_failure = Some(failure);
                stats.activity.tcp_failed = Some(stats.activity.stamp());
                if let Some(request) = request {
                    let tcp = stats.local.listener_tcp(request.listener);
                    tcp.open_failures += 1;
                    tcp.update(request.number, ListenerTcpState::OpenFailed);
                    tcp.unresolved_failure_request =
                        tcp.unresolved_failure_request.max(request.number);
                    if request.number > tcp.newest_failed_request {
                        tcp.newest_failed_request = request.number;
                        tcp.newest_failure_reason = Some(failure);
                        tcp.newest_failure_path = request.path;
                    }
                }
            }
        }
    }

    pub(crate) fn local_write_failed(&self, request: LocalTcpRequest) {
        let mut stats = self.counters();
        let tcp = stats.local.listener_tcp(request.listener);
        tcp.newest_local_write_error_request =
            tcp.newest_local_write_error_request.max(request.number);
        tcp.unresolved_failure_request = tcp.unresolved_failure_request.max(request.number);
        tcp.update(request.number, ListenerTcpState::LocalWriteError);
    }

    pub(crate) fn setup_cancelled(&self, request: LocalTcpRequest) {
        self.counters()
            .local
            .listener_tcp(request.listener)
            .update(request.number, ListenerTcpState::Cancelled);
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
                stats.activity.udp_admitted = Some(stats.activity.stamp());
            }
            Err(error) => {
                stats.udp_open_failures += 1;
                stats.last_udp_failure = Some(OpenFailure::classify(error));
                stats.activity.udp_failed = Some(stats.activity.stamp());
            }
        }
    }

    pub(crate) fn legacy_udp(&self) {
        let mut stats = self.counters();
        stats.udp_h2_legacy += 1;
        stats.activity.udp_admitted = Some(stats.activity.stamp());
    }

    pub(crate) fn udp_reply(&self) {
        let mut stats = self.counters();
        stats.activity.udp_first_reply = Some(stats.activity.stamp());
    }

    /// Wrap only the data relay, after any local SOCKS/HTTP success reply.
    pub(crate) fn observe_reply<S: AsyncRead + AsyncWrite + Unpin>(
        self: &Arc<Self>,
        stream: S,
        request: Option<LocalTcpRequest>,
    ) -> ObservedRelay<S> {
        let mut stats = self.counters();
        stats.active_tcp_relays += 1;
        if let Some(request) = request {
            stats.local.listener_tcp(request.listener).active_relays += 1;
        }
        ObservedRelay {
            stream,
            stats: Arc::clone(self),
            request,
            pending: true,
            end: RelayEnd::Cancelled,
        }
    }
}

pub(crate) struct ObservedRelay<S> {
    stream: S,
    stats: Arc<Observations>,
    request: Option<LocalTcpRequest>,
    pending: bool,
    end: RelayEnd,
}

impl<S> ObservedRelay<S> {
    pub(crate) fn finish(mut self, result: &Result<RelayClose, Error>) {
        self.end = match result {
            Ok(RelayClose::Graceful) => RelayEnd::Graceful,
            Ok(RelayClose::Reset) => RelayEnd::Reset,
            #[cfg(feature = "experimental-h3")]
            Err(error) if error.is::<crate::h3::H3TcpReset>() => RelayEnd::Reset,
            Err(error) if error.is::<TcpIdleTimeout>() => RelayEnd::Idle,
            Err(_) => RelayEnd::Interrupted,
        };
    }
}

// A dropped future skips finish(). Update the active count and outcome under
// the same lock so snapshots never observe a gap between them.
impl<S> Drop for ObservedRelay<S> {
    fn drop(&mut self) {
        let mut stats = self.stats.counters();
        stats.active_tcp_relays -= 1;
        stats.tcp_relay_ends.record(self.end, !self.pending);
        match self.end {
            RelayEnd::Reset => stats.activity.tcp_reset = Some(stats.activity.stamp()),
            RelayEnd::Interrupted => stats.activity.tcp_interrupted = Some(stats.activity.stamp()),
            RelayEnd::Idle => {
                stats.tcp_idle_timeouts = stats.tcp_relay_ends.idle_timeouts;
                stats.activity.tcp_idle_timeout = Some(stats.activity.stamp());
            }
            RelayEnd::Graceful | RelayEnd::Cancelled => {}
        }
        if let Some(request) = self.request {
            let tcp = stats.local.listener_tcp(request.listener);
            tcp.active_relays -= 1;
            tcp.relay_ends.record(self.end, !self.pending);
            tcp.update(
                request.number,
                match self.end {
                    RelayEnd::Graceful => ListenerTcpState::Graceful,
                    RelayEnd::Reset => ListenerTcpState::Reset,
                    RelayEnd::Interrupted => ListenerTcpState::Interrupted,
                    RelayEnd::Idle => ListenerTcpState::IdleTimeout,
                    RelayEnd::Cancelled => ListenerTcpState::Cancelled,
                },
            );
            if matches!(self.end, RelayEnd::Reset | RelayEnd::Interrupted) {
                tcp.newest_interrupted_request = tcp.newest_interrupted_request.max(request.number);
                tcp.unresolved_failure_request = tcp.unresolved_failure_request.max(request.number);
            }
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for ObservedRelay<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl<S> ObservedRelay<S> {
    fn observe(&mut self, result: Poll<std::io::Result<usize>>) -> Poll<std::io::Result<usize>> {
        if self.pending && matches!(result, Poll::Ready(Ok(1..))) {
            self.pending = false;
            let mut stats = self.stats.counters();
            stats.tcp_with_reply += 1;
            stats.activity.tcp_first_reply = Some(stats.activity.stamp());
            if let Some(request) = self.request {
                let tcp = stats.local.listener_tcp(request.listener);
                tcp.flows_with_reply += 1;
                tcp.update(request.number, ListenerTcpState::Replied);
                tcp.newest_replied_request = tcp.newest_replied_request.max(request.number);
                if tcp
                    .handshake_cutoff
                    .is_some_and(|cutoff| request.number > cutoff)
                {
                    tcp.handshake_cutoff = None;
                }
                if request.number > tcp.unresolved_failure_request {
                    tcp.unresolved_failure_request = 0;
                }
            }
        }
        result
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for ObservedRelay<S> {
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
        let request = counts.tcp_requested(Some(ConnectReply::HttpConnect));
        counts.tcp(Ok(TransportKind::H2), Duration::ZERO, request);
        let mut stream = counts.observe_reply(local, request);
        assert!(stream.is_write_vectored());
        assert_eq!(counts.counters().active_tcp_relays, 1);
        assert_eq!(stream.write_vectored(&[IoSlice::new(&[])]).await?, 0);
        assert_eq!(counts.counters().tcp_with_reply, 0);
        let parts = [IoSlice::new(b"hi"), IoSlice::new(b"1234")];
        assert_eq!(stream.write_vectored(&parts).await?, 5);
        let mut buf = [0; 5];
        peer.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"hi123");
        assert_eq!(counts.counters().tcp_with_reply, 1);
        let first = counts.counters().activity.tcp_first_reply.unwrap();
        stream.write_all(b"4").await?;
        drop(stream);
        assert_eq!(counts.counters().tcp_with_reply, 1);
        let stats = counts.counters();
        assert_eq!(stats.activity.tcp_first_reply, Some(first));
        assert_eq!(stats.active_tcp_relays, 0);
        assert_eq!(stats.local.http_tcp.active_relays, 0);
        assert_eq!(stats.local.http_tcp.flows_with_reply, 1);
        assert_eq!(stats.local.http_tcp.newest_replied_request, 1);
        assert_eq!(
            stats.local.http_tcp.latest_request_state,
            Some(ListenerTcpState::Cancelled)
        );
        assert_eq!(stats.local.socks_tcp, ListenerTcpSnapshot::default());
        Ok(())
    }

    #[tokio::test]
    async fn late_completions_keep_the_newest_listener_request() -> std::io::Result<()> {
        use tokio::io::{duplex, AsyncWriteExt};
        let stats = Arc::new(Observations::default());
        let older = stats.tcp_requested(Some(ConnectReply::Socks5));
        let mut newer = stats.tcp_requested(Some(ConnectReply::Socks5));
        newer.as_mut().unwrap().path = Some(AutomaticTcpPath::H2Cooldown);
        let other = stats.tcp_requested(Some(ConnectReply::HttpConnect));
        for request in [newer, other, older] {
            stats.tcp(Ok(TransportKind::H2), Duration::ZERO, request);
            let (local, _peer) = duplex(8);
            let mut relay = stats.observe_reply(local, request);
            relay.write_all(b"reply").await?;
        }
        let first = stats.tcp_requested(Some(ConnectReply::Socks5));
        let mut second = stats.tcp_requested(Some(ConnectReply::Socks5));
        second.as_mut().unwrap().path = Some(AutomaticTcpPath::H3Reuse);
        stats.tcp(Err(&Error::new(OpenFailure::Tls)), Duration::ZERO, second);
        stats.tcp(
            Err(&Error::new(OpenFailure::Network)),
            Duration::ZERO,
            first,
        );
        let snapshot = *stats.counters();
        assert_eq!(snapshot.tcp_requests, 5);
        assert_eq!(snapshot.tcp_with_reply, 3);
        assert_eq!(snapshot.last_tcp_failure, Some(OpenFailure::Network));
        assert_eq!(snapshot.local.http_tcp.newest_replied_request, 1);
        let socks = snapshot.local.socks_tcp;
        assert_eq!(
            (socks.requests, socks.admitted, socks.flows_with_reply),
            (4, 2, 2)
        );
        assert_eq!(socks.newest_admitted_request, 2);
        assert_eq!(
            socks.newest_admitted_path,
            Some(AutomaticTcpPath::H2Cooldown)
        );
        assert_eq!(socks.newest_failure_path, Some(AutomaticTcpPath::H3Reuse));
        assert_eq!(snapshot.local.http_tcp.newest_admitted_path, None);
        assert_eq!(socks.newest_replied_request, 2);
        assert_eq!((socks.open_failures, socks.newest_failed_request), (2, 4));
        assert_eq!(socks.unresolved_failure_request, 4);
        assert_eq!(socks.newest_failure_reason, Some(OpenFailure::Tls));
        assert_eq!(
            socks.latest_request_state,
            Some(ListenerTcpState::OpenFailed)
        );
        assert_eq!(socks.active_relays, 0);
        Ok(())
    }

    #[tokio::test]
    async fn latest_request_distinguishes_idle_no_reply_and_partial_reply() -> std::io::Result<()> {
        use tokio::io::{duplex, AsyncWriteExt};
        use ListenerTcpState::*;
        let stats = Arc::new(Observations::default());
        let socks = || stats.counters().local.socks_tcp;
        let start = || {
            let request = stats.tcp_requested(Some(ConnectReply::Socks5));
            assert_eq!(socks().latest_request_state, Some(Opening));
            stats.tcp(Ok(TransportKind::H2), Duration::ZERO, request);
            let (local, peer) = duplex(8);
            (stats.observe_reply(local, request), peer)
        };
        let (old, _one) = start();
        let (new, _two) = start();
        old.finish(&Err(Error::new(TcpIdleTimeout)));
        assert_eq!(socks().relay_ends.idle_timeouts, 1);
        assert_eq!(socks().latest_request_state, Some(Admitted));
        new.finish(&Ok(RelayClose::Graceful));
        assert_eq!(socks().latest_request_state, Some(Graceful));
        assert_eq!(socks().newest_replied_request, 0);
        let (idle, _three) = start();
        idle.finish(&Err(Error::new(TcpIdleTimeout)));
        assert_eq!(socks().latest_request_state, Some(IdleTimeout));
        let (mut partial, _four) = start();
        partial.write_u8(4).await?;
        assert_eq!(socks().latest_request_state, Some(Replied));
        partial.finish(&Err(anyhow::anyhow!("test interruption")));
        assert_eq!(socks().latest_request_state, Some(Interrupted));
        assert_eq!(socks().newest_replied_request, socks().requests);
        assert_eq!(socks().relay_ends.failures_after_reply, 1);
        let (reset, _five) = start();
        reset.finish(&Ok(RelayClose::Reset));
        assert_eq!(socks().latest_request_state, Some(Reset));
        assert!(socks().newest_replied_request < socks().requests);
        Ok(())
    }

    #[tokio::test]
    async fn handshake_and_local_write_recovery_require_a_fresh_listener_reply(
    ) -> std::io::Result<()> {
        use tokio::io::{duplex, AsyncWriteExt};
        let stats = Arc::new(Observations::default());
        let http = || stats.counters().local.http_tcp;
        let admit = |listener| {
            let request = stats.tcp_requested(Some(listener));
            stats.tcp(Ok(TransportKind::H2), Duration::ZERO, request);
            request
        };
        let answer = |request| {
            let (local, peer) = duplex(8);
            (stats.observe_reply(local, request), peer)
        };
        let (mut old, _one) = answer(admit(ConnectReply::HttpConnect));
        let failed = admit(ConnectReply::HttpConnect).unwrap();
        stats.local_write_failed(failed);
        stats.handshake_timeout(ConnectReply::HttpConnect);
        assert_eq!(stats.counters().local.handshake_timeouts, 1);
        assert!(!stats
            .counters()
            .local
            .socks_tcp
            .handshake_recovery_pending());
        stats.udp_reply();
        let (mut other, _two) = answer(admit(ConnectReply::Socks5));
        other.write_u8(1).await?;
        old.write_u8(2).await?;
        old.finish(&Ok(RelayClose::Graceful));
        assert!(http().handshake_recovery_pending());
        assert_eq!(
            http().latest_request_state,
            Some(ListenerTcpState::LocalWriteError)
        );
        assert_eq!(http().unresolved_failure_request, 2);

        let (mut next, _three) = answer(admit(ConnectReply::HttpConnect));
        // A second handshake warning moves the cutoff past this request.
        stats.local_failure(LocalFailure::HttpRequest);
        next.write_u8(3).await?;
        assert!(http().handshake_recovery_pending());
        assert_eq!(http().unresolved_failure_request, 0);
        let (mut fresh, _four) = answer(admit(ConnectReply::HttpConnect));
        fresh.write_u8(4).await?;
        assert!(!http().handshake_recovery_pending());
        assert_eq!(http().newest_local_write_error_request, 2);
        assert_eq!(http().latest_request_state, Some(ListenerTcpState::Replied));
        stats.local_failure(LocalFailure::Capacity);
        assert!(!http().handshake_recovery_pending());
        assert!(!stats
            .counters()
            .local
            .socks_tcp
            .handshake_recovery_pending());
        Ok(())
    }

    #[tokio::test]
    async fn listener_recovery_requires_a_later_first_reply_on_a_newer_request(
    ) -> std::io::Result<()> {
        use tokio::io::{duplex, AsyncWriteExt};
        let stats = Arc::new(Observations::default());
        let start = |listener| {
            let request = stats.tcp_requested(Some(listener));
            stats.tcp(Ok(TransportKind::H2), Duration::ZERO, request);
            let (local, peer) = duplex(8);
            (stats.observe_reply(local, request), peer)
        };
        let socks = || stats.counters().local.socks_tcp;
        let (mut older, _one) = start(ConnectReply::Socks5);
        let (broken, _two) = start(ConnectReply::Socks5);
        let (mut early, _three) = start(ConnectReply::Socks5);
        let (mut other, _http) = start(ConnectReply::HttpConnect);

        early.write_u8(1).await?;
        broken.finish(&Ok(RelayClose::Reset));
        assert_eq!(socks().newest_replied_request, 3);
        assert_eq!(socks().unresolved_failure_request, 2);
        older.write_u8(1).await?;
        early.write_u8(2).await?; // A second write is not another first reply.
        assert_eq!(socks().unresolved_failure_request, 2);
        other.write_u8(1).await?;
        assert_eq!(socks().unresolved_failure_request, 2);
        let (mut fresh, _four) = start(ConnectReply::Socks5);
        fresh.write_u8(1).await?;
        assert_eq!(socks().unresolved_failure_request, 0);
        assert_eq!(socks().newest_interrupted_request, 2);
        assert_eq!(socks().newest_replied_request, 4);
        Ok(())
    }

    #[test]
    fn events_keep_failure_order_across_recovery_without_a_clock_delay() {
        let stats = Observations::default();
        let failure = Error::new(OpenFailure::Tls);
        stats.tcp(Err(&failure), Duration::ZERO, None);
        stats.udp(Ok(UdpCarrier::H2Reliable));
        stats.tcp(Ok(TransportKind::H2), Duration::ZERO, None);
        let first = *stats.counters();
        assert_eq!(first.last_tcp_failure, Some(OpenFailure::Tls));
        assert!(first.activity.tcp_first_reply.is_none());
        let admitted = first.activity.tcp_admitted.unwrap();
        assert!(first.activity.tcp_failed.unwrap().sequence < admitted.sequence);
        stats.tcp(Err(&failure), Duration::ZERO, None);
        stats.udp(Err(&failure));
        let last = *stats.counters();
        assert_eq!(last.last_tcp_carrier, Some(TransportKind::H2));
        assert!(last.activity.tcp_failed.unwrap().sequence > admitted.sequence);
        assert!(
            last.activity.udp_failed.unwrap().sequence
                > last.activity.udp_admitted.unwrap().sequence
        );
        assert_eq!(last.tcp_open_failures, 2);
    }

    #[test]
    fn local_start_errors_are_typed() {
        use std::io::ErrorKind;
        for (kind, expected) in [
            (ErrorKind::AddrInUse, StartFailure::AddressInUse),
            (ErrorKind::PermissionDenied, StartFailure::Permission),
            (ErrorKind::AddrNotAvailable, StartFailure::LocalIo),
        ] {
            let error = Error::new(std::io::Error::from(kind)).context("test-only details");
            assert_eq!(StartFailure::classify(&error), expected);
        }
        assert_eq!(
            StartFailure::classify(&anyhow::anyhow!("address_in_use")),
            StartFailure::Internal
        );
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
