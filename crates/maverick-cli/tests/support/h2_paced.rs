//! Bounded release-only observations for the manual Linux H2 reference.
//! Keep the historical timing histograms alongside precise endpoint clocks.
use super::*;
use tokio::task::JoinSet;

const FLOWS: usize = 16;
const BLOCK: usize = 64 * 1024;
const SHORT: usize = 16 * 1024;
const LOAD: Duration = Duration::from_secs(30);
const OFFERED: usize = 300;

fn us(start: Instant, at: Instant) -> u64 {
    at.saturating_duration_since(start).as_micros() as u64
}

fn tail(samples: &mut [u64]) -> Result<[u64; 3]> {
    ensure!(!samples.is_empty(), "missing writes");
    samples.sort_unstable();
    Ok([95, 99, 100].map(|p| samples[(samples.len() * p).div_ceil(100) - 1]))
}

#[test]
fn paced_tail_uses_exact_nearest_ranks() -> Result<()> {
    let mut values: Vec<_> = (1..=300).rev().collect();
    ensure!(tail(&mut values)? == [285, 297, 300]);
    ensure!(tail(&mut [18, 12])? == [18; 3] && tail(&mut []).is_err());
    Ok(())
}

// A change in phase never swaps the senders, payloads, task order or clocks.
#[derive(Clone, Copy)]
struct Variant(u8);

impl Variant {
    fn parse(flag: &str) -> Result<Self> {
        ensure!(
            matches!(flag, "0" | "1" | "2" | "3"),
            "unexpected pacing case"
        );
        Ok(Self(flag.parse()?))
    }

    fn parallel(self) -> bool {
        self.0 >= 2
    }

    fn ticks(self, start: Instant, id: usize, download: bool) -> tokio::time::Interval {
        Schedule::Split.ticks(start, id, FLOWS, BLOCK, download ^ (self.0 % 2 == 1))
    }
}

type Sample = [u64; 11];

// Keep the ordinary soak path intact. Both arms here use the same metrics
// request and the same single blocking job as the regular resource snapshot.
#[derive(Clone, Copy)]
struct Probe {
    started: Instant,
    start: Instant,
    address: SocketAddr,
    server: u32,
    client: u32,
}

impl Probe {
    async fn collect(self, due: Deadline, selected: Instant) -> Result<Sample> {
        let query = Instant::now();
        let state = metrics(self.address).await?;
        let returned = Instant::now();
        let mut row = json!({
            "carrier": H2.label(), "phase": "load-0",
            "elapsed_seconds": self.started.elapsed().as_secs_f64(),
            "active_connections": state["active_connections"], "active_flows": state["active_flows"],
            "active_pre_auth": state["active_pre_auth"], "tcp_flows": state["tcp_flows"],
            "h3_packet_queue_drops": state["h3_packet_queue_drops"],
        });
        let (entered, clocks, server_at, client_at, host_at, tool, server, client, host) =
            tokio::task::spawn_blocking(move || {
                let entered = Instant::now();
                let [a, b, tool] = process_times([self.server, self.client, std::process::id()])?;
                let clocks = Instant::now();
                let server = resources_at(self.server, a)?;
                let server_at = Instant::now();
                let client = resources_at(self.client, b)?;
                let client_at = Instant::now();
                let host = host_context::sample().context("read host benchmark context")?;
                Ok::<_, anyhow::Error>((
                    entered,
                    clocks,
                    server_at,
                    client_at,
                    Instant::now(),
                    tool,
                    server,
                    client,
                    host,
                ))
            })
            .await??;
        let resumed = Instant::now();
        row["generator_cpu_seconds"] = json!(tool);
        row["server"] = server;
        row["client"] = client;
        row["host"] = host;
        println!("soak {row}");
        // The owner supplies the final stamp only after reclaiming the result.
        let printed = Instant::now();
        Ok([
            due.into_std(),
            selected,
            query,
            returned,
            entered,
            clocks,
            server_at,
            client_at,
            host_at,
            resumed,
            printed,
        ]
        .map(|at| us(self.start, at)))
    }
}

