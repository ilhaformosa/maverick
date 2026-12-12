//! Manual, loopback-only measurements. UDP delays whole QUIC datagrams (ACKs
//! included). TCP delays the encrypted byte stream between two local sockets,
//! so the H2 control does not simulate a distant TCP congestion controller.
use super::*;
use std::collections::VecDeque;
use tokio::net::UdpSocket;
use tokio::time::{sleep_until, Instant as Deadline};

async fn delay_quic(
    socket: UdpSocket,
    server: SocketAddr,
    delay: Duration,
    loss_every: usize,
) -> Result<()> {
    let mut client = None;
    let mut pending: VecDeque<(Deadline, SocketAddr, Vec<u8>)> = VecDeque::new();
    let mut packet = [0; 2048];
    let mut sequence = 0usize;
    loop {
        // A separate deadline per packet, never a serial sleep per receive.
        let next = pending.front().map(|item| item.0);
        tokio::select! {
            _ = sleep_until(next.unwrap_or_else(Deadline::now)), if next.is_some() => {
                while pending.front().is_some_and(|item| item.0 <= Deadline::now()) {
                    let (_, to, bytes) = pending.pop_front().unwrap();
                    socket.send_to(&bytes, to).await?;
                }
            }
            result = socket.recv_from(&mut packet) => {
                let (size, from) = result?;
                ensure!(from.ip().is_loopback() && size < packet.len(), "unexpected test datagram");
                let to = if from == server {
                    client.context("response before request")?
                } else {
                    ensure!(*client.get_or_insert(from) == from, "expected one QUIC connection");
                    server
                };
                sequence += 1;
                if loss_every > 0 && sequence.is_multiple_of(loss_every) {
                    continue;
                }
                ensure!(pending.len() < 8192, "delay fixture queue exhausted");
                pending.push_back((Deadline::now() + delay, to, packet[..size].to_vec()));
            }
        }
    }
}

async fn delay_stream(
    mut reader: tokio::net::tcp::OwnedReadHalf,
    mut writer: tokio::net::tcp::OwnedWriteHalf,
    delay: Duration,
) -> Result<()> {
    let (send, mut recv) = mpsc::channel::<(Deadline, Vec<u8>)>(256);
    let receive = async move {
        let mut block = [0; 32 * 1024];
        loop {
            let n = reader.read(&mut block).await?;
            if n == 0 {
                return Ok::<_, anyhow::Error>(());
            }
            send.send((Deadline::now() + delay, block[..n].to_vec()))
                .await?;
        }
    };
    let transmit = async move {
        while let Some((at, bytes)) = recv.recv().await {
            if at > Deadline::now() {
                sleep_until(at).await;
            }
            writer.write_all(&bytes).await?;
        }
        writer.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    };
    tokio::try_join!(receive, transmit)?;
    Ok(())
}

async fn delay_tls(listener: TcpListener, server: SocketAddr, delay: Duration) -> Result<()> {
    let (down, _) = listener.accept().await?;
    let up = TcpStream::connect(server).await?;
    up.set_nodelay(true)?;
    down.set_nodelay(true)?;
    let (down_read, down_write) = down.into_split();
    let (up_read, up_write) = up.into_split();
    tokio::try_join!(
        delay_stream(down_read, up_write, delay),
        delay_stream(up_read, down_write, delay)
    )?;
    Ok(())
}

async fn sample(
    h3: bool,
    rtt_ms: u64,
    loss_every: usize,
    bytes: usize,
    download: bool,
) -> Result<()> {
    let fixture = Fixture::for_transport(h3, 8)?;
    fixture.server_config_with_metrics(true)?;
    let dir = fixture.directory.path();
    let mut server = Cli::start(dir, "server", "server.yaml")?;
    let address = server
        .ready(if h3 { SERVER_READY } else { H2_SERVER_READY })
        .await?;
    let metrics = server.ready(METRICS_READY).await?;
    let delay = Duration::from_millis(rtt_ms) / 2;
    let mut relay = tokio::task::JoinSet::new();
    let proxy = if h3 {
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        let addr = socket.local_addr()?;
        relay.spawn(delay_quic(socket, address, delay, loss_every));
        addr
    } else {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        relay.spawn(delay_tls(listener, address, delay));
        addr
    };
    fixture.client_config("client.yaml", proxy, true, Fault::None)?;
    let mut client = Cli::start(dir, "client", "client.yaml")?;
    let socks = client.ready(SOCKS_READY).await?;
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let (upload_bytes, download_bytes) = if download { (0, bytes) } else { (bytes, 0) };
    let (setup, seconds) = tokio::select! {
        result = measured_flow(socks, &target, upload_bytes, download_bytes) => result?,
        ended = relay.join_next() => {
            ended.context("missing delay task")???;
            bail!("delay task closed before measurement completed")
        }
    };
    ensure!(
        setup >= rtt_ms as f64 && seconds > 0.0,
        "delay not observed"
    );
    let state = soak::metrics(metrics).await?;
    println!(
        "delayed_path {}",
        serde_json::json!({
            "carrier": if h3 { "h3_datagram_delay" } else { "h2_stream_delay" },
            "direction": if download { "download" } else { "upload" },
            "injected_rtt_ms": rtt_ms, "drop_every_nth_packet": loss_every,
            "h3_packet_queue_drops": state["h3_packet_queue_drops"],
            "bytes": bytes, "cold_connect_ms": setup, "transfer_seconds": seconds,
            "mbit_s": bytes as f64 * 8.0 / 1e6 / seconds
        })
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "manual release-mode delay and throughput measurements"]
async fn compare_delayed_paths() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "requires --release");
    let loss_every = std::env::var("MAVERICK_DROP_EVERY")
        .ok()
        .map(|s| s.parse::<usize>())
        .transpose()?
        .unwrap_or(0);
    ensure!(
        loss_every == 0 || loss_every >= 20,
        "drop interval must be zero or at least 20"
    );
    let times = std::env::var("MAVERICK_RTT_MS").unwrap_or_else(|_| "20,50,100,200".into());
    let mib = std::env::var("MAVERICK_DELAY_MIB")
        .ok()
        .map(|s| s.parse::<usize>())
        .transpose()?
        .unwrap_or(2);
    ensure!((1..=8).contains(&mib), "transfer size outside 1..=8 MiB");
    for rtt in times.split(',') {
        let rtt = rtt.parse::<u64>()?;
        ensure!((1..=200).contains(&rtt), "RTT outside 1..=200 ms");
        for h3 in [false, true] {
            if !h3 && loss_every != 0 {
                continue; // Dropping bytes would corrupt TLS rather than model TCP loss.
            }
            for download in [false, true] {
                sample(h3, rtt, loss_every, mib * 1024 * 1024, download)
                    .await
                    .with_context(|| {
                        format!("delayed sample rtt={rtt} h3={h3} download={download}")
                    })?;
            }
        }
    }
    Ok(())
}
