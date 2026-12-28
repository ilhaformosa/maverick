//! A secret-free policy link and a matching private credential file.
//! This versions the handoff only. The resulting YAML remains version 1.
use super::*;
use crate::{check_config, config_permission_warning, doctor::material, gen_config};
use anyhow::{bail, ensure};
use maverick_core::config::{EndToEndClientConfig, TlsFingerprintMode, TlsKeyExchange, UdpPolicy};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub(super) const PREFIX: &str = "maverick://profile/v2?";
const INVALID: &str = "invalid portable profile";
const MISMATCH: &str = "credential does not match this portable profile";

#[derive(Debug, Default, PartialEq, clap::Args)]
pub(crate) struct Files {
    /// Matching private file from the same v2 export. The client YAML uses version 1.
    #[arg(long)]
    pub(crate) credential_file: Option<PathBuf>,
    /// Local copy of the outer CA file named by digest in a portable profile.
    #[arg(long, requires = "credential_file")]
    ca_cert: Option<PathBuf>,
    /// Local copy of the protected origin CA file named by digest in a portable profile.
    #[arg(long, requires = "credential_file")]
    origin_ca: Option<PathBuf>,
}

fn digest(data: &[u8]) -> String {
    format!("sha256/{}", URL_SAFE_NO_PAD.encode(Sha256::digest(data)))
}

fn ca_digest(path: Option<&Path>) -> Result<Option<String>> {
    let bytes = material::certificates(path).map_err(|_| {
        anyhow::anyhow!("supply a readable CA file with public PEM certificates only")
    })?;
    Ok(bytes.as_deref().map(digest))
}

fn encode(config: &ClientConfig) -> Result<String> {
    let s = &config.server;
    let a = &config.advanced;
    let carrier = if a.auto_h3 {
        "auto"
    } else if a.quiche_h3 {
        "h3"
    } else if a.end_to_end.is_some() {
        "protected_h2"
    } else {
        "h2"
    };
    let policy = a
        .udp_policy
        .context("portable export requires an explicit UDP policy")?;
    let mut pairs = form_urlencoded::Serializer::for_suffix(PREFIX.to_owned(), PREFIX.len());
    // Reissuing a credential can leave all public settings identical.
    // Bind the companion to one export without exposing a secret-derived ID.
    pairs.append_pair("transfer", &crate::random_id());
    for (name, value) in [
        ("server", s.address.as_str()),
        ("name", &s.server_name),
        ("path", &s.tunnel_path),
        ("mode", mode_name(config.mode)),
        ("credential_id", &s.credential_id),
        ("carrier", carrier),
        ("udp", gen_config::policy_name(policy)),
        ("tls", tls_fingerprint_name(a.stealth.tls_fingerprint)),
        ("kex", a.tls_key_exchange.as_str()),
        (
            "binding",
            if config.auth.channel_binding.require {
                "required"
            } else {
                "optional"
            },
        ),
    ] {
        pairs.append_pair(name, value);
    }
    if let Some(pin) = &s.cert_pin {
        pairs.append_pair("cert_pin", pin);
    }
    if let Some(hash) = ca_digest(s.ca_cert.as_deref())? {
        pairs.append_pair("ca", &hash);
    }
    if let Some(origin) = &a.end_to_end {
        pairs.append_pair("origin_name", &origin.server_name);
        pairs.append_pair("origin_pin", &origin.cert_pin);
        if let Some(hash) = ca_digest(origin.ca_cert.as_deref())? {
            pairs.append_pair("origin_ca", &hash);
        }
    }
    Ok(pairs.finish())
}

struct Policy {
    endpoint: ProfileUri,
    carrier: &'static str,
    udp: UdpPolicy,
    fingerprint: TlsFingerprintMode,
    kex: TlsKeyExchange,
    require_binding: bool,
    origin: Option<EndToEndClientConfig>,
    ca: Option<String>,
    origin_ca: Option<String>,
}