// Reuse the original sampling branch to reap the independent task. There
// is still one sample and a single original deadline for each initial tick.
enum SampleEvent {
    Due(Deadline),
    Collected(Sample),
    Churn(Deadline),
}

// Only resolve the initial tie. Both intervals already exist. The unselected
// interval retains its own due time and Delay behavior, even during an await.
async fn first_tick(
    sampler: &mut tokio::time::Interval,
    churn: &mut tokio::time::Interval,
    sample_first: bool,
) -> SampleEvent {
    let (primary, other) = if sample_first {
        (sampler, churn)
    } else {
        (churn, sampler)
    };
    let (sample, due) = tokio::select! {
        biased;
        due = primary.tick() => (sample_first, due),
        due = other.tick() => (!sample_first, due),
    };
    if sample {
        SampleEvent::Due(due)
    } else {
        SampleEvent::Churn(due)
    }
}

async fn next_sample(
    timer: &mut tokio::time::Interval,
    jobs: &mut JoinSet<Result<Sample>>,
) -> Result<SampleEvent> {
    if jobs.is_empty() {
        Ok(SampleEvent::Due(timer.tick().await))
    } else {
        Ok(SampleEvent::Collected(
            jobs.join_next().await.context("missing sample")???,
        ))
    }
}

#[tokio::test]
async fn split_pacing_preserves_both_lanes_and_periods() -> Result<()> {
    let start = Instant::now() - Duration::from_secs(1);
    let period = Duration::from_millis(100);
    for value in 0..4u8 {
        let case = Variant::parse(&value.to_string())?;
        ensure!(case.parallel() == (value >= 2));
        for id in 0..FLOWS {
            for download in [false, true] {
                let mut ticks = case.ticks(start, id, download);
                let slot = 2 * id + usize::from(download != matches!(value, 1 | 3));
                let first = start + Duration::from_micros(3_125 * slot as u64);
                ensure!(ticks.period() == period);
                ensure!(ticks.tick().await.into_std() == first);
                ensure!(ticks.tick().await.into_std() == first + period);
            }
        }
    }
    for input in ["4", "-1", "00", "split", ""] {
        ensure!(Variant::parse(input).is_err());
    }
    Ok(())
}

#[tokio::test]
async fn split_pacing_keeps_both_first_tick_deadlines() -> Result<()> {
    let reference = Deadline::now() - Duration::from_secs(1);
    for sample_first in [false, true] {
        let mut churn = tokio::time::interval_at(reference, Duration::from_secs(1));
        let sample_at = reference + Duration::from_micros(10);
        let mut timer = tokio::time::interval_at(sample_at, LOAD);
        churn.set_missed_tick_behavior(MissedTickBehavior::Delay);
        timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let event = first_tick(&mut timer, &mut churn, sample_first).await;
        if sample_first {
            ensure!(matches!(event, SampleEvent::Due(t) if t == sample_at));
            ensure!(churn.tick().await == reference);
        } else {
            ensure!(matches!(event, SampleEvent::Churn(t) if t == reference));
            ensure!(timer.tick().await == sample_at);
        }
    }
    // An earlier, ready tick must never wait for the preferred timer.
    let mut timer = tokio::time::interval_at(Deadline::now() + LOAD, LOAD);
    let mut churn = tokio::time::interval_at(reference, Duration::from_secs(1));
    let event = timeout(
        Duration::from_secs(1),
        first_tick(&mut timer, &mut churn, true),
    )
    .await?;
    ensure!(matches!(event, SampleEvent::Churn(t) if t == reference));
    Ok(())
}

#[tokio::test]
async fn split_pacing_reclaims_one_sample_and_surfaces_errors() -> Result<()> {
    let start = Instant::now();
    let mut load = Load::default();
    let mut jobs = JoinSet::new();
    let mut timer = interval(LOAD);
    ensure!(matches!(
        next_sample(&mut timer, &mut jobs).await?,
        SampleEvent::Due(_)
    ));
    jobs.spawn(async { Ok([0; 11]) });
    let SampleEvent::Collected(row) = next_sample(&mut timer, &mut jobs).await? else {
        bail!("expected one collected sample");
    };
    load.reclaim(row, start)?;
    ensure!(jobs.is_empty() && load.reclaim(row, start).is_err());
    let mut bad = row;
    bad[5] = 1;
    ensure!(Load::default().reclaim(bad, start).is_err());
    jobs.spawn(async { bail!("sample failed") });
    ensure!(next_sample(&mut timer, &mut jobs).await.is_err() && jobs.is_empty());
    Ok(())
}

