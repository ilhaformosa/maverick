//! Single-connection H3 uploads, with either a new request or an in-stream change.
use super::*;
use serde_json::Value;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

#[derive(Clone, Copy)]
struct Clock {
    origin: Instant,
    middle: Option<Instant>,
    deadline: Option<Instant>,
    ids: [u32; 3],
}

impl Clock {
    fn us(self, time: Instant) -> u64 {
        window::us(time, self.origin)
    }
}

// Count whole numbered blocks at their own observed event. A write may
// straddle a boundary, and the reader may run before write_all returns.
#[derive(Default)]
struct Counts {
    total: usize,
    middle: usize,
    in_load: usize,
}

impl Counts {
    fn add(&mut self, size: usize, at: Instant, clock: Clock) {
        self.total += size;
        if clock.middle.is_some_and(|end| at < end) {
            self.middle = self.total;
        }
        if clock.deadline.is_none_or(|end| at < end) {
            self.in_load = self.total;
        }
    }
}

struct Direction {
    started: Counts,
    written: Counts,
    verified: Counts,
    first_write: Option<Instant>,
    last_write: Option<Instant>,
    first_read: Option<Instant>,
    last_read: Option<Instant>,
    last_verified: Option<Instant>,
    shutdown: Instant,
    eof: Instant,
    middle_sample: Option<Value>,
}

impl Direction {
    fn trace(&self, clock: Clock) -> Value {
        let at = |t| clock.us(t);
        json!({
            "first_write_us":self.first_write.map(at), "last_write_us":self.last_write.map(at),
            "first_read_us":self.first_read.map(at), "last_read_us":self.last_read.map(at),
            "last_verified_us":self.last_verified.map(at),
            "shutdown_us":at(self.shutdown), "eof_us":at(self.eof),
            "mid_started":clock.middle.map(|_| self.started.middle),
            "mid_written":clock.middle.map(|_| self.written.middle),
            "in_started":self.started.in_load, "in_written":self.written.in_load,
        })
    }
}

impl Counts {
    // Clip the two writer prefixes to the receiver's [middle, deadline)
    // byte range. This partitions the newly verified bytes without assuming
    // that kernel acceptance, write completion and receipt happen in lockstep.
    fn crossing(&self, mid_started: usize, mid_written: usize) -> Value {
        let clip = |offset: usize| offset.min(self.in_load).saturating_sub(self.middle);
        let written = clip(mid_written);
        let started = clip(mid_started);
        json!({
            "written_before":written,
            "started_before":started - written,
            "started_after":self.in_load - self.middle - started,
        })
    }
}

// None means write until the deadline. Some(0) still half-closes and
// requires the receiving application to observe an empty, orderly EOF.
async fn direction(
    mut writer: OwnedWriteHalf,
    mut reader: OwnedReadHalf,
    amount: Option<usize>,
    down: bool,
    clock: Clock,
) -> Result<Direction> {
    let size = amount.filter(|&n| n > 0).unwrap_or(BLOCK).min(BLOCK);
    let marker = if clock.deadline.is_some() {
        u8::from(down)
    } else if down {
        0x5a
    } else {
        0xa5
    };
    let mut started = Counts::default();
    let mut written = Counts::default();
    let mut verified = Counts::default();
    let (mut first_write, mut last_write) = (None, None);
    let (mut first_read, mut last_read) = (None, None);
    let mut last_verified = None;
    let mut middle_sample = None;
    let tx = async {
        let mut block = vec![marker; size];
        if let Some(middle) = clock.middle.filter(|_| down) {
            // Sleep only the reverse writer. The target keeps reading
            // uploads while this branch waits. Record the actual sample
            // before the first reverse write, not at a fabricated tick.
            tokio::time::sleep_until(middle.into()).await;
            middle_sample = Some(transition_clocks::take(clock.ids, clock.origin)?);
        }
        while amount.is_none_or(|limit| started.total < limit) {
            block[..8].copy_from_slice(&(started.total as u64).to_be_bytes());
            let at = Instant::now();
            if clock.deadline.is_some_and(|deadline| at >= deadline) {
                break;
            }
            first_write.get_or_insert(at);
            started.add(size, at, clock);
            writer
                .write_all(&block)
                .await
                .context("transition block write")?;
            let done = Instant::now();
            last_write = Some(done);
            written.add(size, done, clock);
        }
        writer
            .shutdown()
            .await
            .context("transition write shutdown")?;
        Ok::<_, anyhow::Error>(Instant::now())
    };
    let rx = async {
        let mut data = vec![0; size];
        let mut expected = vec![marker; size];
        loop {
            let n = reader.read(&mut data).await.context("transition read")?;
            if n == 0 {
                break;
            }
            first_read.get_or_insert_with(Instant::now);
            reader
                .read_exact(&mut data[n..])
                .await
                .context("incomplete transition block")?;
            last_read = Some(Instant::now());
            expected[..8].copy_from_slice(&(verified.total as u64).to_be_bytes());
            ensure!(
                data == expected,
                "incorrect transition bytes or block order"
            );
            let checked = Instant::now();
            last_verified = Some(checked);
            verified.add(size, checked, clock);
        }
        Ok::<_, anyhow::Error>(Instant::now())
    };
    let (shutdown, eof) = tokio::try_join!(tx, rx)?;
    ensure!(
        started.total == written.total && written.total == verified.total,
        "transition totals differ after EOF"
    );
    if let Some(n) = amount {
        ensure!(verified.total == n, "incorrect fixed transfer length");
    } else {
        ensure!(
            verified.total > 0,
            "no data in an active transition direction"
        );
    }
    Ok(Direction {
        started,
        written,
        verified,
        first_write,
        last_write,
        first_read,
        last_read,
        last_verified,
        shutdown,
        eof,
        middle_sample,
    })
}

