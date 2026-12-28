use crate::diagnostics::OpenFailure;
use std::{path::Path, sync::Arc};

use anyhow::{Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
#[cfg(feature = "browser-tls")]
use boring::ssl::{SslConnector, SslMethod, SslVersion};
use bytes::Bytes;
use h2::client::SendRequest;
use maverick_core::auth::{TlsChannelBinding, TLS_CHANNEL_BINDING_EXPORTER_LABEL};
use maverick_core::config::{EndToEndClientConfig, TlsFingerprintMode};
use maverick_core::h2_io::{H2ReadBudget, BULK_CONNECTION_WINDOW, BULK_STREAM_WINDOW};
use maverick_core::ClientConfig;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{pem::PemObject, CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, DigitallySignedStruct, Error as RustlsError, RootCertStore, SignatureScheme,
};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::time::{timeout, Duration};
use tokio_rustls::TlsConnector;
use tracing::debug;

use crate::transport::H2TunnelRequestSender;

use crate::tls_handshake::TlsHandshake;
#[cfg(all(test, feature = "browser-tls"))]
use crate::tls_handshake::{
    observed_outer_tls_group_from_boring, observed_outer_tls_version_from_boring,
};
#[cfg(test)]
use crate::tls_handshake::{
    observed_outer_tls_group_from_rustls, observed_outer_tls_version_from_rustls,
};
pub(crate) use crate::tls_handshake::{ObservedOuterTlsGroup, ObservedOuterTlsVersion};

pub(crate) struct H2Connection {
    pub transport: H2TunnelRequestSender,
    pub connection_closed: watch::Receiver<bool>,
    pub observed_outer_tls_version: ObservedOuterTlsVersion,
    pub(crate) observed_outer_tls_group: ObservedOuterTlsGroup,
}

pub async fn connect(config: &ClientConfig) -> Result<H2TunnelRequestSender> {
    Ok(connect_with_status(config, None).await?.transport)
}

pub(crate) async fn connect_with_status(
    config: &ClientConfig,
    lifetime: Option<watch::Receiver<bool>>,
) -> Result<H2Connection> {
    crate::reject_retired_v1_h3(config)?;
    if config.advanced.end_to_end.is_some() || config.advanced.udp_policy.is_some() {
        config.validate()?;
    }
    timeout(
        Duration::from_millis(config.advanced.connect_timeout_ms),
        connect_inner(config, lifetime),
    )
    .await
    .context("Maverick server connection timed out")?
}

async fn connect_inner(
    config: &ClientConfig,
    lifetime: Option<watch::Receiver<bool>>,
) -> Result<H2Connection> {
    // An end-to-end tunnel has two independent drivers. The outer one can
    // outlive a failed or cancelled inner handshake.
    let outer = match config.advanced.stealth.tls_fingerprint {
        TlsFingerprintMode::RustlsDefault => connect_rustls_inner(config, lifetime.clone()).await,
        TlsFingerprintMode::BrowserMimic => {
            connect_browser_mimic_inner(config, lifetime.clone()).await
        }
    }?;
    if config.advanced.end_to_end.is_some() {
        connect_end_to_end(config, outer, lifetime).await
    } else {
        Ok(outer)
    }
}

async fn connect_end_to_end(
    config: &ClientConfig,
    outer: H2Connection,
    lifetime: Option<watch::Receiver<bool>>,
) -> Result<H2Connection> {
    use maverick_core::h2_io::{H2Io, CONTENT_TYPE};
    let inner = config
        .advanced
        .end_to_end
        .as_ref()
        .context("missing inner TLS identity")?;
    let mut sender = outer.transport.sender.ready().await?;
    let request = http::Request::builder()
        .method("POST")
        .uri(format!(
            "https://{}{}",
            config.server.server_name, config.server.tunnel_path
        ))
        .header(http::header::CONTENT_TYPE, CONTENT_TYPE)
        .body(())?;
    let (response, send) = sender.send_request(request, false)?;
    let response = response.await.context("protected H2 envelope rejected")?;
    anyhow::ensure!(
        response.status() == http::StatusCode::OK,
        "protected H2 envelope rejected"
    );
    anyhow::ensure!(
        response
            .headers()
            .get(http::header::CONTENT_TYPE)
            .is_some_and(|v| v == CONTENT_TYPE),
        "protected H2 envelope content type mismatch"
    );
    let io = H2Io::new(response.into_body(), send)
        .drain_on_shutdown(Duration::from_millis(config.advanced.connect_timeout_ms));
    // Outer and inner identities are independent. Never inherit the provider's
    // roots or pin for origin verification.
    let mut origin = config.clone();
    origin.server.server_name.clone_from(&inner.server_name);
    origin.server.ca_cert.clone_from(&inner.ca_cert);
    origin.server.cert_pin = Some(inner.cert_pin.clone());
    let mut tls_config = rustls_client_config(&origin)?;
    tls_config.alpn_protocols = vec![b"h2".to_vec()];
    tls_config.enable_early_data = false;
    let tls = TlsConnector::from(Arc::new(tls_config))
        .connect(ServerName::try_from(inner.server_name.clone())?, io)
        .await
        .context(OpenFailure::Tls)
        .context("end-to-end origin TLS verification failed")?;
    anyhow::ensure!(
        tls.get_ref().1.alpn_protocol() == Some(b"h2"),
        "inner TLS requires h2 ALPN"
    );
    TlsHandshake::rustls(tls.get_ref().1).check("origin_h2", config.advanced.tls_key_exchange)?;
    let channel_binding = rustls_client_channel_binding(tls.get_ref().1, true)?;
    let (sender, connection_closed) =
        finish_h2_handshake(tls, H2FingerprintProfile::MaverickDefault, lifetime).await?;
    Ok(H2Connection {
        transport: H2TunnelRequestSender {
            sender,
            channel_binding,
        },
        connection_closed,
        observed_outer_tls_version: outer.observed_outer_tls_version,
        observed_outer_tls_group: outer.observed_outer_tls_group,
    })
}

async fn connect_rustls_inner(
    config: &ClientConfig,
    lifetime: Option<watch::Receiver<bool>>,
) -> Result<H2Connection> {
    let tcp = TcpStream::connect(&config.server.address)
        .await
        .with_context(|| format!("connect {}", config.server.address))?;
    enable_outer_tcp_nodelay(&tcp)?;
    let mut tls_config = rustls_client_config(config)?;
    tls_config.alpn_protocols = vec![b"h2".to_vec()];
    let connector = TlsConnector::from(Arc::new(tls_config));
    let server_name =
        ServerName::try_from(config.server.server_name.clone()).context("invalid server_name")?;
    let tls = connector
        .connect(server_name, tcp)
        .await
        .context(OpenFailure::Tls)
        .context("TLS handshake failed")?;
    let handshake = TlsHandshake::rustls(tls.get_ref().1);
    handshake.check("outer_h2", config.advanced.tls_key_exchange)?;
    let channel_binding =
        rustls_client_channel_binding(tls.get_ref().1, end_to_end_channel_binding_enabled(config))?;
    let profile = if direct_h2(config) {
        H2FingerprintProfile::DirectRustls
    } else {
        H2FingerprintProfile::MaverickDefault
    };
    let (sender, connection_closed) = finish_h2_handshake(tls, profile, lifetime).await?;
    Ok(H2Connection {
        transport: H2TunnelRequestSender {
            sender,
            channel_binding,
        },
        connection_closed,
        observed_outer_tls_version: handshake.version,
        observed_outer_tls_group: handshake.group,
    })
}

#[cfg(not(feature = "browser-tls"))]
async fn connect_browser_mimic_inner(
    _config: &ClientConfig,
    _lifetime: Option<watch::Receiver<bool>>,
) -> Result<H2Connection> {
    anyhow::bail!("advanced.stealth.tls_fingerprint=browser_mimic requires the browser-tls feature")
}

#[cfg(feature = "browser-tls")]
async fn connect_browser_mimic_inner(
    config: &ClientConfig,
    lifetime: Option<watch::Receiver<bool>>,
) -> Result<H2Connection> {
    let tcp = TcpStream::connect(&config.server.address)
        .await
        .with_context(|| format!("connect {}", config.server.address))?;
    enable_outer_tcp_nodelay(&tcp)?;
    let mut builder =
        SslConnector::builder(SslMethod::tls()).context("build browser TLS connector")?;
    builder
        .set_min_proto_version(Some(SslVersion::TLS1_2))
        .context("set browser TLS minimum version")?;
    builder
        .set_max_proto_version(Some(SslVersion::TLS1_3))
        .context("set browser TLS maximum version")?;
    builder
        .set_alpn_protos(b"\x02h2\x08http/1.1")
        .context("set browser TLS ALPN")?;
    crate::browser_tls::configure(&mut builder, config.advanced.tls_key_exchange)?;
    if let Some(path) = &config.server.ca_cert {
        builder
            .set_ca_file(path)
            .with_context(|| format!("open CA cert {}", path.display()))?;
    }
    // SslConnector::builder already loads the platform default roots.
    let connector = builder.build();
    let connect_config = connector
        .configure()
        .context("configure browser TLS connector")?;
    connect_config.set_enable_ech_grease(true);
    // Collect more ready ciphertext per read on Apple Silicon. The
    // buffer is shared by all streams on this outer connection.
    let read_size = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        128 * 1024
    } else {
        64 * 1024
    };
    // Keep room for all TLS records from one upload plus their overhead.
    // H2 flushes even a short request without waiting for a timer.
    let buffered = tokio::io::BufStream::with_capacity(read_size, 68 * 1024, tcp);
    let tls = tokio_boring::connect(connect_config, &config.server.server_name, buffered)
        .await
        .context(OpenFailure::Tls)
        .context("browser TLS handshake failed")?;
    if let Some(pin) = &config.server.cert_pin {
        let expected_sha256 = parse_cert_pin(pin)?;
        let cert = tls
            .ssl()
            .peer_certificate()
            .context("browser TLS peer certificate missing")?;
        let cert_der = cert.to_der().context("encode browser TLS peer cert")?;
        let digest = Sha256::digest(&cert_der);
        if !bool::from(digest.as_slice().ct_eq(&expected_sha256)) {
            return Err(anyhow::Error::new(OpenFailure::Tls)
                .context("browser TLS server certificate pin mismatch"));
        }
    }
    let handshake = TlsHandshake::boring(tls.ssl());
    handshake.check("outer_h2", config.advanced.tls_key_exchange)?;
    let channel_binding =
        boring_client_channel_binding(tls.ssl(), end_to_end_channel_binding_enabled(config))?;
    let profile = H2FingerprintProfile::ChromeReference {
        direct: direct_h2(config),
    };
    let (sender, connection_closed) = finish_h2_handshake(tls, profile, lifetime).await?;
    Ok(H2Connection {
        transport: H2TunnelRequestSender {
            sender,
            channel_binding,
        },
        connection_closed,
        observed_outer_tls_version: handshake.version,
        observed_outer_tls_group: handshake.group,
    })
}

