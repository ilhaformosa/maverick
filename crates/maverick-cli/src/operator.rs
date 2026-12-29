//! Offline workflows use the same permission, parser, TLS and credential
//! checks as the client and server. Keep paths and raw parser errors local.
use crate::{
    check_config,
    doctor::{self, material},
    write_private_file,
};
use anyhow::{anyhow, ensure, Context, Result};
use maverick_core::{config::EndToEndClientConfig, ClientConfig, ServerConfig};
use rustls::pki_types::UnixTime;
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
use time::OffsetDateTime;

pub(crate) mod inspect;
mod prepare;
mod rotate;
pub(super) use prepare::{Prepare, PrepareUser};
pub(super) use rotate::Rotate;

#[derive(Debug, clap::Args)]
pub(super) struct Check {
    /// Server YAML. Use the same working directory as the service for its file references.
    #[arg(short, long)]
    config: PathBuf,
    /// Repeat for each handoff. Each client's CA paths use its own directory.
    #[arg(long)]
    client: Vec<PathBuf>,
    /// Check certificates and credentials at an RFC3339 instant.
    #[arg(long, value_name = "RFC3339")]
    at: Option<String>,
}

impl Check {
    pub(super) fn run(self) -> Result<()> {
        let at = crate::check_time(self.at.as_deref())?.unwrap_or_else(OffsetDateTime::now_utc);
        let (_, server) = read_server(&self.config)?;
        preflight(&server, at)?;
        let mut out = std::io::stdout();
        match self.client.as_slice() {
            [] => {
                ensure!(
                    cfg!(feature = "browser-tls"),
                    "standalone date checks require the full CLI or supply a matching client"
                );
                writeln!(
                    out,
                    "Client identity, trust and credential pairing unverified without --client."
                )?;
            }
            [path] => pair(&server, &read_client(path)?.1, at)?,
            paths => {
                let leaf = leaf_pin(&server.tls.cert_path).ok();
                let mut failed = 0;
                for (index, path) in paths.iter().enumerate() {
                    let number = index + 1;
                    writeln!(out, "Checking handoff {number} of {}.", paths.len())?;
                    let result = read_client(path).and_then(|(_, client)| {
                        renewal_impact(&client, leaf.as_deref())?;
                        pair(&server, &client, at)
                    });
                    match result {
                        Ok(()) => writeln!(out, "Handoff {number} passed offline.")?,
                        // Client and certificate read errors are already
                        // mapped to fixed descriptions. A report write
                        // failure must stop the entire batch.
                        Err(reason) if reason.is::<std::io::Error>() => return Err(reason),
                        Err(reason) => {
                            failed += 1;
                            writeln!(out, "Handoff {number} failed: {reason}")?;
                        }
                    }
                }
                ensure!(
                    failed == 0,
                    "{failed} of {} supplied handoffs failed offline",
                    paths.len()
                );
            }
        }
        writeln!(out, "Server preflight passed offline. Port availability, reachability and live negotiation remain unverified.")?;
        Ok(())
    }
}

// A credential or issuer error can stop pair verification before the pin
// is checked. Report the file comparison independently of that verdict.
fn renewal_impact(client: &ClientConfig, leaf: Option<&str>) -> std::io::Result<()> {
    let mut out = std::io::stdout();
    let (peer, pin, custom) = if let Some(inner) = &client.advanced.end_to_end {
        (
            "Protected origin",
            Some(inner.cert_pin.as_str()),
            inner.ca_cert.is_some(),
        )
    } else if client.advanced.tls_terminating_fronting_enabled()
        || client.advanced.cloudflare_ws_enabled()
    {
        writeln!(
            out,
            "Review the intermediary certificate separately. Its leaf is unverified."
        )?;
        return Ok(());
    } else {
        (
            "Direct server",
            client.server.cert_pin.as_deref(),
            client.server.ca_cert.is_some(),
        )
    };
    let impact = match (pin, leaf) {
        (None, _) => "no pin configured",
        (_, None) => "unverified",
        (Some(old), Some(new)) if old == new => "matches",
        _ => "differs. Verify the new identity and reissue this handoff",
    };
    writeln!(
        out,
        "{peer} leaf pin: {impact}. Custom CA configured: {custom}."
    )
}

fn read_server(path: &Path) -> Result<(String, ServerConfig)> {
    ensure!(
        path.is_file(),
        "server configuration must be a regular file"
    );
    let yaml = check_config::read_private_yaml(path, true)?;
    let server = ServerConfig::from_yaml_str(&yaml)
        .map_err(|_| anyhow!("server configuration rejected. Check version, users and policy"))?;
    Ok((yaml, server))
}

