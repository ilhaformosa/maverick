use anyhow::{anyhow, ensure, Result};
use maverick_client::transport::{default_transport_kind, TransportKind, UdpRoute};
use maverick_core::config::UdpPolicy;
use maverick_core::{ClientConfig, ServerConfig};
use rustls::pki_types::ServerName;
use std::{
    fs,
    io::Write,
    net::SocketAddr,
    path::{Path, PathBuf},
};

const BUILD_TRANSPORTS: &str = if cfg!(feature = "experimental-h3") {
    "H2 and H3"
} else {
    "H2 only"
};

#[derive(Debug, clap::Args)]
pub(super) struct Options {
    #[arg(short, long)]
    config: PathBuf,
    #[arg(long, value_parser = ["client", "server"])]
    kind: String,
    /// Explain the configured route, UDP behavior and compiled transports offline.
    #[arg(long)]
    explain: bool,
    /// Explain DNS, application scope and trust limits for this client offline.
    #[arg(long)]
    privacy: bool,
    /// Check default config-file permissions and configured listener overlaps without binding.
    #[arg(long)]
    check_local: bool,
    /// Load the configured server TLS certificate chain and matching private key offline.
    #[arg(long)]
    check_tls: bool,
    /// Verify a staged public origin chain against a protected H2 client's inner TLS settings.
    #[arg(long, conflicts_with = "check_tls")]
    origin_cert: Option<PathBuf>,
    /// Check the staged origin chain at this RFC3339 instant (explicit time zone).
    #[arg(long, requires = "origin_cert", value_name = "RFC3339")]
    at: Option<String>,
}

/// Only fixed descriptions leave this command. File and YAML errors can contain
/// private paths or excerpts, so detailed diagnostics stay in plain check-config.
pub(super) fn report(options: Options) -> Result<()> {
    let Options {
        config,
        kind,
        explain,
        privacy,
        check_local,
        check_tls,
        origin_cert,
        at,
    } = options;
    let mut out = std::io::stdout().lock();
    if !(explain || privacy || check_local || check_tls || origin_cert.is_some()) {
        match kind.as_str() {
            "client" => {
                let client = super::read_client_config(&config)?;
                require_cli_support(&client)?;
                check_client_endpoint(&client)?;
            }
            "server" => {
                warn_if_all_disabled(&super::read_server_config(&config)?);
            }
            _ => unreachable!(),
        }
        writeln!(out, "{kind} config OK")?;
        return Ok(());
    }
    let kind = kind.as_str();
    let path = &config;
    let origin_cert = origin_cert.as_deref();
    let at = super::check_time(at.as_deref())?;
    ensure!(
        !privacy || kind == "client",
        "--privacy requires --kind client"
    );
    ensure!(
        !check_tls || kind == "server",
        "--check-tls requires --kind server"
    );
    ensure!(
        origin_cert.is_none() || kind == "client",
        "--origin-cert requires --kind client"
    );
    let yaml = read_private_yaml(path, check_local)?;
    let rejected = |_| {
        anyhow!("configuration rejected (compiled direct transports: {BUILD_TRANSPORTS}). Run plain check-config locally for details")
    };
    let ((route, udp), key_exchange) = match kind {
        "client" => {
            let config = ClientConfig::from_yaml_str(&yaml).map_err(rejected)?;
            let policy = client_policy(&config)?;
            check_client_endpoint(&config)?;
            if check_local {
                ensure!(
                    !client_listener_conflict(&config),
                    "local.socks5.listen and local.http_connect.listen overlap on TCP"
                );
            }
            if let Some(chain) = origin_cert {
                let origin = config.advanced.end_to_end.as_ref().ok_or_else(|| {
                    anyhow!("--origin-cert requires a protected H2 client configuration")
                })?;
                let verification_time = if let Some(t) = at {
                    let seconds = u64::try_from(t.unix_timestamp())
                        .map_err(|_| anyhow!("--at must be at or after the Unix epoch"))?;
                    Some(rustls::pki_types::UnixTime::since_unix_epoch(
                        std::time::Duration::from_secs(seconds),
                    ))
                } else {
                    None
                };
                maverick_client::h2_transport::check_staged_origin_chain(
                    origin,
                    chain,
                    verification_time,
                )?;
            }
            if privacy {
                super::client_report::print_privacy(&mut out, &config)?;
            }
            (policy, config.advanced.tls_key_exchange)
        }
        "server" => {
            let config = ServerConfig::from_yaml_str(&yaml).map_err(rejected)?;
            let policy = server_policy(&config)?;
            if check_local {
                check_server_listeners(&config)?;
            }
            if check_tls {
                maverick_server::check_tls_material(&config)?;
            }
            warn_if_all_disabled(&config);
            (policy, config.advanced.tls_key_exchange)
        }
        _ => unreachable!("clap validates the configuration kind"),
    };
    if explain {
        writeln!(out, "configured route: {route}")?;
        writeln!(out, "TLS key exchange policy: {}", key_exchange.as_str())?;
        writeln!(out, "UDP: {udp}")?;
        writeln!(out, "compiled direct transports: {BUILD_TRANSPORTS}")?;
        writeln!(out, "remote connection: unverified (offline)")?;
    }
    if check_local {
        #[cfg(unix)]
        writeln!(out, "configuration file permissions: OK (default startup)")?;
        writeln!(out, "configured TCP listener overlap: none detected")?;
        writeln!(out, "port availability: unverified (offline)")?;
    }
    if origin_cert.is_some() {
        if at.is_some() {
            writeln!(out, "staged origin certificate chain, name, validity and leaf pin: OK at supplied time (offline)")?;
        } else {
            writeln!(
                out,
                "staged origin certificate chain, name, validity and leaf pin: OK (offline)"
            )?;
        }
    }
    if check_tls {
        writeln!(
            out,
            "server TLS certificate chain and private key: OK (offline)"
        )?;
    }
    Ok(())
}