fn enable_outer_tcp_nodelay(tcp: &TcpStream) -> Result<()> {
    tcp.set_nodelay(true)
        .context("enable TCP_NODELAY on Maverick server connection")
}

#[cfg(feature = "browser-tls")]
fn boring_client_channel_binding(
    connection: &boring::ssl::SslRef,
    enabled: bool,
) -> Result<Option<TlsChannelBinding>> {
    if !enabled {
        return Ok(None);
    }
    let label = std::str::from_utf8(TLS_CHANNEL_BINDING_EXPORTER_LABEL)
        .context("TLS channel-binding exporter label is not UTF-8")?;
    let mut output = [0u8; 32];
    connection
        .export_keying_material(&mut output, label, None)
        .context("export browser TLS channel binding")?;
    Ok(Some(TlsChannelBinding::new(output)))
}

fn rustls_client_channel_binding(
    connection: &rustls::ClientConnection,
    enabled: bool,
) -> Result<Option<TlsChannelBinding>> {
    if !enabled {
        return Ok(None);
    }
    let output = connection
        .export_keying_material([0u8; 32], TLS_CHANNEL_BINDING_EXPORTER_LABEL, None)
        .context("export TLS channel binding")?;
    Ok(Some(TlsChannelBinding::new(output)))
}

pub(crate) fn end_to_end_channel_binding_enabled(config: &ClientConfig) -> bool {
    config.auth.channel_binding.enabled && !config.advanced.tls_terminating_fronting_enabled()
}