#[derive(Default)]
struct Sent {
    durations: Vec<u64>,
    first: u64,
    last: u64,
    due: u64,
    written: u64,
    in_load: u64,
    closed: u64,
}

#[derive(Default)]
struct Received {
    bytes: u64,
    reads: u64,
    in_load: u64,
    first: u64,
    last: u64,
    eof: u64,
}

// Retain both directions separately. The original pacing histogram starts
// before accounting, the exact sample brackets write_all alone.
async fn endpoint(
    stream: TcpStream,
    start: Instant,
    mut ticks: tokio::time::Interval,
    pacing: &Pacing,
    (outgoing, incoming): (u8, u8),
) -> Result<(Sent, Received)> {
    let (mut reader, mut writer) = stream.into_split();
    let end = Deadline::from_std(start + LOAD);
    let send = async {
        let block = vec![outgoing; BLOCK];
        let mut tx = Sent {
            durations: Vec::with_capacity(OFFERED),
            ..Default::default()
        };
        while Deadline::now() < end {
            let due = ticks.tick().await;
            let now = Deadline::now();
            if now >= end {
                break;
            }
            pacing.observe(
                now.into_std().saturating_duration_since(start),
                now.saturating_duration_since(due),
            );
            let began = Instant::now();
            writer.write_all(&block).await?;
            let done = Instant::now();
            pacing.write_us[bucket(done.duration_since(now.into_std()))]
                .fetch_add(1, Ordering::Relaxed);
            if tx.durations.is_empty() {
                tx.first = us(start, began);
            }
            tx.durations.push(us(began, done));
            tx.last = us(start, began);
            tx.due = us(start, due.into_std());
            tx.written = us(start, done);
            if done < start + LOAD {
                tx.in_load += BLOCK as u64;
            }
        }
        writer.shutdown().await?;
        tx.closed = us(start, Instant::now());
        Ok::<_, anyhow::Error>(tx)
    };
    let receive = async {
        let mut bytes = vec![0; BLOCK];
        let mut rx = Received::default();
        loop {
            let n = reader.read(&mut bytes).await?;
            if n == 0 {
                break;
            }
            ensure!(
                bytes[..n].iter().all(|b| *b == incoming),
                "long-flow payload corruption"
            );
            let verified = Instant::now();
            pacing.received.fetch_add(n as u64, Ordering::Relaxed);
            pacing.reads.fetch_add(1, Ordering::Relaxed);
            if rx.reads == 0 {
                rx.first = us(start, verified);
            }
            rx.reads += 1;
            rx.last = us(start, verified);
            rx.bytes += n as u64;
            if verified < start + LOAD {
                rx.in_load = rx.bytes;
            }
        }
        rx.eof = us(start, Instant::now());
        Ok::<_, anyhow::Error>(rx)
    };
    tokio::try_join!(send, receive)
}

// Each concurrent request owns its target. Preserve the one-byte start
// marker and both 16 KiB payloads of measured_flow, including both EOFs.
async fn short(proxy: SocketAddr, start: Instant, due: Instant, id: usize) -> Result<[u64; 11]> {
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let address = target.local_addr()?;
    let now = || us(start, Instant::now());
    let began = now();
    let origin = async {
        let mut peer = target.accept().await?.0;
        ensure!(peer.read_u8().await? == 1, "missing short marker");
        short_transfer(peer, start).await
    };
    let request = async {
        let (mut local, status) = socks_connect(proxy, address).await?;
        ensure!(status == 0, "short admission rejected");
        let connected = now();
        local.write_all(&[1]).await?;
        Ok::<_, anyhow::Error>((connected, short_transfer(local, start).await?))
    };
    let ([_, target_full, target_eof], (connected, [first, full, eof])) =
        tokio::try_join!(origin, request)?;
    Ok([
        id as u64,
        (id / 4) as u64 * 1_000_000,
        us(start, due),
        began,
        connected,
        first,
        full,
        eof,
        target_full,
        target_eof,
        now(),
    ])
}