// Inspect the complete handoff offline. Port zero is for local binds only.
pub(super) fn check_client_endpoint(client: &ClientConfig) -> Result<()> {
    let server = &client.server;
    let address = &server.address;
    let valid = match address.parse::<SocketAddr>() {
        Ok(addr) => addr.port() != 0,
        Err(_) => address.rsplit_once(':').is_some_and(|(host, port)| {
            ServerName::try_from(host).is_ok() && port.parse::<u16>().is_ok_and(|p| p != 0)
        }),
    };
    ensure!(
        valid
            && ServerName::try_from(server.server_name.as_str()).is_ok()
            && client
                .advanced
                .end_to_end
                .as_ref()
                .is_none_or(|origin| ServerName::try_from(origin.server_name.as_str()).is_ok()),
        "client endpoint or certificate name is invalid"
    );
    Ok(())
}

pub(super) fn client_listener_conflict(config: &ClientConfig) -> bool {
    config
        .local
        .http_connect
        .as_ref()
        .filter(|http| http.enabled)
        .and_then(|http| http.listen)
        .is_some_and(|listen| tcp_listeners_overlap(config.local.socks5.listen, listen))
}

// Apply only after validating the supplied profile. Keep the listener
// hosts and protocol choices, including any disabled listeners.
pub(super) fn use_ephemeral_ports(config: &mut ClientConfig) -> Result<()> {
    ensure!(
        !config.advanced.allow_non_loopback_listeners,
        "--ephemeral-ports requires a loopback-only profile"
    );
    ensure!(
        !client_listener_conflict(config),
        "local.socks5.listen and local.http_connect.listen overlap on TCP"
    );
    let local = &mut config.local;
    local.socks5.listen.set_port(0);
    if let Some(addr) = local
        .http_connect
        .as_mut()
        .filter(|h| h.enabled)
        .and_then(|h| h.listen.as_mut())
    {
        addr.set_port(0);
    }
    if let Some(addr) = local
        .dns
        .as_mut()
        .filter(|d| d.enabled)
        .and_then(|d| d.listen.as_mut())
    {
        addr.set_port(0);
    }
    Ok(())
}

