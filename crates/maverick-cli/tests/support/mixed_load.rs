//! Mixed application load. Observe packet loss at both endpoints without
//! assuming a successful send means receipt. No private data in output.
use super::native_udp::{packet, socks_udp};
use super::soak::{LoadRoute, ObservedPair};
use super::*;
use tokio::net::UdpSocket;
use tokio::time::{interval, sleep, MissedTickBehavior};

const BURST: usize = 10;
const BURSTS_PER_SECOND: usize = 100;

struct DatagramSample {
    uploads: usize,
    replies: usize,
    send_seconds: f64,
    first_target_ms: f64,
    first_missing: Option<usize>,
    last_missing: Option<usize>,
}

pub(super) async fn under_pressure(proxy: SocketAddr) -> Result<([usize; 3], [Option<usize>; 2])> {
    let count = BURST * BURSTS_PER_SECOND;
    let sample = datagrams(proxy, count).await?;
    Ok((
        [count, sample.uploads, sample.replies],
        [sample.first_missing, sample.last_missing],
    ))
}

async fn datagrams(proxy: SocketAddr, count: usize) -> Result<DatagramSample> {
    let (control, app) = socks_udp(proxy).await?;
    let destination = UdpSocket::bind("127.0.0.1:0").await?;
    let addr = destination.local_addr()?;
    let mut target = [0; 128];
    let mut local = [0; 128];
    let mut uploads = vec![false; count];
    let mut replies = vec![false; count];
    let mut first_target = None;
    let started = Instant::now();
    let send = async {
        let mut ticks = interval(Duration::from_millis(1000 / BURSTS_PER_SECOND as u64));
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        for first in (0..count).step_by(BURST) {
            ticks.tick().await;
            for seq in first..first + BURST {
                app.send(&packet(addr, &(seq as u32).to_be_bytes())).await?;
            }
        }
        let seconds = started.elapsed().as_secs_f64();
        sleep(Duration::from_secs(1)).await;
        Ok::<_, anyhow::Error>(seconds)
    };
    tokio::pin!(send);
    let elapsed = loop {
        tokio::select! {
            done = &mut send => break done?,
            received = destination.recv_from(&mut target) => {
                let (n, peer) = received?;
                ensure!(n == 4, "changed UDP upload");
                let seq = u32::from_be_bytes(target[..4].try_into()?) as usize;
                ensure!(seq < count && !uploads[seq], "invalid or duplicate upload");
                first_target.get_or_insert_with(|| started.elapsed());
                uploads[seq] = true;
                destination.send_to(&target[..n], peer).await?;
            }
            received = app.recv(&mut local) => {
                let n = received?;
                ensure!(n == 14 && local[..n] == packet(addr, &local[10..14]), "invalid SOCKS reply");
                let seq = u32::from_be_bytes(local[10..14].try_into()?) as usize;
                ensure!(seq < count && uploads[seq] && !replies[seq], "invalid or duplicate reply");
                replies[seq] = true;
            }
        }
    };
    drop(control);
    let delivered = replies.iter().filter(|&&v| v).count();
    ensure!(delivered > 0, "all datagrams lost");
    if std::env::var_os("MAVERICK_INGRESS_CASE").is_some() {
        let missing = |seen: &[bool]| (0..count).filter(|&i| !seen[i]).collect::<Vec<_>>();
        println!(
            "ingress_ids {:?} {:?}",
            missing(&uploads),
            missing(&replies)
        );
    }
    Ok(DatagramSample {
        uploads: uploads.iter().filter(|&&v| v).count(),
        replies: delivered,
        send_seconds: elapsed,
        first_target_ms: first_target.context("no target receipt")?.as_secs_f64() * 1000.0,
        first_missing: uploads.iter().position(|seen| !seen),
        last_missing: uploads.iter().rposition(|seen| !seen),
    })
}