// Check the stored values directly, independent of enabled state, ID and
// acceptance time. Server rotation.next is a reminder without secret material.
fn retained_slots(
    server: &ServerConfig,
    secret: &maverick_core::SecretString,
) -> std::collections::BTreeSet<&'static str> {
    let mut slots = std::collections::BTreeSet::new();
    for user in &server.users {
        if &user.secret == secret {
            slots.insert(if user.enabled {
                "enabled current"
            } else {
                "disabled current"
            });
        }
        if user
            .rotation
            .as_ref()
            .is_some_and(|schedule| schedule.previous.iter().any(|key| &key.secret == secret))
        {
            slots.insert(if user.enabled {
                "enabled previous"
            } else {
                "disabled previous"
            });
        }
    }
    slots
}

#[derive(Debug, clap::Args)]
pub(super) struct Retirement {
    /// Candidate server YAML, including disabled accounts and all previous key windows.
    #[arg(long)]
    server: PathBuf,
    /// Old private client YAML. Both current and scheduled secrets are checked.
    #[arg(long, required_unless_present = "previous_server", conflicts_with_all = ["previous_server", "removed_user"])]
    client: Option<PathBuf>,
    /// Original private server YAML if the client file was lost.
    #[arg(long, requires = "removed_user")]
    previous_server: Option<PathBuf>,
    /// Expected removed entry in the original users list, counting from 1.
    #[arg(long, requires = "previous_server", value_name = "N")]
    removed_user: Option<std::num::NonZeroUsize>,
}

impl Retirement {
    pub(super) fn run(self) -> Result<()> {
        let (_, server) = read_server(&self.server)?;
        if let Some(client) = self.client {
            return check_retired(&server, &client);
        }
        let (_, mut prior) =
            read_server(&self.previous_server.context("supply --previous-server")?)?;
        let position = self.removed_user.context("supply --removed-user")?.get();
        ensure!(
            position <= prior.users.len(),
            "user position outside the original users list"
        );
        let removed = prior.users.remove(position - 1);
        ensure!(
            same_server(&server, &prior)?,
            "expected only the selected user to be removed. Check other accounts, limits and service settings"
        );
        ensure!(
            retained_slots(&server, &removed.secret).is_empty()
                && removed
                    .rotation
                    .iter()
                    .flat_map(|r| &r.previous)
                    .all(|key| retained_slots(&server, &key.secret).is_empty()),
            "a removed credential remains in another account. Review shared access"
        );
        let ids = credential_ids(&removed).collect::<std::collections::BTreeSet<_>>();
        ensure!(
            !server
                .users
                .iter()
                .flat_map(credential_ids)
                .any(|id| ids.contains(id)),
            "a removed or scheduled identifier remains in another account"
        );
        let mut out = std::io::stdout().lock();
        writeln!(out, "User entry {position} absent from the candidate. Other parsed service settings and accounts unchanged.")?;
        if !server.users.iter().any(|user| user.enabled) {
            writeln!(out, "No enabled users remain. Keep the service stopped until fresh access has been prepared and checked.")?;
        }
        writeln!(out, "Only the supplied server records were checked. Client-only secrets and running access remain unverified.")?;
        Ok(())
    }
}

fn credential_ids(user: &maverick_core::config::UserConfig) -> impl Iterator<Item = &str> {
    std::iter::once(user.id.as_str())
        .chain(
            user.rotation
                .iter()
                .flat_map(|r| &r.previous)
                .map(|key| key.id.as_str()),
        )
        .chain(
            user.rotation
                .iter()
                .flat_map(|r| &r.next)
                .map(|key| key.id.as_str()),
        )
}

fn check_retired(server: &ServerConfig, client_path: &Path) -> Result<()> {
    let (_, client) =
        doctor::read(client_path).map_err(|reason| anyhow!("old client rejected ({reason})"))?;
    let mut present = false;
    for (label, secret) in [
        ("current", Some(&client.server.secret)),
        (
            "scheduled",
            client.auth.rotation.next.as_ref().map(|next| &next.secret),
        ),
    ] {
        let Some(secret) = secret else { continue };
        for slot in retained_slots(server, secret) {
            writeln!(
                std::io::stderr(),
                "Retained {label} client secret in {slot} server slot"
            )?;
            present = true;
        }
    }
    ensure!(
        !present,
        "old client credential material remains in a configured server credential slot"
    );
    writeln!(std::io::stdout(), "Old client secrets absent from the configured server credential slots. Running access unverified.")?;
    Ok(())
}

