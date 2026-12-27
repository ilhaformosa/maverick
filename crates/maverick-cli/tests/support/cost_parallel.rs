//! Fixed-size, independently checked downloads over one automatically selected connection.
use super::*;
use socket2::SockRef;
use tokio::sync::Barrier;

const FLOWS: usize = 16;

struct End {
    slot: usize,
    began: Instant,
    marks: [Instant; 3],
    done: Instant,
    // Keep the target socket available for a final buffer reading outside the clock.
    target: Option<TcpStream>,
}

async fn download(stream: &mut TcpStream, size: usize, tag: u8) -> Result<[Instant; 3]> {
    let (mut input, mut output) = stream.split();
    let send = async {
        // Match endpoint_observed's block number and per-stream payload.
        let mut block = vec![tag; BLOCK];
        for offset in (0..size).step_by(BLOCK) {
            block[..8].copy_from_slice(&(offset as u64).to_be_bytes());
            output.write_all(&block).await?;
        }
        let written = Instant::now();
        output.shutdown().await?;
        Ok::<_, anyhow::Error>((written, Instant::now()))
    };
    let receive = async {
        ensure!(
            input.read(&mut [0]).await? == 0,
            "unexpected application data"
        );
        Ok::<_, anyhow::Error>(Instant::now())
    };
    let ((written, shutdown), eof) = tokio::try_join!(send, receive)?;
    Ok([written, shutdown, eof])
}

