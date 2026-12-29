//! Only allowlisted values enter the optional JSON file. Do not serialize
//! ClientConfig, log lines, private paths or errors into this report.
use anyhow::{bail, Result};
use maverick_client::diagnostics::{
    AutomaticTcpPath, ConnectionSnapshot, ListenerTcpSnapshot, ObservationTime, OpenFailure,
    TcpRelayEnds,
};
use maverick_client::transport::{TransportKind, UdpRoute};
use maverick_client::udp_session::UdpCarrier;
use maverick_core::{ClientConfig, Mode};
use serde_json::{json, Value};
use std::{io::Write, path::Path};

fn dns_listener(config: &ClientConfig) -> bool {
    config.local.dns.as_ref().is_some_and(|dns| dns.enabled)
}

fn client_shaping(config: &ClientConfig) -> bool {
    config.mode != Mode::Stable && config.advanced.shaping.enabled
}

pub(super) fn print_privacy(mut out: impl Write, config: &ClientConfig) -> std::io::Result<()> {
    writeln!(
        out,
        "scope: applications using the configured local listeners only"
    )?;
    writeln!(out, "system-wide routing and DNS: unchanged")?;
    writeln!(
        out,
        "local UDP DNS relay configured: {}",
        dns_listener(config)
    )?;
    writeln!(
        out,
        "target names sent to the proxy: resolved at the server"
    )?;
    writeln!(
        out,
        "DNS already performed by applications: outside the tunnel"
    )?;
    writeln!(out, "actual application DNS path: unverified (offline)")?;
    writeln!(
        out,
        "server visibility: target addresses and any plaintext application data"
    )?;
    if config.advanced.end_to_end.is_some() {
        writeln!(
            out,
            "intermediary: inner TLS required, timing, volume and origin name remain visible"
        )?;
    } else if config.advanced.tls_terminating_fronting_enabled() {
        writeln!(out, "intermediary: provider can read tunnel contents")?;
    }
    writeln!(out, "encrypted ClientHello: unavailable")?;
    writeln!(
        out,
        "client shaping enabled for this mode: {}",
        client_shaping(config)
    )?;
    writeln!(out, "peer mode agreement: unverified")
}

pub(super) fn template(path: &Path, config: &ClientConfig) -> Result<Value> {
    check_destination(path)?;
    settings(config)
}

pub(super) fn check_destination(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => bail!("diagnostic report already exists, choose a new file"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => bail!("cannot inspect diagnostic report destination"),
    }
    super::check_output_parent(path)
}

pub(super) fn settings(config: &ClientConfig) -> Result<Value> {
    let (route, _) = super::check_config::client_policy(config)?;
    Ok(json!({
        "schema": 1,
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "compiled_h3":cfg!(feature="experimental-h3"),
        "configured": {
            "tcp_route":route,
            "tcp_preference": if config.advanced.auto_h3 { "auto" } else {
                maverick_client::transport::default_transport_kind(config).as_str()
            },
            "intermediary":if config.advanced.end_to_end.is_some() { "protected" }
                else if config.advanced.tls_terminating_fronting_enabled() { "terminating" }
                else { "none" },
            "udp_allowed":UdpRoute::configured(config).allowed(),
            "tls_key_exchange":config.advanced.tls_key_exchange.as_str(),
            "local_dns_relay":dns_listener(config),
            "system_routing_changed":false,
            "application_dns_path":"unverified",
            "client_shaping":client_shaping(config),
        }
    }))
}

