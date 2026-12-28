//! One local practice run, or an entirely offline check of a private client.
//! Never feed paths, YAML, errors or credentials into the shareable result.
use super::{
    check_config, client_report, config_permission_warning, local, network_runtime, NetworkService,
};
use anyhow::{bail, Result};
use maverick_core::ClientConfig;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) mod material;
mod review;

#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("review_source").args(["config", "credential_file"])))]
pub(super) struct Options {
    /// Check this private client instead of running the local practice.
    #[arg(short, long)]
    config: Option<PathBuf>,
    /// Emit one structured result. Without --private-preview, omit addresses.
    #[arg(long)]
    json: bool,
    /// Include private server names and address for local review only.
    #[arg(long, requires_all = ["review_source", "json"])]
    private_preview: bool,
    /// Show configured public certificate pins in the private review only.
    #[arg(long, requires = "private_preview")]
    show_certificate_pins: bool,
    /// Save a checked, independent client and its public certificates in a new directory.
    #[arg(long, requires = "review_source", value_name = "NEW_DIRECTORY")]
    stage: Option<PathBuf>,
    /// Stage only public certificates. Return the checked client on a private Unix socket pair.
    /// With --credential-file, read a portable v2 link on the same private channel.
    #[arg(long, requires_all = ["private_preview", "stage"])]
    session_preview: bool,
    #[command(flatten)]
    files: crate::profile::portable::Files,
    /// Check CA paths relative to the input file, as in the Mac importer.
    #[arg(long, requires = "config")]
    relative_to_config: bool,
    /// Compare against a previous private copy using its directory for CA paths.
    #[arg(long, requires = "private_preview", value_name = "OLD_CLIENT")]
    compare_with: Option<PathBuf>,
    #[command(flatten)]
    ports: review::Ports,
}

type Check<T> = std::result::Result<T, &'static str>;

pub(super) fn run(options: Options) -> Result<()> {
    let compiled_h3 = cfg!(feature = "experimental-h3");
    let offline = options.config.is_some() || options.files.credential_file.is_some();
    let mut out = json!({
        "interface":1, "version":env!("CARGO_PKG_VERSION"), "compiled_h3":compiled_h3,
        "check":if offline {"configuration"} else {"loopback"},
        "remote":"unverified", "system_routing_changed":false,
    });
    let result = match options.config.as_deref() {
        Some(path) => read(path).and_then(|input| inspect(input, &options, &mut out)),
        None if offline && options.session_preview => {
            crate::profile::portable::for_review(&options.files)
                .and_then(parse)
                .and_then(|input| inspect(input, &options, &mut out))
        }
        None if offline => Err("session"),
        None => {
            let mut paths = Vec::new();
            let result = practice(&mut paths);
            out["paths"] = Value::Array(paths);
            result
        }
    };
    out["ok"] = json!(result.is_ok());
    if let Err(reason) = result {
        out["reason"] = json!(reason);
        out["next"] = json!(advice(reason));
    }
    let reported = report(std::io::stdout().lock(), &options, &out, result, offline);
    if options.stage.is_some() && !options.session_preview && result.is_ok() {
        reported.map_err(crate::handoff_report_error)?;
    } else {
        reported?;
    }
    if let Err(reason) = result {
        bail!("doctor failed ({reason})");
    }
    Ok(())
}