// Serialization redacts active and previous secrets. Compare them directly
// after matching the rest of the parsed configuration, including list sizes.
fn same_server(actual: &ServerConfig, expected: &ServerConfig) -> Result<bool> {
    Ok(
        serde_json::to_value(actual)? == serde_json::to_value(expected)?
            && actual.users.iter().zip(&expected.users).all(|(a, b)| {
                a.secret == b.secret
                    && a.rotation
                        .iter()
                        .flat_map(|r| &r.previous)
                        .zip(b.rotation.iter().flat_map(|r| &r.previous))
                        .all(|(x, y)| x.secret == y.secret)
            }),
    )
}

// Edit a versioned document so that omitted fields and stored secrets
// survive. The typed comparison also checks every previous key.
fn editable(yaml: &str) -> Result<Value> {
    let data =
        material::document(yaml).map_err(|_| anyhow!("cannot preserve this YAML document"))?;
    ensure!(data["version"] == 1, "prepare requires version 1 YAML");
    Ok(data)
}

fn render_server(document: &Value, expected: &ServerConfig) -> Result<String> {
    let yaml = serde_json::to_string_pretty(document)?;
    let parsed = ServerConfig::from_yaml_str(&yaml)
        .map_err(|_| anyhow!("replacement server configuration rejected"))?;
    ensure!(
        same_server(&parsed, expected)?,
        "preparation would change unrelated server settings"
    );
    Ok(yaml)
}

fn read_client(path: &Path) -> Result<(String, ClientConfig)> {
    let (yaml, client) =
        doctor::read(path).map_err(|reason| anyhow!("client check failed ({reason})"))?;
    writeln!(
        std::io::stdout(),
        "Relative client CA paths use the handoff directory. Start the CLI client there."
    )?;
    let base = path.parent().context("missing client directory")?;
    Ok((yaml, client.with_ca_base(base)))
}

fn unix(at: OffsetDateTime) -> Result<UnixTime> {
    let timestamp =
        u64::try_from(at.unix_timestamp()).context("choose a time at or after the Unix epoch")?;
    Ok(UnixTime::since_unix_epoch(Duration::from_secs(timestamp)))
}

fn preflight(server: &ServerConfig, at: OffsetDateTime) -> Result<()> {
    let mut out = std::io::stdout();
    use maverick_server::fallback::FallbackHandler;
    writeln!(
        out,
        "Run from the service working directory. Relative server paths start here."
    )?;
    let (route, udp) = check_config::server_policy(server)?;
    check_config::check_server_listeners(server)?;
    let checked = OffsetDateTime::from_unix_timestamp(at.unix_timestamp())?
        .format(&time::format_description::well_known::Rfc3339)?;
    writeln!(
        out,
        "Server preflight at {checked}. Configured route: {route}. UDP: {udp}"
    )?;
    writeln!(
        out,
        "No configured TCP overlap. Port availability is unverified."
    )?;
    let tls = &server.tls;
    ensure!(
        tls.cert_path.is_file() && tls.key_path.is_file(),
        "server TLS files must be readable regular files"
    );
    ensure!(
        crate::config_permission_warning(&tls.key_path)
            .map_err(|_| anyhow!("cannot inspect private key access"))?
            .is_none(),
        "restrict TLS private key permissions to the service account"
    );
    maverick_server::check_tls_material(server)?;
    writeln!(out, "TLS chain and key match.")?;
    let instant = unix(at)?;
    #[cfg(feature = "browser-tls")]
    {
        let remaining = maverick_client::h2_transport::staged_certificate_lifetime(&tls.cert_path,instant)
            .map_err(|_|anyhow!("check certificate dates. A certificate is expired, not yet valid or unreadable at the checked instant"))?;
        writeln!(
            out,
            "Earliest expiry in the offered chain: {} whole days and {} hours remaining.",
            remaining / 86400,
            remaining % 86400 / 3600
        )?;
        if remaining <= 30 * 86400 {
            writeln!(
                out,
                "Warning: an offered certificate expires within 30 days. Prepare its renewal."
            )?;
        }
    }
    #[cfg(not(feature = "browser-tls"))]
    {
        let _ = instant;
        writeln!(out, "Standalone certificate dates unverified in this build. Use the full CLI or supply a matching client for chain verification.")?;
    }
    let handler = FallbackHandler::from_config(&server.fallback);
    tokio::runtime::Builder::new_current_thread()
        .build()?
        .block_on(handler.check_offline())
        .map_err(|_| {
            anyhow!("check fallback index access, content and size or HTTP upstream syntax")
        })?;
    match handler {
        FallbackHandler::Static(_) => writeln!(out, "Fallback index readable.")?,
        FallbackHandler::ReverseProxy(_) => writeln!(
            out,
            "Fallback upstream syntax accepted. No upstream connection attempted."
        )?,
    }
    let e = server.advanced.egress;
    writeln!(out, "Declared target exceptions: loopback={} private={} link_local={} multicast={} unspecified={}",
        e.allow_loopback,e.allow_private,e.allow_link_local,e.allow_multicast,e.allow_unspecified)?;
    if e != Default::default() {
        writeln!(
            out,
            "Warning: review the enabled target exceptions before deployment."
        )?;
    }
    credential_status(server, at)
}

