#![forbid(unsafe_code)]

mod check_config;
mod client_report;
mod client_stdio;
mod doctor;
mod gen_config;
mod local;
mod operator;
mod private_session;
mod profile;
mod tun;

use profile::{run_config_uri_command, ConfigUriCommand};

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use clap::{Parser, Subcommand};
use maverick_core::config::TlsFingerprintMode;
use maverick_core::{experimental_track_registry, ClientConfig, Mode, SecretString, ServerConfig};
use maverick_server::run_server;
use operator::inspect::{inspect_rotation, key_inventory};
#[cfg(test)]
use operator::inspect::{key_inventory_report, rotation_lint_report};
use rustls::pki_types::{pem::PemObject, CertificateDer};
use sha2::{Digest, Sha256};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "maverick", version, about = "Maverick privacy proxy prototype")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Try a private loopback demo or check a supplied client offline.
    Doctor(doctor::Options),
    /// Start the configured local proxy listeners. System routing and DNS stay unchanged.
    Client {
        #[arg(short, long, required_unless_present = "session_config")]
        config: Option<PathBuf>,
        /// Resolve server and origin CA files beside the client YAML, as in doctor.
        /// Otherwise use the working directory. Absolute paths and --report are unchanged.
        #[arg(long, requires = "config", conflicts_with = "control_stdio")]
        relative_to_config: bool,
        /// Read one framed private client from the parent before accepting control messages.
        #[arg(long, requires = "control_stdio", conflicts_with = "config")]
        session_config: bool,
        #[arg(long)]
        allow_loose_permissions: bool,
        /// Report allowed and admitted SOCKS UDP carriers and the first observed target reply.
        #[arg(long)]
        diagnose_udp: bool,
        /// Report the TLS leg, version, negotiated group and handshake type.
        #[arg(long)]
        diagnose_tls: bool,
        /// Show TCP setup duration and carrier or failure category, plus local idle expirations.
        #[arg(long)]
        diagnose_tcp: bool,
        /// Write a new private JSON summary on clean shutdown. Never replaces a file.
        #[arg(long, value_name = "NEW_FILE")]
        report: Option<PathBuf>,
        /// Run for a local controller. Print status JSON at startup and on each newline.
        /// Close standard input to stop. Local addresses in the envelope are private.
        #[arg(long, conflicts_with_all=["allow_loose_permissions","diagnose_udp","diagnose_tls","diagnose_tcp","report"])]
        control_stdio: bool,
        /// Ask the OS for free ports on all enabled loopback listeners for this run.
        /// Use the addresses shown at startup. The original file stays unchanged.
        #[arg(long)]
        ephemeral_ports: bool,
    },
    /// Start the configured TLS proxy server.
    Server {
        #[arg(short, long)]
        config: PathBuf,
        #[arg(long)]
        allow_loose_permissions: bool,
        /// Save aggregate counters to a new private file on clean shutdown.
        #[arg(long, value_name = "NEW_FILE")]
        report: Option<PathBuf>,
    },
    /// Prepare a pinned direct pair and private client handoff offline.
    PreparePair(operator::Prepare),
    /// Add an independent user to a new server copy and prepare a private handoff offline.
    PrepareUser(operator::PrepareUser),
    /// Check server readiness and supplied clients without binding or dialing.
    ServerCheck(operator::Check),
    /// Check old client secrets or verify one user removal against a prior server file.
    CheckRetired(operator::Retirement),
    /// Generate a high-entropy user credential. Without --output, stdout contains the secret.
    ///
    /// Prefer --output to create a new private file. Implicit stdout is deprecated.
    /// If an existing integration needs the plaintext YAML on stdout, use --stdout
    /// and keep the stream out of terminals and logs.
    GenUser {
        #[arg(long, default_value = "user")]
        name: String,
        /// Write the plaintext user YAML to a new private file instead of stdout.
        #[arg(long, value_name = "NEW_FILE")]
        output: Option<PathBuf>,
        /// Send the plaintext user YAML, including the secret, to stdout.
        #[arg(long, conflicts_with = "output")]
        stdout: bool,
    },
    /// Compute a client cert_pin value from the first PEM certificate in a file.
    PinCert {
        #[arg(long)]
        cert: PathBuf,
    },
    /// Create private client and server YAML templates in the current directory.
    GenConfig(gen_config::Options),
    /// Validate a client or server config file.
    CheckConfig(check_config::Options),
    /// Compare a client and server YAML pair offline without printing private values.
    CheckPair {
        #[arg(long)]
        client: PathBuf,
        #[arg(long)]
        server: PathBuf,
        /// Evaluate credential selection and acceptance at this RFC3339 time.
        #[arg(long, value_name = "RFC3339")]
        at: Option<String>,
    },
    /// Dry-run config migration report. Does not rewrite files.
    MigrateConfig {
        #[arg(short, long)]
        config: PathBuf,
        #[arg(long, value_parser = ["client", "server"])]
        kind: String,
    },
    /// Print a redacted inventory of configured key and credential material.
    KeyInventory {
        #[arg(short, long)]
        config: PathBuf,
        #[arg(long, value_parser = ["client", "server"])]
        kind: String,
    },
    /// Inspect a rotation or prepare an independent replacement and retirement plan.
    RotateCredential(operator::Rotate),
    /// Print a local-only TUN dry-run plan. Does not apply system network changes.
    TunPlan(tun::TunPlanOptions),
    /// Run an approved-host-only Linux TUN helper Phase A smoke.
    TunHelperSmoke(tun::TunHelperSmokeOptions),
    /// Run a read-only TUN helper preflight. Does not apply system changes.
    TunHelperPreflight(tun::TunHelperPreflightOptions),
    /// Recover a retained TUN helper rollback journal on an approved Linux host.
    TunHelperRollback(tun::TunHelperRollbackOptions),
    /// Export, preview or import a client profile. Use export --portable for new starters.
    ConfigUri {
        #[command(subcommand)]
        command: ConfigUriCommand,
    },
    /// Inspect disabled-by-default experimental track status.
    Experimental {
        #[command(subcommand)]
        command: ExperimentalCommand,
    },
    /// Print version information.
    Version,
    /// Run a loopback-only direct TCP vs Maverick SOCKS relay micro-benchmark.
    BenchLocal(local::Bench),
    /// Prove the real product path locally with correct and wrong credentials.
    UserSmoke {
        /// Test opt-in H3 TCP; requires a build with experimental-h3.
        #[arg(long)]
        quiche_h3: bool,
    },
}

