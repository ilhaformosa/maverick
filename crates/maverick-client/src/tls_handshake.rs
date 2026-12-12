//! Connection-local TLS observations. Never infer a fresh group from a cached session.
use crate::diagnostics::OpenFailure;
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

    pub(crate) fn check(
        self,
        leg: &'static str,
        policy: maverick_core::config::TlsKeyExchange,
    ) -> anyhow::Result<()> {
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
        if !policy.is_preferred()
            && (self.version != ObservedOuterTlsVersion::Tls13
                || self.group != ObservedOuterTlsGroup::X25519MlKem768)
        {
            return Err(anyhow::Error::new(OpenFailure::Tls).context(format!(
                "TLS key exchange on {leg} requires a fresh X25519MLKEM768 handshake"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;
    use anyhow::{ensure, Result};
    use maverick_core::config::TlsKeyExchange;
    use rustls::pki_types::PrivatePkcs8KeyDer;
    use rustls::{ClientConfig, ClientConnection, RootCertStore, ServerConfig, ServerConnection};
    use std::{sync::Arc, time::Instant};

    fn configs(
        algorithm: &'static rcgen::SignatureAlgorithm,
        hybrid: bool,
        tickets: usize,
    ) -> Result<(Arc<ClientConfig>, Arc<ServerConfig>)> {
        let key = rcgen::KeyPair::generate_for(algorithm)?;
        let cert = rcgen::CertificateParams::new(vec!["localhost".into()])?.self_signed(&key)?;
        let mut roots = RootCertStore::empty();
        roots.add(cert.der().clone())?;
        let mut provider = rustls::crypto::aws_lc_rs::default_provider();
        let group = if hybrid {
            rustls::NamedGroup::X25519MLKEM768
        } else {
            rustls::NamedGroup::X25519
        };
        provider.kx_groups.retain(|kx| kx.name() == group);
        let provider = Arc::new(provider);
        let client = ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let mut server = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.der().clone()],
                PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
            )?;
        server.send_tls13_tickets = tickets;
        Ok((Arc::new(client), Arc::new(server)))
    }

    // Transfer TLS records in memory. Counts include every record up to idle,
    // and exclude sockets, application data and network scheduling.
    fn handshake(
        config: &(Arc<ClientConfig>, Arc<ServerConfig>),
    ) -> Result<(TlsHandshake, usize, usize)> {
        let mut client: rustls::Connection =
            ClientConnection::new(config.0.clone(), "localhost".try_into()?)?.into();
        let mut server: rustls::Connection = ServerConnection::new(config.1.clone())?.into();
        fn send(from: &mut rustls::Connection, to: &mut rustls::Connection) -> Result<usize> {
            let mut wire = Vec::new();
            while from.wants_write() {
                from.write_tls(&mut wire)?;
            }
            let mut input = &wire[..];
            while !input.is_empty() {
                ensure!(to.read_tls(&mut input)? > 0);
                to.process_new_packets()?;
            }
            Ok(wire.len())
        }
        let (mut upload, mut download) = (0, 0);
        while client.wants_write() || server.wants_write() {
            upload += send(&mut client, &mut server)?;
            download += send(&mut server, &mut client)?;
        }
        ensure!(!client.is_handshaking() && !server.is_handshaking());
        let rustls::Connection::Client(client) = client else {
            unreachable!()
        };
        Ok((TlsHandshake::rustls(&client), upload, download))
    }

    #[test]
    fn resumed_tls_session_has_no_fresh_hybrid_claim() -> Result<()> {
        let pair = configs(&rcgen::PKCS_ECDSA_P256_SHA256, true, 1)?;
        handshake(&pair)?
            .0
            .check("outer_h2", TlsKeyExchange::RequireHybrid)?;
        let (session, _, _) = handshake(&pair)?;
        assert_eq!(session.kind, Some(rustls::HandshakeKind::Resumed));
        assert_eq!(session.group, ObservedOuterTlsGroup::OtherOrUnknown);
        assert!(session
            .check("outer_h2", TlsKeyExchange::RequireHybrid)
            .is_err());
        Ok(())
    }

    #[test]
    fn tls_handshake_wire_cost() -> Result<()> {
        for (label, algorithm, hybrid) in [
            ("ecdsa-x25519", &rcgen::PKCS_ECDSA_P256_SHA256, false),
            ("ecdsa-hybrid", &rcgen::PKCS_ECDSA_P256_SHA256, true),
            ("ml-dsa-65-hybrid", &rcgen::PKCS_ML_DSA_65, true),
        ] {
            let pair = configs(algorithm, hybrid, 0)?;
            let mut samples = Vec::new();
            for _ in 0..11 {
                let start = Instant::now();
                let (session, up, down) = handshake(&pair)?;
                samples.push((start.elapsed().as_micros(), up, down));
                assert_eq!(session.kind, Some(rustls::HandshakeKind::Full));
                let expected = if hybrid {
                    ObservedOuterTlsGroup::X25519MlKem768
                } else {
                    ObservedOuterTlsGroup::X25519
                };
                assert_eq!(session.group, expected);
            }
            samples.sort_unstable();
            let (micros, up, down) = samples[5];
            eprintln!("TLS records {label}: client={up} server={down} bytes, median={micros} us over 11 fresh handshakes");
        }
        Ok(())
    }
}
