//! Explicit quiche dialer for the existing TCP tunnel/session path.
mod pool;
pub(crate) use pool::Pool;

use crate::diagnostics::OpenFailure;
use anyhow::{Context, Result};
use boring::ssl::{SslContext, SslContextBuilder, SslMethod, SslVersion};
use maverick_core::frame::MAX_NEGOTIATED_FRAME_SIZE;
use maverick_core::ClientConfig;
use maverick_quiche::TransportCounters;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;
use subtle::ConstantTimeEq;
use tokio::sync::watch;

pub(crate) async fn connect(config: &ClientConfig) -> Result<maverick_quiche::Connected> {
    connect_to(config, &config.server.address).await
}

/// A failed identity, protocol or authentication check never returns None.
pub(crate) async fn auto_connect(
    config: &ClientConfig,
    counters: Option<&Arc<TransportCounters>>,
    lifetime: Option<watch::Receiver<bool>>,
) -> Result<Option<maverick_quiche::Connected>> {
    let budget = Duration::from_millis((config.advanced.connect_timeout_ms / 2).clamp(1, 1000));
    match connect_with_budget(config, &config.server.address, budget, counters, lifetime).await {
        Ok(connection) => Ok(Some(connection)),
        Err(error)
            if error
                .downcast_ref::<maverick_quiche::NetworkUnavailable>()
                .is_some() =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

async fn connect_to(
    config: &ClientConfig,
    address: impl tokio::net::ToSocketAddrs,
) -> Result<maverick_quiche::Connected> {
    connect_with_budget(
        config,
        address,
        Duration::from_millis(config.advanced.connect_timeout_ms),
        None,
        None,
    )
    .await
}

async fn connect_with_budget(
    config: &ClientConfig,
    address: impl tokio::net::ToSocketAddrs,
    budget: Duration,
    counters: Option<&Arc<TransportCounters>>,
    lifetime: Option<watch::Receiver<bool>>,
) -> Result<maverick_quiche::Connected> {
    config.validate()?;
    let deadline = tokio::time::Instant::now() + budget;
    let mut tls = tls_context(config)?;
    let addresses = tokio::time::timeout_at(deadline, tokio::net::lookup_host(address))
        .await
        .context(maverick_quiche::NetworkUnavailable)??;
    let mut last_error = None;
    for peer in addresses {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        let connection = match maverick_quiche::connect_tracked(
            peer,
            &config.server.server_name,
            &config.server.tunnel_path,
            tls,
            maverick_quiche::Limits {
                max_frame_size: MAX_NEGOTIATED_FRAME_SIZE,
                handshake_timeout: remaining,
                idle_timeout: Duration::from_secs(config.advanced.idle_timeout_secs),
            },
            (counters.cloned(), lifetime.clone()),
            |ssl| {
                if let Some(pin) = &config.server.cert_pin {
                    let expected = crate::h2_transport::parse_cert_pin(pin)?;
                    let cert = ssl
                        .peer_certificate()
                        .context("H3 peer certificate missing")?;
                    let digest = Sha256::digest(cert.to_der()?);
                    if !bool::from(digest.as_slice().ct_eq(&expected)) {
                        return Err(anyhow::Error::new(OpenFailure::Tls)
                            .context("H3 server certificate pin mismatch"));
                    }
                }
                crate::tls_handshake::TlsHandshake::boring(ssl)
                    .check("outer_h3", config.advanced.tls_key_exchange)?;
                Ok(())
            },
        )
        .await
        {
            Ok(connection) => connection,
            Err(error)
                if error
                    .downcast_ref::<maverick_quiche::NetworkUnavailable>()
                    .is_some() =>
            {
                last_error = Some(error);
                tls = tls_context(config)?;
                continue;
            }
            // Do not hide a TLS failure by trying another address, then reporting
            // that address's network failure as permission to downgrade.
            Err(error) if maverick_quiche::is_tls_failure(&error) => {
                return Err(error.context(OpenFailure::Tls))
            }
            Err(error) => return Err(error),
        };
        return Ok(connection);
    }
    Err(last_error.unwrap_or_else(|| anyhow::anyhow!("H3 endpoint has no usable addresses")))
}

fn tls_context(config: &ClientConfig) -> Result<SslContextBuilder> {
    let mut tls = SslContext::builder(SslMethod::tls())?;
    tls.set_min_proto_version(Some(SslVersion::TLS1_3))?;
    tls.set_max_proto_version(Some(SslVersion::TLS1_3))?;
    crate::browser_tls::configure(&mut tls, config.advanced.tls_key_exchange)?;
    if let Some(path) = &config.server.ca_cert {
        tls.set_ca_file(path).context("load H3 trust roots")?;
    } else {
        tls.set_default_verify_paths()
            .context("load default H3 trust roots")?;
    }
    Ok(tls)
}

#[cfg(test)]
mod tests;