fn credential_status(server: &ServerConfig, at: OffsetDateTime) -> Result<()> {
    let mut out = std::io::stdout();
    let users = maverick_server::users::UserStore::new(&server.users)
        .map_err(|_| anyhow!("server credential schedule rejected"))?;
    let mut enabled = 0;
    let mut active = 0;
    let mut future = 0;
    let mut expired = 0;
    let mut empty = 0;
    let mut scheduled = 0;
    let mut due = 0;
    for user in server.users.iter().filter(|user| user.enabled) {
        enabled += 1;
        if let Some(rotation) = &user.rotation {
            if let Some(next) = &rotation.next {
                if crate::parse_rotation_timestamp(&next.not_before)?.unix_timestamp()
                    <= at.unix_timestamp()
                {
                    due += 1;
                } else {
                    scheduled += 1;
                }
            }
            for previous in &rotation.previous {
                let start = crate::parse_rotation_timestamp(&previous.not_before)?.unix_timestamp();
                let end = crate::parse_rotation_timestamp(&previous.not_after)?.unix_timestamp();
                if start == end {
                    empty += 1;
                } else if users
                    .lookup_secret(&previous.id, at.unix_timestamp())
                    .is_some()
                {
                    active += 1;
                } else if start > at.unix_timestamp() {
                    future += 1;
                } else {
                    expired += 1;
                }
            }
        }
    }
    ensure!(
        enabled > 0,
        "no enabled users. Keep the service stopped until access is intended"
    );
    writeln!(
        out,
        "Enabled active users: {enabled}. Disabled: {}.",
        server.users.len() - enabled
    )?;
    writeln!(out, "Previous credentials of enabled users: accepted={active} future={future} expired={expired}.")?;
    writeln!(
        out,
        "Staged next credentials: scheduled={scheduled} due={due}. Neither state grants access."
    )?;
    if empty > 0 {
        writeln!(
            out,
            "Warning: previous credentials with no valid login second: {empty}."
        )?;
    }
    if active + future + expired + empty > 0 {
        writeln!(out, "Previous keys apply to new logins from the start second up to the exclusive end. Close existing sessions separately.")?;
    }
    if expired > 0 {
        writeln!(
            out,
            "Review expired entries and keep a protected recovery copy before retirement."
        )?;
    }
    Ok(())
}

