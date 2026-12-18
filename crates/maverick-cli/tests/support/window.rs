// A fixed amount of data finishes sooner on faster machines. Hold all
// connections busy on one common clock as a second, independent comparison.
use super::*;
use tokio::time::{sleep_until, Instant as Deadline};

const MESSAGES: usize = 1_000;
const BURST: usize = 10;
const WARM: Duration = Duration::from_millis(100);
const LOAD: Duration = Duration::from_millis(1400);

async fn transfer(stream: TcpStream, end: Instant, direction: u8) -> Result<(usize, usize)> {
    let side = if direction & 1 == 0 {
        "application"
    } else {
        "target"
    };
    let (mut r, mut w) = stream.into_split();
    let tx = async {
        let mut block = vec![direction; BLOCK];
        let mut bytes = 0usize;
        while Instant::now() < end {
            block[..8].copy_from_slice(&(bytes as u64).to_be_bytes());
            let writing = Instant::now();
            w.write_all(&block).await.with_context(|| {
                format!(
                    "{side} writing after {bytes} bytes, waiting {} ms",
                    writing.elapsed().as_millis()
                )
            })?;
            bytes += BLOCK;
        }
        w.shutdown()
            .await
            .with_context(|| format!("{side} shutdown after {bytes} bytes"))?;
        Ok::<_, anyhow::Error>(bytes)
    };
    let rx = async {
        let mut data = vec![0; BLOCK];
        let mut expected = vec![direction ^ 1; BLOCK];
        let mut bytes = 0usize;
        loop {
            let reading = Instant::now();
            let n = r.read(&mut data).await.with_context(|| {
                format!(
                    "{side} reading after {bytes} verified bytes, waiting {} ms",
                    reading.elapsed().as_millis()
                )
            })?;
            if n == 0 {
                break;
            }
            r.read_exact(&mut data[n..]).await.with_context(|| {
                format!(
                    "partial TCP block at {side} after {bytes} verified bytes, waiting {} ms",
                    reading.elapsed().as_millis()
                )
            })?;
            expected[..8].copy_from_slice(&(bytes as u64).to_be_bytes());
            ensure!(
                data == expected,
                "changed data or order during sustained load"
            );
            bytes += BLOCK;
        }
        Ok::<_, anyhow::Error>(bytes)
    };
    tokio::try_join!(tx, rx)
}

// Check that batching large responses leaves room for a short request
// on the same H2 pool. A slow host may finish the sample after the load.
pub(super) async fn h2_requests(socks: SocketAddr, tls: &Tls) -> Result<serde_json::Value> {
    let idle = short_p95("h2", socks, tls).await?;
    let (a, b) = open("h2", Some(socks), tls, &mut JoinSet::new()).await?;
    let start = Instant::now();
    let end = start + LOAD;
    let mut bulk = JoinSet::new();
    bulk.spawn(async move {
        let (left, right) = tokio::try_join!(transfer(a, end, 0), transfer(b, end, 1))?;
        ensure!(left.0 == right.1 && left.1 == right.0 && left.0 > 0 && left.1 > 0);
        Ok::<_, anyhow::Error>((left.0 + left.1) as f64 * 8e-6 / start.elapsed().as_secs_f64())
    });
    sleep_until((start + WARM).into()).await;
    let loaded = short_p95("h2", socks, tls).await?;
    let in_window = Instant::now() <= end;
    let rate = bulk
        .join_next()
        .await
        .context("missing H2 bulk result")???;
    Ok(
        json!({"idle_p95_ms":idle,"loaded_p95_ms":loaded,"completed_in_window":in_window,"bulk_mbps":rate}),
    )
}

