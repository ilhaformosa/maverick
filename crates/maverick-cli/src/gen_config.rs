//! Version 1 starter files. Keep advanced defaults in maverick-core.
use super::{
    cert_pin_from_pem, mode_name, tls_fingerprint_name, write_private_file,
    yaml_double_quoted as quote,
};
use anyhow::{ensure, Context, Result};
use maverick_core::config::{
    CdnFrontingCarrier, ClientServerConfig, EndToEndClientConfig, HttpConnectConfig, LocalConfig,
    Socks5Config, UdpPolicy,
};
use maverick_core::{ClientConfig, Mode, SecretString, ServerConfig};
use std::fs;
use std::path::{Path, PathBuf};

const GENERATED_CLIENT_CONFIG: &str = "client.generated.yaml";
const GENERATED_SERVER_CONFIG: &str = "server.generated.yaml";

#[derive(Debug, clap::Args)]
pub(super) struct Options {
    /// Generate fixed H2 with reliable UDP. Required for direct use in H2-only builds.
    #[arg(long, conflicts_with_all = ["quiche_h3", "auto_h3", "relay"])]
    h2: bool,
    /// Defaults to native_required for fixed H3 and allow_reliable otherwise.
    #[arg(long, value_parser = ["native_required", "allow_reliable"])]
    udp_policy: Option<String>,
    /// Generate fixed H3 with native UDP in an H3-capable build.
    #[arg(long)]
    quiche_h3: bool,
    /// Generate a dual server and automatic client (the direct default).
    #[arg(long, conflicts_with_all = ["quiche_h3", "relay"])]
    auto_h3: bool,
    /// Generate an H2 intermediary pair with mandatory origin protection.
    #[arg(long, conflicts_with = "quiche_h3", requires_all = ["origin_name", "origin_cert"])]
    relay: bool,
    /// Server name on the origin certificate behind the intermediary.
    #[arg(long, requires = "relay")]
    origin_name: Option<String>,
    /// Owner-verified public leaf certificate, used to derive the origin pin.
    #[arg(long, requires = "relay")]
    origin_cert: Option<PathBuf>,
    /// Optional private CA roots for the inner origin.
    #[arg(long, requires = "relay")]
    origin_ca: Option<PathBuf>,
}
pub(super) fn run(options: Options) -> Result<()> {
    let Options {
        h2,
        udp_policy,
        quiche_h3,
        auto_h3,
        relay,
        origin_name,
        origin_cert,
        origin_ca,
    } = options;
    let auto_h3 = auto_h3 || (!h2 && !quiche_h3 && !relay);
    anyhow::ensure!(
        !(quiche_h3 || auto_h3) || cfg!(feature = "experimental-h3"),
        "default dual/auto and --quiche-h3/--auto-h3 require a build with --features experimental-h3; use --h2 for an H2-only build"
    );
    // Check both outputs before generating a new pair of credentials.
    // create_new below still prevents overwriting a concurrent writer.
    for path in [GENERATED_CLIENT_CONFIG, GENERATED_SERVER_CONFIG] {
        match fs::symlink_metadata(path) {
            Ok(_) => anyhow::bail!(
                "{path} already exists; generate the configuration pair in an empty directory"
            ),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err).with_context(|| format!("inspect {path}")),
        }
    }
    let secret = SecretString::generate();
    let mut client = starter(ClientServerConfig {
        address: "example.com:443".into(),
        server_name: "example.com".into(),
        tunnel_path: "/assets/upload".into(),
        credential_id: "u_example".into(),
        secret: secret.clone(),
        ca_cert: None,
        cert_pin: None,
    })?;
    client.advanced.auto_h3 = auto_h3;
    client.advanced.quiche_h3 = quiche_h3;
    client.advanced.udp_policy = Some(match udp_policy.as_deref() {
        Some("native_required") => UdpPolicy::NativeRequired,
        None if quiche_h3 => UdpPolicy::NativeRequired,
        _ => UdpPolicy::AllowReliable,
    });
    if relay {
        let certificate = fs::read(origin_cert.context("--relay requires --origin-cert")?)
            .context("read owner-supplied origin certificate")?;
        client.advanced.end_to_end = Some(EndToEndClientConfig {
            server_name: origin_name.context("--relay requires --origin-name")?,
            cert_pin: cert_pin_from_pem(&certificate)?,
            ca_cert: origin_ca,
        });
    }
    client.validate().map_err(|_| {
        anyhow::anyhow!("generated client policy is incompatible with the selected transport")
    })?;
    crate::check_config::check_client_endpoint(&client)?;
    let server = server_yaml(&client);
    ServerConfig::from_yaml_str(&server)
        .map_err(|_| anyhow::anyhow!("generated server configuration is invalid"))?;
    let client = client_yaml(&client)?;
    write_private_file(GENERATED_CLIENT_CONFIG, client)
        .with_context(|| format!("write {GENERATED_CLIENT_CONFIG}"))?;
    write_private_file(GENERATED_SERVER_CONFIG, server)
        .with_context(|| format!("write {GENERATED_SERVER_CONFIG}"))?;
    crate::report_handoff(
        std::io::stdout().lock(),
        format_args!("wrote {GENERATED_CLIENT_CONFIG} and {GENERATED_SERVER_CONFIG}"),
    )
}

