//! A fresh CLI pair for two fixed-size, sequential, one-way transfers.
use super::*;
use serde_json::Value;

// Keep the initial automatic decision in the HTTP listener's own report.
// The two bulk requests and the fresh recovery request use SOCKS.
async fn probe(p: &ObservedPair, warm: bool) -> Result<Value> {
    let start = Instant::now();
    let streams = if warm {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let app = http_connect(p.http, listener.local_addr()?).await?;
        (app, listener.accept().await?.0)
    } else {
        socks_pair(p.socks).await?
    };
    let setup = start.elapsed();
    let seconds = exchange(streams, BLOCK, BLOCK, 0).await?;
    soak::wait_for_idle(p.metrics, Some(0)).await?;
    Ok(json!({"setup_us":setup.as_micros(), "exchange_s":seconds,
        "bytes_each_way":BLOCK, "through_release_us":start.elapsed().as_micros()}))
}

async fn copy(
    p: &ObservedPair,
    source: Option<&std::fs::File>,
    bytes: u64,
    upload: bool,
) -> Result<Value> {
    let ids = [p.client.child.id(), p.server.child.id(), std::process::id()];
    let origin = Instant::now();
    let us = |at: Instant| at.duration_since(origin).as_micros();
    let mut opening = [origin; 5];
    let (app, target) = socks_pair_observed(p.socks, Some(&mut opening)).await?;
    // copy_interval takes the receiver first. Both ends require EOF.
    let (receiver, sender) = if upload { (target, app) } else { (app, target) };
    let work_start = Instant::now();
    let before = super::Snapshot::take(&ids);
    let clock_start = Instant::now();
    let cpu_start = soak::process_clocks(ids)?;
    let call = Instant::now();
    let (start, end, io) = efficiency::copy_interval(receiver, sender, source, bytes).await?;
    let verified = Instant::now();
    let cpu_end = soak::process_clocks(ids)?;
    let clock_end = Instant::now();
    let after = super::Snapshot::take(&ids);
    let work_end = Instant::now();
    soak::wait_for_idle(p.metrics, Some(0)).await?;
    let released = Instant::now();
    // The same CPU and work boundaries include preparation and verification.
    // Only a file transfer includes a sync and a separate full readback.
    let cpu_ms = [0, 1, 2].map(|i| cpu_end[i].elapsed_ms(cpu_start[i]));
    Ok(json!({
        "bytes":bytes, "elapsed_us":(end-start).as_micros(), "io":io,
        "cpu_ms":cpu_ms, "work":after.since(&before),
        "at_us":{
            "socks":opening.map(us), "work_before":us(work_start), "cpu_before":us(clock_start),
            "file_call":us(call), "transfer":us(start), "transfer_end":us(end),
            "synced_eof":source.map(|_|us(end)), "readback_complete":source.map(|_|us(verified)),
            "verified":us(verified), "cpu_after":us(clock_end),
            "work_after":us(work_end), "flows_released":us(released)
        }
    }))
}

fn server_counts(closed: &Value) -> Result<Value> {
    ensure!(
        closed["tcp_flows"] == 4
            && closed["authenticated_sessions"] == 4
            && closed["h3_finished_received_packets"]
                .as_u64()
                .is_some_and(|n| n > 0)
            && closed["h3_finished_sent_packets"]
                .as_u64()
                .is_some_and(|n| n > 0)
            && closed["h3_packet_queue_drops"].is_u64(),
        "expected four authenticated TCP flows and completed H3 traffic"
    );
    let mut counts = json!({"tcp_flows":closed["tcp_flows"],
        "authenticated_sessions":closed["authenticated_sessions"]});
    for key in [
        "active_connections",
        "active_flows",
        "active_pre_auth",
        "active_fallbacks",
        "fallback_requests",
        "fallback_overload_rejections",
        "connection_limit_rejections",
        "source_connection_limit_rejections",
        "pre_auth_admission_rejections",
        "unauthenticated_rejections",
        "rejected_client_hellos",
        "auth_rate_limit_rejections",
        "flow_limit_rejections",
        "target_connect_failures",
        "target_connect_timeouts",
        "target_resolution_failures",
        "target_resolution_timeouts",
    ] {
        ensure!(closed[key] == 0, "missing or nonzero server count {key}");
        counts[key] = closed[key].clone();
    }
    Ok(counts)
}