#[derive(Debug, Subcommand)]
enum ExperimentalCommand {
    /// List experiment status, gates, and local-test constraints.
    List,
}

enum NetworkService {
    DirectH2,
    DedicatedH3,
    Other,
}

// Dedicated Linux H3 needs a worker available for the socket while a
// busy relay runs. Keep the host default on a single CPU. An explicit
// Tokio setting takes precedence on both native platforms.
fn network_runtime(
    apple_workers: Option<usize>,
    service: NetworkService,
) -> Result<tokio::runtime::Runtime> {
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    let workers = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        apple_workers
    } else if cfg!(target_os = "linux") && matches!(service, NetworkService::DedicatedH3) {
        std::thread::available_parallelism()
            .ok()
            .map(|n| n.get().min(2))
    } else {
        None
    };
    if env::var_os("TOKIO_WORKER_THREADS").is_none() {
        if let Some(count) = workers {
            builder.worker_threads(count);
            // A busy H2 relay can keep the single Apple Silicon worker
            // runnable. Check for new socket events between shorter runs
            // of ready tasks so new requests can join the connection.
            if count == 1 && matches!(service, NetworkService::DirectH2) {
                builder.event_interval(31);
            }
        }
    }
    builder.enable_all().build().context("start async runtime")
}

fn client_runtime(cfg: &ClientConfig) -> Result<tokio::runtime::Runtime> {
    let workers = if cfg.advanced.end_to_end.is_some() {
        2
    } else {
        1
    };
    let service = if cfg.advanced.quiche_h3 {
        NetworkService::DedicatedH3
    } else if cfg.advanced.auto_h3 || cfg.advanced.tls_terminating_fronting_enabled() {
        NetworkService::Other
    } else {
        NetworkService::DirectH2
    };
    network_runtime(Some(workers), service)
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    // Never mix study output into the framed control protocol.
    #[cfg(feature = "experimental-h3")]
    let capture = match &cli.command {
        Commands::Client {
            control_stdio: false,
            ..
        } => maverick_core::h3_channel::start_study(false),
        Commands::Server { .. } => maverick_core::h3_channel::start_study(true),
        _ => false,
    };
    #[cfg(feature = "experimental-h3")]
    if capture {
        let result = run(cli);
        // The runtime and its drivers have exited. Only emit a complete line.
        let mut line = b"early_trace ".to_vec();
        serde_json::to_writer(&mut line, &maverick_core::h3_channel::finish_study()?)?;
        line.push(b'\n');
        anyhow::ensure!(
            line.len() <= 4 * 1024 * 1024,
            "early trace byte limit exceeded"
        );
        let mut out = std::io::stdout().lock();
        out.write_all(&line).context("write early trace")?;
        out.flush().context("flush early trace")?;
        return result;
    }
    run(cli)
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Commands::Client {
            config,
            relative_to_config,
            allow_loose_permissions,
            diagnose_udp,
            diagnose_tls,
            diagnose_tcp,
            report,
            control_stdio,
            ephemeral_ports,
            session_config: _,
        } => {
            if control_stdio {
                return client_stdio::run(config.as_deref(), ephemeral_ports);
            }
            let config = config.context("client configuration required")?;
            let cfg = read_client_config_for_start(&config, allow_loose_permissions)?;
            let mut cfg = if relative_to_config {
                cfg.with_ca_base(config.parent().context("missing client directory")?)
            } else {
                cfg
            };
            check_config::require_cli_support(&cfg)?;
            check_config::check_client_endpoint(&cfg)?;
            if ephemeral_ports {
                check_config::use_ephemeral_ports(&mut cfg)?;
            }
            init_tracing(&cfg.log.level, diagnose_udp, diagnose_tls, diagnose_tcp);
            let summary = report
                .as_ref()
                .map(|path| client_report::template(path, &cfg))
                .transpose()?;
            let snapshot =
                client_runtime(&cfg)?.block_on(maverick_client::run_client_with_snapshot(cfg))?;
            if let (Some(path), Some(template)) = (report, summary) {
                client_report::write(&path, template, snapshot)?;
            }
            Ok(())
        }
        Commands::Server {
            config,
            allow_loose_permissions,
            report,
        } => {
            let cfg = read_server_config_for_start(&config, allow_loose_permissions)?;
            init_tracing(&cfg.log.level, false, false, false);
            let service = if cfg.advanced.quiche_h3 {
                NetworkService::DedicatedH3
            } else if cfg.advanced.dual_h2_h3
                || cfg.advanced.end_to_end
                || cfg.advanced.tls_terminating_fronting_enabled()
            {
                NetworkService::Other
            } else {
                NetworkService::DirectH2
            };
            let runtime = network_runtime(Some(1), service)?;
            if let Some(path) = report {
                client_report::check_destination(&path)?;
                let counters = runtime.block_on(maverick_server::server::run_with_summary(cfg))?;
                operator::save_summary(&path, &counters)
            } else {
                runtime.block_on(run_server(cfg))
            }
        }
        Commands::PreparePair(options) => options.run(),
        Commands::PrepareUser(options) => options.run(),
        Commands::ServerCheck(options) => options.run(),
        Commands::CheckRetired(options) => options.run(),
        Commands::GenUser {
            name,
            output,
            // Clap rejects conflicting destinations. Legacy and explicit stdout share one format.
            stdout: _,
        } => {
            let secret = SecretString::generate();
            let id = format!("u_{}", random_id());
            let yaml = format!(
                "id: {id}\nname: {}\nsecret: {}\n",
                yaml_double_quoted(&name),
                secret.expose_secret()
            );
            if let Some(path) = output {
                write_private_file(path, yaml).map_err(|_| {
                    anyhow::anyhow!("cannot write private user YAML. Choose a new file in a writable private directory")
                })?;
            } else {
                // The receiving program can exit before it reads the record.
                // Do not panic or repeat any part of the credential on error.
                let mut out = std::io::stdout().lock();
                out.write_all(yaml.as_bytes())
                    .and_then(|()| out.flush())
                    .map_err(|_| anyhow::anyhow!("cannot write user YAML to stdout"))?;
            }
            Ok(())
        }
        Commands::PinCert { cert } => {
            let input = fs::read(&cert).with_context(|| format!("read {}", cert.display()))?;
            println!("{}", cert_pin_from_pem(&input)?);
            Ok(())
        }
        Commands::GenConfig(options) => gen_config::run(options),
        Commands::Doctor(options) => doctor::run(options),
        Commands::CheckConfig(options) => check_config::report(options),
        Commands::CheckPair { client, server, at } => {
            check_config::pair(&client, &server, check_time(at.as_deref())?)
        }
        Commands::MigrateConfig { config, kind } => migrate_config(&config, &kind),
        Commands::KeyInventory { config, kind } => key_inventory(&config, &kind),
        Commands::RotateCredential(options) => options.run(),
        Commands::TunPlan(options) => tun::plan(options),
        Commands::TunHelperSmoke(options) => tun::smoke(options),
        Commands::TunHelperPreflight(options) => tun::preflight(options),
        Commands::TunHelperRollback(options) => tun::rollback(options),
        Commands::ConfigUri { command } => run_config_uri_command(command),
        Commands::Experimental { command } => match command {
            ExperimentalCommand::List => {
                print_experimental_track_list();
                Ok(())
            }
        },
        Commands::Version => {
            let browser_tls = if cfg!(feature = "browser-tls") {
                "browser-tls-default,"
            } else {
                ""
            };
            let h3 = if cfg!(feature = "experimental-h3") {
                ",quiche-h3"
            } else {
                ""
            };
            // A pipeline may close its reader after the first line.
            let report = format!(
                "maverick {}\nprotocol_version: {}\n\
                 features: tls13,h2,{browser_tls}cdn-fronted-h2,socks5,http-connect,tcp-relay,dns-relay,udp-relay,static-fallback,reverse-proxy-fallback,local-metrics,config-uri,key-inventory,rotation-lint,user-smoke,udp-sessions,udp-policy{h3}\n",
                env!("CARGO_PKG_VERSION"),
                maverick_core::PROTOCOL_VERSION,
            );
            std::io::stdout()
                .write_all(report.as_bytes())
                .context("write version")
        }
        Commands::BenchLocal(options) => {
            network_runtime(None, NetworkService::Other)?.block_on(local::bench(options))
        }
        Commands::UserSmoke { quiche_h3 } => {
            network_runtime(None, NetworkService::Other)?.block_on(local::smoke(quiche_h3))
        }
    }
}

