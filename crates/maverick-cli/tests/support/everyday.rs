//! Loopback application work, with planned times and actual receipts.
use super::everyday_bulk::read;
use super::everyday_short::batches;
use super::everyday_udp::paired;
use super::soak::{LoadRoute, ObservedPair};
use super::*;
use serde_json::{json, Value};
use tokio::time::sleep;

fn event(route: LoadRoute, phase: &str, data: Value) {
    println!(
        "everyday {}",
        json!({"route":route.label(),"phase":phase,"data":data})
    );
}

async fn partial_then_whole(socks: SocketAddr) -> Result<Vec<Value>> {
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let payload: Vec<_> = (0..512 * 1024).map(|i| (i % 251) as u8).collect();
    let mut samples = Vec::new();
    // First the target ends early, then the reader asks to stop. A
    // third, independent connection retrieves the whole object.
    for (cutoff, cancel) in [
        (32 * 1024, false),
        (32 * 1024, true),
        (payload.len(), false),
    ] {
        let start = Instant::now();
        let (mut app, reply) = socks_connect(socks, target.local_addr()?).await?;
        ensure!(reply == 0);
        let mut peer = target.accept().await?.0;
        let request = b"chunk 4";
        app.write_all(request).await?;
        let mut query = [0; 7];
        peer.read_exact(&mut query).await?;
        ensure!(&query == request);
        let serve = async {
            peer.write_u32(payload.len() as u32).await?;
            peer.write_all(&payload[..cutoff]).await?;
            if cancel {
                // The fixture waits for an explicit application message.
                // Never infer cancellation from a target that sent less.
                let mut reason = [0; 6];
                peer.read_exact(&mut reason).await?;
                ensure!(&reason == b"cancel");
                ensure!(peer.read(&mut [0]).await? == 0);
                peer.shutdown().await?;
            } else {
                peer.shutdown().await?;
                ensure!(peer.read(&mut [0]).await? == 0);
            }
            Ok::<_, anyhow::Error>(())
        };
        let recv = async {
            ensure!(app.read_u32().await? as usize == payload.len());
            let mut bytes = vec![0; cutoff];
            app.read_exact(&mut bytes[..1]).await?;
            let first = start.elapsed();
            app.read_exact(&mut bytes[1..]).await?;
            ensure!(bytes == payload[..cutoff]);
            if cancel {
                app.write_all(b"cancel").await?;
                app.shutdown().await?;
                ensure!(app.read(&mut [0]).await? == 0);
            } else {
                ensure!(app.read(&mut [0]).await? == 0);
                app.shutdown().await?;
            }
            Ok::<_, anyhow::Error>(json!({"sent":request.len(), "declared":payload.len(),
                "cancelled":cancel, "cancel_bytes":if cancel {6} else {0},
                "bytes":bytes.len(), "first_us":first.as_micros(),
                "complete_us":start.elapsed().as_micros()}))
        };
        let ((), value) = tokio::try_join!(serve, recv)?;
        samples.push(value);
    }
    Ok(samples)
}

async fn window(pair: &ObservedPair, route: LoadRoute, phase: &str) -> Result<usize> {
    let (socks, http) = (pair.socks, pair.http);
    let start = Instant::now() + Duration::from_millis(10);
    // Match both controls and all three application windows. Preserve
    // the request positions even after an individual download ends.
    let shorts = batches(socks, http, start, 32);
    let (requests, large, udp) = match phase {
        "single" => {
            let (s, a) = tokio::try_join!(shorts, read(socks, start, false, 1))?;
            (s, vec![a], Value::Null)
        }
        "media" => {
            let second = async {
                let a = read(socks, start, true, 2).await?;
                let next = Instant::now();
                let mut b = read(socks, next, false, 3).await?;
                b["origin_us"] = json!(next.duration_since(start).as_micros());
                Ok::<_, anyhow::Error>(vec![a, b])
            };
            let (s, large) = tokio::try_join!(shorts, second)?;
            (s, large, Value::Null)
        }
        "mixed" => {
            let (s, a, b, udp) = tokio::try_join!(
                shorts,
                read(socks, start, false, 4),
                read(socks, start, false, 5),
                paired(socks, start, 40)
            )?;
            (s, vec![a, b], udp)
        }
        _ => (shorts.await?, vec![], Value::Null),
    };
    event(
        route,
        phase,
        json!({"short":requests,"large":large,"udp":udp,"elapsed_us":start.elapsed().as_micros()}),
    );
    ensure!(udp.is_null() || (udp["sent"] == 80 && udp["received"] == 80));
    soak::wait_for_flows(pair.metrics).await?;
    Ok(requests.len() + large.len())
}