fn amounts(step: &str) -> Result<(Option<usize>, Option<usize>)> {
    Ok(match step {
        "cold_upload" | "warm_upload" | "third_upload" => (Some(64 * MIB), Some(0)),
        "timed_upload" => (None, Some(0)),
        "timed_duplex" | "change" => (None, None),
        "warmup" => (Some(BLOCK), Some(BLOCK)),
        "recovery" => (Some(4096), Some(4096)),
        _ => bail!("unknown H3 transition step"),
    })
}

async fn operation(p: &ObservedPair, step: &str, ids: [u32; 3], origin: Instant) -> Result<Value> {
    let (amount, reverse) = amounts(step)?;
    let before = transition_clocks::take(ids, origin)?;
    let start = Instant::now();
    let mut stages = [start; 5];
    let (app, target) = socks_pair_observed(p.socks, Some(&mut stages)).await?;
    let begin = Instant::now();
    let middle = (step == "change").then_some(begin + window::LOAD);
    let deadline = amount
        .is_none()
        .then_some(middle.unwrap_or(begin) + window::LOAD);
    let clock = Clock {
        origin,
        middle,
        deadline,
        ids,
    };
    let (app_read, app_write) = app.into_split();
    let (target_read, target_write) = target.into_split();
    let (up, down) = tokio::try_join!(
        direction(app_write, target_read, amount, false, clock),
        direction(target_write, app_read, reverse, true, clock)
    )?;
    let end = Instant::now();
    let after = transition_clocks::take(ids, origin)?;
    if let Some(midpoint) = middle {
        ensure!(
            up.started.middle > 0
                && down.started.middle == 0
                && down.middle_sample.is_some()
                && down.first_write.is_some_and(|at| at >= midpoint),
            "missing or misordered H3 transition"
        );
    }
    let state = soak::metrics(p.metrics).await?;
    let at = |t| clock.us(t);
    Ok(json!({
        "step":step, "start_us":at(start), "begin_us":at(begin),
        "connect_us":at(stages[0]), "connected_us":at(stages[1]),
        "greeted_us":at(stages[2]), "requested_us":at(stages[3]), "admitted_us":at(stages[4]),
        "mid_us":middle.map(at), "deadline_us":deadline.map(at), "end_us":at(end),
        "before":before, "mid":down.middle_sample, "after":after,
        "up":up.verified.total, "down":down.verified.total,
        "in_up":up.verified.in_load, "in_down":down.verified.in_load,
        "mid_up":middle.map(|_| up.verified.middle),
        "mid_down":middle.map(|_| down.verified.middle),
        "up_trace":up.trace(clock), "down_trace":down.trace(clock),
        "crossing":middle.map(|_| up.verified.crossing(up.started.middle, up.written.middle)),
        "queue_drops":state["h3_packet_queue_drops"], "socket_drops":socket_drops(p)?,
    }))
}

#[derive(Default)]
pub(super) struct Progress {
    pub(super) step: Option<&'static str>,
    pub(super) completed: Vec<Value>,
}