async fn short_transfer(stream: TcpStream, start: Instant) -> Result<[u64; 3]> {
    let (mut reader, writer) = stream.into_split();
    let receive = async {
        let mut data = [0; SHORT];
        let n = reader.read(&mut data).await?;
        let first = us(start, Instant::now());
        ensure!(n != 0, "missing short response");
        reader.read_exact(&mut data[n..]).await?;
        ensure!(data.iter().all(|b| *b == 0x5a), "short payload corruption");
        let full = us(start, Instant::now());
        ensure!(reader.read(&mut [0]).await? == 0, "extra short data");
        Ok::<_, anyhow::Error>([first, full, us(start, Instant::now())])
    };
    let (_, times) = tokio::try_join!(send_payload(writer, SHORT), receive)?;
    Ok(times)
}

#[derive(Default)]
struct Load {
    long: Vec<(usize, [(Sent, Received); 2])>,
    short: Vec<[u64; 11]>,
    churn_us: Vec<[u64; 3]>,
    sample_us: Option<[u64; 12]>,
}

impl Load {
    fn reclaim(&mut self, sample: Sample, start: Instant) -> Result<()> {
        let mut stamps = [0; 12];
        stamps[11] = us(start, Instant::now());
        stamps[..11].copy_from_slice(&sample);
        ensure!(
            stamps.is_sorted() && self.sample_us.is_none(),
            "invalid sample clocks"
        );
        self.sample_us = Some(stamps);
        Ok(())
    }

    fn finish(mut self, pacing: &Pacing) -> Result<Value> {
        let sample_us = self.sample_us.context("missing load sample")?;
        self.short.sort_unstable_by_key(|row| row[0]);
        self.long.sort_unstable_by_key(|row| row.0);
        ensure!(
            self.short
                .iter()
                .enumerate()
                .all(|(n, row)| row[0] == n as u64)
                && self.long.len() == FLOWS
                && self.long.iter().enumerate().all(|(n, row)| row.0 == n)
        );
        ensure!(
            self.churn_us.len() * 4 == self.short.len(),
            "missing short batch"
        );
        for (i, batch) in self.churn_us.iter().enumerate() {
            ensure!(
                batch.is_sorted()
                    && (i == 0 || self.churn_us[i - 1][2] <= batch[1])
                    && self.short[4 * i..4 * i + 4]
                        .iter()
                        .all(|r| r[1] == i as u64 * 1_000_000
                            && r[2] == batch[0]
                            && r[3] >= batch[1]
                            && r[10] <= batch[2]),
                "invalid short batch clocks"
            );
        }
        let mut directions = Vec::new();
        let mut samples: [Vec<u64>; 3] = Default::default();
        let mut reads = 0;
        for (id, pair) in self.long {
            for (lane, (mut tx, rx)) in pair.into_iter().enumerate() {
                let count = tx.durations.len();
                ensure!(
                    count <= OFFERED && rx.bytes == (count * BLOCK) as u64,
                    "long-flow byte counts differ"
                );
                reads += rx.reads;
                let [p95, p99, max] = tail(&mut tx.durations)?;
                samples[0].extend_from_slice(&tx.durations);
                samples[lane + 1].extend_from_slice(&tx.durations);
                directions.push([
                    id as u64,
                    lane as u64,
                    (count * BLOCK) as u64,
                    rx.bytes,
                    count as u64,
                    rx.reads,
                    rx.in_load,
                    tx.first,
                    tx.last,
                    tx.written,
                    rx.last,
                    tx.closed,
                    rx.eof,
                    (OFFERED - count) as u64,
                    p95,
                    p99,
                    max,
                    rx.first,
                    tx.due,
                    tx.in_load,
                ]);
            }
        }
        ensure!(
            reads == pacing.reads.load(Ordering::Relaxed)
                && samples[0].len() as u64 == pacing.writes.load(Ordering::Relaxed)
        );
        let [all, up, down] = samples.each_mut().map(|s| tail(s));
        // Serialize after taking the final process clocks.
        for (n, rows) in self.short.chunks(40).enumerate() {
            println!(
                "h2rows {}",
                json!({"kind":"short","offset":40*n,"rows":rows})
            );
        }
        println!(
            "h2rows {}",
            json!({"kind":"long","offset":0,"rows":directions})
        );
        Ok(json!({"write_us":[all?, up?, down?], "sample_us":sample_us, "churn_us":self.churn_us}))
    }
}