async fn parallel_tcp(socks: SocketAddr, http: SocketAddr, seconds: usize) -> Result<()> {
    let target = Arc::new(TcpListener::bind("127.0.0.1:0").await?);
    let mut held = http_connect(http, target.local_addr()?).await?;
    let mut peer = target.accept().await?.0;
    let mut ticks = interval(Duration::from_millis(500));
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    for round in 0..seconds * 2 {
        ticks.tick().await;
        let i = round as u8;
        held.write_u8(i).await?;
        ensure!(peer.read_u8().await? == i);
        peer.write_u8(i).await?;
        ensure!(held.read_u8().await? == i);
        flow_batch(
            socks,
            &target,
            4,
            if i.is_multiple_of(2) {
                1024 * 1024
            } else {
                4096
            },
        )
        .await?;
    }
    held.shutdown().await?;
    ensure!(peer.read(&mut [0]).await? == 0);
    peer.shutdown().await?;
    ensure!(held.read(&mut [0]).await? == 0);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "release-mode mixed TCP and UDP measurements"]
async fn concurrent_applications() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "use --release");
    let requested = std::env::var("MAVERICK_MIXED_SECONDS")
        .ok()
        .map(|value| value.parse::<u64>())
        .transpose()?
        .unwrap_or(5);
    let routes = [LoadRoute::H3, LoadRoute::Auto, LoadRoute::H2];
    let (seconds, budget) = soak::load_budget(Some(requested), routes.len() as u64, 60)?;
    let duration = seconds as usize;
    let count = duration * BURSTS_PER_SECOND * BURST;
    timeout(budget, async {
        for route in routes {
            let h3 = route.uses_h3();
            let fixture = Fixture::for_transport(h3, 16)?;
            let dir = fixture.directory.path();
            let ObservedPair {server: _server, mut client, socks, http, metrics} =
                soak::start_observed_pair(&fixture, route, true).await?;
            let (sample, (), external) = tokio::try_join!(
                datagrams(socks, count), parallel_tcp(socks, http, duration),
                application_bursts(socks, http, duration)
            )?;
            soak::wait_for_drained(metrics, h3).await?;
            let state = soak::metrics(metrics).await?;
            client.stop("-TERM").await?;
            let stats: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("stats.json"))?)?;
            let udp = &stats["udp"];
            let requests = external + 1 + 8 * duration;
            soak::check_relay_ends(&stats, requests)?;
            ensure!(stats["tcp"]["flows_with_reply"] == requests);
            ensure!(stats["tcp"][if h3 { "h3_admitted" } else { "h2_admitted" }] == requests);
            ensure!(stats["tcp"]["open_failures"] == 0 && udp["open_failures"] == 0);
            ensure!(udp[if h3 { "h3_native_admitted" } else { "h2_reliable_admitted" }] == 1);
            ensure!(udp["last_session_carrier"] == if h3 { "h3_native" } else { "h2_reliable" });
            println!("mixed_load {}", serde_json::json!({
                "configured":route.label(), "external_replies":external, "carrier":udp["last_session_carrier"],
                "tcp_replies":stats["tcp"]["flows_with_reply"], "relay_ends":stats["tcp"]["relay_ends"],
                "sent":count, "send_seconds":sample.send_seconds,
                "first_target_ms":sample.first_target_ms, "first_missing_upload":sample.first_missing,
                "last_missing_upload":sample.last_missing,
                "local_received":udp["received"], "queued":udp["queued"], "queue_full":udp["queue_full"],
                "ingress_queue_full":udp["ingress_queue_full"], "session_queue_full":udp["session_queue_full"],
                "ingress_bytes_full":udp["ingress_bytes_full"], "ingress_slots_full":udp["ingress_slots_full"],
                "h3_pool":stats["h3_pool"],
                "h3_packet_queue_drops":state["h3_packet_queue_drops"],
                "target_received":sample.uploads, "returned":udp["target_replies"],
                "local_sent":udp["delivered_to_socket"], "app_received":sample.replies,
                "server_quic":state["h3_finished_datagrams_received"],"client_quic":stats["h3_datagrams"]
            }));
            ensure!(sample.uploads == count && sample.replies == count, "incomplete mixed-load UDP delivery");
            ensure!(udp["queue_full"]==0 && state["h3_packet_queue_drops"]==0,"mixed-load queue overflow");
        }
        Ok::<_, anyhow::Error>(())
    }).await.context("mixed exercise timed out")?
}