pub(super) async fn measure(
    exe: &OsStr,
    writer: Option<usize>,
    reverse: bool,
    smoke: bool,
) -> Result<serde_json::Value> {
    let size = if smoke { 4 * MIB } else { 32 * MIB };
    let fixture = Fixture::for_transport(true, 64)?;
    let mut p = pair(&fixture, LoadRoute::Auto, exe, exe, true, [None; 2]).await?;
    let ids = [p.client.child.id(), p.server.child.id(), std::process::id()];
    // Resolve the platform clock scale before the work counters begin.
    soak::process_clocks(ids)?;
    efficiency::observed_echo(p.socks, 0, Instant::now()).await?;
    soak::wait_for_idle(p.metrics, Some(0)).await?;

    let mut pairs = Vec::with_capacity(FLOWS);
    let mut buffers = Vec::with_capacity(FLOWS);
    for id in 0..FLOWS {
        let (app, target) = socks_pair(p.socks).await?;
        let socket = SockRef::from(&target);
        let initial = socket.send_buffer_size()?;
        if let Some(request) = writer {
            socket.set_send_buffer_size(request)?;
        }
        buffers.push((initial, socket.send_buffer_size()?));
        pairs.push((id, app, target));
    }
    let state = soak::metrics(p.metrics).await?;
    ensure!(state["active_connections"] == 1 && state["active_pre_auth"] == 0);
    ensure!(state["active_flows"] == FLOWS && state["tcp_flows"] == FLOWS + 1);
    ensure!(state["authenticated_sessions"] == FLOWS + 1);

    if reverse {
        pairs.reverse();
    }
    // Establish in the same order in both arms. Only task submission changes.
    let ready = Arc::new(Barrier::new(2 * FLOWS + 1));
    let release = Arc::new(Barrier::new(2 * FLOWS + 1));
    let mut jobs = JoinSet::new();
    for (id, app, target) in pairs {
        let tag = 0x20 + id as u8;
        for (slot, mut stream) in [(2 * id, app), (2 * id + 1, target)] {
            let ready = ready.clone();
            let release = release.clone();
            jobs.spawn(async move {
                ready.wait().await;
                release.wait().await;
                let began = Instant::now();
                let (marks, target) = if slot % 2 == 0 {
                    let mut times = [began; 4];
                    endpoint_observed(stream, [0, size], 0, BLOCK, began, !tag, Some(&mut times))
                        .await?;
                    ([times[1], times[2], times[3]], None)
                } else {
                    (download(&mut stream, size, tag).await?, Some(stream))
                };
                Ok::<_, anyhow::Error>(End {
                    slot,
                    began,
                    marks,
                    done: Instant::now(),
                    target,
                })
            });
        }
    }

    let mut ends = Vec::with_capacity(2 * FLOWS);
    ready.wait().await;
    let before = super::Snapshot::take(&ids);
    let cpu_before = soak::process_clocks(ids)?;
    let start = Instant::now();
    release.wait().await;
    while let Some(joined) = jobs.join_next().await {
        ends.push(joined??);
    }
    let end = Instant::now();
    let cpu_after = soak::process_clocks(ids)?;
    let after = super::Snapshot::take(&ids);
    let cpu_ms = [0, 1, 2].map(|i| cpu_after[i].elapsed_ms(cpu_before[i]));
    let work = after.since(&before);
    let us = |at| window::us(at, start);

    ensure!(ends.len() == 2 * FLOWS);
    ends.sort_unstable_by_key(|e| e.slot);
    let mut streams = Vec::with_capacity(FLOWS);
    for (id, [app, target]) in ends.as_chunks::<2>().0.iter().enumerate() {
        ensure!(app.slot == 2 * id && target.slot == 2 * id + 1);
        let socket = target.target.as_ref().context("missing target socket")?;
        let final_size = SockRef::from(socket).send_buffer_size()?;
        let done = app.done.max(target.done);
        streams.push(json!({
            "opened":id, "submitted":if reverse {FLOWS - 1 - id} else {id},
            "bytes":size, "sndbuf_before":buffers[id].0, "sndbuf":buffers[id].1, "sndbuf_end":final_size,
            "app_start_us":us(app.began), "target_start_us":us(target.began),
            "write_done_us":us(target.marks[0]), "shutdown_us":us(target.marks[1]),
            "target_eof_us":us(target.marks[2]), "app_first_us":us(app.marks[0]),
            "received_us":us(app.marks[1]), "app_eof_us":us(app.marks[2]),
            "done_us":us(done), "elapsed_us":window::us(done, app.began.min(target.began))
        }));
    }
    drop(ends);
    soak::wait_for_idle(p.metrics, Some(0)).await?;
    let recovery = Instant::now();
    efficiency::observed_echo(p.socks, (FLOWS + 1) as u64, recovery).await?;
    let recovery_us = window::us(Instant::now(), recovery);
    soak::wait_for_idle(p.metrics, Some(0)).await?;
    p.client.stop("-INT").await?;
    soak::wait_for_drained(p.metrics, true).await?;
    let state = soak::metrics(p.metrics).await?;
    p.server.stop("-INT").await?;
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.directory.path().join("stats.json"))?)?;

    let n = FLOWS + 2;
    soak::check_relay_ends(&report, n)?;
    let tcp = &report["tcp"];
    ensure!(tcp["h3_admitted"] == n && tcp["h2_admitted"] == 0);
    ensure!(tcp["flows_with_reply"] == n && tcp["relay_ends"]["graceful"] == n);
    let selection = &report["automatic_selection"];
    ensure!(selection["h3_unavailable"] == 0 && selection["h3_cooldown_skips"] == 0);
    let pool = &report["h3_pool"];
    ensure!(pool["connections_created"] == 1 && pool["streams_reused"] == n - 1);
    ensure!(pool["idle_replacements"] == 0 && pool["single_stream_peers"] == 0);
    let local = &report["local"];
    ensure!(local["socks_accepted"] == n && local["socks_invalid"] == 0);
    ensure!(local["handshake_timeouts"] == 0 && local["capacity"] == 0);
    ensure!(state["tcp_flows"] == n && state["authenticated_sessions"] == n);
    for key in [
        "active_connections",
        "active_flows",
        "active_pre_auth",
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
        ensure!(state[key] == 0, "missing or nonzero server count {key}");
    }
    Ok(json!({
        "bytes":FLOWS * size, "elapsed_us":us(end), "cpu_ms":cpu_ms, "work":work,
        "writer":writer, "reverse":reverse, "smoke":smoke, "streams":streams,
        "recovery_us":recovery_us, "connections":pool["connections_created"],
        "reused":pool["streams_reused"], "graceful":tcp["relay_ends"]["graceful"],
        "quic":transport_metrics(&state), "drained":true
    }))
}
