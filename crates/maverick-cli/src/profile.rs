//! Profile URI interface. The v1 grammar and output stay compatible.
use super::{
    mode_name, parse_mode, read_client_config, tls_fingerprint_name, write_private_file,
    yaml_double_quoted,
};
use anyhow::{Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use clap::Subcommand;
use maverick_core::config::{
    ClientAdvancedConfig, ClientServerConfig, LocalConfig, LogConfig, Socks5Config,
};
use maverick_core::{ClientConfig, Mode, SecretString};
use qrcode::{render::unicode, QrCode};
use std::fs;
use std::io::Read;
#[cfg(unix)]
use std::io::Write;
use std::path::{Path, PathBuf};
#[cfg(any(unix, target_os = "windows"))]
use std::process::Command;

pub(super) mod portable;

#[derive(Debug, Subcommand)]
pub(super) enum ConfigUriCommand {
    /// Export a private client link. Use --portable for a generated starter.
    Export {
        /// Source client YAML. Keep the original for advanced settings.
        #[arg(long)]
        client: PathBuf,
        /// Include the plaintext secret in a legacy v1 link. Keep it confidential.
        #[arg(long)]
        include_secret: bool,
        /// Render a text QR code without the secret. Decode locally.
        #[arg(long)]
        qr: bool,
        /// Preserve starter settings in a secret-free v2 link. Preview only without --credential-file.
        #[arg(long, conflicts_with = "include_secret")]
        portable: bool,
        /// With --portable, read server and origin CA files beside the client YAML.
        #[arg(long, requires = "portable")]
        relative_to_config: bool,
        /// Allow only the SOCKS5 port to change to 1080 on import.
        /// Requires --portable and an exporter that supports this flag.
        /// The link remains v2. Older exporters must use the original private YAML for custom ports.
        #[arg(long, requires = "portable")]
        use_starter_port: bool,
        /// Write the matching plaintext credential. Transfer separately through a private channel.
        #[arg(long, requires = "portable", value_name = "NEW_FILE")]
        credential_file: Option<PathBuf>,
        /// Save the link or text QR in a new owner-only file instead of printing.
        #[arg(long, value_name = "NEW_FILE")]
        output: Option<PathBuf>,
    },
    /// Import a canonical maverick://profile/v1?... or portable v2 link. Use --uri - for stdin.
    Import {
        /// Read one profile link. Use - for standard input to avoid shell history.
        #[arg(
            long,
            required_unless_present = "clipboard",
            conflicts_with = "clipboard"
        )]
        uri: Option<String>,
        /// Read the clipboard and try to clear it after a successful file write.
        #[arg(long)]
        clipboard: bool,
        /// Preview without writing or clearing the clipboard. With --output, validate the intended import.
        #[arg(long)]
        dry_run: bool,
        /// Destination for the private client YAML. Omit for a preview.
        #[arg(long)]
        output: Option<PathBuf>,
        /// Read a portable v2 link on stdin (--uri -). Return only check categories.
        #[arg(long, conflicts_with = "clipboard")]
        json: bool,
        #[command(flatten)]
        files: portable::Files,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ProfileUri {
    server: String,
    server_name: String,
    tunnel_path: String,
    mode: Mode,
    credential_id: Option<String>,
    secret: Option<SecretString>,
    cert_pin: Option<String>,
    experimental_h3: bool,
    experimental_ech: bool,
    experimental_tun: bool,
}

const INVALID_PROFILE_URI_QUERY: &str = "invalid profile URI query";
const INVALID_PROFILE_URI: &str = "invalid profile URI";
const PROFILE_V1_FORMAT_HINT: &str = "expected profile URI version 1 (maverick://profile/v1?...). Re-export the original client YAML with Maverick 1.2.6.";
const PROFILE_URI_MAX_BYTES: usize = 16 * 1024;

fn export_config_uri(path: &Path, include_secret: bool, qr: bool) -> Result<String> {
    validate_qr_export(include_secret, qr)?;
    let cfg = read_client_config(&path.to_path_buf())?;
    // URI v1 supplies local defaults, but must not silently lose the remote
    // connection's carrier, authentication or trust requirements.
    let rotation = &cfg.auth.rotation;
    for (unsupported, field) in [
        (
            !cfg.advanced.tls_key_exchange.is_preferred(),
            "advanced.tls_key_exchange",
        ),
        (cfg.advanced.end_to_end.is_some(), "advanced.end_to_end"),
        (cfg.advanced.quiche_h3, "advanced.quiche_h3"),
        (cfg.advanced.auto_h3, "advanced.auto_h3"),
        (cfg.advanced.udp_policy.is_some(), "advanced.udp_policy"),
        (cfg.server.ca_cert.is_some(), "server.ca_cert"),
        (
            !cfg.auth.channel_binding.enabled || cfg.auth.channel_binding.require,
            "auth.channel_binding",
        ),
        (cfg.auth.v2.enabled || cfg.auth.v2.require, "auth.v2"),
        (
            rotation.active_epoch.is_some()
                || rotation.next_credential_id.is_some()
                || rotation.auto_switch
                || rotation.next.is_some(),
            "auth.rotation",
        ),
        (
            cfg.advanced.tls_terminating_fronting_enabled(),
            "advanced.stealth.cdn_fronting",
        ),
        (
            cfg.advanced.stealth.tls_fingerprint
                != ClientAdvancedConfig::default().stealth.tls_fingerprint,
            "advanced.stealth.tls_fingerprint",
        ),
    ] {
        anyhow::ensure!(
            !unsupported,
            "profile URI v1 cannot represent {field}; use the YAML configuration"
        );
    }
    let defaults = ClientAdvancedConfig {
        experimental_h3: cfg.advanced.experimental_h3,
        experimental_ech: cfg.advanced.experimental_ech,
        experimental_tun: cfg.advanced.experimental_tun,
        ..ClientAdvancedConfig::default()
    };
    anyhow::ensure!(
        serde_json::to_value(&defaults)? == serde_json::to_value(&cfg.advanced)?,
        "profile URI v1 cannot preserve customized advanced settings. Use private YAML"
    );
    super::check_config::check_client_endpoint(&cfg)?;
    let profile = ProfileUri {
        server: cfg.server.address,
        server_name: cfg.server.server_name,
        tunnel_path: cfg.server.tunnel_path,
        mode: cfg.mode,
        credential_id: Some(cfg.server.credential_id),
        secret: include_secret.then_some(cfg.server.secret),
        cert_pin: cfg.server.cert_pin,
        experimental_h3: cfg.advanced.experimental_h3,
        experimental_ech: cfg.advanced.experimental_ech,
        experimental_tun: cfg.advanced.experimental_tun,
    };
    let uri = profile.to_uri();
    anyhow::ensure!(
        ProfileUri::parse(&uri).is_ok(),
        "profile URI v1 cannot represent these values in a link of at most 16 KiB. Use the YAML configuration."
    );
    let output = if qr { render_profile_qr(&uri)? } else { uri };
    if cfg.local.socks5.listen.to_string() != "127.0.0.1:1080"
        || cfg.local.dns.is_some()
        || cfg.local.http_connect.is_some()
        || serde_json::to_value(&cfg.log)? != serde_json::to_value(LogConfig::default())?
    {
        eprintln!("warning: profile URI v1 resets local listeners and logging to defaults. Use private YAML to keep them");
    }
    Ok(output)
}

fn validate_qr_export(include_secret: bool, qr: bool) -> Result<()> {
    if include_secret && qr {
        anyhow::bail!(
            "refusing to render a secret-bearing profile URI as QR; omit --include-secret for QR export"
        );
    }
    Ok(())
}

fn render_profile_qr(uri: &str) -> Result<String> {
    let code = QrCode::new(uri.as_bytes()).context("encode profile URI as QR")?;
    Ok(code
        .render::<unicode::Dense1x2>()
        .module_dimensions(1, 1)
        .build())
}

trait ClipboardReader {
    fn read_profile_uri(&self) -> Result<String>;

    fn clear_profile_uri(&self) -> Result<()> {
        Ok(())
    }
}

struct OsClipboardReader;

impl ClipboardReader for OsClipboardReader {
    fn read_profile_uri(&self) -> Result<String> {
        read_os_clipboard()
    }

    fn clear_profile_uri(&self) -> Result<()> {
        clear_os_clipboard()
    }
}

pub(super) fn run_config_uri_command(command: ConfigUriCommand) -> Result<()> {
    match command {
        ConfigUriCommand::Export {
            client,
            include_secret,
            qr,
            portable,
            relative_to_config,
            use_starter_port,
            credential_file,
            output,
        } => {
            if let Some(path) = &output {
                check_destination(path)?;
                anyhow::ensure!(
                    Some(path) != credential_file.as_ref(),
                    "link and credential need separate output files"
                );
            }
            let text = if portable {
                portable::export(
                    &client,
                    qr,
                    credential_file.as_deref(),
                    relative_to_config,
                    use_starter_port,
                )?
            } else {
                export_config_uri(&client, include_secret, qr)?
            };
            if let Some(path) = output {
                write_private_file(path, format!("{text}\n"))?;
            } else {
                crate::report_handoff(std::io::stdout().lock(), text)?;
            }
            Ok(())
        }
        ConfigUriCommand::Import {
            uri,
            clipboard,
            dry_run,
            output,
            files,
            json: true,
        } => {
            anyhow::ensure!(
                uri.as_deref() == Some("-") && !clipboard,
                "--json requires --uri -"
            );
            portable::structured(dry_run, output.as_deref(), &files)
        }
        ConfigUriCommand::Import {
            uri,
            clipboard,
            dry_run,
            output,
            files,
            json: false,
        } => import_config_uri_from_args(
            uri.as_deref(),
            clipboard,
            dry_run,
            output.as_deref(),
            &files,
        ),
    }
}

fn import_config_uri_from_args(
    uri: Option<&str>,
    clipboard: bool,
    dry_run: bool,
    output: Option<&Path>,
    files: &portable::Files,
) -> Result<()> {
    if clipboard {
        return import_config_uri_from_clipboard(&OsClipboardReader, dry_run, output, files);
    }
    let uri = uri.context("--uri is required unless --clipboard is set")?;
    let uri = if uri == "-" {
        read_profile_uri_from_stdin()?
    } else {
        if profile_uri_contains_secret(uri) {
            eprintln!(
                "warning: secret-bearing profile URI was passed via argv; prefer --uri - or --clipboard"
            );
        }
        uri.to_owned()
    };
    import_profile(&uri, dry_run, output, files)
}

fn import_config_uri_from_clipboard(
    reader: &impl ClipboardReader,
    dry_run: bool,
    output: Option<&Path>,
    files: &portable::Files,
) -> Result<()> {
    let payload = reader.read_profile_uri()?;
    anyhow::ensure!(
        !payload.trim().is_empty(),
        "clipboard does not contain a Maverick profile URI"
    );
    let result = import_profile(&payload, dry_run, output, files);
    if result.is_ok() && !dry_run && output.is_some() {
        if let Err(err) = reader.clear_profile_uri() {
            eprintln!("warning: failed to clear OS clipboard after import: {err}");
        }
    }
    result
}

fn read_profile_uri_from_stdin() -> Result<String> {
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .context("read profile URI from stdin")?;
    Ok(input)
}

fn profile_uri_contains_secret(uri: &str) -> bool {
    if uri.contains("secret=") || uri.contains("secret%3D") {
        return true;
    }
    let uri = profile_text_for_warning(uri);
    let before_fragment = uri.split('#').next().unwrap_or_default();
    let (location, query) = before_fragment
        .split_once('?')
        .unwrap_or((before_fragment, ""));
    let password = location.split_once(':').is_some_and(|(_, rest)| {
        let authority = rest
            .trim_start_matches('/')
            .split('/')
            .next()
            .unwrap_or_default();
        authority
            .rsplit_once('@')
            .is_some_and(|(userinfo, _)| userinfo.contains(':'))
    });
    password || form_urlencoded::parse(query.as_bytes()).any(|(key, _)| key == "secret")
}

#[cfg(target_os = "macos")]
fn read_os_clipboard() -> Result<String> {
    read_clipboard_command("pbpaste", &[])
}

#[cfg(target_os = "macos")]
fn clear_os_clipboard() -> Result<()> {
    write_clipboard_command("pbcopy", &[], b"")
}

#[cfg(target_os = "windows")]
fn read_os_clipboard() -> Result<String> {
    read_clipboard_command(
        "powershell",
        &["-NoProfile", "-Command", "Get-Clipboard -Raw"],
    )
}

#[cfg(target_os = "windows")]
fn clear_os_clipboard() -> Result<()> {
    run_clipboard_command(
        "powershell",
        &["-NoProfile", "-Command", "Set-Clipboard -Value ''"],
    )
}

#[cfg(all(unix, not(target_os = "macos")))]
fn read_os_clipboard() -> Result<String> {
    if let Ok(text) = read_clipboard_command("wl-paste", &["--no-newline"]) {
        return Ok(text);
    }
    if let Ok(text) = read_clipboard_command("xclip", &["-selection", "clipboard", "-o"]) {
        return Ok(text);
    }
    anyhow::bail!("no supported OS clipboard command found; pass --uri instead")
}

#[cfg(all(unix, not(target_os = "macos")))]
fn clear_os_clipboard() -> Result<()> {
    if run_clipboard_command("wl-copy", &["--clear"]).is_ok() {
        return Ok(());
    }
    write_clipboard_command("xclip", &["-selection", "clipboard"], b"")
}

#[cfg(not(any(unix, target_os = "windows")))]
fn read_os_clipboard() -> Result<String> {
    anyhow::bail!("OS clipboard import is not supported on this platform; pass --uri instead")
}

#[cfg(not(any(unix, target_os = "windows")))]
fn clear_os_clipboard() -> Result<()> {
    anyhow::bail!("OS clipboard clear is not supported on this platform")
}

#[cfg(any(unix, target_os = "windows"))]
fn read_clipboard_command(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("run OS clipboard command {program}"))?;
    anyhow::ensure!(
        output.status.success(),
        "OS clipboard command {program} failed"
    );
    String::from_utf8(output.stdout).context("OS clipboard payload is not valid UTF-8")
}