pub(super) fn starter(server: ClientServerConfig) -> Result<ClientConfig> {
    let mut client = ClientConfig {
        version: 1,
        mode: Mode::Auto,
        local: LocalConfig {
            socks5: Socks5Config {
                listen: "127.0.0.1:1080".parse()?,
            },
            http_connect: Some(HttpConnectConfig {
                enabled: false,
                listen: Some("127.0.0.1:18080".parse()?),
            }),
            dns: None,
        },
        server,
        auth: Default::default(),
        advanced: Default::default(),
        log: Default::default(),
    };
    // Keep the generator's disabled H2 intermediary template. The legacy
    // YAML default for an omitted carrier is WebSocket.
    client.advanced.stealth.cdn_fronting.carrier = CdnFrontingCarrier::H2;
    Ok(client)
}

fn path_field(file: Option<&Path>) -> Result<String> {
    match file {
        Some(p) => Ok(quote(p.to_str().context("CA path must be UTF-8")?)),
        None => Ok("null".into()),
    }
}

pub(super) fn policy_name(policy: UdpPolicy) -> &'static str {
    match policy {
        UdpPolicy::AllowReliable => "allow_reliable",
        UdpPolicy::NativeRequired => "native_required",
    }
}

/// Render only the starter subset. Check the resulting settings against the
/// input so that extending either the generator or import cannot lose policy.
pub(super) fn client_yaml(config: &ClientConfig) -> Result<String> {
    let server = &config.server;
    let advanced = &config.advanced;
    let http = config
        .local
        .http_connect
        .as_ref()
        .context("missing starter HTTP settings")?;
    let policy = policy_name(
        advanced
            .udp_policy
            .context("explicit UDP policy required")?,
    );
    let mut yaml = format!(
        r#"version: 1
mode: {}

local:
  socks5:
    listen: "{}"
  http_connect:
    enabled: {}
    listen: "{}"

# Keep this file private. Edit the address and certificate name together.
server:
  address: {}
  server_name: {}
  tunnel_path: {}
  credential_id: {}
  secret: {}
  ca_cert: {}
  cert_pin: {}
"#,
        mode_name(config.mode),
        config.local.socks5.listen,
        http.enabled,
        http.listen.context("missing starter HTTP address")?,
        quote(&server.address),
        quote(&server.server_name),
        quote(&server.tunnel_path),
        quote(&server.credential_id),
        quote(server.secret.expose_secret()),
        path_field(server.ca_cert.as_deref())?,
        server
            .cert_pin
            .as_deref()
            .map(quote)
            .unwrap_or_else(|| "null".into()),
    );
    if config.auth.channel_binding.require {
        yaml.push_str("\nauth:\n  channel_binding:\n    enabled: true\n    require: true\n");
    }
    yaml.push_str("\nadvanced:\n");
    if advanced.quiche_h3 {
        yaml.push_str("  quiche_h3: true\n");
    } else if advanced.auto_h3 {
        yaml.push_str("  auto_h3: true\n");
    }
    if let Some(origin) = &advanced.end_to_end {
        yaml.push_str(&format!(
            "  end_to_end:\n    server_name: {}\n    ca_cert: {}\n    cert_pin: {}\n",
            quote(&origin.server_name),
            path_field(origin.ca_cert.as_deref())?,
            quote(&origin.cert_pin)
        ));
    }
    if !advanced.tls_key_exchange.is_preferred() {
        yaml.push_str("  tls_key_exchange: require_hybrid\n");
    }
    yaml.push_str(&format!(
        r#"  udp_policy: {policy}
  max_concurrent_flows: 256
  stealth:
    tls_fingerprint: "{}"
    cdn_fronting:
      enabled: false
      carrier: "h2"
"#,
        tls_fingerprint_name(advanced.stealth.tls_fingerprint)
    ));
    let parsed = ClientConfig::from_yaml_str(&yaml)
        .map_err(|_| anyhow::anyhow!("invalid starter client configuration"))?;
    ensure!(
        parsed.server.secret == server.secret
            && serde_json::to_value(&parsed)? == serde_json::to_value(config)?,
        "custom client settings cannot be represented by a starter profile. Use private YAML"
    );
    Ok(yaml)
}

fn server_yaml(client: &ClientConfig) -> String {
    let mut yaml = format!(
        r#"version: 1
listen: "0.0.0.0:443"

tls:
  cert_path: "./certs/fullchain.pem"
  key_path: "./certs/privkey.pem"

maverick:
  tunnel_path: {}
  max_concurrent_flows_per_user: 128

users:
  - id: {}
    name: "alice"
    secret: {}
    enabled: true

fallback:
  type: "static"
  static_dir: "./public"

# Only for requests to the optional DNS relay. No client DNS listener by default.
dns:
  upstream: "1.1.1.1:53"

metrics:
  enabled: false
  listen: "127.0.0.1:19090"

advanced:
  max_frame_size: 65536
  egress:
    allow_loopback: false
  stealth:
    cdn_fronting:
      enabled: false
      carrier: "h2"
"#,
        quote(&client.server.tunnel_path),
        quote(&client.server.credential_id),
        quote(client.server.secret.expose_secret()),
    );
    if client.advanced.quiche_h3 {
        yaml.push_str("  quiche_h3: true\n");
    } else if client.advanced.auto_h3 {
        yaml.push_str("  dual_h2_h3: true\n");
    } else if client.advanced.end_to_end.is_some() {
        yaml.push_str("  end_to_end: true\n");
    }
    yaml
}