fn migrate_config(path: &Path, kind: &str) -> Result<()> {
    warn_if_config_permissions_loose(path)?;
    let input = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let report = migration_report(kind, &input)?;
    println!("migrate-config dry-run");
    println!("kind: {kind}");
    println!("config: {}", path.display());
    if report.is_empty() {
        println!("status: no changes required");
    } else {
        println!("status: defaults would be materialized");
        for item in report {
            println!("would_add: {item}");
        }
    }
    Ok(())
}

fn print_experimental_track_list() {
    for line in experimental_track_report() {
        println!("{line}");
    }
}

fn experimental_track_report() -> Vec<String> {
    let mut report = vec!["experimental-tracks".to_owned()];
    for descriptor in experimental_track_registry() {
        report.push(format!("track: {}", descriptor.track));
        report.push(format!("title: {}", descriptor.title));
        report.push(format!("status: {}", descriptor.status));
        report.push(format!(
            "build_gate: {}",
            descriptor.build_gate.unwrap_or("none")
        ));
        report.push(format!(
            "runtime_gate: {}",
            descriptor.runtime_gate.unwrap_or("none")
        ));
        report.push(format!(
            "default: {}",
            if descriptor.default_enabled {
                "on"
            } else {
                "off"
            }
        ));
        report.push(format!(
            "requires_external_test_host: {}",
            descriptor.requires_external_test_host
        ));
        report.push(format!(
            "default_security_claim: {}",
            if descriptor.no_default_security_claim {
                "excluded"
            } else {
                "included"
            }
        ));
    }
    report
}