fn report(
    mut writer: impl std::io::Write,
    options: &Options,
    out: &Value,
    result: Check<()>,
    offline: bool,
) -> std::io::Result<()> {
    if options.json {
        writeln!(writer, "{out}")?;
    } else {
        let program = if cfg!(feature = "experimental-h3") {
            "H2, H3 and automatic selection"
        } else {
            "H2"
        };
        writeln!(
            writer,
            "Maverick {} supports {program}.",
            env!("CARGO_PKG_VERSION")
        )?;
        if let Some(paths) = out["paths"].as_array() {
            for check in paths {
                writeln!(
                    writer,
                    "{} {} {}",
                    check["route"].as_str().unwrap_or(""),
                    check["path"].as_str().unwrap_or(""),
                    if check["ok"] == true {
                        "passed"
                    } else {
                        "failed"
                    }
                )?;
            }
        }
        if let Err(reason) = result {
            writeln!(writer, "Check failed ({reason}). {}", advice(reason))?;
        } else if offline {
            writeln!(
                writer,
                "The private client passed offline checks. Ports have not been opened."
            )?;
            if options.stage.is_some() {
                writeln!(writer, "A separate private copy is ready. In the new directory use maverick client -c client.yaml.")?;
                writeln!(
                    writer,
                    "Keep the previous directory and its credentials for recovery."
                )?;
            } else if options.relative_to_config {
                writeln!(writer, "Start with maverick client -c FILE --relative-to-config to use the same CA paths.")?;
            } else {
                writeln!(
                    writer,
                    "Start the client with maverick client -c FILE in this directory."
                )?;
            }
            match out["trust"]["roots"].as_str() {
                Some("auto_mixed") => writeln!(
                    writer,
                    "H3 uses only the supplied CA. H2 also trusts the default verification paths."
                )?,
                Some("paths_and_custom") => writeln!(
                    writer,
                    "The supplied CA is added to the default verification paths."
                )?,
                Some("custom_only") => writeln!(
                    writer,
                    "Only the supplied CA file provides server trust roots."
                )?,
                Some("default_paths") => writeln!(
                    writer,
                    "Server trust uses the TLS library's default verification paths."
                )?,
                _ => writeln!(writer, "Server trust uses the built-in WebPKI roots.")?,
            }
            if out["trust"]["outer_pin"] == true {
                writeln!(writer, "The server certificate must also match its pin.")?;
            }
            if out["trust"]["intermediary"] == "terminating" {
                writeln!(writer, "The intermediary can read tunnel contents.")?;
            }
            writeln!(
                writer,
                "Set the proxy in just the app you want to use. Check for a reply in that app."
            )?;
        } else {
            writeln!(writer, "Local practice passed. The temporary server rejected a wrong login. Valid clients received TCP and UDP replies.")?;
            writeln!(writer, "The temporary services have stopped. Next, get a private client from an operator you trust and run maverick doctor -c FILE.")?;
        }
        writeln!(writer, "Remote service and application DNS remain unverified. System routing and DNS are unchanged.")?;
    }
    writer.flush()
}

fn practice(paths: &mut Vec<Value>) -> Check<()> {
    let runtime = network_runtime(None, NetworkService::Other).map_err(|_| "runtime")?;
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(90), local::practice(paths))
            .await
            .map_err(|_| "timeout")?
    })
}

pub(super) fn read(path: &Path) -> Check<(String, ClientConfig)> {
    if !path.is_file() {
        return Err("local_io");
    }
    if config_permission_warning(path)
        .map_err(|_| "local_io")?
        .is_some()
    {
        return Err("permission");
    }
    parse(std::fs::read_to_string(path).map_err(|_| "local_io")?)
}

fn parse(yaml: String) -> Check<(String, ClientConfig)> {
    use maverick_core::config::ClientConfigIssue;
    let config = ClientConfig::from_yaml_private(&yaml).map_err(|e| match e {
        ClientConfigIssue::Credential => "credential",
        ClientConfigIssue::Unsupported => "unsupported",
        _ => "config",
    })?;
    check_config::require_cli_support(&config).map_err(|_| "unsupported")?;
    Ok((yaml, config))
}

