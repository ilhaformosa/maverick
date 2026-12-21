// A fixed amount of data finishes sooner on faster machines. Hold all
// connections busy on one common clock as a second, independent comparison.
use super::*;
use tokio::time::{sleep_until, Instant as Deadline};

const MESSAGES: usize = 1_000;
const SIZES: [usize; 4] = [4, 256, 1024, 1100];
const BURST: usize = 10;
const WARM: Duration = Duration::from_millis(100);
const LOAD: Duration = Duration::from_millis(1400);

pub(in crate::bulk) async fn transfer(
    stream: TcpStream,
    end: Instant,
    direction: u8,
    one_block: bool,
) -> Result<(usize, usize)> {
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
            if one_block {
                break;
            }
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
    let idle = short_requests("h2", socks, tls).await?;
    let (a, b) = open("h2", Some(socks), tls, &mut JoinSet::new()).await?;
    let start = Instant::now();
    let end = start + LOAD;
    let mut bulk = JoinSet::new();
    bulk.spawn(async move {
        let (left, right) =
            tokio::try_join!(transfer(a, end, 0, false), transfer(b, end, 1, false))?;
        ensure!(left.0 == right.1 && left.1 == right.0 && left.0 > 0 && left.1 > 0);
        Ok::<_, anyhow::Error>((left.0 + left.1) as f64 * 8e-6 / start.elapsed().as_secs_f64())
    });
    sleep_until((start + WARM).into()).await;
    let loaded = short_requests("h2", socks, tls).await?;
    let count = loaded.within(start, end);
    let rate = bulk
        .join_next()
        .await
        .context("missing H2 bulk result")???;
    Ok(
        json!({"idle_p95_ms":idle.p95_ms,"loaded_p95_ms":loaded.p95_ms,
            "completed_in_window":count==loaded.times.len(),"short_in_window":count,"bulk_mbps":rate}),
    )
}

// A burst of ten packets has one common deadline. Keep the original
// clock even when a late producer catches up in the next turn.
fn due(start: Instant, index: usize) -> Instant {
    start + WARM + Duration::from_millis((index / BURST * BURST) as u64)
}

fn p95_us(values: &mut [u64]) -> Option<u64> {
    values.sort_unstable();
    values
        .get((values.len() * 95).div_ceil(100).checked_sub(1)?)
        .copied()
}

#[test]
fn burst_deadlines_survive_late_sends() {
    let start = Instant::now();
    let sent = due(start, 400) + Duration::from_millis(155);
    let reply = sent + Duration::from_millis(3);
    assert_eq!(due(start, 409), due(start, 400));
    assert_eq!(due(start, 410) - due(start, 409), Duration::from_millis(10));
    assert_eq!(reply - due(start, 409), Duration::from_millis(158));
    assert_eq!(p95_us(&mut []), None);
    assert_eq!(p95_us(&mut [5, 1, 3]), Some(5));
}

const LATE_US: u64 = 100_000;

fn us(a: Instant, b: Instant) -> u64 {
    a.saturating_duration_since(b).as_micros() as u64
}

#[derive(Default)]
struct Late {
    plan_only: u64,
    upload: u64,
    echo: u64,
    download: u64,
    combined: u64,
}

impl Late {
    // Classify each late response once. Include sender-only lateness
    // separately. A round trip can be late with no single leg over 100 ms.
    fn observe(&mut self, due: Instant, sent: Instant, at: Instant, back: Instant, reply: Instant) {
        if us(reply, sent) <= LATE_US {
            self.plan_only += u64::from(us(reply, due) > LATE_US);
            return;
        }
        let legs = [us(at, sent), us(back, at), us(reply, back)];
        let longest = *legs.iter().max().unwrap();
        if longest <= LATE_US || legs.iter().filter(|d| **d == longest).count() > 1 {
            self.combined += 1;
        } else if longest == legs[0] {
            self.upload += 1;
        } else if longest == legs[1] {
            self.echo += 1;
        } else {
            self.download += 1;
        }
    }
}