impl Policy {
    fn parse(uri: &str) -> Result<Self> {
        ensure!(
            uri.len() <= PROFILE_URI_MAX_BYTES
                && !uri.contains('#')
                && !uri.chars().any(char::is_control),
            INVALID
        );
        let query = uri.strip_prefix(PREFIX).context(INVALID)?;
        let mut seen = HashSet::new();
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').context(INVALID)?;
            // Field names must be literal. Never accept an encoded alias,
            // local path, credential secret or experimental flag in a link.
            ensure!(
                matches!(
                    key,
                    "server"
                        | "transfer"
                        | "name"
                        | "path"
                        | "mode"
                        | "credential_id"
                        | "cert_pin"
                        | "carrier"
                        | "udp"
                        | "tls"
                        | "kex"
                        | "binding"
                        | "origin_name"
                        | "origin_pin"
                        | "ca"
                        | "origin_ca"
                ) && seen.insert(key)
                    && !value.is_empty()
                    && profile_uri_query_component_is_lossless(value),
                INVALID
            );
        }
        let endpoint = ProfileUri::from_checked_query(query)?;
        ensure!(endpoint.credential_id.is_some(), INVALID);
        let field = |name| required_profile_query(query, name);
        ensure!(
            URL_SAFE_NO_PAD.decode(field("transfer")?)?.len() == 9,
            INVALID
        );
        let carrier = match field("carrier")?.as_str() {
            "h2" => "h2",
            "h3" => "h3",
            "auto" => "auto",
            "protected_h2" => "protected_h2",
            _ => bail!(INVALID),
        };
        let udp = match field("udp")?.as_str() {
            "native_required" if matches!(carrier, "auto" | "h3") => UdpPolicy::NativeRequired,
            "allow_reliable" => UdpPolicy::AllowReliable,
            _ => bail!(INVALID),
        };
        let fingerprint = match field("tls")?.as_str() {
            "browser_mimic" => TlsFingerprintMode::BrowserMimic,
            "rustls_default" if matches!(carrier, "h2" | "protected_h2") => {
                TlsFingerprintMode::RustlsDefault
            }
            _ => bail!(INVALID),
        };
        let kex = match field("kex")?.as_str() {
            "require_hybrid" => TlsKeyExchange::RequireHybrid,
            "prefer_hybrid" => TlsKeyExchange::PreferHybrid,
            _ => bail!(INVALID),
        };
        let require_binding = match field("binding")?.as_str() {
            "required" => true,
            "optional" => false,
            _ => bail!(INVALID),
        };
        let origin = if carrier == "protected_h2" {
            let cert_pin = field("origin_pin")?;
            validate_profile_cert_pin(&cert_pin)?;
            Some(EndToEndClientConfig {
                server_name: field("origin_name")?,
                cert_pin,
                ca_cert: None,
            })
        } else {
            ensure!(
                !seen.iter().any(|field| field.starts_with("origin_")),
                INVALID
            );
            None
        };
        let ca = optional_profile_query(query, "ca")?;
        let origin_ca = optional_profile_query(query, "origin_ca")?;
        for hash in ca.iter().chain(&origin_ca) {
            validate_profile_cert_pin(hash)?;
        }
        Ok(Self {
            endpoint,
            carrier,
            udp,
            fingerprint,
            kex,
            require_binding,
            origin,
            ca,
            origin_ca,
        })
    }

    fn client(self, secret: SecretString, files: &Files) -> Result<ClientConfig> {
        let mut cfg = gen_config::starter(ClientServerConfig {
            address: self.endpoint.server,
            server_name: self.endpoint.server_name,
            tunnel_path: self.endpoint.tunnel_path,
            credential_id: self.endpoint.credential_id.context(INVALID)?,
            secret,
            ca_cert: files.ca_cert.clone(),
            cert_pin: self.endpoint.cert_pin,
        })?;
        cfg.mode = self.endpoint.mode;
        cfg.advanced.auto_h3 = self.carrier == "auto";
        cfg.advanced.quiche_h3 = self.carrier == "h3";
        cfg.advanced.udp_policy = Some(self.udp);
        cfg.advanced.tls_key_exchange = self.kex;
        cfg.advanced.stealth.tls_fingerprint = self.fingerprint;
        cfg.advanced.end_to_end = self.origin.map(|mut origin| {
            origin.ca_cert = files.origin_ca.clone();
            origin
        });
        cfg.auth.channel_binding.require = self.require_binding;
        check_config::require_cli_support(&cfg)?;
        cfg.validate().map_err(|_| {
            anyhow::anyhow!("portable profile incompatible with this build or policy")
        })?;
        Ok(cfg)
    }
}