pub(super) fn check_server_listeners(config: &ServerConfig) -> Result<()> {
    // Fixed H3 listens on UDP only. H2 and dual servers also bind TCP.
    let metrics = config.metrics.as_ref().filter(|metrics| metrics.enabled);
    ensure!(
        config.advanced.quiche_h3
            || !metrics.is_some_and(|m| tcp_listeners_overlap(config.listen, m.listen)),
        "server listen and metrics.listen overlap on TCP"
    );
    Ok(())
}

fn tcp_listeners_overlap(a: SocketAddr, b: SocketAddr) -> bool {
    a.port() != 0
        && a.port() == b.port()
        && a.is_ipv4() == b.is_ipv4()
        && (a == b || a.ip().is_unspecified() || b.ip().is_unspecified())
}

pub(super) fn read_private_yaml(path: &Path, require_private: bool) -> Result<String> {
    if super::config_permission_warning(path)
        .map_err(|_| anyhow!("cannot inspect configuration file permissions"))?
        .is_some()
    {
        ensure!(
            !require_private,
            "configuration is accessible by group/other users; restrict permissions with chmod 600"
        );
        writeln!(
            std::io::stderr(),
            "warning: configuration is accessible by group/other users; consider chmod 600"
        )?;
    }
    fs::read_to_string(path).map_err(|_| anyhow!("cannot read configuration file"))
}

fn require_compiled_h3(required: bool) -> Result<()> {
    ensure!(
        !required || cfg!(feature = "experimental-h3"),
        "configured route requires H3 (compiled direct transports: {BUILD_TRANSPORTS})"
    );
    Ok(())
}

fn h2_route(protected: bool, fronted: bool) -> &'static str {
    if protected {
        "origin-protected H2 intermediary (pinned inner TLS)"
    } else if fronted {
        "legacy H2 intermediary (provider can read tunnel contents)"
    } else {
        "direct H2"
    }
}

pub(super) fn require_cli_support(config: &ClientConfig) -> Result<()> {
    ensure!(!config.advanced.experimental_tun, "advanced.experimental_tun requires an SDK host with packet I/O and is unavailable in the CLI");
    maverick_client::check_runtime_support(config)
}

pub(super) fn client_policy(config: &ClientConfig) -> Result<(&'static str, &'static str)> {
    let advanced = &config.advanced;
    let carrier = default_transport_kind(config);
    require_compiled_h3(carrier == TransportKind::H3)?;
    require_cli_support(config)?;
    let route = match carrier {
        TransportKind::H3 if advanced.auto_h3 => "direct automatic (new TCP connections prefer H3; H2 only after a pre-response network failure)",
        TransportKind::H3 => "direct H3",
        TransportKind::H2 => h2_route(advanced.end_to_end.is_some(), advanced.cdn_fronted_h2_enabled()),
        TransportKind::CloudflareWs => "legacy WebSocket intermediary (provider can read tunnel contents)",
    };
    let udp = match UdpRoute::configured(config) {
        UdpRoute::Unsupported => "policy omitted; UDP unsupported over WebSocket",
        UdpRoute::H2Legacy => "policy omitted; legacy H2 request/reply",
        UdpRoute::H3Native if advanced.udp_policy.is_none() => "policy omitted; native H3 only",
        UdpRoute::H3Native if advanced.udp_policy == Some(UdpPolicy::NativeRequired) => "native_required; native H3 only",
        UdpRoute::PreferNative =>
            "allow_reliable; prefer native H3; allow reliable H2 before sending data if H3 is unreachable before a reply or the authenticated peer lacks native UDP",
        UdpRoute::H3Native => "allow_reliable; fixed H3 uses native datagrams only",
        UdpRoute::H2Reliable => "allow_reliable; reliable H2 session",
    };
    Ok((route, udp))
}

pub(super) fn warn_if_all_disabled(config: &ServerConfig) {
    if !config.users.iter().any(|user| user.enabled) {
        // Losing this advisory must not block startup or a valid check.
        // Required reports still propagate their own write failures.
        let _ = writeln!(
            std::io::stderr(),
            "No enabled users remain. The server can still listen, but no user can authenticate."
        );
    }
}

// An H2 connection keeps one permit while the request needs another.
// Validation already requires three for protected H2, but allows one
// when a different carrier can authenticate on its own.
fn has_h2_capacity(config: &ServerConfig) -> bool {
    config.advanced.pre_auth_max_concurrent >= 2
}

