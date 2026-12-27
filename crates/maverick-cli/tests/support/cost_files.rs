//! One fresh CLI pair and two checked, one-way file transfers per position.
use super::*;
use serde_json::Value;

async fn start(
    fixture: &Fixture,
    exe: &OsStr,
    route: LoadRoute,
) -> Result<(ObservedPair, Option<UdpSocket>)> {
    if route.uses_h3() {
        return Ok((pair(fixture, route, exe, exe, true, [None; 2]).await?, None));
    }
    // Give the automatic client an H2-only peer. Own the UDP port for the
    // entire position so no other listener can answer the initial H3 probe.
    let dir = fixture.directory.path();
    fixture.server_config_with_metrics(true)?;
    let ((mut server, address), guard) = port_guard::with_port_guard(
        async || {
            let mut server = Cli::spawn_binary(exe, dir, "server", "server.yaml", &[], None)?;
            let address = server.ready(H2_SERVER_READY).await?;
            Ok(((server, address), address))
        },
        UdpSocket::bind,
        async |(mut server, _)| server.stop("-TERM").await,
    )
    .await?;
    let metrics = server.ready(METRICS_READY).await?;
    fixture.client_config("client.yaml", address, true, Fault::None)?;
    let path = dir.join("client.yaml");
    let input = std::fs::read_to_string(&path)?;
    let auto = input.replacen(
        "  quiche_h3: false",
        "  auto_h3: true\n  udp_policy: allow_reliable",
        1,
    );
    ensure!(auto != input, "missing automatic client fixture");
    std::fs::write(path, auto)?;
    let mut client = Cli::spawn_binary(
        exe,
        dir,
        "client",
        "client.yaml",
        &["--report", "stats.json"],
        None,
    )?;
    let socks = client.ready(SOCKS_READY).await?;
    let http = client.ready(HTTP_READY).await?;
    Ok((
        ObservedPair {
            server,
            client,
            socks,
            http,
            metrics,
        },
        Some(guard),
    ))
}

// Keep the initial automatic decision in the HTTP listener's own report.
// The two file requests and the fresh recovery request use SOCKS.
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
    soak::wait_for_flows(p.metrics).await?;
    Ok(json!({"setup_us":setup.as_micros(), "exchange_s":seconds,
        "bytes_each_way":BLOCK, "through_release_us":start.elapsed().as_micros()}))
}

async fn copy(p: &ObservedPair, source: &std::fs::File, bytes: u64, upload: bool) -> Result<Value> {
    let ids = [p.client.child.id(), p.server.child.id(), std::process::id()];
    let origin = Instant::now();
    let us = |at: Instant| at.duration_since(origin).as_micros();
    let mut opening = [origin; 5];
    let (app, target) = socks_pair_observed(p.socks, Some(&mut opening)).await?;
    // file_interval takes the receiver first. Both ends require EOF.
    let (receiver, sender) = if upload { (target, app) } else { (app, target) };
    let work_start = Instant::now();
    let before = super::Snapshot::take(&ids);
    let clock_start = Instant::now();
    let cpu_start = soak::process_clocks(ids)?;
    let call = Instant::now();
    let (start, end, io) = efficiency::file_interval(receiver, sender, source, bytes).await?;
    let verified = Instant::now();
    let cpu_end = soak::process_clocks(ids)?;
    let clock_end = Instant::now();
    let after = super::Snapshot::take(&ids);
    let work_end = Instant::now();
    soak::wait_for_flows(p.metrics).await?;
    // The transfer ends after both half-closes and sync_data. The process
    // samples also include file preparation and the full readback check.
    let cpu_ms = [0, 1, 2].map(|i| cpu_end[i].elapsed_ms(cpu_start[i]));
    Ok(json!({
        "bytes":bytes, "elapsed_us":(end-start).as_micros(), "io":io,
        "cpu_ms":cpu_ms, "work":after.since(&before),
        "at_us":{
            "socks":opening.map(us), "work_before":us(work_start), "cpu_before":us(clock_start),
            "file_call":us(call), "transfer":us(start), "synced_eof":us(end),
            "readback_complete":us(verified), "cpu_after":us(clock_end),
            "work_after":us(work_end), "flows_released":origin.elapsed().as_micros()
        }
    }))
}

