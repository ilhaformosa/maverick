//! One local practice run, or an entirely offline check of a private client.
//! Never feed paths, YAML, errors or credentials into the shareable result.
use super::{
    check_config, client_report, config_permission_warning, local, network_runtime, NetworkService,
};
use anyhow::{bail, Result};
use maverick_core::ClientConfig;
use rustls::pki_types::ServerName;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

mod material;

#[derive(Debug, clap::Args)]
pub(super) struct Options {
    /// Check this private client instead of running the local practice.
    #[arg(short, long)]
    config: Option<PathBuf>,
    /// Emit one structured result. Without --private-preview, omit addresses.
    #[arg(long)]
    json: bool,
    /// Include private server names and address for local review only.
    #[arg(long, requires_all = ["config", "json"])]
    private_preview: bool,
    /// Save a checked, independent client and its public certificates in a new directory.
    #[arg(long, requires = "config", value_name = "NEW_DIRECTORY")]
    stage: Option<PathBuf>,
}

type Check<T> = std::result::Result<T, &'static str>;

pub(super) fn run(options: Options) -> Result<()> {
    let compiled_h3 = cfg!(feature = "experimental-h3");
    let offline = options.config.is_some();
    let mut out = json!({
        "interface":1, "version":env!("CARGO_PKG_VERSION"), "compiled_h3":compiled_h3,
        "check":if offline {"configuration"} else {"loopback"},
        "remote":"unverified", "system_routing_changed":false,
    });
    let result = match options.config {
        Some(path) => inspect(
            &path,
            options.stage.as_deref(),
            options.private_preview,
            &mut out,
        ),
        None => practice(),
    };
    out["ok"] = json!(result.is_ok());
    if let Err(reason) = result {
        out["reason"] = json!(reason);
        out["next"] = json!(advice(reason));
    }
    if options.json {
        println!("{out}");
    } else {
        let program = if compiled_h3 {
            "H2, H3 and automatic selection"
        } else {
            "H2"
        };
        println!("Maverick {} supports {program}.", env!("CARGO_PKG_VERSION"));
        if let Err(reason) = result {
            println!("Check failed ({reason}). {}", advice(reason));
        } else if offline {
            println!("The private client passed offline checks. Ports have not been opened.");
            if options.stage.is_some() {
                println!("A separate private copy is ready. In the new directory use maverick client -c client.yaml.");
                println!("Keep the previous directory and its credentials for recovery.");
            } else {
                println!("Start the client with maverick client -c FILE in this directory.");
            }
            if out["trust"]["intermediary"] == "terminating" {
                println!("The intermediary can read tunnel contents.");
            }
            println!(
                "Set the proxy in just the app you want to use. Check for a reply in that app."
            );
        } else {
            println!("Local practice passed. The temporary server rejected a wrong login. Valid clients received TCP and UDP replies.");
            println!("The temporary services have stopped. Next, get a private client from an operator you trust and run maverick doctor -c FILE.");
        }
        println!("Remote service and application DNS remain unverified. System routing and DNS are unchanged.");
    }
    if let Err(reason) = result {
        bail!("doctor failed ({reason})");
    }
    Ok(())
}

fn practice() -> Check<()> {
    let runtime = network_runtime(None, NetworkService::Other).map_err(|_| "runtime")?;
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(90), local::practice())
            .await
            .map_err(|_| "timeout")?
    })
}

fn endpoint_ok(address: &str) -> bool {
    if let Ok(addr) = address.parse::<std::net::SocketAddr>() {
        return addr.port() != 0;
    }
    address.rsplit_once(':').is_some_and(|(host, port)| {
        ServerName::try_from(host).is_ok() && port.parse::<u16>().is_ok_and(|p| p != 0)
    })
}

fn inspect(path: &Path, stage: Option<&Path>, preview: bool, out: &mut Value) -> Check<()> {
    if !path.is_file() {
        return Err("local_io");
    }
    if config_permission_warning(path)
        .map_err(|_| "local_io")?
        .is_some()
    {
        return Err("permission");
    }
    let yaml = std::fs::read_to_string(path).map_err(|_| "local_io")?;
    use maverick_core::config::ClientConfigIssue;
    let config = ClientConfig::from_yaml_private(&yaml).map_err(|e| match e {
        ClientConfigIssue::Credential => "credential",
        ClientConfigIssue::Unsupported => "unsupported",
        _ => "config",
    })?;
    check_config::require_cli_support(&config).map_err(|_| "unsupported")?;
    if check_config::client_listener_conflict(&config) {
        return Err("listener_overlap");
    }
    if config.advanced.allow_non_loopback_listeners {
        return Err("listener_scope");
    }
    let server = &config.server;
    let origin = config.advanced.end_to_end.as_ref();
    if !endpoint_ok(&server.address)
        || ServerName::try_from(server.server_name.as_str()).is_err()
        || origin.is_some_and(|o| ServerName::try_from(o.server_name.as_str()).is_err())
    {
        return Err("endpoint");
    }
    let settings = client_report::settings(&config).map_err(|_| "unsupported")?;
    let outer = material::certificates(server.ca_cert.as_deref()).map_err(|_| "outer_ca")?;
    let inner = material::certificates(origin.and_then(|o| o.ca_cert.as_deref()))
        .map_err(|_| "origin_ca")?;
    if let Some(dir) = stage {
        material::stage(dir, &yaml, &config, outer.as_deref(), inner.as_deref())?;
    }
    out["staged"] = json!(stage.is_some());
    out["trust"] = json!({
        "outer_ca":outer.is_some(), "outer_pin":server.cert_pin.is_some(),
        "origin_ca":inner.is_some(), "origin_pin":origin.is_some(),
        "intermediary":settings["configured"]["intermediary"]
    });
    out["configured"] = settings["configured"].clone();
    out["port_availability"] = json!("unverified");
    if preview {
        out["private"] = json!({"address":server.address, "name":server.server_name,
            "origin":origin.map(|o|&o.server_name)});
    }
    Ok(())
}

fn advice(reason: &str) -> &'static str {
    match reason {
        "local_io" => "Choose a readable private client file.",
        "permission" => "Use an owner-only client file (chmod 600 on Unix).",
        "credential" => "Ask the operator for a matching client credential.",
        "unsupported" => "Check this build's transport support. Packet mode needs a separate host.",
        "endpoint" => "Ask the operator to check the server address, port and certificate names.",
        "listener_scope" => "Use a loopback-only client for local practice and managed profiles.",
        "listener_overlap" => "Choose different TCP ports for SOCKS and HTTP, or ask the OS to assign them.",
        "outer_ca" => "Check the server CA file from this directory. Use public PEM certificates only.",
        "origin_ca" => "Check the origin CA file from this directory. Use public PEM certificates only.",
        "conflict" => "Choose a new directory. The existing entry was left alone.",
        "save" => "Check the parent directory and free space. Keep any partial copy private and use the previous client.",
        "preservation" => "Cannot safely copy these settings. Keep using the original private YAML.",
        "loopback_h2" | "loopback_h3" | "loopback_auto" | "runtime" | "timeout" =>
            "Check local loopback access, temporary storage and the installed package. No remote server was used.",
        _ => "Use a complete, supported private client. Check it locally with check-config --kind client -c FILE.",
    }
}