// Run two independent applications alongside the in-process TCP/UDP traffic.
// The explicit local proxy and numeric target bypass any user curl settings.
async fn applications(socks: SocketAddr, http: SocketAddr) -> Result<()> {
    use tokio::process::Command;
    let page = TcpListener::bind("127.0.0.1:0").await?;
    let target = page.local_addr()?;
    let serve = async {
        for _ in 0..2 {
            let mut stream = page.accept().await?.0;
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                ensure!(request.len() < 4096);
                request.push(stream.read_u8().await?);
            }
            ensure!(request.starts_with(b"GET / HTTP/1."));
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nlocal",
                )
                .await?;
            stream.shutdown().await?;
        }
        Ok::<_, anyhow::Error>(())
    };
    let mut curl = Command::new("curl");
    curl.args([
        "-q",
        "--silent",
        "--fail",
        "--max-time",
        "10",
        "--noproxy",
        "",
        "--socks5",
        &socks.to_string(),
        &format!("http://{target}/"),
    ])
    .kill_on_drop(true);
    let mut python = Command::new("python3");
    python
        .args([
            "-I",
            "-B",
            "-c",
            r#"
import http.client, sys
c = http.client.HTTPConnection("127.0.0.1", int(sys.argv[1]), timeout=10)
c.set_tunnel("127.0.0.1", int(sys.argv[2]))
c.request("GET", "/")
r = c.getresponse()
if r.status != 200:
    sys.exit(1)
sys.stdout.buffer.write(r.read())
c.close()
"#,
            &http.port().to_string(),
            &target.port().to_string(),
        ])
        .kill_on_drop(true);
    timeout(Duration::from_secs(15), async {
        let run = async |mut app: Command| -> Result<()> {
            let output = app.output().await?;
            ensure!(
                output.status.success() && output.stdout == b"local",
                "independent client failed"
            );
            Ok(())
        };
        tokio::try_join!(serve, run(curl), run(python))?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("application check timed out")?
}

async fn application_bursts(socks: SocketAddr, http: SocketAddr, duration: usize) -> Result<usize> {
    let mut ticks = interval(Duration::from_secs(30));
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let bursts = duration.div_ceil(30);
    for _ in 0..bursts {
        ticks.tick().await;
        applications(socks, http).await?;
    }
    Ok(2 * bursts)
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "manual simultaneous application idle and reconnect exercise"]
async fn idle_and_reconnect() -> Result<()> {
    let check = async |route: LoadRoute| -> Result<()> {
        let fixture = Fixture::for_transport(route.uses_h3(), 16)?;
        let pair = soak::start_observed_pair(&fixture, route, true).await?;
        for phase in ["before", "after"] {
            if phase == "after" {
                sleep(Duration::from_secs(120)).await;
                soak::wait_for_drained(pair.metrics, true).await?;
            }
            applications(pair.socks, pair.http).await?;
            soak::wait_for_drained(pair.metrics, route.uses_h3()).await?;
            let state = soak::metrics(pair.metrics).await?;
            ensure!(state["tcp_flows"] == if phase == "before" { 2 } else { 4 });
            println!(
                "idle_apps {}",
                serde_json::json!({"route":route.label(),"phase":phase,"tcp_flows":state["tcp_flows"]})
            );
        }
        Ok(())
    };
    timeout(Duration::from_secs(180), async {
        tokio::try_join!(
            check(LoadRoute::H3),
            check(LoadRoute::Auto),
            check(LoadRoute::H2)
        )?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("idle exercise timed out")?
}