async fn numbered(
    app: UdpSocket,
    target: UdpSocket,
    start: Instant,
    source: u32,
    catch_up: bool,
) -> Result<serde_json::Value> {
    // Separate target and application readers from the traffic source. Use
    // absolute deadlines, and count the packets actually sent under load.
    let address = target.local_addr()?;
    // Keep the same packet sizes in the report and in the generated traffic.
    let sizes = [4, 256, 1024, 1100];
    let mut packets = Vec::with_capacity(MESSAGES);
    for n in 0..MESSAGES {
        let mut data = vec![0xa8; sizes[n % sizes.len()]];
        data[..4].copy_from_slice(&(source + n as u32).to_be_bytes());
        packets.push(native_udp::packet(address, &data));
    }
    let end = Deadline::from_std(start + LOAD + Duration::from_secs(1));
    let echo = async {
        let mut buf = [0; 1201];
        let mut got = vec![false; MESSAGES];
        let mut n = 0;
        while let Ok(result) = tokio::time::timeout_at(end, target.recv_from(&mut buf)).await {
            let (len, peer) = result?;
            ensure!(len >= 4);
            let seq = u32::from_be_bytes(buf[..4].try_into()?).wrapping_sub(source) as usize;
            ensure!(
                seq < MESSAGES && !got[seq] && buf[..len] == packets[seq][10..],
                "bad UDP request"
            );
            got[seq] = true;
            target.send_to(&buf[..len], peer).await?;
            n += 1;
            if n == MESSAGES {
                break;
            }
        }
        Ok::<_, anyhow::Error>(got)
    };
    let receive = async {
        let mut buf = [0; 1211];
        let mut got = vec![None; MESSAGES];
        let mut n = 0;
        while n < MESSAGES {
            let Ok(res) = tokio::time::timeout_at(end, app.recv(&mut buf)).await else {
                break;
            };
            let len = res?;
            ensure!(len >= 14);
            let seq = u32::from_be_bytes(buf[10..14].try_into()?).wrapping_sub(source) as usize;
            ensure!(
                seq < MESSAGES && got[seq].is_none() && buf[..len] == packets[seq],
                "bad UDP reply"
            );
            got[seq] = Some(Instant::now());
            n += 1;
        }
        Ok::<_, anyhow::Error>(got)
    };
    let send = async {
        let mut stamps = Vec::with_capacity(MESSAGES);
        for (i, packet) in packets.iter().enumerate() {
            if i % BURST == 0 {
                sleep_until((start + WARM + Duration::from_millis(i as u64)).into()).await;
            }
            // Reproduce a late sender without delaying the echo or receive
            // futures. Keep all original deadlines after this one pause.
            if catch_up && i == 400 {
                tokio::time::sleep(Duration::from_millis(155)).await;
            }
            ensure!(app.send(packet).await? == packet.len());
            stamps.push(Instant::now());
        }
        Ok::<_, anyhow::Error>(stamps)
    };
    let (sent, received, replies) = tokio::try_join!(send, echo, receive)?;
    let mut rtt = Vec::new();
    let mut missing = [0usize; 4];
    let mut missed_upload = [0usize; 4];
    for (n, v) in replies.iter().enumerate() {
        if let Some(t) = v {
            ensure!(received[n]);
            rtt.push(t.saturating_duration_since(sent[n]).as_micros() as u64);
        } else {
            missing[n % 4] += 1;
            if !received[n] {
                missed_upload[n % 4] += 1;
            }
        }
    }
    let at_target = received.iter().filter(|v| **v).count();
    let overlapped = sent.iter().filter(|t| **t < start + LOAD).count();
    let max_gap_us = sent
        .windows(2)
        .map(|p| (p[1] - p[0]).as_micros())
        .max()
        .unwrap_or(0);
    // If the sender misses the window entirely there may be no RTT samples.
    // Report both counts before rejecting either kind of incomplete trial.
    ensure!(
        overlapped == MESSAGES && !rtt.is_empty(),
        "incomplete pressure window for source {source}: {overlapped}/{MESSAGES} sent in time, \
         {at_target} at target, {} replies, first send {} us after start, max gap {max_gap_us} us, elapsed {} ms",
        rtt.len(),
        sent[0].duration_since(start).as_micros(),
        start.elapsed().as_millis(),
    );
    rtt.sort_unstable();
    if catch_up {
        ensure!(max_gap_us >= 150_000, "sender pause missing");
    }
    Ok(
        json!({"sizes":sizes,"max_gap_us":max_gap_us,"sent_in_window":overlapped,"at_target":at_target,"replies":rtt.len(),
        "unanswered_by_size":missing,"missing_up_by_size":missed_upload,"p95_us":rtt[(rtt.len()*95).div_ceil(100)-1],
        "p99_us":rtt[(rtt.len()*99).div_ceil(100)-1],"over_100ms":rtt.iter().filter(|v|**v>100_000).count()}),
    )
}