#[cfg(any(all(unix, not(target_os = "macos")), target_os = "windows"))]
fn run_clipboard_command(program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("run OS clipboard command {program}"))?;
    anyhow::ensure!(status.success(), "OS clipboard command {program} failed");
    Ok(())
}

#[cfg(unix)]
fn write_clipboard_command(program: &str, args: &[&str], input: &[u8]) -> Result<()> {
    use std::process::Stdio;

    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .spawn()
        .with_context(|| format!("run OS clipboard command {program}"))?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(input)
            .with_context(|| format!("write OS clipboard command {program}"))?;
    }
    let status = child
        .wait()
        .with_context(|| format!("wait for OS clipboard command {program}"))?;
    anyhow::ensure!(status.success(), "OS clipboard command {program} failed");
    Ok(())
}

fn import_profile(
    input: &str,
    dry_run: bool,
    output: Option<&Path>,
    files: &portable::Files,
) -> Result<()> {
    let uri = normalize_profile_uri_payload(input)?;
    if uri.starts_with(portable::PREFIX) {
        return portable::import(uri, dry_run, output, files);
    }
    anyhow::ensure!(
        files == &portable::Files::default(),
        "credential and CA files require a portable profile v2"
    );
    import_config_uri(uri, dry_run, output)
}

fn check_destination(output: &Path) -> Result<()> {
    match fs::symlink_metadata(output) {
        Ok(_) => anyhow::bail!(
            "refusing to overwrite existing config: {}",
            output.display()
        ),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err).context("cannot inspect output path"),
    }
    super::check_output_parent(output)
}