fn steps(shape: &str) -> Result<&'static [&'static str]> {
    let sequence: &[&str] = match shape {
        "history" => &["cold_upload", "warm_upload", "timed_upload", "timed_duplex"],
        "change" => &["cold_upload", "warm_upload", "change"],
        "alone" => &["warmup", "timed_duplex"],
        "series" => &["cold_upload", "warm_upload", "third_upload"],
        _ => bail!("unknown H3 transition shape"),
    };
    Ok(sequence)
}

pub(super) async fn measure(
    [route, listener]: [LoadRoute; 2],
    client: &OsStr,
    server: &OsStr,
    shape: &str,
    origin: Instant,
    progress: &mut Progress,
) -> Result<serde_json::Value> {
    ensure!(
        route.uses_h3() && listener.uses_h3(),
        "transition comparison requires H3 on both sides"
    );
    let steps = steps(shape)?;
    progress.step = Some("start");
    let fixture = Fixture::for_transport(true, 16)?;
    let mut p = soak::start_routes(
        &fixture,
        [route, listener],
        true,
        true,
        None,
        program(client, None),
        program(server, None),
    )
    .await?;
    let ids = [p.client.child.id(), p.server.child.id(), std::process::id()];
    progress.completed.reserve(steps.len() + 1);
    for &step in steps {
        progress.step = Some(step);
        let sample = operation(&p, step, ids, origin)
            .await
            .with_context(|| format!("H3 {step}"))?;
        progress.completed.push(sample);
    }
    progress.step = Some("recovery");
    let recovery = operation(&p, "recovery", ids, origin)
        .await
        .context("H3 recovery")?;
    progress.completed.push(recovery);
    progress.step = Some("close");
    soak::wait_for_flows(p.metrics).await?;
    p.client.stop("-INT").await?;
    soak::wait_for_drained(p.metrics, true).await?;
    let closed = soak::metrics(p.metrics).await?;
    let report: Value =
        serde_json::from_slice(&std::fs::read(fixture.directory.path().join("stats.json"))?)?;
    p.server.stop("-INT").await?;
    let expected = steps.len() + 1;
    let tcp = &report["tcp"];
    let pool = &report["h3_pool"];
    ensure!(
        report["configured"]["tcp_preference"] == route.label()
            && closed["tcp_flows"] == expected
            && tcp["h3_admitted"] == expected
            && tcp["h2_admitted"] == 0
            && tcp["websocket_admitted"] == 0
            && report["automatic_selection"]["h3_unavailable"] == 0
            && report["automatic_selection"]["h3_cooldown_skips"] == 0,
        "missing H3 admission or unexpected fallback"
    );
    soak::check_relay_ends(&report, expected)?;
    ensure!(
        pool["connections_created"] == 1
            && pool["streams_reused"] == expected - 1
            && pool["idle_replacements"] == 0
            && pool["single_stream_peers"] == 0,
        "transition or recovery did not reuse the original H3 connection"
    );
    let (recovery, samples) = progress
        .completed
        .split_last()
        .context("missing transfer recovery")?;
    Ok(json!({
        "carrier":route.label(), "listener":listener.label(), "shape":shape,
        "samples":samples, "recovery":recovery,
        "h3_pool":pool, "quic":transport_metrics(&closed),
        "tcp":{"requests":tcp["requests"], "h3_admitted":tcp["h3_admitted"],
            "open_failures":tcp["open_failures"], "relay_ends":tcp["relay_ends"]},
        "parallelism":std::thread::available_parallelism()?.get(),
    }))
}

#[test]
fn transition_series_preserves_three_fixed_uploads_and_recovery() -> Result<()> {
    let series = steps("series")?;
    assert_eq!(series, ["cold_upload", "warm_upload", "third_upload"]);
    for &step in series {
        assert_eq!(amounts(step)?, (Some(64 * MIB), Some(0)));
    }
    assert_eq!(amounts("recovery")?, (Some(4096), Some(4096)));
    assert_eq!(
        steps("history")?,
        ["cold_upload", "warm_upload", "timed_upload", "timed_duplex"]
    );
    assert_eq!(steps("change")?, ["cold_upload", "warm_upload", "change"]);
    assert_eq!(steps("alone")?, ["warmup", "timed_duplex"]);
    assert_eq!(amounts("timed_upload")?, (None, Some(0)));
    assert_eq!(amounts("timed_duplex")?, (None, None));
    assert_eq!(amounts("change")?, (None, None));
    assert_eq!(amounts("warmup")?, (Some(BLOCK), Some(BLOCK)));
    Ok(())
}

