//! Mixed application load. Observe packet loss at both endpoints without
//! assuming a successful send means receipt. No private data in output.
use super::native_udp::{packet, socks_udp};
use super::*;
use tokio::net::UdpSocket;
use tokio::time::{interval, sleep, MissedTickBehavior};

const BURST: usize = 10;
const BURSTS_PER_SECOND: usize = 100;

async fn datagrams(proxy: SocketAddr, count: usize) -> Result<(usize, usize, f64)> {
    let (control, app) = socks_udp(proxy).await?;
    let destination = UdpSocket::bind("127.0.0.1:0").await?;
    let addr = destination.local_addr()?;
    let mut target = [0; 128];
    let mut local = [0; 128];
    let mut uploads = vec![false; count];
    let mut replies = vec![false; count];
    let send = async {
        let mut ticks = interval(Duration::from_millis(1000 / BURSTS_PER_SECOND as u64));
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let started = Instant::now();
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
    Ok((uploads.iter().filter(|&&v| v).count(), delivered, elapsed))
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
    let duration = std::env::var("MAVERICK_MIXED_SECONDS")
        .ok()
        .map(|value| value.parse::<usize>())
        .transpose()?
        .unwrap_or(5);
    ensure!(
        (1..=3600).contains(&duration),
        "use 1 to 3600 seconds per carrier"
    );
    let count = duration * BURSTS_PER_SECOND * BURST;
    timeout(Duration::from_secs(60 + duration as u64 * 3), async {
        for h3 in [false, true] {
            let fixture = Fixture::for_transport(h3, 16)?;
            let dir = fixture.directory.path();
            fixture.server_config_with_metrics(true)?;
            let mut server = Cli::start(dir, "server", "server.yaml")?;
            let address = server.ready(if h3 { SERVER_READY } else { H2_SERVER_READY }).await?;
            let metrics = server.ready(METRICS_READY).await?;
            fixture.client_config("client.yaml", address, true, Fault::None)?;
            OpenOptions::new().append(true).open(dir.join("client.yaml"))?
                .write_all(b"  udp_policy: allow_reliable\n")?;
            let mut client = Cli::spawn(dir, "client", "client.yaml", &["--report","stats.json"], None)?;
            let socks = client.ready(SOCKS_READY).await?;
            let http = client.ready(HTTP_READY).await?;
            let ((uploads, replies, seconds), ()) = tokio::try_join!(datagrams(socks, count), parallel_tcp(socks, http, duration))?;
            soak::wait_for_drained(metrics, h3).await?;
            let state = soak::metrics(metrics).await?;
            client.stop("-TERM").await?;
            let stats: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("stats.json"))?)?;
            let udp = &stats["udp"];
            ensure!(stats["tcp"]["flows_with_reply"] == 1 + 8 * duration);
            ensure!(stats["tcp"]["open_failures"] == 0 && udp["open_failures"] == 0);
            ensure!(udp[if h3 { "h3_native_admitted" } else { "h2_reliable_admitted" }] == 1);
            ensure!(udp["last_session_carrier"] == if h3 { "h3_native" } else { "h2_reliable" });
            println!("mixed_load {}", serde_json::json!({
                "carrier":udp["last_session_carrier"], "tcp_replies":stats["tcp"]["flows_with_reply"], "sent":count, "send_seconds":seconds,
                "local_received":udp["received"], "queued":udp["queued"], "queue_full":udp["queue_full"],
                "h3_packet_queue_drops":state["h3_packet_queue_drops"],
                "target_received":uploads, "returned":udp["target_replies"],
                "local_sent":udp["delivered_to_socket"], "app_received":replies
            }));
        }
        Ok::<_, anyhow::Error>(())
    }).await.context("mixed exercise timed out")?
}