fn import_config_uri(uri: &str, dry_run: bool, output: Option<&Path>) -> Result<()> {
    let profile = ProfileUri::parse(uri)?;
    let Some(output) = output else {
        print_config_uri_import_summary(&profile, None);
        return Ok(());
    };

    check_destination(output)?;
    let cfg = profile.to_client_config()?;
    super::check_config::check_client_endpoint(&cfg)?;
    if dry_run {
        print_config_uri_import_summary(&profile, Some(output));
        return Ok(());
    }
    let yaml = client_config_secret_yaml(&cfg);
    write_private_file(output, yaml)?;
    crate::report_handoff(
        std::io::stdout().lock(),
        format_args!(
            "config-uri import wrote client config\noutput: {}\nsecret: [REDACTED]",
            output.display()
        ),
    )
}

fn print_config_uri_import_summary(profile: &ProfileUri, output: Option<&Path>) {
    println!("config-uri import dry-run");
    println!("status: parsed");
    if let Some(output) = output {
        println!("output: {}", output.display());
        println!("configuration: valid for import");
        println!("file creation: unverified (dry-run)");
    }
    println!("server: {}", profile.server);
    println!("server_name: {}", profile.server_name);
    println!("tunnel_path: {}", profile.tunnel_path);
    println!("mode: {}", mode_name(profile.mode));
    for (field, present) in [
        ("credential_id", profile.credential_id.is_some()),
        ("secret", profile.secret.is_some()),
        ("cert_pin", profile.cert_pin.is_some()),
    ] {
        let status = if present { "[REDACTED]" } else { "[MISSING]" };
        println!("{field}: {status}");
    }
    println!("experimental_h3: {}", profile.experimental_h3);
    println!("experimental_ech: {}", profile.experimental_ech);
    println!("experimental_tun: {}", profile.experimental_tun);
}

fn client_config_secret_yaml(cfg: &ClientConfig) -> String {
    let cert_pin = cfg
        .server
        .cert_pin
        .as_deref()
        .map(yaml_double_quoted)
        .unwrap_or_else(|| "null".to_owned());
    let tls_fingerprint = tls_fingerprint_name(cfg.advanced.stealth.tls_fingerprint);
    format!(
        r#"version: 1
mode: {}

local:
  socks5:
    listen: "127.0.0.1:1080"
  dns: null
  http_connect: null

server:
  address: {}
  server_name: {}
  tunnel_path: {}
  credential_id: {}
  secret: {}
  ca_cert: null
  cert_pin: {cert_pin}

auth:
  channel_binding:
    enabled: true
    require: false
  v2:
    enabled: false
    require: false
  rotation:
    active_epoch: null
    next_credential_id: null
    auto_switch: false
    next: null

log:
  level: "info"
  redact: true

advanced:
  connect_timeout_ms: 10000
  idle_timeout_secs: 300
  max_concurrent_flows: 256
  padding: "auto"
  udp_idle_timeout_ms: 30000
  shaping:
    enabled: false
    max_padding_bytes_per_frame: 256
    max_overhead_ratio: 0.25
    max_delay_ms: 20
    max_batch_bytes: 65536
    cover_traffic: false
    cover_traffic_operator_approved: false
    cover_traffic_window_ms: 1000
  stealth:
    tls_fingerprint: "{tls_fingerprint}"
    active_probe_resistance: true
    cdn_fronting:
      enabled: false
      provider: "cloudflare"
      carrier: "h2"
      trusted_tls_terminating_provider: false
  allow_non_loopback_listeners: false
  experimental_h3: {}
  experimental_cloudflare_ws: false
  experimental_ech: {}
  experimental_tun: {}
  ech_fallback_policy: "fail_closed"
  crypto:
    offered_suites:
      - "tls13"
    allow_experimental: false
    require_experimental: false
"#,
        mode_name(cfg.mode),
        yaml_double_quoted(&cfg.server.address),
        yaml_double_quoted(&cfg.server.server_name),
        yaml_double_quoted(&cfg.server.tunnel_path),
        yaml_double_quoted(&cfg.server.credential_id),
        yaml_double_quoted(cfg.server.secret.expose_secret()),
        cfg.advanced.experimental_h3,
        cfg.advanced.experimental_ech,
        cfg.advanced.experimental_tun,
    )
}

impl ProfileUri {
    fn parse(input: &str) -> Result<Self> {
        let input = normalize_profile_uri_payload(input)?;
        let query = profile_v1_query(input)?;
        validate_profile_uri_v1_query(query)?;
        Self::from_checked_query(query)
    }

    fn from_checked_query(query: &str) -> Result<Self> {
        let server = required_profile_query(query, "server")?;
        let server_name = required_profile_query(query, "name")?;
        let tunnel_path = required_profile_query(query, "path")?;
        anyhow::ensure!(
            tunnel_path.starts_with('/'),
            "profile path must start with '/'"
        );
        let mode = parse_mode(&required_profile_query(query, "mode")?)?;
        let experimental_h3 = parse_bool_query(query, "experimental_h3")?.unwrap_or(false);
        if experimental_h3 {
            return Err(anyhow::Error::new(maverick_core::Error::Config(
                "advanced.experimental_h3=true is retired for config version 1".into(),
            )));
        }
        let credential_id = optional_profile_query(query, "credential_id")?;
        if credential_id.as_deref() == Some("") {
            anyhow::bail!("credential_id must not be empty");
        }
        let secret = optional_profile_query(query, "secret")?
            .map(SecretString::new)
            .transpose()?;
        let cert_pin = optional_profile_query(query, "cert_pin")?;
        if let Some(pin) = &cert_pin {
            validate_profile_cert_pin(pin)?;
        }
        let experimental_ech = parse_bool_query(query, "experimental_ech")?.unwrap_or(false);
        let experimental_tun = parse_bool_query(query, "experimental_tun")?.unwrap_or(false);
        anyhow::ensure!(
            !experimental_ech,
            "experimental_ech is not supported by this binary"
        );
        Ok(Self {
            server,
            server_name,
            tunnel_path,
            mode,
            credential_id,
            secret,
            cert_pin,
            experimental_h3,
            experimental_ech,
            experimental_tun,
        })
    }