const H2: LoadRoute = LoadRoute::H2;

async fn transfer(
    pair: &ObservedPair,
    variant: Variant,
    sample_first: bool,
    started: Instant,
) -> Result<(usize, Value)> {
    let mut pairs = Vec::with_capacity(FLOWS);
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let setup = Instant::now();
    for _ in 0..FLOWS {
        let (app, status) = socks_connect(pair.socks, listener.local_addr()?).await?;
        ensure!(status == 0, "long-flow setup rejected");
        pairs.push((app, listener.accept().await?.0));
    }
    let setup_seconds = setup.elapsed().as_secs_f64();
    let mut long = JoinSet::new();
    let mut load = Load::default();
    let pacing = Arc::new(Pacing {
        starts: (0..LOAD.as_millis()).map(|_| AtomicU32::new(0)).collect(),
        ..Default::default()
    });
    let ids = [
        pair.client.child.id(),
        pair.server.child.id(),
        std::process::id(),
    ];
    let proxy = pair.socks;
    phase("load", started);
    let before = process_clocks(ids)?;
    let start = Instant::now();
    let end = Deadline::from_std(start + LOAD);
    for (id, (local, peer)) in pairs.into_iter().enumerate() {
        let pacing = Arc::clone(&pacing);
        long.spawn(async move {
            let ticks = |download| variant.ticks(start, id, download);
            let ((up, received_down), (down, received_up)) = tokio::try_join!(
                endpoint(local, start, ticks(false), &pacing, (0x35, 0x6a)),
                endpoint(peer, start, ticks(true), &pacing, (0x6a, 0x35))
            )?;
            ensure!(Deadline::now() >= end, "early long flow completion");
            Ok::<_, anyhow::Error>((id, [(up, received_up), (down, received_down)]))
        });
    }
    let probe = Probe {
        started,
        start,
        address: pair.metrics,
        server: ids[1],
        client: ids[0],
    };
    let mut sampling = JoinSet::new();
    let mut churn = interval(Duration::from_secs(1));
    churn.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut samples = interval(LOAD);
    samples.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut initial = Some(sample_first);
    loop {
        let event = if let Some(prefer) = initial.take() {
            tokio::select! {
                biased;
                _ = sleep_until(end) => break,
                joined = long.join_next(), if !long.is_empty() => {
                    load.long.push(joined.context("missing long flow")???);
                    continue;
                }
                event = first_tick(&mut samples, &mut churn, prefer) => event,
            }
        } else {
            tokio::select! {
                _ = sleep_until(end) => break,
                joined = long.join_next(), if !long.is_empty() => {
                    load.long.push(joined.context("missing long flow")???);
                    continue;
                }
                due = churn.tick() => SampleEvent::Churn(due),
                event = next_sample(&mut samples, &mut sampling), if load.sample_us.is_none() => event?,
            }
        };
        let selected = Instant::now();
        match event {
            SampleEvent::Churn(due) => {
                if Deadline::now() >= end {
                    break;
                }
                let mut jobs = JoinSet::new();
                for id in load.short.len()..load.short.len() + 4 {
                    jobs.spawn(timeout(LOAD, short(proxy, start, due.into_std(), id)));
                }
                while let Some(result) = jobs.join_next().await {
                    load.short.push(result???);
                }
                load.churn_us.push([
                    us(start, due.into_std()),
                    us(start, selected),
                    us(start, Instant::now()),
                ]);
            }
            SampleEvent::Due(due) => {
                if Deadline::now() >= end {
                    break;
                }
                pacing.report(H2, 0, start, load.short.len());
                let work = probe.collect(due, selected);
                if variant.parallel() {
                    sampling.spawn(work);
                } else {
                    load.reclaim(work.await?, start)?;
                }
            }
            SampleEvent::Collected(row) => load.reclaim(row, start)?,
        }
    }
    phase("drain", started);
    timeout(Duration::from_secs(15), async {
        while let Some(result) = long.join_next().await {
            load.long.push(result??);
        }
        if let Some(result) = sampling.join_next().await {
            load.reclaim(result??, start)?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("long-flow completion timed out")??;
    let transfer_seconds = start.elapsed().as_secs_f64();
    let after = process_clocks(ids)?;
    let transfer_cpu_ms = [0, 1, 2].map(|i| after[i].elapsed_ms(before[i]));
    let short_flows = load.short.len();
    let long_bytes: u64 = load
        .long
        .iter()
        .flat_map(|(_, pair)| pair)
        .map(|(_, rx)| rx.bytes)
        .sum();
    pacing.report(H2, 0, start, short_flows);
    let timing = pacing.summary(BLOCK, long_bytes)?;
    let mut study = load.finish(&pacing)?;
    study["variant"] = json!(variant.0);
    study["sample_first"] = json!(sample_first);
    study["load_us"] = json!(us(started, start));
    let total = FLOWS + short_flows;
    phase("cancel", started);
    cancelled_local_flow(proxy).await?;
    phase("interrupt", started);
    interrupt_flows(proxy, 4).await?;
    phase("recover", started);
    let target = Arc::new(listener);
    flow_batch(proxy, &target, 8, BLOCK).await?;
    wait_for_drained(pair.metrics, false).await?;
    snapshot(
        H2,
        "drained-0",
        started,
        &pair.server,
        Some(&pair.client),
        pair.metrics,
        true,
    )
    .await?;
    println!(
        "soak {}",
        json!({"carrier":"h2", "cycle":0, "load_seconds":30,
        "setup_seconds":setup_seconds,"transfer_seconds":transfer_seconds,
        "transfer_cpu_ms":transfer_cpu_ms,"concurrency":FLOWS, "block_bytes":BLOCK,
        "long_bytes":long_bytes, "short_flows":short_flows,"timing":timing,"recovery":"passed"})
    );
    Ok((total + 8, study))
}

// Verify the final report after a successful process exit. The first
// client includes five one-way fault probes and one flow held through stop.
async fn stop_client(
    client: &mut Cli,
    dir: &Path,
    filename: &str,
    clean: usize,
    faults: usize,
) -> Result<Value> {
    client.stop("-INT").await?;
    let pool = client
        .reader
        .take()
        .context("missing reader")?
        .join()
        .map_err(|_| anyhow::anyhow!("failed pool reader"))?
        .context("missing pool counters")?
        .counts;
    let report: Value = serde_json::from_slice(&std::fs::read(dir.join(filename))?)?;
    let tcp = &report["tcp"];
    let total = clean + faults;
    ensure!(
        report["version"] == "1.16.0"
            && report["configured"]["tcp_preference"] == "h2"
            && tcp["h2_admitted"] == total
            && tcp["h3_admitted"] == 0
            && tcp["websocket_admitted"] == 0
            && tcp["flows_with_reply"] == clean,
        "unexpected CLI, admission or reply count"
    );
    check_tcp_outcomes(&report, clean, faults)?;
    let created = pool["connections_created"]
        .as_u64()
        .context("missing connection count")?;
    ensure!(
        created > 0
            && created <= total as u64
            && pool["streams_opened"] == total
            && pool["streams_reused"] == total as u64 - created
            && pool["reconnects"] == created - 1,
        "invalid H2 reuse history"
    );
    for key in [
        "stream_open_failures",
        "readiness_failures",
        "handshake_timeouts",
        "timeout_retirements",
    ] {
        ensure!(pool[key] == 0, "H2 setup failure");
    }
    Ok(json!({"admitted":total,"replies":clean,"pool":pool,"ends":tcp["relay_ends"]}))
}

fn phase(name: &str, start: Instant) {
    println!("h2phase {name} {}", us(start, Instant::now()));
}

pub(super) async fn run() -> Result<()> {
    let variant = Variant::parse(&std::env::var("MAVERICK_H2_PACED_CASE")?)?;
    let sample_first = std::env::var("MAVERICK_H2_SAMPLE_FIRST")?.parse::<bool>()?;
    let started = Instant::now();
    phase("start", started);
    let fixture = Fixture::for_transport(false, FLOWS * 2)?;
    let dir = fixture.directory.path();
    let exe = tested_cli();
    // Request the shutdown report without changing the reference UDP policy.
    let mut pair = start_programs(
        &fixture,
        H2,
        true,
        false,
        None,
        Command::new(&exe),
        Command::new(&exe),
    )
    .await?;
    let address = pair.metrics;
    phase("baseline", started);
    snapshot(
        H2,
        "baseline",
        started,
        &pair.server,
        Some(&pair.client),
        address,
        true,
    )
    .await?;
    phase("setup", started);
    let (clean, mut study) = transfer(&pair, variant, sample_first, started).await?;
    phase("idle", started);
    sleep(Duration::from_secs(15)).await;
    snapshot(
        H2,
        "idle-0",
        started,
        &pair.server,
        Some(&pair.client),
        address,
        true,
    )
    .await?;

    phase("held", started);
    let target = Arc::new(TcpListener::bind("127.0.0.1:0").await?);
    let (mut held, status) = socks_connect(pair.socks, target.local_addr()?).await?;
    ensure!(status == 0, "client-exit setup rejected");
    let mut peer = target.accept().await?.0;
    held.write_all(b"active").await?;
    let mut bytes = [0; 6];
    peer.read_exact(&mut bytes).await?;
    ensure!(&bytes == b"active", "changed exit probe");
    snapshot(
        H2,
        "before-client-stop",
        started,
        &pair.server,
        Some(&pair.client),
        address,
        true,
    )
    .await?;
    phase("client_stop", started);
    let initial = stop_client(&mut pair.client, dir, "stats.json", clean, 6).await?;
    let mut rest = Vec::new();
    timeout(Duration::from_secs(15), peer.read_to_end(&mut rest))
        .await
        .context("client exit did not release target")??;
    ensure!(rest.is_empty(), "unexpected exit payload");
    drop(held);
    wait_for_drained(address, true).await?;
    snapshot(
        H2,
        "client-stopped",
        started,
        &pair.server,
        None,
        address,
        true,
    )
    .await?;

    phase("restart", started);
    let mut restarted = Cli::spawn(
        dir,
        "client",
        "client.yaml",
        &["--report", "restart.json"],
        None,
    )?;
    let socks = restarted.ready(SOCKS_READY).await?;
    restarted.ready(HTTP_READY).await?;
    phase("resume", started);
    flow_batch(socks, &target, 8, BLOCK).await?;
    wait_for_drained(address, false).await?;
    snapshot(
        H2,
        "restarted",
        started,
        &pair.server,
        Some(&restarted),
        address,
        true,
    )
    .await?;
    phase("restart_stop", started);
    let resumed = stop_client(&mut restarted, dir, "restart.json", 8, 0).await?;
    wait_for_drained(address, true).await?;
    let final_state = metrics(address).await?;
    ensure!(
        final_state["tcp_flows"] == clean + 6 + 8
            && final_state["active_flows"] == 0
            && final_state["active_connections"] == 0
            && final_state["active_pre_auth"] == 0
    );
    phase("server_stop", started);
    pair.server.stop("-INT").await?;
    phase("complete", started);
    study["initial"] = initial;
    study["resumed"] = resumed;
    study["stopped"] = json!([1, 1, 1]);
    study["final_flows"] = final_state["tcp_flows"].clone();
    println!("h2study {study}");
    Ok(())
}