fn pair(server: &ServerConfig, client: &ClientConfig, at: OffsetDateTime) -> Result<()> {
    let mut out = std::io::stdout();
    let s = &client.server;
    ensure!(
        !check_config::client_listener_conflict(client),
        "client TCP listeners overlap"
    );
    for path in [
        s.ca_cert.as_deref(),
        client
            .advanced
            .end_to_end
            .as_ref()
            .and_then(|o| o.ca_cert.as_deref()),
    ] {
        material::certificates(path)
            .map_err(|_| anyhow!("check client CA file access and certificate-only contents"))?;
    }
    if let Some(next) = &client.auth.rotation.next {
        let state = if !client.auth.rotation.auto_switch {
            "automatic switch disabled"
        } else if crate::parse_rotation_timestamp(&next.not_before)?.unix_timestamp()
            > at.unix_timestamp()
        {
            "scheduled"
        } else {
            "selected for new logins"
        };
        writeln!(out, "Client next credential: {state}.")?;
    }
    check_config::compare(client, server, Some(at), true)?;
    if client.advanced.allow_non_loopback_listeners {
        writeln!(out, "Warning: operator-only listener policy. This client permits non-loopback listeners. Doctor and Maverick Menu will reject this handoff.")?;
    } else {
        writeln!(out, "Client listener policy: loopback only. Check the delivered files with doctor before starting.")?;
    }
    if client.advanced.auto_h3 && !server.advanced.dual_h2_h3 {
        writeln!(
            out,
            "Warning: only part of the automatic client policy is available on this server."
        )?;
    }
    let chain = &server.tls.cert_path;
    let direct;
    let identity = if let Some(inner) = &client.advanced.end_to_end {
        writeln!(
            out,
            "Checking protected origin only. Outer intermediary TLS remains unverified."
        )?;
        inner
    } else if client.advanced.tls_terminating_fronting_enabled()
        || client.advanced.cloudflare_ws_enabled()
    {
        ensure!(
            cfg!(feature = "browser-tls"),
            "use the full CLI to verify server dates behind this intermediary"
        );
        writeln!(out, "Intermediary terminates TLS. Its public identity cannot be verified from origin files.")?;
        return Ok(());
    } else {
        if s.address
            .rsplit_once(':')
            .and_then(|(_, p)| p.parse::<u16>().ok())
            != Some(server.listen.port())
        {
            writeln!(out, "Warning: the client and service ports differ. Confirm the intended forwarding arrangement.")?;
        }
        // When the existing client has no pin, use the offered leaf only
        // inside this check. Normal chain and name verification still apply.
        let pin = match &s.cert_pin {
            Some(pin) => pin.clone(),
            None => leaf_pin(chain)?,
        };
        direct = EndToEndClientConfig {
            server_name: s.server_name.clone(),
            ca_cert: s.ca_cert.clone(),
            cert_pin: pin,
        };
        writeln!(out, "Direct identity check uses the supplied CA or built-in WebPKI roots. Configured leaf pin: {}.",s.cert_pin.is_some())?;
        &direct
    };
    if client.advanced.end_to_end.is_some() || s.cert_pin.is_some() {
        writeln!(out, "A different leaf requires reissuing this pin even if the certificate name stays the same. Verify the replacement independently.")?;
    }
    maverick_client::h2_transport::check_staged_origin_chain(identity, chain, Some(unix(at)?))?;
    writeln!(out, "Staged certificate chain and name accepted at the checked instant. Runtime trust sources can differ.")?;
    Ok(())
}

fn leaf_pin(path: &Path) -> Result<String> {
    let bytes = material::certificates(Some(path))
        .ok()
        .flatten()
        .context("expected a certificate-only public chain")?;
    crate::cert_pin_from_pem(&bytes).map_err(|_| anyhow!("cannot read the public leaf"))
}

fn ensure_outside_public(server: &ServerConfig, output: &Path) -> Result<()> {
    if let maverick_core::config::FallbackConfig::Static { static_dir, .. } = &server.fallback {
        let parent = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let public = static_dir
            .canonicalize()
            .map_err(|_| anyhow!("cannot inspect public content directory"))?;
        for path in [parent, &server.tls.key_path] {
            let private = path
                .canonicalize()
                .map_err(|_| anyhow!("check private key and output parent"))?;
            ensure!(
                !private.starts_with(&public),
                "keep private files outside the public fallback directory"
            );
        }
    }
    Ok(())
}

fn create_output(output: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(output)
        .map_err(|_| anyhow!("choose a new output directory under a writable private parent"))
}

fn write(output: &Path, name: &str, contents: &str) -> Result<()> {
    write_private_file(output.join(name), contents)
        .map_err(|_| anyhow!("cannot write private output. Do not use partial files"))
}

fn handoff(output: &Path, yaml: &str, client: &ClientConfig) -> Result<()> {
    let ca = material::certificates(client.server.ca_cert.as_deref())
        .map_err(|_| anyhow!("check the server CA file"))?;
    let origin = material::certificates(
        client
            .advanced
            .end_to_end
            .as_ref()
            .and_then(|o| o.ca_cert.as_deref()),
    )
    .map_err(|_| anyhow!("check the origin CA file"))?;
    // Request a complete round trip even without a CA. The renderer
    // checks the active and scheduled secrets separately from settings.
    material::stage(
        material::Stage::File(&output.join("client")),
        yaml,
        client,
        ca.as_deref(),
        origin.as_deref(),
        true,
    )
    .map_err(|e| anyhow!("cannot stage the client ({e}). Do not use partial files"))
}

pub(super) fn save_summary(path: &Path, counters: &str) -> Result<()> {
    let values: Value = serde_json::from_str(counters).context("cannot read server counters")?;
    ensure!(
        values
            .as_object()
            .is_some_and(|m| m.values().all(Value::is_u64)),
        "expected numeric counters"
    );
    let report = json!({"schema":1,"version":env!("CARGO_PKG_VERSION"),"scope":"server_shutdown","counters":values});
    write_private_file(path, serde_json::to_vec_pretty(&report)?)
        .map_err(|_| anyhow!("cannot save server summary. Choose a new private file"))
}