    fn to_uri(&self) -> String {
        let mut pairs = profile_uri_serializer();
        pairs.append_pair("server", &self.server);
        pairs.append_pair("name", &self.server_name);
        pairs.append_pair("path", &self.tunnel_path);
        pairs.append_pair("mode", mode_name(self.mode));
        if let Some(credential_id) = &self.credential_id {
            pairs.append_pair("credential_id", credential_id);
        }
        if let Some(secret) = &self.secret {
            pairs.append_pair("secret", secret.expose_secret());
        }
        if let Some(cert_pin) = &self.cert_pin {
            pairs.append_pair("cert_pin", cert_pin);
        }
        if self.experimental_h3 {
            pairs.append_pair("experimental_h3", "true");
        }
        if self.experimental_ech {
            pairs.append_pair("experimental_ech", "true");
        }
        if self.experimental_tun {
            pairs.append_pair("experimental_tun", "true");
        }
        pairs.finish()
    }

    fn to_client_config(&self) -> Result<ClientConfig> {
        let credential_id = self
            .credential_id
            .clone()
            .context("profile URI must include credential_id to write config")?;
        let secret = self
            .secret
            .clone()
            .context("profile URI must include secret to write config")?;
        let cfg = ClientConfig {
            version: 1,
            mode: self.mode,
            local: LocalConfig {
                socks5: Socks5Config {
                    listen: "127.0.0.1:1080".parse()?,
                },
                dns: None,
                http_connect: None,
            },
            server: ClientServerConfig {
                address: self.server.clone(),
                server_name: self.server_name.clone(),
                tunnel_path: self.tunnel_path.clone(),
                credential_id,
                secret,
                ca_cert: None,
                cert_pin: self.cert_pin.clone(),
            },
            auth: Default::default(),
            log: LogConfig::default(),
            advanced: ClientAdvancedConfig {
                experimental_h3: self.experimental_h3,
                experimental_ech: self.experimental_ech,
                experimental_tun: self.experimental_tun,
                ..ClientAdvancedConfig::default()
            },
        };
        cfg.validate()?;
        Ok(cfg)
    }
}

fn profile_uri_query_component_is_lossless(component: &str) -> bool {
    let encoded = component.as_bytes();
    let mut decoded = Vec::with_capacity(encoded.len());
    let mut index = 0;
    while index < encoded.len() {
        if encoded[index] == b'%' {
            let Some(high) = encoded.get(index + 1).and_then(|byte| hex_value(*byte)) else {
                return false;
            };
            let Some(low) = encoded.get(index + 2).and_then(|byte| hex_value(*byte)) else {
                return false;
            };
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(if encoded[index] == b'+' {
                b' '
            } else {
                encoded[index]
            });
            index += 1;
        }
    }
    std::str::from_utf8(&decoded).is_ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn profile_uri_serializer() -> form_urlencoded::Serializer<'static, String> {
    const PREFIX: &str = "maverick://profile/v1?";
    form_urlencoded::Serializer::for_suffix(PREFIX.to_owned(), PREFIX.len())
}

// Inspect even malformed argv input for credentials before reporting an import error.
fn profile_text_for_warning(input: &str) -> std::borrow::Cow<'_, str> {
    let input = input.trim_matches(|c: char| c <= ' ');
    if input.contains(['\t', '\r', '\n']) {
        input.replace(['\t', '\r', '\n'], "").into()
    } else {
        input.into()
    }
}

fn profile_v1_query(input: &str) -> Result<&str> {
    anyhow::ensure!(input.len() <= PROFILE_URI_MAX_BYTES, INVALID_PROFILE_URI);
    anyhow::ensure!(!input.chars().any(char::is_control), PROFILE_V1_FORMAT_HINT);
    let (scheme, rest) = input.split_once(':').context("parse profile URI")?;
    anyhow::ensure!(
        scheme.eq_ignore_ascii_case("maverick"),
        "URI scheme must be maverick"
    );
    anyhow::ensure!(!rest.contains('#'), INVALID_PROFILE_URI);
    let (location, query) = rest.split_once('?').unwrap_or((rest, ""));
    let location = location
        .strip_prefix("//")
        .context(PROFILE_V1_FORMAT_HINT)?;
    let (authority, path) = location.split_once('/').unwrap_or((location, ""));
    anyhow::ensure!(!authority.contains(['@', ':']), INVALID_PROFILE_URI);
    anyhow::ensure!(
        authority == "profile" && path == "v1",
        PROFILE_V1_FORMAT_HINT
    );
    // Form decoding is lossy on malformed escapes or UTF-8. Reject those first.
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        anyhow::ensure!(
            profile_uri_query_component_is_lossless(key)
                && profile_uri_query_component_is_lossless(value),
            INVALID_PROFILE_URI
        );
    }
    Ok(query)
}

fn validate_profile_uri_v1_query(query: &str) -> Result<()> {
    let mut seen = 0_u16;
    for (key, _) in form_urlencoded::parse(query.as_bytes()) {
        let bit = match key.as_ref() {
            "server" => 1 << 0,
            "name" => 1 << 1,
            "path" => 1 << 2,
            "mode" => 1 << 3,
            "credential_id" => 1 << 4,
            "secret" => 1 << 5,
            "cert_pin" => 1 << 6,
            "experimental_h3" => 1 << 7,
            "experimental_ech" => 1 << 8,
            "experimental_tun" => 1 << 9,
            _ => anyhow::bail!(INVALID_PROFILE_URI_QUERY),
        };
        anyhow::ensure!(seen & bit == 0, INVALID_PROFILE_URI_QUERY);
        seen |= bit;
    }
    Ok(())
}

fn normalize_profile_uri_payload(input: &str) -> Result<&str> {
    let mut lines = input.lines().map(str::trim).filter(|line| !line.is_empty());
    let uri = lines
        .next()
        .context("profile URI payload must contain one URI")?;
    anyhow::ensure!(
        lines.next().is_none(),
        "profile URI payload must contain exactly one non-empty URI"
    );
    Ok(uri)
}

fn required_query(query: &str, key: &str) -> Result<String> {
    optional_query(query, key)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow::anyhow!("missing required query field: {key}"))
}

fn required_profile_query(query: &str, key: &str) -> Result<String> {
    let value = required_query(query, key)?;
    validate_profile_query_value(key, &value)?;
    Ok(value)
}