pub(super) fn server_policy(config: &ServerConfig) -> Result<(&'static str, &'static str)> {
    let advanced = &config.advanced;
    require_compiled_h3(advanced.dual_h2_h3 || advanced.quiche_h3)?;
    Ok(if advanced.dual_h2_h3 && !has_h2_capacity(config) {
        (
            "direct dual H2/H3 (H2 needs advanced.pre_auth_max_concurrent >= 2)",
            "native over H3 only",
        )
    } else if advanced.dual_h2_h3 {
        (
            "direct dual H2/H3",
            "reliable over H2 or native over H3; client selects",
        )
    } else if advanced.quiche_h3 {
        ("direct H3", "native over H3")
    } else if advanced.cloudflare_ws_enabled() && !has_h2_capacity(config) {
        (
            "legacy WebSocket intermediary (provider can read tunnel contents)",
            "unsupported over WebSocket. H2 needs advanced.pre_auth_max_concurrent >= 2",
        )
    } else if advanced.cloudflare_ws_enabled() {
        (
            "H2 with legacy WebSocket intermediary support (provider can read tunnel contents)",
            "UDP unsupported over WebSocket; legacy request/reply over H2",
        )
    } else if advanced.cdn_fronted_h2_enabled() && !advanced.end_to_end {
        (
            h2_route(false, true),
            "legacy request/reply over H2 with an unprotected intermediary",
        )
    } else {
        (
            h2_route(advanced.end_to_end, advanced.cdn_fronted_h2_enabled()),
            "reliable over H2 (including legacy request/reply)",
        )
    })
}

/// Compare static policy only. Use the same instant and credential lookup as a new handshake.
pub(super) fn pair(
    client_path: &Path,
    server_path: &Path,
    at: Option<time::OffsetDateTime>,
) -> Result<()> {
    let client_yaml = read_private_yaml(client_path, false)
        .map_err(|_| anyhow!("cannot read client configuration"))?;
    let client = ClientConfig::from_yaml_str(&client_yaml).map_err(|_| {
        anyhow!("client configuration rejected (compiled direct transports: {BUILD_TRANSPORTS})")
    })?;
    let server_yaml = read_private_yaml(server_path, false)
        .map_err(|_| anyhow!("cannot read server configuration"))?;
    let server = ServerConfig::from_yaml_str(&server_yaml).map_err(|_| {
        anyhow!("server configuration rejected (compiled direct transports: {BUILD_TRANSPORTS})")
    })?;
    compare(&client, &server, at, true)
}