#[test]
fn transition_boundaries_credit_only_completed_blocks_before_each_cutoff() {
    let origin = Instant::now();
    let middle = origin + window::LOAD;
    let deadline = middle + window::LOAD;
    let tick = Duration::from_nanos(1);
    let clock = Clock {
        origin,
        middle: Some(middle),
        deadline: Some(deadline),
        ids: [0; 3],
    };
    let mut up = Counts::default();
    for at in [middle - tick, middle, deadline - tick, deadline] {
        up.add(BLOCK, at, clock);
    }
    assert_eq!(up.middle, BLOCK);
    assert_eq!(up.in_load - up.middle, 2 * BLOCK);
    assert_eq!(up.total - up.in_load, BLOCK);
    let mut down = Counts::default();
    down.add(BLOCK, middle, clock);
    down.add(BLOCK, deadline, clock);
    assert_eq!(down.middle, 0);
    assert_eq!(down.in_load, BLOCK);
    assert_eq!(down.total, 2 * BLOCK);
}

#[test]
fn transition_midpoint_counts_only_blocks_verified_in_the_second_interval() {
    let verified = Counts {
        total: 8 * BLOCK,
        middle: 3 * BLOCK,
        in_load: 7 * BLOCK,
    };
    let split = verified.crossing(5 * BLOCK, 4 * BLOCK);
    assert_eq!(split["written_before"], BLOCK);
    assert_eq!(split["started_before"], BLOCK);
    assert_eq!(split["started_after"], 2 * BLOCK);
    // A read can finish before the matching write returns.
    let ahead = verified.crossing(3 * BLOCK, 2 * BLOCK);
    assert_eq!(ahead["written_before"], 0);
    assert_eq!(ahead["started_before"], 0);
    assert_eq!(ahead["started_after"], 4 * BLOCK);
}

#[tokio::test]
async fn transition_verifies_the_final_block_after_a_one_way_shutdown() -> Result<()> {
    timeout(Duration::from_secs(5), async {
        let (left, right) = local_pair().await?;
        let (lr, lw) = left.into_split();
        let (rr, rw) = right.into_split();
        let clock = Clock {
            origin: Instant::now(),
            middle: None,
            deadline: None,
            ids: [std::process::id(); 3],
        };
        let (up, down) = tokio::try_join!(
            direction(lw, rr, Some(BLOCK * 2), false, clock),
            direction(rw, lr, Some(0), true, clock),
        )?;
        ensure!(up.verified.in_load == 2 * BLOCK && down.verified.total == 0);
        ensure!(up.last_verified.is_some_and(|t| t <= up.eof));
        ensure!(down.first_read.is_none() && down.last_verified.is_none());
        ensure!(down.first_write.is_none() && down.last_write.is_none());

        // Force the empty reverse EOF to precede the first upload byte.
        let (left, right) = local_pair().await?;
        let (lr, lw) = left.into_split();
        let (rr, rw) = right.into_split();
        let empty = direction(rw, lr, Some(0), true, clock).await?;
        let upload = direction(lw, rr, Some(BLOCK), false, clock).await?;
        ensure!(upload.first_write.is_some_and(|t| t >= empty.eof));
        ensure!(
            upload.verified.total == BLOCK && upload.last_verified.is_some_and(|t| t <= upload.eof)
        );

        // Recovery is a fresh request with a body and orderly EOF both ways.
        let (left, right) = local_pair().await?;
        let (lr, lw) = left.into_split();
        let (rr, rw) = right.into_split();
        let (request, reply) = amounts("recovery")?;
        let (up, down) = tokio::try_join!(
            direction(lw, rr, request, false, clock),
            direction(rw, lr, reply, true, clock),
        )?;
        for result in [up, down] {
            ensure!(result.written.total == 4096 && result.verified.in_load == 4096);
            ensure!(result.last_write.is_some_and(|t| t <= result.shutdown));
            ensure!(result.last_verified.is_some_and(|t| t <= result.eof));
        }
        let clocks = transition_clocks::take(clock.ids, clock.origin)?;
        ensure!(clocks["driver"]["user_ticks"].is_u64());
        Ok::<_, anyhow::Error>(())
    })
    .await?
}