fn inspect(
    (yaml, mut config): (String, ClientConfig),
    options: &Options,
    out: &mut Value,
) -> Check<()> {
    let changed_ports = options.ports.apply(&mut config)?;
    if check_config::client_listener_conflict(&config) {
        return Err("listener_overlap");
    }
    if config.advanced.allow_non_loopback_listeners {
        return Err("listener_scope");
    }
    let server = &config.server;
    let origin = config.advanced.end_to_end.as_ref();
    check_config::check_client_endpoint(&config).map_err(|_| "endpoint")?;
    let settings = client_report::settings(&config).map_err(|_| "unsupported")?;
    let base = if options.relative_to_config {
        options
            .config
            .as_deref()
            .and_then(Path::parent)
            .ok_or("local_io")?
    } else {
        Path::new("")
    };
    let certificates =
        |file: Option<&Path>| material::certificates(file.map(|p| base.join(p)).as_deref());
    let outer = certificates(server.ca_cert.as_deref()).map_err(|_| "outer_ca")?;
    let inner = certificates(origin.and_then(|o| o.ca_cert.as_deref())).map_err(|_| "origin_ca")?;
    let changes = options
        .compare_with
        .as_deref()
        .map(|old| {
            review::changes(old, &config, outer.as_deref(), inner.as_deref())
                .map_err(|_| "comparison")
        })
        .transpose()?;
    if let Some(dir) = &options.stage {
        let destination = if options.session_preview {
            material::Stage::Session(dir)
        } else {
            material::Stage::File(dir)
        };
        material::stage(
            destination,
            &yaml,
            &config,
            outer.as_deref(),
            inner.as_deref(),
            changed_ports,
        )?;
    }
    out["staged"] = json!(options.stage.is_some());
    if options.session_preview {
        out["session_frame"] = json!(1);
    }
    out["trust"] = json!({
        "roots":review::roots(&config),
        "outer_ca":outer.is_some(), "outer_pin":server.cert_pin.is_some(),
        "origin_ca":inner.is_some(), "origin_pin":origin.is_some(),
        "intermediary":settings["configured"]["intermediary"]
    });
    out["configured"] = settings["configured"].clone();
    out["port_availability"] = json!("unverified");
    if options.private_preview {
        // Show the choice for a new authentication at review time. Never
        // serialize the selected identity, material or an operator's epoch.
        use maverick_core::config::{select_client_credential, ClientCredentialSelection};
        use time::{format_description::well_known::Rfc3339, OffsetDateTime};

        let now = OffsetDateTime::now_utc();
        let rotation = &config.auth.rotation;
        let choice = select_client_credential(server, rotation, now).map_err(|_| "credential")?;
        let next_at = rotation
            .next
            .as_ref()
            .map(|next| OffsetDateTime::parse(&next.not_before, &Rfc3339))
            .transpose()
            .map_err(|_| "credential")?
            .map(OffsetDateTime::unix_timestamp);
        out["private"] = json!({"address":server.address, "name":server.server_name,
            "credential_schedule": {
                "checked_at": now.unix_timestamp(),
                "automatic": rotation.auto_switch,
                "next_at": next_at,
                "next_referenced": rotation.next_credential_id.is_some(),
                "using_next": choice.selection == ClientCredentialSelection::Next
            },
            "origin":origin.map(|o|&o.server_name), "listeners":review::listeners(&config),
            "key_exchange":config.advanced.tls_key_exchange.as_str(),
            "binding_enabled":config.auth.channel_binding.enabled,
            "binding_required":config.auth.channel_binding.require, "changes":changes,
            "root_environment":std::env::var_os("SSL_CERT_FILE").is_some()
                || std::env::var_os("SSL_CERT_DIR").is_some()});
        if options.show_certificate_pins {
            out["private"]["server_pin"] = json!(server.cert_pin);
            out["private"]["origin_pin"] = json!(origin.map(|o| &o.cert_pin));
        }
    }
    Ok(())
}

fn advice(reason: &str) -> &'static str {
    match reason {
        "session" => "Use the matching app and its private review channel.",
        "local_io" => "Choose a readable private client file.",
        "permission" => "Use an owner-only client file (chmod 600 on Unix).",
        "credential" => "Request the full client profile with the current credential and any scheduled replacement.",
        "unsupported" => "Check this build's transport support. Packet mode needs a separate host.",
        "endpoint" => "Ask the operator to check the server address, port and certificate names.",
        "listener_scope" => "Use a loopback-only client for local practice and managed profiles.",
        "comparison" => "Check the previous private client and its public CA files. No new copy was installed.",
        "listener_disabled" => "Only change ports of listeners already enabled in this profile.",
        "listener_overlap" => "Choose different TCP ports for SOCKS and HTTP, or ask the OS to assign them.",
        "outer_ca" => "Check the server CA file against the chosen base directory. Use public PEM certificates only.",
        "origin_ca" => "Check the origin CA file against the chosen base directory. Use public PEM certificates only.",
        "conflict" => "Choose a new directory. The existing entry was left alone.",
        "save" => "Check the parent directory and free space. Keep any partial copy private and use the previous client.",
        "preservation" => "Cannot safely copy these settings. Keep using the original private YAML.",
        "loopback_h2" | "loopback_h3" | "loopback_auto" | "runtime" | "timeout" =>
            "Check local loopback access, temporary storage and the installed package. No remote server was used.",
        _ => "Use a complete, supported private client. Check it locally with check-config --kind client -c FILE.",
    }
}
