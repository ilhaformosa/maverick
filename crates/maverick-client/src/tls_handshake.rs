//! Connection-local TLS observations. Never infer a fresh group from a cached session.
#[cfg(feature = "browser-tls")]
use boring::ssl::{SslRef, SslVersion};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ObservedOuterTlsVersion {
    Tls12,
    Tls13,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ObservedOuterTlsGroup {
    X25519MlKem768,
    X25519,
    Secp256r1,
    Secp384r1,
    OtherOrUnknown,
}

pub(crate) fn observed_outer_tls_version_from_rustls(
    version: Option<rustls::ProtocolVersion>,
) -> ObservedOuterTlsVersion {
    match version {
        Some(rustls::ProtocolVersion::TLSv1_2) => ObservedOuterTlsVersion::Tls12,
        Some(rustls::ProtocolVersion::TLSv1_3) => ObservedOuterTlsVersion::Tls13,
        Some(_) | None => ObservedOuterTlsVersion::Unknown,
    }
}

pub(crate) fn observed_outer_tls_group_from_rustls(
    group: Option<&'static dyn rustls::crypto::SupportedKxGroup>,
) -> ObservedOuterTlsGroup {
    match group.map(rustls::crypto::SupportedKxGroup::name) {
        Some(rustls::NamedGroup::X25519MLKEM768) => ObservedOuterTlsGroup::X25519MlKem768,
        Some(rustls::NamedGroup::X25519) => ObservedOuterTlsGroup::X25519,
        Some(rustls::NamedGroup::secp256r1) => ObservedOuterTlsGroup::Secp256r1,
        Some(rustls::NamedGroup::secp384r1) => ObservedOuterTlsGroup::Secp384r1,
        Some(_) | None => ObservedOuterTlsGroup::OtherOrUnknown,
    }
}

#[cfg(feature = "browser-tls")]
pub(crate) fn observed_outer_tls_version_from_boring(
    version: Option<SslVersion>,
) -> ObservedOuterTlsVersion {
    match version {
        Some(SslVersion::TLS1_2) => ObservedOuterTlsVersion::Tls12,
        Some(SslVersion::TLS1_3) => ObservedOuterTlsVersion::Tls13,
        Some(_) | None => ObservedOuterTlsVersion::Unknown,
    }
}

#[cfg(feature = "browser-tls")]
pub(crate) fn observed_outer_tls_group_from_boring(group_id: Option<u16>) -> ObservedOuterTlsGroup {
    const SECP256R1: u16 = 23;
    const SECP384R1: u16 = 24;
    const X25519: u16 = 29;
    const X25519_MLKEM768: u16 = 0x11ec;

    match group_id {
        Some(X25519_MLKEM768) => ObservedOuterTlsGroup::X25519MlKem768,
        Some(X25519) => ObservedOuterTlsGroup::X25519,
        Some(SECP256R1) => ObservedOuterTlsGroup::Secp256r1,
        Some(SECP384R1) => ObservedOuterTlsGroup::Secp384r1,
        Some(_) | None => ObservedOuterTlsGroup::OtherOrUnknown,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TlsHandshake {
    pub(crate) version: ObservedOuterTlsVersion,
    pub(crate) group: ObservedOuterTlsGroup,
    kind: Option<rustls::HandshakeKind>,
}

impl TlsHandshake {
    pub(crate) fn rustls(tls: &rustls::ClientConnection) -> Self {
        Self::new(
            observed_outer_tls_version_from_rustls(tls.protocol_version()),
            observed_outer_tls_group_from_rustls(tls.negotiated_key_exchange_group()),
            tls.handshake_kind(),
        )
    }

    #[cfg(feature = "browser-tls")]
    pub(crate) fn boring(tls: &SslRef) -> Self {
        let kind = if tls.session_reused() {
            rustls::HandshakeKind::Resumed
        } else {
            rustls::HandshakeKind::Full
        };
        Self::new(
            observed_outer_tls_version_from_boring(tls.version2()),
            observed_outer_tls_group_from_boring(tls.curve()),
            Some(kind),
        )
    }

    fn new(
        version: ObservedOuterTlsVersion,
        group: ObservedOuterTlsGroup,
        kind: Option<rustls::HandshakeKind>,
    ) -> Self {
        let group = match kind {
            Some(
                rustls::HandshakeKind::Full | rustls::HandshakeKind::FullWithHelloRetryRequest,
            ) => group,
            _ => ObservedOuterTlsGroup::OtherOrUnknown,
        };
        Self {
            version,
            group,
            kind,
        }
    }

    pub(crate) fn report(self, leg: &'static str) {
        let version = match self.version {
            ObservedOuterTlsVersion::Tls13 => "tls13",
            ObservedOuterTlsVersion::Tls12 => "tls12",
            ObservedOuterTlsVersion::Unknown => "unknown",
        };
        let group = match self.group {
            ObservedOuterTlsGroup::X25519MlKem768 => "x25519_mlkem768",
            ObservedOuterTlsGroup::X25519 => "x25519",
            ObservedOuterTlsGroup::Secp256r1 => "secp256r1",
            ObservedOuterTlsGroup::Secp384r1 => "secp384r1",
            ObservedOuterTlsGroup::OtherOrUnknown => "other_or_unknown",
        };
        let kind = match self.kind {
            Some(rustls::HandshakeKind::Full) => "full",
            Some(rustls::HandshakeKind::FullWithHelloRetryRequest) => "full_retry",
            Some(rustls::HandshakeKind::Resumed) => "resumed",
            _ => "unknown",
        };
        tracing::debug!(target: "maverick::tls_handshake", "TLS handshake leg={leg} version={version} group={group} kind={kind}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resumed_session_does_not_report_cached_hybrid_group() {
        let tls = TlsHandshake::new(
            ObservedOuterTlsVersion::Tls13,
            ObservedOuterTlsGroup::X25519MlKem768,
            Some(rustls::HandshakeKind::Resumed),
        );
        assert_eq!(tls.group, ObservedOuterTlsGroup::OtherOrUnknown);
    }
}