#[test]
fn separates_sender_upload_echo_download_and_combined_delays() {
    let mut late = Late::default();
    let start = Instant::now();
    let t = |n| start + Duration::from_millis(n);
    late.observe(start, t(155), t(156), t(157), t(158));
    late.observe(start, t(0), t(120), t(121), t(122));
    late.observe(start, t(0), t(1), t(141), t(142));
    late.observe(start, t(0), t(1), t(2), t(111));
    late.observe(start, t(0), t(70), t(73), t(129));
    late.observe(start, t(0), t(40), t(50), t(100));
    // The published counters use whole microseconds. Fractions below
    // the next tick must not create an extra category in the breakdown.
    let just_below = t(100) + Duration::from_nanos(999);
    late.observe(start, start, t(40), t(50), just_below);
    late.observe(start, t(40), t(50), t(60), just_below);
    assert_eq!(
        [
            late.plan_only,
            late.upload,
            late.echo,
            late.download,
            late.combined
        ],
        [1; 5]
    );
    late.observe(
        start,
        start,
        t(40),
        t(50),
        t(100) + Duration::from_micros(1),
    );
    assert_eq!(late.combined, 2);
}

async fn numbered(
    app: UdpSocket,
    target: UdpSocket,
    start: Instant,
    source: u32,
    packets: Vec<Vec<u8>>,
    catch_up: bool,
) -> Result<serde_json::Value> {
    // Separate target and application readers from the traffic source. Use
    // absolute deadlines, and count the packets actually sent under load.
    let end = Deadline::from_std(start + LOAD + Duration::from_secs(1));
    let echo = async {
        let mut buf = [0; 1201];
        let mut got = vec![None; MESSAGES];
        let mut n = 0;
        while let Ok(result) = tokio::time::timeout_at(end, target.recv_from(&mut buf)).await {
            let (len, peer) = result?;
            ensure!(len >= 4);
            let seq = u32::from_be_bytes(buf[..4].try_into()?).wrapping_sub(source) as usize;
            ensure!(
                seq < MESSAGES && got[seq].is_none() && buf[..len] == packets[seq][10..],
                "bad UDP request"
            );
            let arrived = Instant::now();
            ensure!(
                target.send_to(&buf[..len], peer).await? == len,
                "partial target reply"
            );
            got[seq] = Some((arrived, Instant::now()));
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
                sleep_until(due(start, i).into()).await;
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
    let mut lateness = Vec::new();
    let mut scheduled = Vec::new();
    let mut upload = Vec::new();
    let mut echo = Vec::new();
    let mut download = Vec::new();
    let mut late = Late::default();
    let mut longest_missing = 0;
    let mut consecutive = 0;
    let mut missing = [0usize; 4];
    let mut missed_upload = [0usize; 4];
    for (n, v) in replies.iter().enumerate() {
        let planned = due(start, n);
        lateness.push(us(sent[n], planned));
        if let Some((at, back)) = received[n] {
            upload.push(us(at, sent[n]));
            echo.push(us(back, at));
        }
        if let Some(t) = v {
            let (at, back) = received[n].context("reply without target receipt")?;
            late.observe(planned, sent[n], at, back, *t);
            rtt.push(us(*t, sent[n]));
            scheduled.push(us(*t, planned));
            download.push(us(*t, back));
            consecutive = 0;
        } else {
            consecutive += 1;
            longest_missing = longest_missing.max(consecutive);
            missing[n % 4] += 1;
            if received[n].is_none() {
                missed_upload[n % 4] += 1;
            }
        }
    }
    let at_target = upload.len();
    let mut arrivals: Vec<_> = replies.into_iter().flatten().collect();
    arrivals.sort_unstable();
    let reply_gap = arrivals.windows(2).map(|p| us(p[1], p[0])).max();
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
        ensure!(lateness[400] >= 150_000, "sender delay was omitted");
    }
    Ok(
        json!({"sizes":SIZES,"max_gap_us":max_gap_us,"sent_in_window":overlapped,"at_target":at_target,"replies":rtt.len(),
        "unanswered_by_size":missing,"missing_up_by_size":missed_upload,"p95_us":rtt[(rtt.len()*95).div_ceil(100)-1],
        "p99_us":rtt[(rtt.len()*99).div_ceil(100)-1],"over_100ms":rtt.iter().filter(|v|**v>LATE_US).count(),
        "send_late_p95_us":p95_us(&mut lateness),"upload_p95_us":p95_us(&mut upload),
        "target_p95_us":p95_us(&mut echo),"reply_p95_us":p95_us(&mut download),
        "scheduled_p95_us":p95_us(&mut scheduled),
        "scheduled_over_100ms":scheduled.iter().filter(|v|**v>LATE_US).count(),
        "target_sent":at_target,"sender_over_100ms":lateness.iter().filter(|v|**v>LATE_US).count(),
        "plan_only":late.plan_only,"late_upload":late.upload,"late_echo":late.echo,
        "late_download":late.download,"late_combined":late.combined,
        "longest_missing_run":longest_missing,"max_inter_reply_us":reply_gap}),
    )
}

pub(super) async fn run(
    proxies: &[(SocketAddr, Option<u32>)],
    controls: &mut Vec<TcpStream>,
    catch_up: bool,
    pause: Option<(&Cli, u64)>,
    started: tokio::sync::oneshot::Sender<Instant>,
) -> Result<(serde_json::Value, SocketDrops, Instant, Instant)> {
    let mut peers = Vec::new();
    for &(socks, pid) in proxies {
        let i = peers.len();
        let (a, b) = pressure_pair(socks, proxies.len())
            .await
            .with_context(|| format!("pressure window TCP setup for client {i}"))?;
        let (control, app) = native_udp::socks_udp(socks)
            .await
            .with_context(|| format!("pressure window UDP setup for client {i}"))?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        // Keep all local associations open until Linux counters have been read.
        controls.push(control);
        // Packet construction scales with target count. Complete it for
        // every target before starting the common 100 ms warm-up clock.
        let address = target.local_addr()?;
        let source = (i * MESSAGES) as u32;
        let mut packets = Vec::with_capacity(MESSAGES);
        for n in 0..MESSAGES {
            let mut data = vec![0xa8; SIZES[n % SIZES.len()]];
            data[..4].copy_from_slice(&(source + n as u32).to_be_bytes());
            packets.push(native_udp::packet(address, &data));
        }
        peers.push((a, b, app, target, pid, source, packets));
    }
    let start = Instant::now();
    started
        .send(start)
        .map_err(|_| anyhow::anyhow!("missing pressure observer"))?;
    let mut jobs = JoinSet::new();
    for (i, (a, b, app, target, pid, source, packets)) in peers.into_iter().enumerate() {
        jobs.spawn(async move {
            // Keep the two bulk endpoints and the numbered UDP exchange
            // independently schedulable. Both TCP directions share one deadline.
            let mut bulk = JoinSet::new();
            for (stream, direction) in [(a, 2 * i as u8), (b, 2 * i as u8 + 1)] {
                bulk.spawn(async move {
                    let counts = transfer(stream, start + LOAD, direction, false)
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
            let (data, udp) =
                tokio::try_join!(tcp, numbered(app, target, start, source, packets, catch_up))?;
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
    // Only the manual comparison suspends its own child. Leave time for
    // recovery between stops and measure the actual signal intervals.
    let mut pauses_us = Vec::new();
    let mut stop_lag_us = Vec::new();
    let mut next_stop = start + WARM;
    while !jobs.is_empty() {
        let event = tokio::select! {
            row = jobs.join_next() => row,
            _ = tick.tick() => None,
            _ = sleep_until(Deadline::from_std(next_stop)), if pause.is_some() && pauses_us.len() < 8 => {
                let (server, ms) = pause.unwrap();
                server.signal("-STOP")?;
                let stopped = Instant::now();
                stop_lag_us.push(stopped.duration_since(next_stop).as_micros());
                tokio::time::sleep(Duration::from_millis(ms)).await;
                server.signal("-CONT")?;
                pauses_us.push(stopped.elapsed().as_micros());
                next_stop = Instant::now() + Duration::from_millis(45);
                None
            }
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
    if pause.is_some() {
        ensure!(
            pauses_us.len() == 8 && next_stop <= start + LOAD,
            "incomplete server pauses: durations_us={pauses_us:?} stop_lag_us={stop_lag_us:?} \
             recovery_end_us={} load_us={}",
            next_stop.duration_since(start).as_micros(),
            LOAD.as_micros()
        );
    }
    Ok((
        json!({"bulk_mbps":bytes as f64*8e-6/elapsed,"samples":by_client,"driver_gap_us":max_gap.as_micros(),
            "requested_pause_ms":pause.map(|(_,ms)|ms), "server_pauses_us":pauses_us,
            "server_stop_lag_us":stop_lag_us}),
        others,
        start,
        start + LOAD,
    ))
}