fn check_time(at: Option<&str>) -> Result<Option<OffsetDateTime>> {
    at.map(parse_rotation_timestamp)
        .transpose()
        .map_err(|_| anyhow::anyhow!("--at requires an RFC3339 timestamp with a UTC offset"))
}

fn parse_rotation_timestamp(value: &str) -> Result<OffsetDateTime> {
    OffsetDateTime::parse(value, &Rfc3339).context("parse RFC3339 rotation timestamp")
}

fn output_parent(output: &Path) -> &Path {
    output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn check_output_parent(output: &Path) -> Result<()> {
    anyhow::ensure!(
        output_parent(output).is_dir(),
        "output parent must be an existing directory"
    );
    Ok(())
}

// The private files may already be complete when the receiving end
// stops reading. A failed status write must fail the handoff as well.
fn report_handoff(mut output: impl Write, message: impl std::fmt::Display) -> Result<()> {
    writeln!(output, "{message}")
        .and_then(|()| output.flush())
        .map_err(handoff_report_error)
}

fn handoff_report_error(_: std::io::Error) -> anyhow::Error {
    anyhow::anyhow!("Cannot report completion. Nothing deployed. Do not use any files or partial output from this attempt. Keep them private and repeat with a new output directory.")
}

// Publish one complete owner-only file. A short write (e.g. a full disk)
// must not leave a partial credential or profile at the requested name.
fn write_private_file(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> Result<()> {
    let path = path.as_ref();
    let mut pending = tempfile::NamedTempFile::new_in(output_parent(path))?;
    pending.write_all(contents.as_ref())?;
    pending.as_file().sync_all()?;
    pending
        .persist_noclobber(path)
        .map_err(|err| err.error)
        .with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

fn yaml_double_quoted(value: &str) -> String {
    use std::fmt::Write as _;

    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for ch in value.chars() {
        match ch {
            '"' | '\\' => {
                quoted.push('\\');
                quoted.push(ch);
            }
            c if c.is_control()
                || matches!(
                    c,
                    '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
                ) =>
            {
                write!(quoted, "\\u{:04X}", u32::from(ch)).expect("writing to a String");
            }
            _ => quoted.push(ch),
        }
    }
    quoted.push('"');
    quoted
}

fn parse_mode(value: &str) -> Result<Mode> {
    match value {
        "auto" => Ok(Mode::Auto),
        "stable" => Ok(Mode::Stable),
        "private" => Ok(Mode::Private),
        _ => anyhow::bail!("mode must be auto, stable, or private"),
    }
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Auto => "auto",
        Mode::Stable => "stable",
        Mode::Private => "private",
    }
}

fn tls_fingerprint_name(mode: TlsFingerprintMode) -> &'static str {
    match mode {
        TlsFingerprintMode::RustlsDefault => "rustls_default",
        TlsFingerprintMode::BrowserMimic => "browser_mimic",
    }
}

fn migration_report(kind: &str, input: &str) -> Result<Vec<String>> {
    match kind {
        "client" => {
            ClientConfig::from_yaml_str(input)?;
            migration_defaults(
                input,
                &[
                    "advanced.experimental_h3",
                    "advanced.experimental_cloudflare_ws",
                    "advanced.udp_idle_timeout_ms",
                    "advanced.shaping.enabled",
                    "advanced.experimental_ech",
                    "advanced.experimental_tun",
                    "advanced.ech_fallback_policy",
                    "advanced.crypto.offered_suites",
                    "auth.v2.enabled",
                    "auth.rotation.auto_switch",
                    "auth.rotation.next",
                ],
            )
        }
        "server" => {
            ServerConfig::from_yaml_str(input)?;
            migration_defaults(
                input,
                &[
                    "advanced.experimental_h3",
                    "advanced.experimental_cloudflare_ws",
                    "advanced.udp_idle_timeout_ms",
                    "advanced.max_concurrent_connections",
                    "advanced.max_concurrent_connections_per_source",
                    "advanced.pre_auth_max_concurrent",
                    "advanced.fallback_max_concurrent",
                    "advanced.auth_failure_window_secs",
                    "advanced.max_auth_failures_per_window",
                    "advanced.auth_failure_cache_max_entries",
                    "advanced.shaping.enabled",
                    "advanced.experimental_ech",
                    "advanced.crypto.offered_suites",
                    "auth.v2.enabled",
                ],
            )
        }
        _ => anyhow::bail!("kind must be client or server"),
    }
}

fn migration_defaults(input: &str, fields: &[&str]) -> Result<Vec<String>> {
    // Canonical typed validation already ran; this pass only inspects keys.
    let options = serde_saphyr::options! {
        with_snippet: false,
        reject_non_finite_typeless_float: false,
    };
    let value: serde_json::Value = serde_saphyr::from_str_with_options(input, options)?;
    Ok(fields
        .iter()
        .filter(|field| !yaml_has_path(&value, field))
        .map(|field| match *field {
            "advanced.experimental_h3" => "advanced.experimental_h3=false".to_owned(),
            "advanced.experimental_cloudflare_ws" => format!("{field}=false"),
            "advanced.udp_idle_timeout_ms" => "advanced.udp_idle_timeout_ms=30000".to_owned(),
            "advanced.max_concurrent_connections" => format!("{field}=2048"),
            "advanced.max_concurrent_connections_per_source" => format!("{field}=256"),
            "advanced.pre_auth_max_concurrent" => "advanced.pre_auth_max_concurrent=512".to_owned(),
            "advanced.fallback_max_concurrent" => format!("{field}=512"),
            "advanced.auth_failure_window_secs" => {
                "advanced.auth_failure_window_secs=60".to_owned()
            }
            "advanced.max_auth_failures_per_window" => {
                "advanced.max_auth_failures_per_window=24".to_owned()
            }
            "advanced.auth_failure_cache_max_entries" => {
                "advanced.auth_failure_cache_max_entries=4096".to_owned()
            }
            "advanced.shaping.enabled" => "advanced.shaping.enabled=false".to_owned(),
            "advanced.experimental_ech" => "advanced.experimental_ech=false".to_owned(),
            "advanced.experimental_tun" => "advanced.experimental_tun=false".to_owned(),
            "advanced.ech_fallback_policy" => "advanced.ech_fallback_policy=fail_closed".to_owned(),
            "advanced.crypto.offered_suites" => "advanced.crypto.offered_suites=[tls13]".to_owned(),
            "auth.v2.enabled" => "auth.v2.enabled=false".to_owned(),
            "auth.rotation.auto_switch" => "auth.rotation.auto_switch=false".to_owned(),
            "auth.rotation.next" => "auth.rotation.next=null".to_owned(),
            other => other.to_owned(),
        })
        .collect())
}

fn yaml_has_path(value: &serde_json::Value, path: &str) -> bool {
    let mut current = value;
    for segment in path.split('.') {
        let Some(next) = current.get(segment) else {
            return false;
        };
        current = next;
    }
    true
}

fn read_client_config(path: &PathBuf) -> Result<ClientConfig> {
    warn_if_config_permissions_loose(path)?;
    let input = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    ClientConfig::from_yaml_str(&input).map_err(Into::into)
}

fn read_server_config(path: &PathBuf) -> Result<ServerConfig> {
    warn_if_config_permissions_loose(path)?;
    let input = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    ServerConfig::from_yaml_str(&input).map_err(Into::into)
}

fn read_client_config_for_start(
    path: &PathBuf,
    allow_loose_permissions: bool,
) -> Result<ClientConfig> {
    enforce_config_permissions(path, allow_loose_permissions)?;
    let input = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    ClientConfig::from_yaml_str(&input).map_err(Into::into)
}

fn read_server_config_for_start(
    path: &PathBuf,
    allow_loose_permissions: bool,
) -> Result<ServerConfig> {
    enforce_config_permissions(path, allow_loose_permissions)?;
    let input = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    ServerConfig::from_yaml_str(&input).map_err(Into::into)
}

fn warn_if_config_permissions_loose(path: &Path) -> Result<()> {
    if let Some(warning) = config_permission_warning(path)? {
        eprintln!("{warning}");
    }
    Ok(())
}

fn enforce_config_permissions(path: &Path, allow_loose_permissions: bool) -> Result<()> {
    if let Some(warning) = config_permission_warning(path)? {
        if allow_loose_permissions {
            eprintln!("{warning}");
            return Ok(());
        }
        anyhow::bail!(
            "{}; refusing to start without --allow-loose-permissions",
            warning
        );
    }
    Ok(())
}

fn config_permission_warning(path: &Path) -> Result<Option<String>> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let metadata = fs::metadata(path)
            .with_context(|| format!("inspect permissions {}", path.display()))?;
        let mode = metadata.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Ok(Some(format!(
                "warning: {} is accessible by group/other users; consider chmod 600",
                path.display()
            )));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(None)
}