pub(super) fn compare(
    client: &ClientConfig,
    server: &ServerConfig,
    at: Option<time::OffsetDateTime>,
    describe: bool,
) -> Result<()> {
    use maverick_core::config::{
        parse_auth_epoch, select_client_credential_at_unix, ClientCredentialSelection,
    };
    use maverick_server::users::{CredentialState, UserStore};

    require_cli_support(client)?;
    check_client_endpoint(client)?;
    let kind = default_transport_kind(client);
    let server_h3 = server.advanced.quiche_h3 || server.advanced.dual_h2_h3;
    require_compiled_h3(kind == TransportKind::H3 || server_h3)?;
    let configured_h2 =
        (kind == TransportKind::H2 || client.advanced.auto_h3) && !server.advanced.quiche_h3;
    let h2 = configured_h2 && has_h2_capacity(server);
    let h3 = kind == TransportKind::H3 && server_h3;
    let ws = kind == TransportKind::CloudflareWs
        && server.advanced.cloudflare_ws_enabled()
        && !server.advanced.quiche_h3;
    let tcp = if ws { "WebSocket" } else { shared_http(h2, h3) };
    let udp_h2 = h2
        && matches!(
            UdpRoute::configured(client),
            UdpRoute::H2Legacy | UdpRoute::H2Reliable | UdpRoute::PreferNative
        );
    let udp = shared_http(udp_h2, h3);
    let dns_requested = client.local.dns.as_ref().is_some_and(|dns| dns.enabled);
    let dns_ok = !dns_requested || (h2 && server.dns.is_some());

    let protected = client.advanced.end_to_end.is_some();
    let protection_ok = protected == server.advanced.end_to_end;
    let path_ok = client.server.tunnel_path == server.maverick.tunnel_path;
    let epoch_ok = !client.auth.v2.enabled
        || client
            .auth
            .rotation
            .active_epoch
            .as_deref()
            .and_then(|epoch| parse_auth_epoch(epoch).ok())
            .is_some_and(|epoch| server.auth.v2.accepted_epochs.contains(&epoch));
    let auth_ok = client.auth.v2.enabled == server.auth.v2.enabled && epoch_ok;
    let client_binding = client.auth.channel_binding.enabled
        && (protected || !client.advanced.tls_terminating_fronting_enabled());
    let server_binding = server.auth.channel_binding.enabled
        && (server.advanced.end_to_end || !server.advanced.tls_terminating_fronting_enabled());
    let binding_ok = (!client_binding || server_binding)
        && (!(server.auth.channel_binding.require || server.advanced.end_to_end) || client_binding);

    let now = at.map_or_else(maverick_core::auth::current_unix, |t| t.unix_timestamp());
    let selected = select_client_credential_at_unix(&client.server, &client.auth.rotation, now)
        .map_err(|_| anyhow!("client credential selection failed"))?;
    let users = UserStore::new(&server.users)
        .map_err(|_| anyhow!("server credential configuration rejected"))?;
    // Only fixed labels and a verdict leave the credential comparison.
    let (credential_ok, credential, server_slot) = match users.lookup_secret(selected.id, now) {
        Some(found) => {
            let slot = match found.state {
                CredentialState::Active => "active",
                CredentialState::Previous => "previous",
            };
            if found.secret == selected.secret {
                (true, "match", slot)
            } else {
                (false, "secret mismatch", slot)
            }
        }
        None if users.get(selected.id).is_some_and(|user| !user.enabled) => {
            (false, "disabled user", "none")
        }
        None => (
            false,
            "no enabled credential in its acceptance window",
            "none",
        ),
    };

    if describe {
        let mut out = std::io::stdout().lock();
        let verdict = |ok| if ok { "match" } else { "mismatch" };
        writeln!(out, "shared TCP carriers: {tcp}")?;
        writeln!(out, "shared UDP carriers: {udp}")?;
        if configured_h2 && !h2 {
            let route = if client.advanced.auto_h3 {
                "H2 fallback"
            } else {
                "H2"
            };
            writeln!(
                out,
                "{route} unavailable. H2 needs advanced.pre_auth_max_concurrent >= 2."
            )?;
        }
        if dns_requested {
            writeln!(out, "configured DNS relay: {}", verdict(dns_ok))?;
        }
        writeln!(out, "origin protection: {}", verdict(protection_ok))?;
        writeln!(out, "tunnel path: {}", verdict(path_ok))?;
        writeln!(out, "authentication version/epoch: {}", verdict(auth_ok))?;
        writeln!(out, "TLS channel binding policy: {}", verdict(binding_ok))?;
        writeln!(
            out,
            "TLS key exchange policies: client={}, server={}",
            client.advanced.tls_key_exchange.as_str(),
            server.advanced.tls_key_exchange.as_str()
        )?;
        writeln!(out, "negotiated TLS group: unverified (offline)")?;
        if at.is_some() {
            let slot = match selected.selection {
                ClientCredentialSelection::Active => "active",
                ClientCredentialSelection::Next => "next",
            };
            writeln!(out, "client credential at supplied time: {slot}")?;
            writeln!(out, "server credential at supplied time: {server_slot}")?;
        }
        writeln!(out, "selected credential: {credential}")?;
        writeln!(out, "remote connection: unverified (offline)")?;
    }
    ensure!(
        (udp_h2 || h3 || ws)
            && dns_ok
            && protection_ok
            && path_ok
            && auth_ok
            && binding_ok
            && credential_ok,
        "configuration pair mismatch"
    );
    Ok(())
}

fn shared_http(h2: bool, h3: bool) -> &'static str {
    match (h2, h3) {
        (true, true) => "H2, H3",
        (true, false) => "H2",
        (false, true) => "H3",
        (false, false) => "none",
    }
}