pub(super) async fn measure(
    exe: &OsStr,
    routes: [LoadRoute; 2],
    reverse: bool,
    smoke: bool,
    file: bool,
) -> Result<Value> {
    let mib = if smoke { 4 } else { 128 };
    let bytes = (mib * MIB) as u64;
    let prepare = Instant::now();
    let source = file.then(|| efficiency::file_source(bytes)).transpose()?;
    let source_us = file.then(|| prepare.elapsed().as_micros());
    let fixture = Fixture::for_transport(true, 8)?;
    let startup = Instant::now();
    // start_routes checks the selected server's exact H3 or dual readiness marker.
    let mut p = cost_pair(&fixture, exe, routes).await?;
    let startup_us = startup.elapsed().as_micros();
    // Resolve the process clock scale before taking the first work snapshot.
    soak::process_clocks([p.client.child.id(), p.server.child.id(), std::process::id()])?;
    let warm = probe(&p, true).await?;
    let first = copy(&p, source.as_ref(), bytes, reverse).await?;
    let second = copy(&p, source.as_ref(), bytes, !reverse).await?;
    let (upload, download) = if reverse {
        (first, second)
    } else {
        (second, first)
    };
    let recovery = probe(&p, false).await?;
    p.client.stop("-INT").await?;
    soak::wait_for_drained(p.metrics, true).await?;
    let closed = soak::metrics(p.metrics).await?;
    p.server.stop("-INT").await?;
    let counts = server_counts(&closed)?;
    let report: Value =
        serde_json::from_slice(&std::fs::read(fixture.directory.path().join("stats.json"))?)?;
    soak::check_relay_ends(&report, 4)?;
    let tcp = &report["tcp"];
    let selection = &report["automatic_selection"];
    let local = &report["local"];
    let http = &local["http_tcp"];
    let socks = &local["socks_tcp"];
    let initial = http
        .get("newest_admitted_path")
        .context("missing warm selection")?;
    let last = socks
        .get("newest_admitted_path")
        .context("missing recovery selection")?;
    let [route, listener] = routes;
    let pref = route.label();
    ensure!(report["configured"]["tcp_preference"] == pref && report["compiled_h3"] == true);
    ensure!(
        tcp["h3_admitted"] == 4
            && tcp["h2_admitted"] == 0
            && tcp["websocket_admitted"] == 0
            && tcp["last_admitted_carrier"] == "h3"
            && tcp["relay_ends"]["graceful"] == 4
            && report["h3_datagrams"]["finished_traffic"] == true,
        "unexpected TCP carrier, incomplete relay or missing H3 evidence"
    );
    ensure!(
        selection["h3_unavailable"] == 0
            && selection["h3_cooldown_skips"] == 0
            && selection["h3_udp_unsupported"] == 0,
        "unexpected automatic selection"
    );
    if route == LoadRoute::Auto {
        ensure!(initial == "h3_connect" && last == "h3_reuse");
    } else {
        ensure!(initial.is_null() && last.is_null());
    }
    let pool = &report["h3_pool"];
    ensure!(
        pool["connections_created"] == 1
            && pool["streams_reused"] == 3
            && pool["single_stream_peers"] == 0
            && pool["idle_replacements"] == 0
    );
    ensure!(local["http_accepted"] == 1 && local["socks_accepted"] == 3);
    ensure!(
        local["http_invalid"] == 0
            && local["socks_invalid"] == 0
            && local["handshake_timeouts"] == 0
            && local["capacity"] == 0
    );
    // The upload intentionally carries no response payload.
    ensure!(tcp["flows_with_reply"] == 3);
    for (listener, requests, replies) in [(http, 1, 1), (socks, 3, 2)] {
        ensure!(
            listener["requests"] == requests
                && listener["admitted"] == requests
                && listener["flows_with_reply"] == replies
                && listener["newest_replied_request"] == requests
                && listener["open_failures"] == 0
                && listener["active_relays"] == 0
                && listener["newest_failed_request"] == 0
                && listener["newest_interrupted_request"] == 0
                && listener["unresolved_failure_request"] == 0,
            "incomplete local transfer or recovery"
        );
    }
    Ok(json!({
        "version":report["version"], "preference":pref, "carrier":tcp["last_admitted_carrier"],
        "listener":if listener == LoadRoute::Auto {"dual"} else {"h3"}, "file":file,
        "h3_admitted":tcp["h3_admitted"], "h2_admitted":tcp["h2_admitted"],
        "initial_path":initial, "last_path":last, "automatic_selection":selection,
        "h3_pool":pool, "relay_ends":tcp["relay_ends"], "quic":transport_metrics(&closed),
        "server_counts":counts, "drained":true,
        "queue_drops":closed["h3_packet_queue_drops"], "source_us":source_us,
        "startup_us":startup_us, "warm":warm, "upload_first":reverse,
        "upload":upload, "download":download, "recovery":recovery
    }))
}