fn optional_query(query: &str, key: &str) -> Option<String> {
    form_urlencoded::parse(query.as_bytes())
        .find(|(field, _)| field == key)
        .map(|(_, value)| value.into_owned())
}

fn optional_profile_query(query: &str, key: &str) -> Result<Option<String>> {
    let Some(value) = optional_query(query, key) else {
        return Ok(None);
    };
    validate_profile_query_value(key, &value)?;
    Ok(Some(value))
}

fn validate_profile_query_value(key: &str, value: &str) -> Result<()> {
    anyhow::ensure!(
        !value.chars().any(char::is_control),
        "profile URI field {key} must not contain control characters"
    );
    Ok(())
}

fn parse_bool_query(query: &str, key: &str) -> Result<Option<bool>> {
    optional_query(query, key)
        .map(|value| match value.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => anyhow::bail!("{key} must be true or false"),
        })
        .transpose()
}

fn validate_profile_cert_pin(pin: &str) -> Result<()> {
    let encoded = pin
        .strip_prefix("sha256/")
        .ok_or_else(|| anyhow::anyhow!("cert_pin must use sha256/<base64url-no-pad>"))?;
    let decoded = URL_SAFE_NO_PAD
        .decode(encoded.as_bytes())
        .context("cert_pin is not valid base64url")?;
    anyhow::ensure!(
        decoded.len() == 32,
        "cert_pin SHA-256 value must be 32 bytes"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cli, Commands};
    use clap::Parser;

    fn assert_fixed_private_safe_profile_uri_error(error: &str) {
        assert_eq!(error, INVALID_PROFILE_URI);
        assert!(error.len() <= 64);
        assert!(!error.contains("PRIVATE"));
        assert!(!error.contains('\n'));
        assert!(!error.contains('\u{1b}'));
    }

    #[test]
    fn config_uri_export_parses_qr_flag() {
        let cli = Cli::try_parse_from([
            "maverick",
            "config-uri",
            "export",
            "--client",
            "client.yaml",
            "--qr",
        ])
        .unwrap();
        match cli.command {
            Commands::ConfigUri {
                command:
                    ConfigUriCommand::Export {
                        client,
                        include_secret,
                        qr,
                        ..
                    },
            } => {
                assert_eq!(client, PathBuf::from("client.yaml"));
                assert!(!include_secret);
                assert!(qr);
            }
            _ => panic!("expected config-uri export command"),
        }
    }

    #[test]
    fn config_uri_import_parses_clipboard_flag() {
        let cli = Cli::try_parse_from([
            "maverick",
            "config-uri",
            "import",
            "--clipboard",
            "--dry-run",
        ])
        .unwrap();
        match cli.command {
            Commands::ConfigUri {
                command:
                    ConfigUriCommand::Import {
                        uri,
                        clipboard,
                        dry_run,
                        output,
                        ..
                    },
            } => {
                assert!(uri.is_none());
                assert!(clipboard);
                assert!(dry_run);
                assert!(output.is_none());
            }
            _ => panic!("expected config-uri import command"),
        }
    }

    #[test]
    fn config_uri_import_accepts_stdin_sentinel() {
        let cli = Cli::try_parse_from([
            "maverick",
            "config-uri",
            "import",
            "--uri",
            "-",
            "--dry-run",
        ])
        .unwrap();
        match cli.command {
            Commands::ConfigUri {
                command:
                    ConfigUriCommand::Import {
                        uri,
                        clipboard,
                        dry_run,
                        output,
                        ..
                    },
            } => {
                assert_eq!(uri.as_deref(), Some("-"));
                assert!(!clipboard);
                assert!(dry_run);
                assert!(output.is_none());
            }
            _ => panic!("expected config-uri import command"),
        }
    }

    #[test]
    fn secret_bearing_profile_uri_is_detected_for_argv_warning() {
        let secret = SecretString::generate();
        let plain = format!(
            "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&secret={}",
            secret.expose_secret()
        );
        let encoded = format!(
            "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&se%63ret={}",
            secret.expose_secret()
        );
        let malformed_raw = format!("not-a-profile-uri?secret={}", secret.expose_secret());
        let malformed_raw_encoded_equals =
            format!("not-a-profile-uri?secret%3D{}", secret.expose_secret());
        let password = format!(
            "maverick://user:{}@profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto",
            secret.expose_secret()
        );

        assert!(profile_uri_contains_secret(&plain));
        assert!(profile_uri_contains_secret(&encoded));
        assert!(profile_uri_contains_secret(&malformed_raw));
        assert!(profile_uri_contains_secret(&malformed_raw_encoded_equals));
        assert!(profile_uri_contains_secret(&password));
        assert!(profile_uri_contains_secret("maverick://user:@profile/v1"));
        assert!(profile_uri_contains_secret("relative?%73ecret=example"));
        assert_eq!(
            ProfileUri::parse(&password).unwrap_err().to_string(),
            INVALID_PROFILE_URI
        );
        let parsed = ProfileUri::parse(&encoded).unwrap();
        assert_eq!(
            parsed.secret.as_ref().map(SecretString::expose_secret),
            Some(secret.expose_secret())
        );
        assert!(!profile_uri_contains_secret(
            "maverick://profile/v1?server=example.com"
        ));
        assert!(!profile_uri_contains_secret("not a profile URI"));
    }

    #[test]
    fn config_uri_import_rejects_uri_and_clipboard_together() {
        let err = Cli::try_parse_from([
            "maverick",
            "config-uri",
            "import",
            "--uri",
            "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload",
            "--clipboard",
        ])
        .unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    #[cfg(all(
        feature = "experimental-h3",
        any(
            all(target_os = "macos", target_arch = "aarch64"),
            all(target_os = "linux", target_arch = "x86_64")
        )
    ))]
    #[test]
    fn export_config_uri_rejects_quiche_h3_instead_of_losing_transport_selection() {
        let secret = SecretString::generate();
        let input = format!(
            "version: 1\nlocal:\n  socks5:\n    listen: '127.0.0.1:0'\nserver:\n  address: 'example.invalid:443'\n  server_name: example.invalid\n  tunnel_path: /assets/upload\n  credential_id: u_example\n  secret: '{}'\nadvanced:\n  quiche_h3: true\n  stealth:\n    tls_fingerprint: browser_mimic\n",
            secret.expose_secret()
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("client.yaml");
        write_private_file(&path, input).unwrap();
        for (include_secret, qr) in [(false, false), (true, false), (false, true)] {
            assert_eq!(
                export_config_uri(&path, include_secret, qr)
                    .unwrap_err()
                    .to_string(),
                "profile URI v1 cannot represent advanced.quiche_h3; use the YAML configuration"
            );
        }
    }

    #[test]
    fn parses_minimal_profile_uri() {
        let profile = ProfileUri::parse(
            "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto",
        )
        .unwrap();
        assert_eq!(profile.server, "example.com:443");
        assert_eq!(profile.server_name, "example.com");
        assert_eq!(profile.tunnel_path, "/assets/upload");
        assert_eq!(profile.mode, Mode::Auto);
        assert!(profile.secret.is_none());
    }

    #[test]
    fn profile_uri_accepts_trimmed_qr_or_clipboard_payload() {
        let profile = ProfileUri::parse(
            "\n  maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto  \n",
        )
        .unwrap();
        assert_eq!(profile.server, "example.com:443");
        assert_eq!(profile.mode, Mode::Auto);
    }

    #[test]
    fn profile_uri_rejects_multi_uri_clipboard_payload() {
        let err = ProfileUri::parse(
            "\
maverick://profile/v1?server=a.example%3A443&name=a.example&path=%2Fassets%2Fupload&mode=auto
maverick://profile/v1?server=b.example%3A443&name=b.example&path=%2Fassets%2Fupload&mode=auto
",
        )
        .unwrap_err();
        assert!(err.to_string().contains("exactly one"));
    }

    #[test]
    fn profile_uri_rejects_percent_decoded_control_characters() {
        let err = ProfileUri::parse(
            "maverick://profile/v1?server=example.com%0aevil%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto",
        )
        .unwrap_err();
        assert!(err.to_string().contains("control characters"));
    }

    #[test]
    fn profile_uri_requires_literal_v1_location() {
        let query = "?server=example.com%3A443&name=example.com&path=%2Fx&mode=auto";
        let canonical = format!("maverick://profile/v1{query}");
        let uppercase_scheme = format!("MAVERICK://profile/v1{query}");
        assert_eq!(
            ProfileUri::parse(&uppercase_scheme).unwrap().to_uri(),
            canonical
        );
        for prefix in [
            "maverick://profile/./v1",
            "maverick://profile/other/../v1",
            "maverick://profile/%2e/v1",
            "maverick://profile/other/.%2E/v1",
            "maverick://pro\tfile/v1",
            "maverick://pro\rfile/v1",
            "maverick://PROFILE/v1",
            "maverick://profile//v1",
            "maverick://profile/%76%31",
            "maverick://profile/v1/",
        ] {
            let err = ProfileUri::parse(&format!("{prefix}{query}")).unwrap_err();
            assert_eq!(err.to_string(), PROFILE_V1_FORMAT_HINT);
        }
        assert_eq!(
            ProfileUri::parse(&canonical.replace("example.com", "example.\tcom"))
                .unwrap_err()
                .to_string(),
            PROFILE_V1_FORMAT_HINT
        );
    }

    #[test]
    fn profile_uri_v1_rejects_ambiguous_outer_envelopes() {
        let query = "?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto";
        let cases = [
            ("empty username", format!("maverick://@profile/v1{query}")),
            (
                "empty username and password",
                format!("maverick://:@profile/v1{query}"),
            ),
            ("empty port", format!("maverick://profile:/v1{query}")),
            (
                "out-of-range port",
                format!("maverick://profile:65536/v1{query}"),
            ),
            (
                "malformed port",
                format!("maverick://profile:not-a-port/v1{query}"),
            ),
            ("username", format!("maverick://user@profile/v1{query}")),
            (
                "password",
                format!("maverick://user:PRIVATE_PASSWORD@profile/v1{query}"),
            ),
            ("port", format!("maverick://profile:443/v1{query}")),
            (
                "fragment",
                format!("maverick://profile/v1{query}#PRIVATE_FRAGMENT"),
            ),
            ("empty fragment", format!("maverick://profile/v1{query}#")),
        ];
        let accepted: Vec<_> = cases
            .iter()
            .filter_map(|(label, uri)| ProfileUri::parse(uri).is_ok().then_some(*label))
            .collect();

        assert!(
            accepted.is_empty(),
            "strict parser unexpectedly accepted {accepted:?}"
        );
        for (_, uri) in cases {
            let error = ProfileUri::parse(&uri).unwrap_err().to_string();
            assert_fixed_private_safe_profile_uri_error(&error);
        }

        let legal_query_delimiters = ProfileUri::parse(
            "maverick://profile/v1?server=example.com:443&name=user@example.com&path=%2Fassets%2Fupload&mode=auto",
        )
        .unwrap();
        assert_eq!(legal_query_delimiters.server, "example.com:443");
        assert_eq!(legal_query_delimiters.server_name, "user@example.com");
    }

    #[test]
    fn profile_uri_v1_rejects_non_lossless_query_encoding() {
        let cases = [
            ("bare percent", "PRIVATE_MARKER%"),
            ("one hex digit", "PRIVATE_MARKER%0"),
            ("non-hex digits", "PRIVATE_MARKER%GG"),
            ("invalid UTF-8", "PRIVATE_MARKER%FF"),
        ];
        let accepted: Vec<_> = cases
            .iter()
            .filter_map(|(label, name)| {
                let uri = format!(
                    "maverick://profile/v1?server=example.com%3A443&name={name}&path=%2Fassets%2Fupload&mode=auto"
                );
                ProfileUri::parse(&uri).is_ok().then_some(*label)
            })
            .collect();

        assert!(
            accepted.is_empty(),
            "strict parser unexpectedly accepted {accepted:?}"
        );
        for (_, name) in cases {
            let uri = format!(
                "maverick://profile/v1?server=example.com%3A443&name={name}&path=%2Fassets%2Fupload&mode=auto"
            );
            let error = ProfileUri::parse(&uri).unwrap_err().to_string();
            assert_fixed_private_safe_profile_uri_error(&error);
        }
    }

    #[test]
    fn profile_uri_v1_query_decoder_preserves_form_semantics() {
        let valid_components = [
            "plain",
            "lower%2fupper%2F",
            "%E2%9C%93",
            "%e2%9c%93",
            "hello+world",
            "%26amp%3B",
            "left%3Dright",
            "raw=✓✓",
        ];
        let invalid_components = ["%", "%0", "%GG", "%FF", "%E2%82"];

        for component in valid_components {
            assert!(
                profile_uri_query_component_is_lossless(component),
                "valid component rejected: {component}"
            );
        }
        for component in invalid_components {
            assert!(
                !profile_uri_query_component_is_lossless(component),
                "invalid component accepted: {component}"
            );
        }

        let profile = ProfileUri::parse(
            "maverick://profile/v1?server=example.com%3a443&name=%E2%9C%93+Name&path=%2fassets%2Fencoded%26amp%3B%3D&mode=auto",
        )
        .unwrap();
        assert_eq!(profile.server, "example.com:443");
        assert_eq!(profile.server_name, "✓ Name");
        assert_eq!(profile.tunnel_path, "/assets/encoded&amp;=");
    }

    #[test]
    fn profile_uri_v1_rejects_input_over_16_kib() {
        fn sized_uri(target_len: usize) -> String {
            let prefix = "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2F";
            let suffix = "&mode=auto";
            assert!(prefix.len() + suffix.len() <= target_len);
            format!(
                "{prefix}{}{suffix}",
                "a".repeat(target_len - prefix.len() - suffix.len())
            )
        }

        let at_limit = sized_uri(16 * 1024);
        let over_limit = sized_uri(16 * 1024 + 1);
        assert_eq!(at_limit.len(), 16 * 1024);
        assert_eq!(over_limit.len(), 16 * 1024 + 1);
        ProfileUri::parse(&at_limit).unwrap();
        let err = ProfileUri::parse(&over_limit).unwrap_err();
        assert_fixed_private_safe_profile_uri_error(&err.to_string());
    }

    #[test]
    fn invalid_profile_uri_envelope_rejects_before_secret_or_file_materialization() {
        let dir = tempfile::tempdir().unwrap();
        let cases = [
            "maverick://@profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&credential_id=u_example&secret=mv1_short",
            "maverick://:@profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&credential_id=u_example&secret=mv1_short",
            "maverick://profile:/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&credential_id=u_example&secret=mv1_short",
            "maverick://user:PRIVATE_PASSWORD@profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&credential_id=u_example&secret=mv1_short",
            "maverick://profile/v1?server=example.com%3A443&name=PRIVATE_MARKER%GG&path=%2Fassets%2Fupload&mode=auto&credential_id=u_example&secret=mv1_short",
        ];

        for (index, uri) in cases.into_iter().enumerate() {
            let output = dir.path().join(format!("must-not-exist-{index}.yaml"));
            let error = import_config_uri(uri, false, Some(&output))
                .unwrap_err()
                .to_string();
            assert_fixed_private_safe_profile_uri_error(&error);
            assert!(!output.exists());
        }
    }

    #[test]
    fn config_uri_import_command_rejects_invalid_authority_before_file_creation() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("must-not-exist.yaml");
        let uri = "maverick://profile:65536/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&credential_id=u_example&secret=mv1_short";
        let cli = Cli::try_parse_from([
            "maverick",
            "config-uri",
            "import",
            "--uri",
            uri,
            "--output",
            output.to_str().unwrap(),
        ])
        .unwrap();
        let Commands::ConfigUri { command } = cli.command else {
            panic!("expected config-uri command");
        };

        let error = run_config_uri_command(command).unwrap_err().to_string();

        assert_fixed_private_safe_profile_uri_error(&error);
        assert!(!output.exists());
    }

    #[test]
    fn profile_uri_rejects_unknown_query_key() {
        let err = ProfileUri::parse(
            "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&cert_pni=sha256%2Fignored",
        )
        .unwrap_err();
        assert_eq!(err.to_string(), INVALID_PROFILE_URI_QUERY);
    }

    #[test]
    fn profile_uri_rejects_duplicate_required_query_key() {
        let err = ProfileUri::parse(
            "maverick://profile/v1?server=first.example%3A443&server=second.example%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto",
        )
        .unwrap_err();
        assert_eq!(err.to_string(), INVALID_PROFILE_URI_QUERY);
    }

    #[test]
    fn profile_uri_rejects_every_recognized_duplicate_query_key() {
        let cases = [
            ("server", "second.example:443"),
            ("name", "second.example"),
            ("path", "/second"),
            ("mode", "stable"),
            ("credential_id", "u_second"),
            ("secret", "mv1_second"),
            ("cert_pin", "sha256/second"),
            ("experimental_h3", "false"),
            ("experimental_ech", "false"),
            ("experimental_tun", "false"),
        ];

        for (duplicate_key, duplicate_value) in cases {
            let mut pairs = profile_uri_serializer();
            pairs.append_pair("server", "first.example:443");
            pairs.append_pair("name", "first.example");
            pairs.append_pair("path", "/first");
            pairs.append_pair("mode", "auto");
            if !matches!(duplicate_key, "server" | "name" | "path" | "mode") {
                pairs.append_pair(duplicate_key, "first");
            }
            pairs.append_pair(duplicate_key, duplicate_value);

            let err = ProfileUri::parse(&pairs.finish()).unwrap_err();
            assert_eq!(
                err.to_string(),
                INVALID_PROFILE_URI_QUERY,
                "duplicate key {duplicate_key}"
            );
        }
    }

    #[test]
    fn profile_uri_rejects_percent_encoded_unknown_and_duplicate_keys() {
        let unknown = ProfileUri::parse(
            "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&cert%5Fpni=ignored",
        )
        .unwrap_err();
        assert_eq!(unknown.to_string(), INVALID_PROFILE_URI_QUERY);

        let duplicate = ProfileUri::parse(
            "maverick://profile/v1?server=first.example%3A443&%73erver=second.example%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto",
        )
        .unwrap_err();
        assert_eq!(duplicate.to_string(), INVALID_PROFILE_URI_QUERY);
    }

    #[test]
    fn profile_uri_query_error_does_not_echo_untrusted_input() {
        let private_marker = "PRIVATE_MARKER_DO_NOT_ECHO";
        let long_text = "x".repeat(4096);
        let cases = [
            (
                format!("unknown\n\u{1b}[31m{private_marker}"),
                "ignored".to_owned(),
            ),
            (
                "unknown".to_owned(),
                format!("value\n\u{1b}[31m{private_marker}{long_text}"),
            ),
        ];

        for (unknown_key, unknown_value) in cases {
            let mut pairs = profile_uri_serializer();
            pairs.append_pair("server", "example.com:443");
            pairs.append_pair("name", "example.com");
            pairs.append_pair("path", "/assets/upload");
            pairs.append_pair("mode", "auto");
            pairs.append_pair(&unknown_key, &unknown_value);

            let err = ProfileUri::parse(&pairs.finish()).unwrap_err().to_string();
            assert_eq!(err, INVALID_PROFILE_URI_QUERY);
            assert!(!err.contains(private_marker));
            assert!(!err.contains('\n'));
            assert!(!err.contains('\u{1b}'));
            assert!(!err.contains(&long_text));
        }
    }

    #[test]
    fn invalid_profile_uri_query_rejects_before_secret_or_file_materialization() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("must-not-exist.yaml");
        let uri = "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&credential_id=u_example&secret=mv1_short&unknown=ignored";

        let err = import_config_uri(uri, false, Some(&output))
            .unwrap_err()
            .to_string();

        assert_eq!(err, INVALID_PROFILE_URI_QUERY);
        assert!(!output.exists());
    }

    #[test]
    fn profile_uri_accepts_legal_fields_in_arbitrary_order() {
        let secret = SecretString::generate();
        let cert_pin = format!("sha256/{}", URL_SAFE_NO_PAD.encode([7_u8; 32]));
        let uri = format!(
            "maverick://profile/v1?experimental_tun=true&cert_pin={cert_pin}&secret={}&mode=private&path=%2Fassets%2Fupload&experimental_ech=false&credential_id=u_example&name=example.com&experimental_h3=false&server=example.com%3A443",
            secret.expose_secret()
        );

        let profile = ProfileUri::parse(&uri).unwrap();

        assert_eq!(profile.server, "example.com:443");
        assert_eq!(profile.server_name, "example.com");
        assert_eq!(profile.tunnel_path, "/assets/upload");
        assert_eq!(profile.mode, Mode::Private);
        assert_eq!(profile.credential_id.as_deref(), Some("u_example"));
        assert_eq!(
            profile.secret.as_ref().map(SecretString::expose_secret),
            Some(secret.expose_secret())
        );
        assert_eq!(profile.cert_pin.as_deref(), Some(cert_pin.as_str()));
        assert!(!profile.experimental_h3);
        assert!(!profile.experimental_ech);
        assert!(profile.experimental_tun);
    }

    #[test]
    fn profile_uri_rejects_retired_h3_before_secret_materialization() {
        let uri = "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&experimental_h3=true&credential_id=u_example&secret=mv1_short";

        let error = ProfileUri::parse(uri).unwrap_err();

        assert_eq!(
            error.to_string(),
            "configuration error: advanced.experimental_h3=true is retired for config version 1"
        );
    }

    #[test]
    fn profile_uri_roundtrips_without_secret_by_default() {
        let secret = SecretString::generate();
        let profile = ProfileUri {
            server: "example.com:443".into(),
            server_name: "example.com".into(),
            tunnel_path: "/assets/upload".into(),
            mode: Mode::Stable,
            credential_id: Some("u_example".into()),
            secret: None,
            cert_pin: None,
            experimental_h3: false,
            experimental_ech: false,
            experimental_tun: false,
        };
        let uri = profile.to_uri();
        assert!(!uri.contains(secret.expose_secret()));
        let parsed = ProfileUri::parse(&uri).unwrap();
        assert_eq!(parsed, profile);
    }

    #[test]
    fn profile_uri_can_include_valid_secret_when_explicit() {
        let secret = SecretString::generate();
        let uri = format!(
            "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=private&credential_id=u_example&secret={}",
            secret.expose_secret()
        );
        let parsed = ProfileUri::parse(&uri).unwrap();
        assert!(parsed.secret.is_some());
        assert_eq!(parsed.mode, Mode::Private);
    }

    #[test]
    fn profile_uri_qr_rendering_is_text_only_and_omits_raw_uri() {
        let uri = "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto";
        let qr = render_profile_qr(uri).unwrap();
        assert!(qr.lines().count() > 10);
        assert!(qr.lines().all(|line| line.len() > 10));
        assert!(!qr.contains(uri));
    }

    #[test]
    fn profile_uri_qr_export_rejects_secret_bearing_uri() {
        validate_qr_export(false, true).unwrap();
        let err = validate_qr_export(true, true).unwrap_err();
        assert!(err.to_string().contains("secret-bearing"));
    }

    #[test]
    fn profile_uri_materializes_valid_client_config() {
        let secret = SecretString::generate();
        let uri = format!(
            "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&credential_id=u_example&secret={}&experimental_h3=false&experimental_tun=true",
            secret.expose_secret()
        );
        let cfg = ProfileUri::parse(&uri).unwrap().to_client_config().unwrap();
        assert_eq!(cfg.mode, Mode::Auto);
        assert_eq!(cfg.local.socks5.listen.to_string(), "127.0.0.1:1080");
        assert_eq!(cfg.server.credential_id, "u_example");
        assert_eq!(cfg.server.secret.expose_secret(), secret.expose_secret());
        assert!(!cfg.advanced.experimental_h3);
        assert!(!cfg.advanced.quiche_h3);
        assert!(cfg.advanced.experimental_tun);
    }

    #[test]
    fn profile_uri_materialization_requires_secret_and_credential() {
        let profile = ProfileUri::parse(
            "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto",
        )
        .unwrap();
        let err = profile.to_client_config().unwrap_err();
        assert!(err.to_string().contains("credential_id"));

        let profile = ProfileUri {
            credential_id: Some("u_example".into()),
            ..profile
        };
        let err = profile.to_client_config().unwrap_err();
        assert!(err.to_string().contains("secret"));
    }

    #[test]
    fn import_config_uri_writes_output_and_refuses_overwrite() {
        let secret = SecretString::generate();
        let uri = format!(
            "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&credential_id=u_example&secret={}",
            secret.expose_secret()
        );
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("client.yaml");
        import_config_uri(&uri, false, Some(&output)).unwrap();
        let written = fs::read_to_string(&output).unwrap();
        let cfg = ClientConfig::from_yaml_str(&written).unwrap();
        assert_eq!(cfg.server.credential_id, "u_example");
        assert_eq!(cfg.server.secret.expose_secret(), secret.expose_secret());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&output).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let err = import_config_uri(&uri, false, Some(&output)).unwrap_err();
        assert!(err.to_string().contains("overwrite"));
    }

    struct FakeClipboard {
        payload: std::cell::RefCell<String>,
    }

    impl ClipboardReader for FakeClipboard {
        fn read_profile_uri(&self) -> Result<String> {
            Ok(self.payload.borrow().clone())
        }

        fn clear_profile_uri(&self) -> Result<()> {
            self.payload.borrow_mut().clear();
            Ok(())
        }
    }

    #[test]
    fn clipboard_import_materializes_valid_client_config_without_real_clipboard() {
        let secret = SecretString::generate();
        let uri = format!(
            "\n maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&credential_id=u_example&secret={} \n",
            secret.expose_secret()
        );
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("client.yaml");
        let clipboard = FakeClipboard {
            payload: uri.clone().into(),
        };

        import_config_uri_from_clipboard(&clipboard, false, None, &Default::default()).unwrap();
        import_config_uri_from_clipboard(&clipboard, true, Some(&output), &Default::default())
            .unwrap();
        assert!(!output.exists());
        assert!(clipboard.payload.borrow().as_str() == uri);
        let occupied = dir.path().join("occupied.yaml");
        fs::write(&occupied, "existing").unwrap();
        assert!(import_config_uri_from_clipboard(
            &clipboard,
            false,
            Some(&occupied),
            &Default::default()
        )
        .is_err());
        assert!(clipboard.payload.borrow().as_str() == uri);

        import_config_uri_from_clipboard(&clipboard, false, Some(&output), &Default::default())
            .unwrap();
        assert!(clipboard.payload.borrow().is_empty());

        let written = fs::read_to_string(&output).unwrap();
        let cfg = ClientConfig::from_yaml_str(&written).unwrap();
        assert_eq!(cfg.server.credential_id, "u_example");
        assert_eq!(cfg.server.secret.expose_secret(), secret.expose_secret());
    }

    #[test]
    fn clipboard_import_rejects_empty_payload_without_real_clipboard() {
        let clipboard = FakeClipboard {
            payload: String::from(" \n\t ").into(),
        };
        let err = import_config_uri_from_clipboard(&clipboard, true, None, &Default::default())
            .unwrap_err();
        assert!(err.to_string().contains("clipboard"));
    }

    #[test]
    fn profile_uri_rejects_invalid_version() {
        let err = ProfileUri::parse(
            "maverick://profile/v2?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto",
        )
        .unwrap_err();
        assert!(err.to_string().contains("version"));
    }

    #[test]
    fn profile_uri_rejects_invalid_secret() {
        let err = ProfileUri::parse(
            "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&secret=mv1_short",
        )
        .unwrap_err();
        assert!(err.to_string().contains("invalid high-entropy secret"));
    }

    #[test]
    fn profile_uri_rejects_unsupported_ech() {
        let err = ProfileUri::parse(
            "maverick://profile/v1?server=example.com%3A443&name=example.com&path=%2Fassets%2Fupload&mode=auto&experimental_ech=true",
        )
        .unwrap_err();
        assert!(err.to_string().contains("experimental_ech"));
    }
}