fn init_tracing(level: &str, diagnose_udp: bool, diagnose_tls: bool, diagnose_tcp: bool) {
    let filter = EnvFilter::try_from_default_env()
        .or_else(|_| EnvFilter::try_new(level))
        .unwrap_or_else(|_| EnvFilter::new("info"));
    // Announce the actual loopback ports once even with quiet diagnostics.
    // Control mode returns before tracing is initialized.
    let filter = filter.add_directive(
        "maverick::local_listener=info"
            .parse()
            .expect("listener directive"),
    );
    let tcp_filter = if diagnose_tcp {
        "maverick::tcp_open=debug"
    } else {
        "maverick::tcp_open=off"
    };
    let filter = filter.add_directive(tcp_filter.parse().expect("static TCP log directive"));
    let udp_filter = if diagnose_udp {
        "maverick::socks_udp=debug"
    } else {
        "maverick::socks_udp=off"
    };
    let tls_filter = if diagnose_tls {
        "maverick::tls_handshake=debug"
    } else {
        "maverick::tls_handshake=off"
    };
    let filter = filter.add_directive(tls_filter.parse().expect("static TLS log directive"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            filter.add_directive(udp_filter.parse().expect("static UDP log directive")),
        )
        .with_target(false)
        .try_init();
}

fn random_id() -> String {
    use rand::TryRng;

    let mut bytes = [0u8; 9];
    rand::rngs::SysRng
        .try_fill_bytes(&mut bytes)
        .expect("OS random generator failed");
    URL_SAFE_NO_PAD.encode(bytes)
}

fn cert_pin_from_pem(input: &[u8]) -> Result<String> {
    let cert = CertificateDer::from_pem_slice(input).context("parse certificate PEM")?;
    let digest = Sha256::digest(cert.as_ref());
    Ok(format!("sha256/{}", URL_SAFE_NO_PAD.encode(digest)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn warns_for_group_readable_config() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        fs::write(&path, "version: 1\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(config_permission_warning(&path).unwrap().is_some());

        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(config_permission_warning(&path).unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn start_config_permission_gate_requires_explicit_override() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        fs::write(&path, "version: 1\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

        assert!(enforce_config_permissions(&path, false).is_err());
        assert!(enforce_config_permissions(&path, true).is_ok());
    }

    #[test]
    fn computes_cert_pin_from_pem() {
        let certified = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let pin = cert_pin_from_pem(certified.cert.pem().as_bytes()).unwrap();
        assert!(pin.starts_with("sha256/"));
        assert_eq!(pin.len(), "sha256/".len() + 43);
    }

    #[test]
    fn experimental_list_command_parses() {
        let cli = Cli::try_parse_from(["maverick", "experimental", "list"]).unwrap();
        match cli.command {
            Commands::Experimental {
                command: ExperimentalCommand::List,
            } => {}
            _ => panic!("expected experimental list command"),
        }
    }

    #[test]
    fn experimental_track_report_is_default_off_and_secret_free() {
        let rendered = experimental_track_report().join("\n");
        assert!(rendered.contains("track: h3_quic_carrier"));
        assert!(rendered.contains("track: ech"));
        assert!(rendered.contains("track: blinded_credential_lookup"));
        assert!(rendered.contains("build_gate: blinded-lookup-experimental"));
        assert!(rendered.contains("default: off"));
        assert!(rendered.contains("default_security_claim: excluded"));
        assert!(rendered.contains("requires_external_test_host: true"));
        assert!(!rendered.contains("default: on"));
        assert!(!rendered.contains("mv1_"));
        assert!(!rendered.contains("[REDACTED]"));
    }

    #[test]
    fn migration_report_lists_missing_v2_defaults() {
        let secret = SecretString::generate();
        let input = format!(
            r#"
version: 1
mode: auto
local:
  socks5:
    listen: "127.0.0.1:1080"
server:
  address: "example.com:443"
  server_name: "example.com"
  tunnel_path: "/assets/upload"
  credential_id: "u_abc123"
  secret: "{}"
"#,
            secret.expose_secret()
        );
        let report = migration_report("client", &input).unwrap();
        assert!(report.contains(&"advanced.experimental_h3=false".to_owned()));
        assert!(report.contains(&"advanced.experimental_cloudflare_ws=false".to_owned()));
        assert!(!report
            .iter()
            .any(|line| line.contains("max_concurrent_connections")));
        assert!(report.contains(&"advanced.udp_idle_timeout_ms=30000".to_owned()));
        assert!(report.contains(&"advanced.shaping.enabled=false".to_owned()));
        assert!(report.contains(&"advanced.experimental_ech=false".to_owned()));
        assert!(report.contains(&"advanced.experimental_tun=false".to_owned()));
        assert!(report.contains(&"advanced.ech_fallback_policy=fail_closed".to_owned()));
        assert!(report.contains(&"advanced.crypto.offered_suites=[tls13]".to_owned()));
        assert!(report.contains(&"auth.v2.enabled=false".to_owned()));
        assert!(report.contains(&"auth.rotation.auto_switch=false".to_owned()));
        assert!(report.contains(&"auth.rotation.next=null".to_owned()));
        assert!(!report.iter().any(|line| line.contains("mv1_")));
    }

    #[test]
    fn migration_report_accepts_non_finite_text_in_string_fields() {
        let secret = SecretString::generate();
        for credential in [
            ".nan", ".NaN", ".inf", "-.inf", "1e999", "\".inf\"", "ordinary",
        ] {
            let input = format!(
                "version: 1\nmode: auto\nlocal:\n  socks5:\n    listen: \"127.0.0.1:1080\"\nserver:\n  address: \"example.com:443\"\n  server_name: \"example.com\"\n  tunnel_path: \"/assets/upload\"\n  credential_id: {credential}\n  secret: \"{}\"\nauth:\n  v2:\n    enabled: false\n",
                secret.expose_secret()
            );
            ClientConfig::from_yaml_str(&input).expect("valid typed string configuration");
            let report = migration_report("client", &input).expect("migration presence check");
            assert!(report.contains(&"advanced.experimental_h3=false".to_owned()));
            assert!(!report.contains(&"auth.v2.enabled=false".to_owned()));
            assert!(!report
                .iter()
                .any(|line| line.contains(secret.expose_secret())));
        }
    }

    #[test]
    fn cli_canonical_yaml_entrypoints_reject_v2_before_v1_deserialization() {
        let client = "version: 2\nprofile:\n  endpoints: []\n";
        let server = "version: 2\nservice:\n  listeners: []\n";

        assert_eq!(
            migration_report("client", client).unwrap_err().to_string(),
            "configuration error: unsupported configuration version"
        );
        assert_eq!(
            migration_report("server", server).unwrap_err().to_string(),
            "configuration error: unsupported configuration version"
        );
    }

    #[test]
    fn server_migration_report_lists_auth_limit_defaults() {
        let secret = SecretString::generate();
        let input = format!(
            r#"
version: 1
listen: "127.0.0.1:443"
tls:
  cert_path: "./cert.pem"
  key_path: "./key.pem"
maverick:
  tunnel_path: "/assets/upload"
users:
  - id: "u_abc123"
    secret: "{}"
    enabled: true
fallback:
  type: "static"
  static_dir: "./public"
  index: "index.html"
"#,
            secret.expose_secret()
        );
        let report = migration_report("server", &input).unwrap();
        let defaults = ServerConfig::from_yaml_str(&input).unwrap().advanced;
        let configured = format!(
            "{input}advanced:\n  experimental_cloudflare_ws: false\n  max_concurrent_connections: 2049\n  max_concurrent_connections_per_source: 255\n  fallback_max_concurrent: 511\n"
        );
        let explicit = migration_report("server", &configured).unwrap();
        for (field, value) in [
            (
                "experimental_cloudflare_ws",
                defaults.experimental_cloudflare_ws.to_string(),
            ),
            (
                "max_concurrent_connections",
                defaults.max_concurrent_connections.to_string(),
            ),
            (
                "max_concurrent_connections_per_source",
                defaults.max_concurrent_connections_per_source.to_string(),
            ),
            (
                "fallback_max_concurrent",
                defaults.fallback_max_concurrent.to_string(),
            ),
        ] {
            assert!(report.contains(&format!("advanced.{field}={value}")));
            assert!(!explicit
                .iter()
                .any(|item| item.starts_with(&format!("advanced.{field}="))));
        }
        assert!(report.contains(&"advanced.pre_auth_max_concurrent=512".to_owned()));
        assert!(report.contains(&"advanced.auth_failure_window_secs=60".to_owned()));
        assert!(report.contains(&"advanced.max_auth_failures_per_window=24".to_owned()));
        assert!(report.contains(&"advanced.auth_failure_cache_max_entries=4096".to_owned()));
        assert!(!report.iter().any(|line| line.contains("mv1_")));
    }

    #[test]
    fn client_key_inventory_is_redacted() {
        let secret = SecretString::generate();
        let next_secret = SecretString::generate();
        let input = format!(
            r#"
version: 1
mode: auto
local:
  socks5:
    listen: "127.0.0.1:1080"
server:
  address: "example.com:443"
  server_name: "example.com"
  tunnel_path: "/assets/upload"
  credential_id: "u_sensitive_client_2026"
  secret: "{}"
auth:
  rotation:
    active_epoch: "202607"
    next_credential_id: "u_sensitive_next_2026"
    auto_switch: true
    next:
      id: "u_sensitive_next_2026"
      secret: "{}"
      not_before: "2026-07-15T00:00:00Z"
"#,
            secret.expose_secret(),
            next_secret.expose_secret()
        );
        let report = key_inventory_report("client", &input).unwrap();
        let rendered = report.join("\n");
        assert!(rendered.contains("credential_secret: [REDACTED]"));
        assert!(rendered.contains("rotation_auto_switch: true"));
        assert!(rendered.contains("rotation_next_secret: [REDACTED]"));
        assert!(rendered.contains("u_se...26"));
        assert!(!rendered.contains(secret.expose_secret()));
        assert!(!rendered.contains(next_secret.expose_secret()));
        assert!(!rendered.contains("u_sensitive_client_2026"));
        assert!(!rendered.contains("u_sensitive_next_2026"));
    }

    #[test]
    fn server_key_inventory_is_redacted() {
        let secret = SecretString::generate();
        let previous_secret = SecretString::generate();
        let input = format!(
            r#"
version: 1
listen: "127.0.0.1:8443"
tls:
  cert_path: "./cert.pem"
  key_path: "./key.pem"
maverick:
  tunnel_path: "/assets/upload"
users:
  - id: "u_sensitive_server_2026"
    name: "alice"
    secret: "{}"
    enabled: true
    rotation:
      previous:
        - id: "u_sensitive_previous_2026"
          secret: "{}"
          not_before: "2026-06-01T00:00:00Z"
          not_after: "2026-07-01T00:00:00Z"
      next:
        id: "u_sensitive_next_2026"
        not_before: "2026-07-01T00:00:00Z"
fallback:
  type: "static"
  static_dir: "./public"
"#,
            secret.expose_secret(),
            previous_secret.expose_secret()
        );
        let report = key_inventory_report("server", &input).unwrap();
        let rendered = report.join("\n");
        assert!(rendered.contains("tls_private_key: configured"));
        assert!(rendered.contains("active_secret=[REDACTED]"));
        assert!(rendered.contains("secret=[REDACTED]"));
        assert!(!rendered.contains(secret.expose_secret()));
        assert!(!rendered.contains(previous_secret.expose_secret()));
        assert!(!rendered.contains("u_sensitive_server_2026"));
        assert!(!rendered.contains("u_sensitive_previous_2026"));
        assert!(!rendered.contains("u_sensitive_next_2026"));
    }

    fn rotation_example() -> (String, SecretString, SecretString) {
        let secret = SecretString::generate();
        let previous_secret = SecretString::generate();
        let input = format!(
            r#"
version: 1
listen: "127.0.0.1:8443"
tls:
  cert_path: "./cert.pem"
  key_path: "./key.pem"
maverick:
  tunnel_path: "/assets/upload"
users:
  - id: "u_sensitive_server_2026"
    name: "alice"
    secret: "{}"
    enabled: true
    rotation:
      previous:
        - id: "u_sensitive_previous_2026"
          secret: "{}"
          not_before: "2026-06-01T00:00:00Z"
          not_after: "2026-06-20T00:00:00Z"
      next:
        id: "u_sensitive_next_2026"
        not_before: "2026-06-15T00:00:00Z"
fallback:
  type: "static"
  static_dir: "./public"
"#,
            secret.expose_secret(),
            previous_secret.expose_secret()
        );
        (input, secret, previous_secret)
    }

    #[test]
    fn rotation_lint_matches_the_server_at_fractional_boundaries() {
        let input = rotation_example()
            .0
            .replace("2026-06-01T00:00:00Z", "2026-06-01T02:00:00.900+02:00")
            .replace("2026-06-20T00:00:00Z", "2026-06-01T00:00:01.700Z")
            .replace("2026-06-15T00:00:00Z", "2026-06-01T00:00:00.900Z");
        let cfg = ServerConfig::from_yaml_str(&input).unwrap();
        let users = maverick_server::users::UserStore::new(&cfg.users).unwrap();
        for (when, previous, next) in [
            ("2026-05-31T23:59:59.999Z", "pending", "scheduled"),
            (
                "2026-06-01T00:00:00Z",
                "active_overlap",
                "ready_for_promotion",
            ),
            (
                "2026-06-01T00:00:00.500Z",
                "active_overlap",
                "ready_for_promotion",
            ),
            ("2026-06-01T00:00:01Z", "expired", "ready_for_promotion"),
        ] {
            let at = parse_rotation_timestamp(when).unwrap();
            let report = rotation_lint_report(&cfg, None, at).unwrap().join("\n");
            assert!(report.contains("start of each stated second"));
            assert!(report.contains(&format!("state={previous} ")), "{when}");
            assert!(report.contains(&format!("state={next} ")), "{when}");
            let accepted = users
                .lookup_secret("u_sensitive_previous_2026", at.unix_timestamp())
                .is_some();
            assert_eq!(accepted, previous == "active_overlap");
        }

        let empty = input.replace("00:00:01.700Z", "00:00:00.950Z");
        let cfg = ServerConfig::from_yaml_str(&empty).unwrap();
        let at = parse_rotation_timestamp("2026-06-01T00:00:00.920Z").unwrap();
        let report = rotation_lint_report(&cfg, None, at).unwrap().join("\n");
        assert!(report.contains("state=empty_window"));
        assert!(report.contains("warning: previous_credential_empty_window"));
        assert!(!report.contains("u_sensitive"));
    }

    #[test]
    fn rotation_lint_reports_windows_without_leaking_secrets() {
        let (input, secret, previous_secret) = rotation_example();
        let cfg = ServerConfig::from_yaml_str(&input).unwrap();
        let now = parse_rotation_timestamp("2026-06-26T12:00:00Z").unwrap();
        let report = rotation_lint_report(&cfg, Some("u_sensitive_server_2026"), now).unwrap();
        let rendered = report.join("\n");
        assert!(rendered.contains("warnings: 2"));
        assert!(!rendered.contains("start of each stated second"));
        assert!(rendered.contains("state=expired"));
        assert!(rendered.contains("state=ready_for_promotion"));
        assert!(rendered.contains("secret=[REDACTED]"));
        assert!(!rendered.contains(secret.expose_secret()));
        assert!(!rendered.contains(previous_secret.expose_secret()));
        assert!(!rendered.contains("u_sensitive_server_2026"));
        assert!(!rendered.contains("u_sensitive_previous_2026"));
        assert!(!rendered.contains("u_sensitive_next_2026"));
    }

    #[test]
    fn disabled_rotation_reports_time_without_granting_access() {
        let (input, _, _) = rotation_example();
        let mut cfg = ServerConfig::from_yaml_str(&input).unwrap();
        let now = parse_rotation_timestamp("2026-06-16T00:00:00Z").unwrap();
        for enabled in [true, false] {
            cfg.users[0].enabled = enabled;
            let report = rotation_lint_report(&cfg, None, now).unwrap().join("\n");
            assert!(report.contains("state=active_overlap"));
            assert!(report.contains("state=ready_for_promotion"));
            assert_eq!(
                report.contains("disabled_user_has_rotation_state"),
                !enabled
            );
            assert_eq!(
                report.contains("Window states describe timing only"),
                !enabled
            );
        }
    }

    #[test]
    fn rotation_lint_unknown_user_is_redacted() {
        let secret = SecretString::generate();
        let input = format!(
            r#"
version: 1
listen: "127.0.0.1:8443"
tls:
  cert_path: "./cert.pem"
  key_path: "./key.pem"
maverick:
  tunnel_path: "/assets/upload"
users:
  - id: "u_sensitive_server_2026"
    name: "alice"
    secret: "{}"
    enabled: true
fallback:
  type: "static"
  static_dir: "./public"
"#,
            secret.expose_secret()
        );
        let cfg = ServerConfig::from_yaml_str(&input).unwrap();
        let now = parse_rotation_timestamp("2026-06-26T12:00:00Z").unwrap();
        let err = rotation_lint_report(&cfg, Some("u_sensitive_missing_2026"), now)
            .unwrap_err()
            .to_string();
        assert!(err.contains("u_se...26"));
        assert!(!err.contains("u_sensitive_missing_2026"));
        assert!(!err.contains(secret.expose_secret()));
    }
}
