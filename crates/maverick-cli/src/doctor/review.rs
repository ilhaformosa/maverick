//! Only private local review can compare two revisions. Never emit a
//! credential identifier, credential-derived digest, raw YAML or path.
use super::{material, Check};
use maverick_core::{config::TlsFingerprintMode, ClientConfig};
use serde_json::{json, Value};
use std::path::Path;

pub(super) fn roots(config: &ClientConfig) -> &'static str {
    let a = &config.advanced;
    let custom = config.server.ca_cert.is_some();
    if a.auto_h3 {
        return if custom {
            "auto_mixed"
        } else {
            "default_paths"
        };
    }
    if a.quiche_h3 {
        return if custom {
            "custom_only"
        } else {
            "default_paths"
        };
    }
    if a.stealth.tls_fingerprint == TlsFingerprintMode::BrowserMimic && !a.cloudflare_ws_enabled() {
        return if custom {
            "paths_and_custom"
        } else {
            "default_paths"
        };
    }
    if custom {
        "custom_only"
    } else {
        "webpki"
    }
}

pub(super) fn listeners(c: &ClientConfig) -> Value {
    let l = &c.local;
    json!({
        "socks":l.socks5.listen,
        "http":l.http_connect.as_ref().filter(|h| h.enabled).and_then(|h| h.listen),
        "dns":l.dns.as_ref().filter(|d| d.enabled).and_then(|d| d.listen)
    })
}

pub(super) fn changes(
    path: &Path,
    new: &ClientConfig,
    outer: Option<&[u8]>,
    inner: Option<&[u8]>,
) -> Check<Vec<&'static str>> {
    let (_, old) = super::read(path)?;
    let base = path.parent().ok_or("comparison")?;
    let read = |path: Option<&Path>| {
        material::certificates(path.map(|p| base.join(p)).as_deref()).map_err(|_| "comparison")
    };
    let (s, t) = (&old.server, &new.server);
    let (a, b) = (&old.advanced, &new.advanced);
    let (i, j) = (a.end_to_end.as_ref(), b.end_to_end.as_ref());
    let mut diff = Vec::new();
    let mut note = |changed, key| {
        if changed {
            diff.push(key)
        }
    };
    note(s.address != t.address, "address");
    note(s.server_name != t.server_name, "certificate_name");
    note(s.tunnel_path != t.tunnel_path, "tunnel");
    note(read(s.ca_cert.as_deref())?.as_deref() != outer, "server_ca");
    note(s.cert_pin != t.cert_pin, "server_pin");
    note(
        i.map(|v| &v.server_name) != j.map(|v| &v.server_name),
        "origin",
    );
    note(
        read(i.and_then(|v| v.ca_cert.as_deref()))?.as_deref() != inner,
        "origin_ca",
    );
    note(
        i.map(|v| &v.cert_pin) != j.map(|v| &v.cert_pin),
        "origin_pin",
    );
    note(roots(&old) != roots(new), "root_policy");
    note(
        a.tls_terminating_fronting_enabled() != b.tls_terminating_fronting_enabled()
            || i.is_some() != j.is_some(),
        "intermediary",
    );
    note(
        s.credential_id != t.credential_id
            || s.secret != t.secret
            || old.auth.rotation.next.as_ref().map(|v| &v.secret)
                != new.auth.rotation.next.as_ref().map(|v| &v.secret),
        "credential",
    );
    note(
        old.mode != new.mode
            || a.quiche_h3 != b.quiche_h3
            || a.auto_h3 != b.auto_h3
            || a.udp_policy != b.udp_policy
            || a.stealth.tls_fingerprint != b.stealth.tls_fingerprint,
        "transport",
    );
    note(a.tls_key_exchange != b.tls_key_exchange, "key_exchange");
    note(listeners(&old) != listeners(new), "listeners");
    // Also flag changes outside the named groups, including rotation times,
    // binding policy, intermediary options, shaping and logging.
    let old = serde_json::to_value(&old).map_err(|_| "comparison")?;
    let new = serde_json::to_value(new).map_err(|_| "comparison")?;
    note(old["auth"] != new["auth"], "authentication");
    note(
        old["advanced"] != new["advanced"] || old["log"] != new["log"],
        "settings",
    );
    Ok(diff)
}

#[derive(Debug, Default, clap::Args)]
pub(super) struct Ports {
    /// Override the SOCKS port in the new copy only. Zero asks the OS.
    #[arg(long, requires = "stage")]
    socks_port: Option<u16>,
    /// Override an enabled HTTP CONNECT port in the new copy only.
    #[arg(long, requires = "stage")]
    http_port: Option<u16>,
    /// Override an enabled DNS port in the new copy only.
    #[arg(long, requires = "stage")]
    dns_port: Option<u16>,
}

impl Ports {
    pub(super) fn apply(&self, c: &mut ClientConfig) -> Check<bool> {
        if let Some(port) = self.socks_port {
            c.local.socks5.listen.set_port(port);
        }
        if let Some(port) = self.http_port {
            c.local
                .http_connect
                .as_mut()
                .filter(|h| h.enabled)
                .and_then(|h| h.listen.as_mut())
                .ok_or("listener_disabled")?
                .set_port(port);
        }
        if let Some(port) = self.dns_port {
            c.local
                .dns
                .as_mut()
                .filter(|d| d.enabled)
                .and_then(|d| d.listen.as_mut())
                .ok_or("listener_disabled")?
                .set_port(port);
        }
        Ok(self.socks_port.is_some() || self.http_port.is_some() || self.dns_port.is_some())
    }
}