fn direct_h2(config: &ClientConfig) -> bool {
    config.advanced.end_to_end.is_none() && !config.advanced.tls_terminating_fronting_enabled()
}

#[derive(Clone, Copy)]
enum H2FingerprintProfile {
    MaverickDefault,
    DirectRustls,
    #[cfg(feature = "browser-tls")]
    ChromeReference {
        direct: bool,
    },
}

async fn finish_h2_handshake<T>(
    tls: T,
    profile: H2FingerprintProfile,
    lifetime: Option<watch::Receiver<bool>>,
) -> Result<(SendRequest<Bytes>, watch::Receiver<bool>)>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut builder = h2::client::Builder::new();
    let direct = match profile {
        H2FingerprintProfile::DirectRustls => {
            builder
                .max_frame_size(64 * 1024)
                .initial_window_size(BULK_STREAM_WINDOW)
                .initial_connection_window_size(BULK_CONNECTION_WINDOW);
            true
        }
        H2FingerprintProfile::MaverickDefault => {
            builder
                .max_frame_size(64 * 1024)
                .initial_window_size(4 * 1024 * 1024)
                .initial_connection_window_size(8 * 1024 * 1024);
            false
        }
        #[cfg(feature = "browser-tls")]
        H2FingerprintProfile::ChromeReference { direct } => {
            builder
                .header_table_size(65_536)
                .enable_push(false)
                .initial_window_size(6 * 1024 * 1024)
                .max_header_list_size(256 * 1024)
                .initial_connection_window_size(15 * 1024 * 1024);
            direct
        }
    };
    if direct && cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        // Leave room for six complete upload messages in the local queue.
        // This does not change the advertised HTTP/2 receive settings.
        builder.max_send_buffer_size(6 * maverick_core::grpc::H2_REQUEST_MESSAGE);
    }
    let (client, connection) = builder
        .handshake(H2ReadBudget::new(tls))
        .await
        .context("h2 handshake failed")?;
    let (closed_tx, closed_rx) = watch::channel(false);
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            debug!(error = %err, "h2 client connection closed");
        }
        let _ = closed_tx.send(true);
        drop(lifetime);
    });
    Ok((client, closed_rx))
}