pub(super) async fn run(
    proxies: &[(SocketAddr, Option<u32>)],
    tls: &Tls,
    controls: &mut Vec<TcpStream>,
    catch_up: bool,
) -> Result<(serde_json::Value, SocketDrops)> {
    let mut peers = Vec::new();
    for &(socks, pid) in proxies {
        let mut relays = JoinSet::new();
        let i = peers.len();
        let (a, b) = open("h3", Some(socks), tls, &mut relays)
            .await
            .with_context(|| format!("pressure window TCP setup for client {i}"))?;
        let (control, app) = native_udp::socks_udp(socks)
            .await
            .with_context(|| format!("pressure window UDP setup for client {i}"))?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        // Keep all local associations open until Linux counters have been read.
        controls.push(control);
        peers.push((a, b, app, target, pid));
    }
    let start = Instant::now();
    let mut jobs = JoinSet::new();
    for (i, (a, b, app, target, pid)) in peers.into_iter().enumerate() {
        jobs.spawn(async move {
            // Keep the two bulk endpoints and the numbered UDP exchange
            // independently schedulable. Both TCP directions share one deadline.
            let mut bulk = JoinSet::new();
            for (stream, direction) in [(a, 2 * i as u8), (b, 2 * i as u8 + 1)] {
                bulk.spawn(async move {
                    let counts = transfer(stream, start + LOAD, direction)
                        .await
                        .with_context(|| format!("pressure window TCP client {i}"))?;
                    Ok::<_, anyhow::Error>((counts, start.elapsed().as_secs_f64()))
                });
            }
            let tcp = async {
                let (left, t1) = bulk
                    .join_next()
                    .await
                    .context("missing first TCP endpoint")???;
                let (right, t2) = bulk
                    .join_next()
                    .await
                    .context("missing other TCP endpoint")???;
                ensure!(
                    left.0 == right.1 && left.1 == right.0 && left.0 > 0 && left.1 > 0,
                    "pressure window TCP client {i} sent/received {left:?} and {right:?}"
                );
                Ok::<_, anyhow::Error>((left.0 + left.1, t1.max(t2)))
            };
            let (data, udp) = tokio::try_join!(
                tcp,
                numbered(app, target, start, (i * MESSAGES) as u32, catch_up)
            )?;
            let drops = pid
                .map(live_udp_drops)
                .transpose()?
                .flatten()
                .unwrap_or_default();
            Ok::<_, anyhow::Error>((i, data, udp, drops))
        });
    }
    let mut by_client = vec![json!(null); proxies.len()];
    let mut others = SocketDrops::default();
    let mut bytes = 0;
    let mut elapsed = 0.0_f64;
    // A long wait for data need not imply a gap in the test task itself.
    // Sample only the task collecting results, off the data path.
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last = start;
    let mut max_gap = Duration::ZERO;
    while !jobs.is_empty() {
        let event = tokio::select! {
            row = jobs.join_next() => row,
            _ = tick.tick() => None,
        };
        let now = Instant::now();
        max_gap = max_gap.max(now.duration_since(last));
        last = now;
        let Some(row) = event else { continue };
        let (i, (n, t), udp, drops) = row?.with_context(|| {
            format!(
                "pressure window after {} ms, largest driver gap {} ms",
                start.elapsed().as_millis(),
                max_gap.as_millis(),
            )
        })?;
        others.merge(drops);
        bytes += n;
        elapsed = elapsed.max(t);
        by_client[i] = json!({"mbps":n as f64*8e-6/t,"udp":udp});
    }
    Ok((
        json!({"bulk_mbps":bytes as f64*8e-6/elapsed,"samples":by_client,"driver_gap_us":max_gap.as_micros()}),
        others,
    ))
}
