//! A local parent owns one foreground CLI over its standard streams.
//! No control socket, access log, unsolicited probes or periodic reports.
use std::io::{self, Read, Write};
use std::path::Path;

use anyhow::{bail, Context, Result};
use maverick_client::{diagnostics::StartFailure, ClientHandle};
use maverick_core::ClientConfig;
use serde_json::{json, Value};

use super::client_report;

fn send(record: Value) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{record}")?;
    out.flush()?;
    Ok(())
}

pub(super) fn run(path: Option<&Path>, ephemeral_ports: bool) -> Result<()> {
    // Ordinary configuration and tracing errors may include private paths.
    // Only the fixed label is suitable for this channel.
    if let Err(error) = start(path, ephemeral_ports) {
        let reason = StartFailure::classify(&error).as_str();
        let _ = send(json!({"interface":1,"state":"error","reason":reason}));
        bail!("client control failed ({reason})");
    }
    Ok(())
}

fn start(path: Option<&Path>, ephemeral_ports: bool) -> Result<()> {
    let yaml = if let Some(path) = path {
        if super::config_permission_warning(path)?.is_some() {
            return Err(StartFailure::Permission.into());
        }
        std::fs::read_to_string(path)?
    } else {
        super::private_session::read(io::stdin().lock()).map_err(|_| StartFailure::Config)?
    };
    let mut config = ClientConfig::from_yaml_private(&yaml).map_err(|e| match e {
        maverick_core::config::ClientConfigIssue::Unsupported => StartFailure::Unsupported,
        _ => StartFailure::Config,
    })?;
    drop(yaml);
    if config.advanced.allow_non_loopback_listeners || config.advanced.experimental_tun {
        return Err(StartFailure::Unsupported.into());
    }
    // Classify an unsupported carrier before rendering the policy summary.
    maverick_client::check_runtime_support(&config)?;
    super::check_config::check_client_endpoint(&config).map_err(|_| StartFailure::Config)?;
    if ephemeral_ports {
        // Keep validation on the original profile. A temporary port must
        // not hide a conflicting listener or change its address family.
        if super::check_config::client_listener_conflict(&config) {
            return Err(StartFailure::Config.into());
        }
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
    }
    let settings = client_report::settings(&config)?;
    super::client_runtime(&config)?.block_on(async {
        let stop = maverick_client::process_stop_signal()?;
        let client = maverick_client::start_client(config).await?;
        let result = observe(&client, &settings, stop).await;
        let final_stats = client.shutdown_with_snapshot().await?;
        result?;
        send(json!({"interface":1,"state":"stopped",
            "report":client_report::summary(settings,final_stats)}))
    })
}

async fn observe(
    client: &ClientHandle,
    settings: &Value,
    stop: impl std::future::Future<Output = ()>,
) -> Result<()> {
    let listeners =
        json!({"socks": client.local_addr, "http":client.http_connect_addr, "dns":client.dns_addr});
    let status = || {
        send(
            json!({"interface":1,"state":"listening","listeners":listeners,
        "report":client_report::summary(settings.clone(),client.connection_snapshot())}),
        )
    };
    status()?;

    // Blocking stdin must not hold a Tokio worker or prevent process shutdown
    // on SIGTERM with the parent's pipe still open.
    let (tx, mut input) = tokio::sync::mpsc::channel(1);
    std::thread::Builder::new()
        .spawn(move || {
            let mut stdin = io::stdin().lock();
            let mut byte = [0];
            while stdin.read_exact(&mut byte).is_ok() {
                if tx.blocking_send(byte[0]).is_err() {
                    break;
                }
            }
        })
        .context("start controller input")?;
    tokio::pin!(stop);
    loop {
        tokio::select! {
            _ = &mut stop => break,
            command = input.recv() => match command {
                Some(b'\n') => status()?,
                Some(_) => return Err(StartFailure::Config.into()),
                None => break,
            }
        }
    }
    Ok(())
}