pub(super) fn export(
    path: &Path,
    qr: bool,
    credential_file: Option<&Path>,
    relative_to_config: bool,
    use_starter_port: bool,
) -> Result<String> {
    let yaml = check_config::read_private_yaml(path, true)?;
    let mut config = ClientConfig::from_yaml_str(&yaml)
        .map_err(|_| anyhow::anyhow!("client configuration rejected. Run check-config locally"))?;
    check_config::require_cli_support(&config)?;
    check_config::check_client_endpoint(&config)?;
    if relative_to_config {
        config = config.with_ca_base(path.parent().context("missing client directory")?);
    }
    let uri = encode(&config)?;
    let policy = Policy::parse(&uri)
        .map_err(|_| anyhow::anyhow!("cannot encode portable starter profile within 16 KiB"))?;
    let local = Files {
        ca_cert: config.server.ca_cert.clone(),
        origin_ca: config
            .advanced
            .end_to_end
            .as_ref()
            .and_then(|o| o.ca_cert.clone()),
        ..Files::default()
    };
    ensure!(
        ca_digest(local.ca_cert.as_deref())? == policy.ca
            && ca_digest(local.origin_ca.as_deref())? == policy.origin_ca,
        "CA changed during export"
    );
    let restored = policy.client(config.server.secret.clone(), &local)?;
    // A v2 receiver constructs the starter listeners. Compare all remaining
    // fields before offering a port-only choice. Never change the source file.
    let change_port = config.local.socks5.listen.port() != 1080;
    if change_port {
        config.local.socks5.listen.set_port(1080);
    }
    let original = serde_json::to_value(&config)?;
    let decoded = serde_json::to_value(&restored)?;
    if original != decoded {
        // Report only a schema section. Values can disclose local policy or identity.
        let section = ["local", "server", "auth", "log", "advanced"]
            .into_iter()
            .find(|field| original[*field] != decoded[*field])
            .unwrap_or("client");
        bail!("portable export cannot preserve customized {section} settings. Use the original private YAML and any CA files");
    }
    ensure!(
        !change_port || use_starter_port,
        "portable v2 uses SOCKS5 port 1080. Deliver the original private YAML with its public CA files to keep the port setting, or explicitly allow only this change with --use-starter-port"
    );
    let output = if qr {
        render_profile_qr(&uri)?
    } else {
        uri.clone()
    };
    if let Some(destination) = credential_file {
        let content = format!(
            "{}\n{}\n",
            digest(uri.as_bytes()),
            config.server.secret.expose_secret()
        );
        write_private_file(destination, content)?;
    }
    Ok(output)
}

pub(super) fn import(uri: &str, dry_run: bool, output: Option<&Path>, files: &Files) -> Result<()> {
    let policy = Policy::parse(uri).map_err(|_| anyhow::anyhow!(INVALID))?;
    if let Some(path) = output {
        check_destination(path)?;
    }
    let Some(path) = &files.credential_file else {
        ensure!(
            output.is_none(),
            "writing a portable profile requires --credential-file"
        );
        println!("portable profile v2: parsed, credential and runtime unverified");
        println!("carrier: {}", policy.carrier);
        println!("UDP: {}", gen_config::policy_name(policy.udp));
        println!("TLS key exchange: {}", policy.kex.as_str());
        println!("outer CA file required: {}", policy.ca.is_some());
        println!("origin CA file required: {}", policy.origin_ca.is_some());
        return Ok(());
    };
    let config =
        matched(uri, policy, path, files).map_err(|reason| anyhow::anyhow!(advice(reason)))?;
    let yaml = gen_config::client_yaml(&config)?;
    if let Some(output) = output.filter(|_| !dry_run) {
        write_private_file(output, yaml)?;
        let relative = [files.ca_cert.as_deref(), files.origin_ca.as_deref()]
            .into_iter()
            .flatten()
            .any(Path::is_relative);
        let guidance = if relative {
            "Relative CA paths still use the import working directory. Stage the complete profile there before moving it.\n"
        } else {
            ""
        };
        return crate::report_handoff(
            std::io::stdout().lock(),
            format_args!("portable profile v2: wrote private client configuration\n{guidance}remote connection: unverified (offline)"),
        );
    } else {
        let (route, udp) = check_config::client_policy(&config)?;
        println!("portable profile v2: matching file, offline configuration OK");
        println!("configured route: {route}");
        println!("UDP: {udp}");
    }
    println!("remote connection: unverified (offline)");
    Ok(())
}