pub(crate) fn rustls_client_config(config: &ClientConfig) -> Result<rustls::ClientConfig> {
    crate::reject_retired_v1_h3(config)?;
    let roots = rustls_roots(config.server.ca_cert.as_deref())?;
    let builder = rustls::ClientConfig::builder_with_protocol_versions(&[&rustls::version::TLS13]);
    let strict = !config.advanced.tls_key_exchange.is_preferred();
    let builder = if strict {
        let mut provider = builder.crypto_provider().as_ref().clone();
        provider
            .kx_groups
            .retain(|group| group.name() == rustls::NamedGroup::X25519MLKEM768);
        rustls::ClientConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(&[&rustls::version::TLS13])?
    } else {
        builder
    };
    let mut tls = if let Some(pin) = &config.server.cert_pin {
        let verifier = pinned_verifier(roots, pin)?;
        builder
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth()
    } else {
        builder.with_root_certificates(roots).with_no_client_auth()
    };
    if strict {
        tls.resumption = rustls::client::Resumption::disabled();
    }
    Ok(tls)
}

fn rustls_roots(ca_cert: Option<&Path>) -> Result<RootCertStore> {
    let mut roots = RootCertStore::empty();
    if let Some(path) = ca_cert {
        let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(path)
            .with_context(|| format!("open CA cert {}", path.display()))?
            .collect::<std::result::Result<Vec<_>, _>>()
            .context("parse CA certs")?;
        let (added, _ignored) = roots.add_parsable_certificates(certs);
        if added == 0 {
            anyhow::bail!("no valid CA certificates found in {}", path.display());
        }
    } else {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    Ok(roots)
}

fn pinned_verifier(roots: RootCertStore, pin: &str) -> Result<Arc<PinnedServerVerifier>> {
    let inner = rustls::client::WebPkiServerVerifier::builder(Arc::new(roots))
        .build()
        .context("build WebPKI verifier")?;
    Ok(Arc::new(PinnedServerVerifier {
        inner,
        expected_sha256: parse_cert_pin(pin)?,
    }))
}

/// Check dates on the offered certificates without assuming any trust anchor.
/// Returns the shortest remaining lifetime in seconds, independent of pin and name.
#[cfg(feature = "browser-tls")]
pub fn staged_certificate_lifetime(path: &Path, at: UnixTime) -> Result<u64> {
    use boring::{asn1::Asn1Time, x509::X509};
    let time = Asn1Time::from_unix(at.as_secs().try_into()?)?;
    let mut minimum = None;
    for item in CertificateDer::pem_file_iter(path)? {
        let cert = X509::from_der(&item?)?;
        anyhow::ensure!(
            !cert.not_before().compare(&time)?.is_gt(),
            "certificate not yet valid"
        );
        let expires = time.diff(cert.not_after())?;
        let remaining = i64::from(expires.days) * 86400 + i64::from(expires.secs);
        let seconds = u64::try_from(remaining).context("certificate expired")?;
        minimum = Some(minimum.map_or(seconds, |v: u64| v.min(seconds)));
    }
    minimum.context("empty certificate chain")
}

/// Verify a staged public chain using the same trust roots, name and leaf pin
/// that the protected H2 client uses for the inner TLS connection.
pub fn check_origin_chain(origin: &EndToEndClientConfig, path: &Path) -> Result<()> {
    check_staged_origin_chain(origin, path, None)
}

/// Offline verification of supplied files, optionally at a scheduled cutover instant.
pub fn check_staged_origin_chain(
    origin: &EndToEndClientConfig,
    path: &Path,
    at: Option<UnixTime>,
) -> Result<()> {
    let certs = CertificateDer::pem_file_iter(path)
        .and_then(|iter| iter.collect::<std::result::Result<Vec<_>, _>>())
        .map_err(|_| anyhow::anyhow!("cannot read staged origin certificate chain"))?;
    let (leaf, intermediates) = certs
        .split_first()
        .context("empty staged origin certificate chain")?;
    let name = ServerName::try_from(origin.server_name.as_str())
        .map_err(|_| anyhow::anyhow!("invalid configured origin name"))?;
    let roots = rustls_roots(origin.ca_cert.as_deref())
        .map_err(|_| anyhow::anyhow!("cannot load configured origin trust roots"))?;
    let verifier = pinned_verifier(roots, &origin.cert_pin)
        .map_err(|_| anyhow::anyhow!("cannot configure origin certificate verification"))?;
    verifier
        .verify_server_cert(
            leaf,
            intermediates,
            &name,
            &[],
            at.unwrap_or_else(UnixTime::now),
        )
        .map_err(|err| {
            anyhow::anyhow!(match err {
                RustlsError::InvalidCertificate(
                    CertificateError::ApplicationVerificationFailure,
                ) => "staged origin leaf pin mismatch",
                RustlsError::InvalidCertificate(CertificateError::UnknownIssuer) =>
                    "staged origin certificate chain is untrusted or incomplete",
                RustlsError::InvalidCertificate(
                    CertificateError::NotValidForName
                    | CertificateError::NotValidForNameContext { .. },
                ) => "staged origin certificate name mismatch",
                RustlsError::InvalidCertificate(
                    CertificateError::Expired | CertificateError::ExpiredContext { .. },
                ) =>
                    if at.is_some() {
                        "staged origin certificate chain expired at supplied time"
                    } else {
                        "staged origin certificate outside its validity period"
                    },
                RustlsError::InvalidCertificate(
                    CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. },
                ) =>
                    if at.is_some() {
                        "staged origin certificate chain not yet valid at supplied time"
                    } else {
                        "staged origin certificate outside its validity period"
                    },
                _ => "staged origin certificate verification failed",
            })
        })?;
    Ok(())
}