pub(super) fn summary(mut report: Value, stats: ConnectionSnapshot) -> Value {
    let now = std::time::Instant::now();
    let event = |time: Option<ObservationTime>| {
        time.map(|t| {
            json!({
                "sequence":t.sequence, "age_ms":now.saturating_duration_since(t.at).as_millis()
            })
        })
    };
    let activity = stats.activity;
    report["activity"] = json!({
        "local_accepted":event(activity.local_accepted),
        "local_failed":event(activity.local_failed),
        "dns_reply":event(activity.dns_reply),
        "tcp_requested":event(activity.tcp_requested),
        "tcp_admitted":event(activity.tcp_admitted),
        "tcp_failed":event(activity.tcp_failed),
        "tcp_first_reply":event(activity.tcp_first_reply),
        "tcp_reset":event(activity.tcp_reset),
        "tcp_interrupted":event(activity.tcp_interrupted),
        "tcp_idle_timeout":event(activity.tcp_idle_timeout),
        "udp_admitted":event(activity.udp_admitted),
        "udp_failed":event(activity.udp_failed),
        "udp_first_reply":event(activity.udp_first_reply),
        "udp_first_delivery":event(activity.udp_first_delivery),
        "h3_unavailable":event(activity.h3_unavailable),
        "h3_cooldown_skip":event(activity.h3_cooldown_skip),
        "h3_udp_unsupported":event(activity.h3_udp_unsupported),
    });
    let relay_ends = |ends: TcpRelayEnds| {
        json!({
            "graceful":ends.graceful,
            "reset":ends.reset,
            "interrupted":ends.interrupted,
            "idle_timeouts":ends.idle_timeouts,
            "cancelled":ends.cancelled,
            "failures_after_reply":ends.failures_after_reply,
        })
    };
    let listener_tcp = |tcp: ListenerTcpSnapshot| {
        json!({
            "requests":tcp.requests,
            "latest_request_state":tcp.latest_request_state.map(|state| state.as_str()),
            "newest_local_write_error_request":tcp.newest_local_write_error_request,
            "handshake_recovery_pending":tcp.handshake_recovery_pending(),
            "admitted":tcp.admitted,
            "flows_with_reply":tcp.flows_with_reply,
            "open_failures":tcp.open_failures,
            "active_relays":tcp.active_relays,
            "newest_admitted_request":tcp.newest_admitted_request,
            "newest_admitted_path":tcp.newest_admitted_path.map(AutomaticTcpPath::as_str),
            "newest_failure_path":tcp.newest_failure_path.map(AutomaticTcpPath::as_str),
            "newest_replied_request":tcp.newest_replied_request,
            "newest_failed_request":tcp.newest_failed_request,
            "newest_failure_reason":tcp.newest_failure_reason.map(OpenFailure::as_str),
            "newest_interrupted_request":tcp.newest_interrupted_request,
            "unresolved_failure_request":tcp.unresolved_failure_request,
            "relay_ends":relay_ends(tcp.relay_ends),
        })
    };
    let local = stats.local;
    report["local"] = json!({
        "socks_tcp":listener_tcp(local.socks_tcp),
        "http_tcp":listener_tcp(local.http_tcp),
        "socks_accepted":local.socks_accepted, "http_accepted":local.http_accepted,
        "socks_invalid":local.socks_invalid, "http_invalid":local.http_invalid,
        "handshake_timeouts":local.handshake_timeouts, "capacity":local.capacity,
        "udp_invalid":local.udp_invalid, "udp_receive_errors":local.udp_receive_errors,
        "udp_send_errors":local.udp_send_errors,
        "dns_requests":local.dns_requests, "dns_replies":local.dns_replies, "dns_failures":local.dns_failures,
        "last_failure":local.last_failure.map(|f| f.as_str()),
    });
    report["tcp"] = json!({
        "requests":stats.tcp_requests,
        "active_relays":stats.active_tcp_relays,
        "h2_admitted":stats.tcp_h2, "h3_admitted":stats.tcp_h3,
        "websocket_admitted":stats.tcp_websocket,
        "flows_with_reply":stats.tcp_with_reply,
        "idle_timeouts":stats.tcp_idle_timeouts,
        "relay_ends":relay_ends(stats.tcp_relay_ends),
        "open_failures":stats.tcp_open_failures,
        "last_admitted_carrier":stats.last_tcp_carrier.map(TransportKind::as_str),
        "last_setup_ms":stats.last_tcp_setup.map(|d|d.as_millis()),
        "last_failure":stats.last_tcp_failure.map(OpenFailure::as_str)
    });
    let udp = stats.socks_udp;
    report["udp"] = json!({
        "h2_legacy_admitted":stats.udp_h2_legacy,
        "h2_reliable_admitted":stats.udp_h2_reliable,
        "h3_native_admitted":stats.udp_h3_native,
        "last_session_carrier":stats.last_udp_carrier.map(UdpCarrier::as_str),
        "open_failures":stats.udp_open_failures,
        "last_failure":stats.last_udp_failure.map(OpenFailure::as_str),
        "received":udp.received, "queued":udp.queued,
        "oversize":udp.oversize, "queue_full":udp.queue_full,
        "ingress_queue_full":udp.ingress_queue_full, "session_queue_full":udp.session_queue_full,
        "ingress_bytes_full":udp.ingress_bytes_full, "ingress_slots_full":udp.ingress_slots_full,
        "session_limit":udp.session_limit, "session_closed":udp.session_closed,
        "target_replies":udp.target_replies,
        "delivered_to_socket":udp.delivered_to_socket, "reply_oversize":udp.reply_oversize,
        "last_first_reply_ms":udp.last_first_reply.map(|d|d.as_millis())
    });
    #[cfg(feature = "experimental-h3")]
    {
        report["h3_datagrams"] = json!({
            "finished_traffic":stats.h3_finished_traffic,
            "datagrams_sent":stats.h3_datagrams_sent,
            "datagrams_received":stats.h3_datagrams_received,
            "datagrams_lost":stats.h3_datagrams_lost,
            "datagrams_evicted":stats.h3_datagrams_evicted,
            "datagrams_unread":stats.h3_datagrams_unread,
            "inbound_datagram_drops":stats.h3_inbound_datagram_drops,
            "outbound_datagram_drops":stats.h3_outbound_datagram_drops,
        });
    }
    report["h3_pool"] = json!({
        "connections_created":stats.h3_connections,
        "streams_reused":stats.h3_streams_reused,
        "single_stream_peers":stats.h3_single_stream_peers,
        "idle_replacements":stats.h3_idle_replacements,
    });
    report["automatic_selection"] = json!({
        "h3_unavailable":stats.h3_unavailable,
        "h3_cooldown_skips":stats.h3_cooldown_skips,
        "h3_udp_unsupported":stats.h3_udp_unsupported,
    });
    report
}

pub(super) fn write(path: &Path, settings: Value, stats: ConnectionSnapshot) -> Result<()> {
    super::write_private_file(path, serde_json::to_vec_pretty(&summary(settings, stats))?)
}