fn advice(code: &str) -> &'static str {
    match code {
        "permission" => "credential file must be private (chmod 600)",
        "local_io" => "cannot read private credential or CA file",
        "pair" => MISMATCH,
        "server_ca_missing" | "server_ca_mismatch" => {
            "supply the matching outer CA with --ca-cert only when requested. Use public PEM certificates only"
        }
        "origin_ca_missing" | "origin_ca_mismatch" => {
            "supply the matching origin CA with --origin-ca only when requested. Use public PEM certificates only"
        }
        "endpoint" => "client endpoint or certificate name is invalid",
        "unsupported" => "portable profile incompatible with this build or policy",
        "save" => "cannot write a new private client",
        _ => INVALID,
    }
}

fn matched(
    uri: &str,
    policy: Policy,
    path: &Path,
    files: &Files,
) -> Result<ClientConfig, &'static str> {
    if config_permission_warning(path)
        .map_err(|_| "local_io")?
        .is_some()
    {
        return Err("permission");
    }
    let input = fs::read_to_string(path).map_err(|_| "local_io")?;
    let mut lines = input.lines();
    if lines.next() != Some(digest(uri.as_bytes()).as_str()) {
        return Err("pair");
    }
    let secret = SecretString::new(lines.next().ok_or("pair")?).map_err(|_| "pair")?;
    if lines.next().is_some() {
        return Err("pair");
    }
    for (path, hash, missing, mismatch) in [
        (
            &files.ca_cert,
            &policy.ca,
            "server_ca_missing",
            "server_ca_mismatch",
        ),
        (
            &files.origin_ca,
            &policy.origin_ca,
            "origin_ca_missing",
            "origin_ca_mismatch",
        ),
    ] {
        if hash.is_some() && path.is_none() {
            return Err(missing);
        }
        // An older sender could hash arbitrary bytes. Check the same bytes
        // for both certificate-only contents and exact agreement with the link.
        let bytes = material::certificates(path.as_deref()).map_err(|reason| match reason {
            "local_io" => reason,
            _ => mismatch,
        })?;
        if bytes.as_deref().map(digest) != *hash {
            return Err(mismatch);
        }
    }
    let client = policy.client(secret, files).map_err(|_| "unsupported")?;
    check_config::check_client_endpoint(&client).map_err(|_| "endpoint")?;
    Ok(client)
}

/// Pair a link for a private review without creating an intermediate YAML file.
pub(crate) fn for_review(files: &Files) -> Result<String, &'static str> {
    let input = read_profile_uri_from_stdin().map_err(|_| "link")?;
    let uri = normalize_profile_uri_payload(&input).map_err(|_| "link")?;
    let policy = Policy::parse(uri).map_err(|_| "link")?;
    let path = files.credential_file.as_deref().ok_or("pair")?;
    let config = matched(uri, policy, path, files)?;
    gen_config::client_yaml(&config).map_err(|_| "unsupported")
}

pub(super) fn structured(dry_run: bool, output: Option<&Path>, files: &Files) -> Result<()> {
    use serde_json::json;
    let mut report = json!({
        "interface":1, "version":env!("CARGO_PKG_VERSION"), "remote":"unverified",
        "written":false, "paired":false,
    });
    let result = (|| -> Result<(), &'static str> {
        let input = read_profile_uri_from_stdin().map_err(|_| "link")?;
        let uri = normalize_profile_uri_payload(&input).map_err(|_| "link")?;
        let policy = Policy::parse(uri).map_err(|_| "link")?;
        report["outer_ca"] = json!(policy.ca.is_some());
        report["origin_ca"] = json!(policy.origin_ca.is_some());
        let Some(path) = files.credential_file.as_deref() else {
            return if output.is_some() {
                Err("pair")
            } else {
                Ok(())
            };
        };
        let config = matched(uri, policy, path, files)?;
        let yaml = gen_config::client_yaml(&config).map_err(|_| "unsupported")?;
        report["paired"] = json!(true);
        if let Some(output) = output {
            check_destination(output).map_err(|_| "save")?;
            if !dry_run {
                write_private_file(output, yaml).map_err(|_| "save")?;
                report["written"] = json!(true);
            }
        }
        Ok(())
    })();
    report["ok"] = json!(result.is_ok());
    if let Err(code) = result {
        report["reason"] = json!(code);
    }
    crate::report_handoff(std::io::stdout().lock(), report)?;
    result.map_err(|code| anyhow::anyhow!(advice(code)))
}
