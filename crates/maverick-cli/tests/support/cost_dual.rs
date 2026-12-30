//! Two fixed-carrier clients downloading concurrently from one dual listener.
use super::*;
use serde_json::Value;
use tokio::sync::Barrier;

const LANES: usize = 2;
const FLOWS: usize = 2 * LANES;
const REQUESTS: usize = LANES + 2; // Warm-up, downloads, recovery.
const CARRIERS: [&str; 2] = ["h2", "h3"];
const REPORTS: [&str; 2] = ["h2.json", "h3.json"];

struct Download {
    id: usize,
    began: Instant,
    first_read: Instant,
    first_block: Instant,
    last_in_load: Instant,
    received: Instant,
    done: Instant,
    cutoff_bytes: usize,
    bytes: usize,
}

async fn download(
    id: usize,
    mut app: TcpStream,
    mut target: TcpStream,
    start: Instant,
    smoke_gate: Option<&Barrier>,
) -> Result<Download> {
    let began = Instant::now();
    let cutoff = smoke_gate.is_none().then_some(start + window::LOAD);
    let tag = 0x40 + id as u8;
    let (mut input, mut output) = target.split();
    let send = async {
        let mut block = vec![tag; BLOCK];
        let mut sent = 0usize;
        while cutoff.map_or(sent < MIB, |end| Instant::now() < end) {
            block[..8].copy_from_slice(&(sent as u64).to_be_bytes());
            output.write_all(&block).await?;
            sent += BLOCK;
            // Only the small functional run synchronizes after one block.
            if let Some(gate) = smoke_gate.filter(|_| sent == BLOCK) {
                gate.wait().await;
            }
        }
        output.shutdown().await?;
        Ok::<_, anyhow::Error>(sent)
    };
    let upload = async {
        ensure!(input.read(&mut [0]).await? == 0, "unexpected upload");
        Ok::<_, anyhow::Error>(())
    };
    let receive = async {
        app.shutdown().await?;
        let mut expected = vec![tag; BLOCK];
        let mut data = vec![0; BLOCK];
        let mut result = Download {
            id,
            began,
            first_read: began,
            first_block: began,
            last_in_load: began,
            received: began,
            done: began,
            cutoff_bytes: 0,
            bytes: 0,
        };
        loop {
            let n = app.read(&mut data).await?;
            if n == 0 {
                break;
            }
            if result.bytes == 0 {
                result.first_read = Instant::now();
            }
            app.read_exact(&mut data[n..]).await?;
            expected[..8].copy_from_slice(&(result.bytes as u64).to_be_bytes());
            ensure!(data == expected, "wrong carrier, stream or block offset");
            result.bytes += BLOCK;
            result.received = Instant::now();
            if cutoff.is_none_or(|end| result.received < end) {
                result.last_in_load = result.received;
                result.cutoff_bytes = result.bytes;
            }
            if result.bytes == BLOCK {
                result.first_block = result.received;
                if let Some(gate) = smoke_gate {
                    gate.wait().await;
                }
            }
        }
        Ok::<_, anyhow::Error>(result)
    };
    let (sent, (), mut row) = tokio::try_join!(send, upload, receive)?;
    row.done = Instant::now();
    ensure!(
        sent == row.bytes && row.cutoff_bytes > 0,
        "incomplete download"
    );
    ensure!(smoke_gate.is_none() || sent == MIB);
    Ok(row)
}

fn check_report(report: &Value, role: usize, h2_reused: u64) -> Result<()> {
    let route = CARRIERS[role];
    let tcp = &report["tcp"];
    let pool = &report["h3_pool"];
    let h3 = role == 1;
    ensure!(
        report["schema"] == 1
            && report["version"] == "1.16.0"
            && report["compiled_h3"] == true
            && report["configured"]["tcp_preference"] == route
            && report["configured"]["intermediary"] == "none"
            && tcp["last_admitted_carrier"] == route,
        "unexpected client build or route"
    );
    soak::check_relay_ends(report, REQUESTS)?;
    ensure!(
        tcp["h2_admitted"] == if h3 { 0 } else { REQUESTS }
            && tcp["h3_admitted"] == if h3 { REQUESTS } else { 0 }
            && tcp["websocket_admitted"] == 0
            && tcp["flows_with_reply"] == REQUESTS
            && tcp["relay_ends"]["graceful"] == REQUESTS,
        "incomplete or misrouted TCP work"
    );
    ensure!(
        h2_reused == if h3 { 0 } else { (REQUESTS - 1) as u64 }
            && pool["connections_created"] == usize::from(h3)
            && pool["streams_reused"] == if h3 { REQUESTS - 1 } else { 0 }
            && pool["idle_replacements"] == 0
            && pool["single_stream_peers"] == 0,
        "unexpected connection reuse"
    );
    Ok(())
}