pub(super) async fn measure(
    exe: &OsStr,
    route: LoadRoute,
    reverse: bool,
    smoke: bool,
) -> Result<Value> {
    ensure!(route != LoadRoute::H2Rustls, "unsupported file route");
    ensure!(
        std::env::var_os("TOKIO_WORKER_THREADS").is_none(),
        "use default workers"
    );
    let mib = if smoke { 4 } else { 128 };
    let bytes = (mib * MIB) as u64;
    let prepare = Instant::now();
    let source = efficiency::file_source(bytes)?;
    let source_us = prepare.elapsed().as_micros();
    let fixture = Fixture::for_transport(route.uses_h3(), 8)?;
    let startup = Instant::now();
    let (mut p, guard) = start(&fixture, exe, route).await?;
    let startup_us = startup.elapsed().as_micros();
    let warm = probe(&p, true).await?;
    if let Some(socket) = &guard {
        let mut probe = [0; 2048];
        let (n, peer) = timeout(Duration::from_secs(1), socket.recv_from(&mut probe))
            .await
            .context("no QUIC probe at the H2-only peer")??;
        ensure!(n > 0 && peer.ip().is_loopback(), "missing local QUIC probe");
    }
    let first = copy(&p, &source, bytes, reverse).await?;
    let second = copy(&p, &source, bytes, !reverse).await?;
    let (upload, download) = if reverse {
        (first, second)
    } else {
        (second, first)
    };
    let recovery = probe(&p, false).await?;
    p.client.stop("-INT").await?;
    soak::wait_for_drained(p.metrics, true).await?;
    let closed = soak::metrics(p.metrics).await?;
    p.server.stop("-TERM").await?;
    drop(guard);
    ensure!(closed["tcp_flows"] == 4 && closed["authenticated_sessions"] == 4);
    let report: Value =
        serde_json::from_slice(&std::fs::read(fixture.directory.path().join("stats.json"))?)?;
    soak::check_relay_ends(&report, 4)?;
    let tcp = &report["tcp"];
    let selection = &report["automatic_selection"];
    let http = &report["local"]["http_tcp"];
    let socks = &report["local"]["socks_tcp"];
    let initial = &http["newest_admitted_path"];
    let last = &socks["newest_admitted_path"];
    let pref = if route == LoadRoute::H3 { "h3" } else { "auto" };
    ensure!(report["configured"]["tcp_preference"] == pref);
    ensure!(report["compiled_h3"] == true);
    ensure!(http["admitted"] == 1 && socks["admitted"] == 3);
    // The upload intentionally has no response payload.
    ensure!(tcp["flows_with_reply"] == 3 && socks["newest_replied_request"] == 3);
    if route == LoadRoute::H2 {
        ensure!(tcp["h2_admitted"] == 4 && tcp["h3_admitted"] == 0);
        ensure!(initial == "h2_fallback" && last == "h2_cooldown");
        ensure!(selection["h3_unavailable"] == 1 && selection["h3_cooldown_skips"] == 3);
    } else {
        ensure!(tcp["h3_admitted"] == 4 && tcp["h2_admitted"] == 0);
        ensure!(selection["h3_unavailable"] == 0 && selection["h3_cooldown_skips"] == 0);
        if route == LoadRoute::Auto {
            ensure!(initial == "h3_connect" && last == "h3_reuse");
        }
    }
    Ok(json!({
        "version":report["version"], "preference":pref, "carrier":tcp["last_admitted_carrier"],
        "h3_admitted":tcp["h3_admitted"], "h2_admitted":tcp["h2_admitted"],
        "initial_path":initial, "last_path":last, "automatic_selection":selection,
        "h3_pool":report["h3_pool"], "relay_ends":tcp["relay_ends"],
        "queue_drops":closed["h3_packet_queue_drops"], "source_us":source_us,
        "startup_us":startup_us, "warm":warm, "upload_first":reverse,
        "upload":upload, "download":download, "recovery":recovery
    }))
}
