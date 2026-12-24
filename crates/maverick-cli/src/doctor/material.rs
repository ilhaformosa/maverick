//! Preserve effective client policy, credential rotation and explicit field
//! presence. Stage only a new private directory. The caller selects it later.
use super::Check;
use crate::write_private_file;
use anyhow::{ensure, Result};
use maverick_core::ClientConfig;
use rustls::pki_types::{pem::PemObject, CertificateDer};
use serde_json::Value;
use std::{fs, path::Path};

pub(crate) fn certificates(path: Option<&Path>) -> Check<Option<Vec<u8>>> {
    let Some(path) = path else { return Ok(None) };
    if !path.is_file() {
        return Err("local_io");
    }
    let bytes = fs::read(path).map_err(|_| "local_io")?;
    validate_certificates(&bytes).map_err(|_| "certificate")?;
    Ok(Some(bytes))
}

fn validate_certificates(bytes: &[u8]) -> Result<()> {
    // A PEM reader can skip other blocks. A managed copy must never carry
    // a key or unrelated private file along with the requested certificates.
    let mut inside = false;
    for line in std::str::from_utf8(bytes)?.lines().map(str::trim) {
        match line {
            "" => (),
            "-----BEGIN CERTIFICATE-----" if !inside => inside = true,
            "-----END CERTIFICATE-----" if inside => inside = false,
            _ => ensure!(
                inside
                    && line
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
            ),
        }
    }
    let mut roots = rustls::RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(bytes) {
        roots.add(cert?)?;
    }
    ensure!(!inside && !roots.is_empty());
    Ok(())
}

pub(crate) fn document(yaml: &str) -> Result<Value> {
    let options = serde_saphyr::options! {
        duplicate_keys: serde_saphyr::DuplicateKeyPolicy::Error,
        merge_keys: serde_saphyr::MergeKeyPolicy::AsOrdinary,
        with_snippet: false,
    };
    Ok(serde_saphyr::from_str_with_options(yaml, options)?)
}

fn relocate(yaml: &str, config: &ClientConfig, changed_ports: bool) -> Result<String> {
    let mut expected = config.clone();
    // Edit only certificate paths and explicitly chosen listener ports. Rendering
    // ClientConfig directly would replace credentials with redaction labels.
    let mut document = document(yaml)?;
    if let Some(ca) = &mut expected.server.ca_cert {
        *ca = "server.pem".into();
        document["server"]["ca_cert"] = "server.pem".into();
    }
    if let Some(ca) = expected
        .advanced
        .end_to_end
        .as_mut()
        .and_then(|o| o.ca_cert.as_mut())
    {
        *ca = "origin.pem".into();
        document["advanced"]["end_to_end"]["ca_cert"] = "origin.pem".into();
    }
    if changed_ports {
        let local = &expected.local;
        document["local"]["socks5"]["listen"] = serde_json::json!(local.socks5.listen);
        if let Some(http) = local.http_connect.as_ref().filter(|h| h.enabled) {
            document["local"]["http_connect"]["listen"] = serde_json::json!(http.listen);
        }
        if let Some(dns) = local.dns.as_ref().filter(|d| d.enabled) {
            document["local"]["dns"]["listen"] = serde_json::json!(dns.listen);
        }
    }
    let rendered = serde_json::to_string_pretty(&document)?;
    let parsed = ClientConfig::from_yaml_str(&rendered)?;
    ensure!(serde_json::to_value(&parsed)? == serde_json::to_value(&expected)?);
    ensure!(parsed.server.secret == expected.server.secret);
    ensure!(
        parsed.auth.rotation.next.as_ref().map(|n| &n.secret)
            == expected.auth.rotation.next.as_ref().map(|n| &n.secret)
    );
    Ok(rendered)
}

pub(crate) enum Stage<'a> {
    File(&'a Path),
    Session(&'a Path),
}

pub(crate) fn stage(
    destination: Stage<'_>,
    yaml: &str,
    config: &ClientConfig,
    outer: Option<&[u8]>,
    inner: Option<&[u8]>,
    changed_ports: bool,
) -> Check<()> {
    let dir = match destination {
        Stage::File(path) | Stage::Session(path) => path,
    };
    let moved;
    let content = if changed_ports || outer.is_some() || inner.is_some() {
        moved = relocate(yaml, config, changed_ports).map_err(|_| "preservation")?;
        &moved
    } else {
        yaml
    };
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            "conflict"
        } else {
            "save"
        }
    })?;
    if let Some(bytes) = outer {
        write_private_file(dir.join("server.pem"), bytes).map_err(|_| "save")?;
    }
    if let Some(bytes) = inner {
        write_private_file(dir.join("origin.pem"), bytes).map_err(|_| "save")?;
    }
    // The config is the last file. Never replace an existing installation.
    match destination {
        Stage::File(_) => write_private_file(dir.join("client.yaml"), content).map_err(|_| "save"),
        Stage::Session(_) => {
            crate::private_session::return_to_parent(content).map_err(|_| "session")
        }
    }
}