pub(super) async fn measure(
    exe: &OsStr,
    workers: usize,
    reverse: bool,
    smoke: bool,
) -> Result<Value> {
    ensure!(matches!(workers, 2 | 4) && std::env::var_os("TOKIO_WORKER_THREADS").is_none());
    let fixture = Fixture::for_transport(true, 64)?;
    let dir = fixture.directory.path();
    let (mut server, metrics) = soak::prepare_routes(
        &fixture,
        [LoadRoute::H3, LoadRoute::Auto],
        true,
        None,
        program(exe, Some(workers)),
    )
    .await?;
    // The H3 fixture sets quiche_h3 even if given an H2 route label.
    // Keep the same private credentials, endpoint and trust configuration.
    let original = std::fs::read_to_string(dir.join("client.yaml"))?;
    let h2 = original.replace("  quiche_h3: true\n", "  quiche_h3: false\n");
    ensure!(h2 != original, "missing fixed H3 setting");
    private_file(dir, "h2.yaml", h2)?;
    let order = if reverse { [1, 0] } else { [0, 1] };
    let launch = async |role: usize| -> Result<_> {
        let mut cli = Cli::spawn_command(
            program(exe, None),
            dir,
            "client",
            ["h2.yaml", "client.yaml"][role],
            &["--report", REPORTS[role]],
            None,
        )?;
        let socks = cli.ready(SOCKS_READY).await?;
        cli.ready(HTTP_READY).await?;
        Ok((cli, socks))
    };
    let mut clients = [launch(order[0]).await?, launch(order[1]).await?];
    if reverse {
        clients.reverse();
    }
    let ids = [
        clients[0].0.child.id(),
        clients[1].0.child.id(),
        server.child.id(),
        std::process::id(),
    ];
    soak::process_clocks(ids)?;
    for role in order {
        efficiency::observed_echo(clients[role].1, role as u64, Instant::now()).await?;
    }
    soak::wait_for_flows(metrics).await?;

    let ready = Arc::new(Barrier::new(FLOWS + 1));
    let gate = smoke.then(|| Arc::new(Barrier::new(2 * FLOWS)));
    let (release, armed) = tokio::sync::watch::channel(None::<Instant>);
    let mut jobs = JoinSet::new();
    for lane in 0..LANES {
        for role in order {
            let (app, target) = socks_pair(clients[role].1).await?;
            let mut clock = armed.clone();
            let ready = ready.clone();
            let gate = gate.clone();
            jobs.spawn(async move {
                ready.wait().await;
                clock.changed().await?;
                let start = (*clock.borrow()).context("missing start time")?;
                download(role * LANES + lane, app, target, start, gate.as_deref()).await
            });
        }
    }
    ready.wait().await;
    let active = soak::metrics(metrics).await?;
    ensure!(active["active_connections"] == 2 && active["active_flows"] == FLOWS);
    ensure!(active["tcp_flows"] == FLOWS + 2 && active["authenticated_sessions"] == FLOWS + 2);
    let mut downloads = Vec::with_capacity(FLOWS);
    let before = Snapshot::take(&ids);
    let cpu_before = soak::process_clocks(ids)?;
    let start = Instant::now();
    release.send(Some(start))?;
    while let Some(finished) = jobs.join_next().await {
        downloads.push(finished??);
    }
    let end = Instant::now();
    let cpu_after = soak::process_clocks(ids)?;
    let work = Snapshot::take(&ids).since(&before);
    let cpu_ms = [0, 1, 2, 3].map(|i| cpu_after[i].elapsed_ms(cpu_before[i]));
    let us = |at| window::us(at, start);
    ensure!(downloads.len() == FLOWS);
    downloads.sort_unstable_by_key(|d| d.id);
    // Use application verification times. Open sockets alone cannot establish overlap.
    let first = downloads
        .iter()
        .map(|d| d.first_block)
        .max()
        .context("missing first block")?;
    let last = downloads
        .iter()
        .map(|d| d.last_in_load)
        .min()
        .context("missing final block")?;
    ensure!(us(first) < us(last), "no common download progress interval");

    soak::wait_for_flows(metrics).await?;
    let mut recovery_us = [0; 2];
    for role in order {
        let at = Instant::now();
        efficiency::observed_echo(clients[role].1, 2 + role as u64, at).await?;
        recovery_us[role] = window::us(Instant::now(), at);
    }
    soak::wait_for_flows(metrics).await?;
    let mut peers = Vec::new();
    for (role, (cli, _)) in clients.iter_mut().enumerate() {
        cli.stop("-INT").await?;
        let h2_reused = cli
            .reader
            .take()
            .context("missing pool reader")?
            .join()
            .map_err(|_| anyhow::anyhow!("pool reader failed"))?
            .context("missing H2 shutdown count")?;
        let report: Value = serde_json::from_slice(&std::fs::read(dir.join(REPORTS[role]))?)?;
        check_report(&report, role, h2_reused)?;
        let lanes = &downloads[role * LANES..(role + 1) * LANES];
        let streams: Vec<_> = lanes
            .iter()
            .map(|d| {
                json!({
                    "id":d.id, "start_us":us(d.began), "first_read_us":us(d.first_read),
                    "first_block_us":us(d.first_block), "last_in_load_us":us(d.last_in_load),
                    "received_us":us(d.received), "done_us":us(d.done),
                    "bytes":d.bytes, "cutoff_bytes":d.cutoff_bytes
                })
            })
            .collect();
        peers.push(json!({
            "carrier":CARRIERS[role], "preference":CARRIERS[role], "streams":streams,
            "bytes":lanes.iter().map(|d| d.bytes).sum::<usize>(),
            "cutoff_bytes":lanes.iter().map(|d| d.cutoff_bytes).sum::<usize>(),
            "recovery_us":recovery_us[role], "h2_reused":h2_reused,
            "h3_reused":report["h3_pool"]["streams_reused"],
            "h2_admitted":report["tcp"]["h2_admitted"], "h3_admitted":report["tcp"]["h3_admitted"],
            "graceful":report["tcp"]["relay_ends"]["graceful"]
        }));
    }
    soak::wait_for_drained(metrics, true).await?;
    let state = soak::metrics(metrics).await?;
    server.stop("-INT").await?;
    ensure!(state["tcp_flows"] == 2 * REQUESTS && state["authenticated_sessions"] == 2 * REQUESTS);
    for key in [
        "active_connections",
        "active_flows",
        "active_pre_auth",
        "flow_limit_rejections",
        "connection_limit_rejections",
        "source_connection_limit_rejections",
        "pre_auth_admission_rejections",
        "unauthenticated_rejections",
        "rejected_client_hellos",
        "auth_rate_limit_rejections",
        "target_connect_failures",
        "target_connect_timeouts",
        "target_resolution_failures",
        "target_resolution_timeouts",
        "h2_send_stalls",
        "h2_stream_resets",
    ] {
        ensure!(state[key] == 0, "missing or nonzero server count {key}");
    }
    Ok(json!({
        "listener":"dual", "server_workers":workers, "reverse":reverse, "smoke":smoke,
        "processes":["h2","h3","server","driver"], "cpu_ms":cpu_ms, "work":work,
        "load_us":(!smoke).then_some(window::LOAD.as_micros()), "elapsed_us":us(end),
        "overlap_us":us(last)-us(first), "clients":peers,
        "bytes":downloads.iter().map(|d| d.bytes).sum::<usize>(),
        "cutoff_bytes":downloads.iter().map(|d| d.cutoff_bytes).sum::<usize>(),
        "active_connections":active["active_connections"], "active_flows":active["active_flows"],
        "authenticated_sessions":state["authenticated_sessions"], "tcp_flows":state["tcp_flows"],
        "drained":true
    }))
}