pub(crate) fn parse_cert_pin(pin: &str) -> Result<[u8; 32]> {
    let encoded = pin
        .strip_prefix("sha256/")
        .context("cert_pin must use sha256/<base64url-no-pad>")?;
    let decoded = URL_SAFE_NO_PAD
        .decode(encoded.as_bytes())
        .context("cert_pin is not valid base64url")?;
    let expected_sha256: [u8; 32] = decoded
        .try_into()
        .map_err(|_| anyhow::anyhow!("cert_pin SHA-256 value must be 32 bytes"))?;
    Ok(expected_sha256)
}

#[derive(Debug)]
struct PinnedServerVerifier {
    inner: Arc<dyn ServerCertVerifier>,
    expected_sha256: [u8; 32],
}

impl ServerCertVerifier for PinnedServerVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, RustlsError> {
        let verified = self.inner.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        )?;
        let digest = Sha256::digest(end_entity.as_ref());
        if bool::from(digest.as_slice().ct_eq(&self.expected_sha256)) {
            Ok(verified)
        } else {
            Err(RustlsError::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, RustlsError> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, RustlsError> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

#[cfg(all(test, feature = "ech"))]
mod ech_api_tests {
    #[test]
    fn rustls_client_ech_api_is_present_for_feature_harness() {
        let _ = std::any::type_name::<rustls::client::EchConfig>();
        let _ = std::any::type_name::<rustls::client::EchMode>();
        let _ = std::any::type_name::<rustls::client::EchStatus>();
        let _ = std::any::type_name::<rustls::pki_types::EchConfigListBytes<'static>>();
        let _with_ech =
            rustls::ConfigBuilder::<rustls::ClientConfig, rustls::WantsVersions>::with_ech;
    }
}

#[cfg(test)]
mod tcp_socket_tests {
    use super::{
        connect, enable_outer_tcp_nodelay, observed_outer_tls_group_from_rustls,
        observed_outer_tls_version_from_rustls, rustls_client_config, ObservedOuterTlsGroup,
        ObservedOuterTlsVersion,
    };
    use anyhow::Result;
    use maverick_core::config::{
        ClientAdvancedConfig, ClientServerConfig, LocalConfig, LogConfig, Socks5Config,
    };
    use maverick_core::{ClientConfig, Mode, SecretString};
    use tokio::net::{TcpListener, TcpStream};

    fn retired_h3_config() -> ClientConfig {
        let advanced = ClientAdvancedConfig {
            experimental_h3: true,
            ..Default::default()
        };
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
                credential_id: "u_test".into(),
                secret: SecretString::generate(),
                ca_cert: Some("missing-retired-h3-ca.pem".into()),
                cert_pin: None,
            },
            auth: Default::default(),
            log: LogConfig::default(),
            advanced,
        }
    }

    #[test]
    fn rustls_protocol_version_maps_to_fixed_observed_outer_tls_class() {
        assert_eq!(
            observed_outer_tls_version_from_rustls(Some(rustls::ProtocolVersion::TLSv1_2)),
            ObservedOuterTlsVersion::Tls12
        );
        assert_eq!(
            observed_outer_tls_version_from_rustls(Some(rustls::ProtocolVersion::TLSv1_3)),
            ObservedOuterTlsVersion::Tls13
        );
        assert_eq!(
            observed_outer_tls_version_from_rustls(None),
            ObservedOuterTlsVersion::Unknown
        );
        assert_eq!(
            observed_outer_tls_version_from_rustls(Some(rustls::ProtocolVersion::TLSv1_1)),
            ObservedOuterTlsVersion::Unknown
        );
    }

    #[test]
    fn rustls_negotiated_group_api_maps_to_fixed_observed_outer_tls_class() {
        use rustls::crypto::aws_lc_rs::kx_group::{
            SECP256R1, SECP256R1MLKEM768, SECP384R1, X25519, X25519MLKEM768,
        };

        assert_eq!(
            observed_outer_tls_group_from_rustls(Some(X25519MLKEM768)),
            ObservedOuterTlsGroup::X25519MlKem768
        );
        assert_eq!(
            observed_outer_tls_group_from_rustls(Some(X25519)),
            ObservedOuterTlsGroup::X25519
        );
        assert_eq!(
            observed_outer_tls_group_from_rustls(Some(SECP256R1)),
            ObservedOuterTlsGroup::Secp256r1
        );
        assert_eq!(
            observed_outer_tls_group_from_rustls(Some(SECP384R1)),
            ObservedOuterTlsGroup::Secp384r1
        );
        assert_eq!(
            observed_outer_tls_group_from_rustls(Some(SECP256R1MLKEM768)),
            ObservedOuterTlsGroup::OtherOrUnknown
        );
        assert_eq!(
            observed_outer_tls_group_from_rustls(None),
            ObservedOuterTlsGroup::OtherOrUnknown
        );
    }

    #[cfg(feature = "browser-tls")]
    #[test]
    fn boring_protocol_version_maps_to_fixed_observed_outer_tls_class() {
        use super::observed_outer_tls_version_from_boring;
        use boring::ssl::SslVersion;

        assert_eq!(
            observed_outer_tls_version_from_boring(Some(SslVersion::TLS1_2)),
            ObservedOuterTlsVersion::Tls12
        );
        assert_eq!(
            observed_outer_tls_version_from_boring(Some(SslVersion::TLS1_3)),
            ObservedOuterTlsVersion::Tls13
        );
        assert_eq!(
            observed_outer_tls_version_from_boring(None),
            ObservedOuterTlsVersion::Unknown
        );
        assert_eq!(
            observed_outer_tls_version_from_boring(Some(SslVersion::TLS1_1)),
            ObservedOuterTlsVersion::Unknown
        );
    }

    #[cfg(feature = "browser-tls")]
    #[test]
    fn boring_selected_group_api_maps_to_fixed_observed_outer_tls_class() {
        use super::observed_outer_tls_group_from_boring;

        assert_eq!(
            observed_outer_tls_group_from_boring(Some(0x11ec)),
            ObservedOuterTlsGroup::X25519MlKem768
        );
        assert_eq!(
            observed_outer_tls_group_from_boring(Some(29)),
            ObservedOuterTlsGroup::X25519
        );
        assert_eq!(
            observed_outer_tls_group_from_boring(Some(23)),
            ObservedOuterTlsGroup::Secp256r1
        );
        assert_eq!(
            observed_outer_tls_group_from_boring(Some(24)),
            ObservedOuterTlsGroup::Secp384r1
        );
        assert_eq!(
            observed_outer_tls_group_from_boring(Some(0x0202)),
            ObservedOuterTlsGroup::OtherOrUnknown
        );
        assert_eq!(
            observed_outer_tls_group_from_boring(None),
            ObservedOuterTlsGroup::OtherOrUnknown
        );
    }

    #[tokio::test]
    async fn outer_tcp_configuration_enables_nodelay() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let client = TcpStream::connect(listener.local_addr()?).await?;
        let (_server, _) = listener.accept().await?;

        enable_outer_tcp_nodelay(&client)?;

        assert!(client.nodelay()?);
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn last_sender_can_drop_before_the_h2_driver_finishes() -> Result<()> {
        use tokio::io::{duplex, AsyncReadExt};
        use tokio::time::{timeout, Duration};

        // Only the 24-byte H2 preface fits. The driver cannot finish its
        // shutdown writes until the peer starts reading.
        let (io, mut peer) = duplex(24);
        let (shutdown, lifetime) = tokio::sync::watch::channel(false);
        let (sender, closed) = super::finish_h2_handshake(
            io,
            super::H2FingerprintProfile::MaverickDefault,
            Some(lifetime),
        )
        .await?;
        shutdown.send(true)?;
        drop(sender);
        let budget = Duration::from_secs(1);
        assert!(timeout(budget, shutdown.closed()).await.is_err());
        assert!(!*closed.borrow());

        let mut bytes = Vec::new();
        timeout(budget, peer.read_to_end(&mut bytes)).await??;
        assert!(bytes.len() > 24);
        timeout(budget, shutdown.closed()).await?;
        assert!(*closed.borrow());
        Ok(())
    }

    #[tokio::test]
    async fn direct_h2_entry_rejects_retired_h3_before_tcp_or_ca_file_io() {
        let config = retired_h3_config();
        let fixed =
            "configuration error: advanced.experimental_h3=true is retired for config version 1";

        assert_eq!(
            rustls_client_config(&config).unwrap_err().to_string(),
            fixed
        );
        let error = match connect(&config).await {
            Ok(_) => panic!("H2 entry accepted a retired H3 config"),
            Err(error) => error,
        };
        assert_eq!(error.to_string(), fixed);
    }
}