async fn finish(
    pair: &mut ObservedPair,
    route: LoadRoute,
    report: &Path,
    expected: usize,
    replies: usize,
    phase: &str,
) -> Result<()> {
    soak::wait_for_flows(pair.metrics).await?;
    let stop = Instant::now();
    pair.client.stop("-TERM").await?;
    let client_us = stop.elapsed().as_micros();
    soak::wait_for_drained(pair.metrics, true).await?;
    let released_us = stop.elapsed().as_micros();
    let state = soak::metrics(pair.metrics).await?;
    let stats: Value = serde_json::from_slice(&std::fs::read(report)?)?;
    let tcp = &stats["tcp"];
    let udp = &stats["udp"];
    let h3 = route.uses_h3();
    event(
        route,
        phase,
        json!({"client_us":client_us,"released_us":released_us,
        "active":[state["active_connections"],state["active_pre_auth"],state["active_flows"]],
        "queue_drops":state["h3_packet_queue_drops"],"tcp":tcp,"udp":udp,"pool":stats["h3_pool"]}),
    );
    soak::check_relay_ends(&stats, expected)?;
    ensure!(
        tcp["flows_with_reply"] == expected
            && tcp[if h3 { "h3_admitted" } else { "h2_admitted" }] == expected
    );
    ensure!(
        udp["received"] == replies
            && udp["delivered_to_socket"] == replies
            && udp["target_replies"] == replies
    );
    ensure!(
        udp["open_failures"] == 0 && udp["queue_full"] == 0 && state["h3_packet_queue_drops"] == 0
    );
    ensure!(udp["last_session_carrier"] == if h3 { "h3_native" } else { "h2_reliable" });
    Ok(())
}

async fn resume(pair: &ObservedPair, route: LoadRoute, phase: &str) -> Result<usize> {
    let start = Instant::now() + Duration::from_millis(10);
    let (s, udp) = tokio::try_join!(
        batches(pair.socks, pair.http, start, 3),
        paired(pair.socks, start, 5)
    )?;
    event(route, phase, json!({"short":s,"udp":udp}));
    ensure!(udp["sent"] == 10 && udp["received"] == 10);
    Ok(s.len())
}

async fn cycle(route: LoadRoute, reversed: bool) -> Result<()> {
    let fixture = Fixture::for_transport(route.uses_h3(), 16)?;
    let dir = fixture.directory.path();
    let mut pair = soak::start_observed_pair(&fixture, route, true).await?;
    let warm = batches(
        pair.socks,
        pair.http,
        Instant::now() + Duration::from_millis(10),
        1,
    )
    .await?;
    event(route, "warm", json!({"short":warm}));
    let mut expected = warm.len();
    let mut middle = ["single", "media", "mixed"];
    if reversed {
        middle.reverse();
    }
    for name in ["before"].into_iter().chain(middle).chain(["after"]) {
        expected += window(&pair, route, name)
            .await
            .with_context(|| format!("workload {name}"))?;
    }
    let idle = Instant::now();
    let home = std::path::PathBuf::from(
        std::env::var_os("EVERYDAY_PAUSE_DIR").context("missing pause directory")?,
    );
    std::fs::File::create_new(home.join("no-traffic"))?;
    sleep(Duration::from_secs(12)).await;
    // A busy host can lengthen the idle interval. Never send a recovery
    // probe until the observer confirms another stable interval.
    while !home.join("resume-traffic").try_exists()? {
        sleep(Duration::from_millis(50)).await;
    }
    event(route, "idle", json!({"idle_us":idle.elapsed().as_micros()}));
    expected += resume(&pair, route, "resumed").await?;
    finish(
        &mut pair,
        route,
        &dir.join("stats.json"),
        expected,
        90,
        "stop",
    )
    .await?;

    let restart = Instant::now();
    pair.client = Cli::spawn_command(
        Command::new(tested_cli()),
        dir,
        "client",
        "client.yaml",
        &["--report", "new.json"],
        None,
    )?;
    pair.socks = pair.client.ready(SOCKS_READY).await?;
    pair.http = pair.client.ready(HTTP_READY).await?;
    event(
        route,
        "ready",
        json!({"ready_us":restart.elapsed().as_micros()}),
    );
    let expected = resume(&pair, route, "restarted").await?;
    let retry = partial_then_whole(pair.socks).await?;
    let total = expected + retry.len();
    event(route, "refetch", json!({"attempts":retry}));
    finish(&mut pair, route, &dir.join("new.json"), total, 10, "restop").await?;
    pair.server.stop("-TERM").await?;
    event(route, "done", json!({"reversed":reversed}));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual local application measurements"]
async fn usage() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "use release mode");
    let route = match std::env::var("EVERYDAY_ROUTE")?.as_str() {
        "h2" => LoadRoute::H2,
        "h3" => LoadRoute::H3,
        "auto" => LoadRoute::Auto,
        _ => bail!("route"),
    };
    let reversed = std::env::var("EVERYDAY_REVERSED")?.parse::<bool>()?;
    timeout(Duration::from_secs(60), cycle(route, reversed))
        .await
        .context("application timeout")?
}
