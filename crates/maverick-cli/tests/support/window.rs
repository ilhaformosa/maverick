// A fixed amount of data finishes sooner on faster machines. Hold all
// connections busy on one common clock as a second, independent comparison.
use super::*;
use tokio::time::{sleep_until, Instant as Deadline};

pub(super) const MESSAGES: usize = 1_000;
pub(super) const SIZES: [usize; 4] = [4, 256, 1024, 1100];
pub(super) const WARM: Duration = Duration::from_millis(100);
pub(super) const LOAD: Duration = Duration::from_millis(1400);
const REPLY_TAIL: Duration = Duration::from_secs(1);

pub(in crate::bulk) async fn transfer(
    stream: TcpStream,
    end: Instant,
    direction: u8,
    one_block: bool,
) -> Result<(usize, usize)> {
    let (sent, received, _) = transfer_until(stream, end, end, direction, one_block).await?;
    Ok((sent, received))
}

pub(super) async fn transfer_until(
    stream: TcpStream,
    write_until: Instant,
    read_cutoff: Instant,
    direction: u8,
    one_block: bool,
) -> Result<(usize, usize, usize)> {
    let (sent, received, [verified]) = transfer_at(
        stream,
        write_until,
        [read_cutoff],
        direction,
        one_block,
        None,
    )
    .await?;
    Ok((sent, received, verified))
}

pub(super) fn segment_cutoffs(start: Instant, end: Instant) -> (Instant, [Instant; 3]) {
    let span = end.duration_since(start);
    (start, [start + span / 3, start + 2 * span / 3, end])
}

// Each endpoint supplies both its write and read clocks. Per direction,
// the sender records completed bytes and write_all time in fields 0..6.
// The receiver records time from a full read to the next read in 6..9.
// Both clocks include descheduling and cover only the local endpoint.
// Fields 9..12 mark the first operation, first positive read or full
// write, and first verified block (same full write for the sender).
// Nanoseconds since the common start plus one. Zero means no data.
pub(super) async fn transfer_study(
    stream: TcpStream,
    write_until: Instant,
    (start, cutoffs): (Instant, [Instant; 3]),
    direction: u8,
) -> Result<(usize, usize, [usize; 3], [[u64; 12]; 2])> {
    let mut supply = EndpointStudy::new(start, cutoffs);
    let mut verification = EndpointStudy::new(start, cutoffs);
    let (sent, received, verified) = transfer_at(
        stream,
        write_until,
        cutoffs,
        direction,
        false,
        Some((&mut supply, &mut verification)),
    )
    .await?;
    Ok((
        sent,
        received,
        verified,
        [supply.finish(true), verification.finish(false)],
    ))
}

struct EndpointStudy<const N: usize> {
    start: Instant,
    first: [Option<Instant>; 3],
    cutoffs: [Instant; N],
    next: usize,
    written: [u64; N],
    elapsed: [Duration; N],
}

impl<const N: usize> EndpointStudy<N> {
    fn new(start: Instant, cutoffs: [Instant; N]) -> Self {
        Self {
            start,
            first: [None; 3],
            cutoffs,
            next: 0,
            written: [0; N],
            elapsed: [Duration::ZERO; N],
        }
    }

    fn observe(&mut self, from: Instant, to: Instant, written: usize) {
        // Split elapsed time across boundaries, but credit a completed
        // block only to the interval containing its completion.
        while let Some(&end) = self.cutoffs.get(self.next) {
            let begin = self.cutoffs[..self.next]
                .last()
                .copied()
                .unwrap_or(self.start);
            self.elapsed[self.next] += to.min(end).saturating_duration_since(from.max(begin));
            if to < end {
                self.written[self.next] += written as u64;
                break;
            }
            self.next += 1;
        }
    }

    fn finish(self, writer: bool) -> [u64; 12] {
        let mut row = [0; 12];
        for (i, at) in self.first.into_iter().enumerate() {
            if let Some(at) = at {
                row[9 + i] = at.duration_since(self.start).as_nanos() as u64 + 1;
            }
        }
        let mut cumulative = 0;
        for (i, elapsed) in self.elapsed.into_iter().enumerate() {
            let micros = elapsed.as_micros() as u64;
            if !writer {
                row[6 + i] = micros;
            } else {
                cumulative += self.written[i];
                row[i] = cumulative;
                row[3 + i] = micros;
            }
        }
        row
    }
}

// Each cutoff records the last whole-block count observed strictly before it.
// Advance the cursor at most N times over the entire transfer.
struct VerifiedBytes<const N: usize> {
    cutoffs: [Instant; N],
    counts: [usize; N],
    next: usize,
    previous: usize,
}

impl<const N: usize> VerifiedBytes<N> {
    fn new(cutoffs: [Instant; N]) -> Self {
        Self {
            cutoffs,
            counts: [0; N],
            next: 0,
            previous: 0,
        }
    }

    fn observe(&mut self, reading: Instant, bytes: usize) {
        while self.next < N && reading >= self.cutoffs[self.next] {
            self.counts[self.next] = self.previous;
            self.next += 1;
        }
        self.previous = bytes;
    }

    fn finish(mut self) -> [usize; N] {
        self.counts[self.next..].fill(self.previous);
        self.counts
    }
}

async fn transfer_at<const N: usize>(
    stream: TcpStream,
    write_until: Instant,
    read_cutoffs: [Instant; N],
    direction: u8,
    one_block: bool,
    study: Option<(&mut EndpointStudy<N>, &mut EndpointStudy<N>)>,
) -> Result<(usize, usize, [usize; N])> {
    let side = if direction & 1 == 0 {
        "application"
    } else {
        "target"
    };
    let (mut supply, mut verification) = study.unzip();
    let (mut r, mut w) = stream.into_split();
    let tx = async {
        let mut block = vec![direction; BLOCK];
        let mut bytes = 0usize;
        let mut ready = Instant::now();
        while ready < write_until {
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
            // Reuse the next loop's deadline check as the completion clock.
            ready = Instant::now();
            if let Some(study) = &mut supply {
                if bytes == BLOCK {
                    study.first = [Some(writing), Some(ready), Some(ready)];
                }
                study.observe(writing, ready, BLOCK);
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
        let mut verified = VerifiedBytes::new(read_cutoffs);
        let mut checking = None;
        loop {
            let reading = Instant::now();
            // The next read (including the one returning EOF) follows
            // verification of the previous whole block. Reuse its clock.
            verified.observe(reading, bytes);
            if let (Some(study), Some(from)) = (&mut verification, checking) {
                if bytes == BLOCK {
                    study.first[2] = Some(reading);
                }
                study.observe(from, reading, 0);
            }
            let n = r.read(&mut data).await.with_context(|| {
                format!(
                    "{side} reading after {bytes} verified bytes, waiting {} ms",
                    reading.elapsed().as_millis()
                )
            })?;
            if n == 0 {
                break;
            }
            if let Some(study) = &mut verification {
                if bytes == 0 {
                    study.first[0] = Some(reading);
                    study.first[1] = Some(Instant::now());
                }
            }
            r.read_exact(&mut data[n..]).await.with_context(|| {
                format!(
                    "partial TCP block at {side} after {bytes} verified bytes, waiting {} ms",
                    reading.elapsed().as_millis()
                )
            })?;
            if verification.is_some() {
                checking = Some(Instant::now());
            }
            expected[..8].copy_from_slice(&(bytes as u64).to_be_bytes());
            ensure!(
                data == expected,
                "changed data or order during sustained load"
            );
            bytes += BLOCK;
        }
        Ok::<_, anyhow::Error>((bytes, verified.finish()))
    };
    let (sent, (received, in_load)) = tokio::try_join!(tx, rx)?;
    Ok((sent, received, in_load))
}

#[test]
fn single_interval_credits_only_blocks_completed_before_the_cutoff() {
    let end = Instant::now() + LOAD;
    let tick = Duration::from_micros(1);
    let mut supply = EndpointStudy::new(end - LOAD, [end]);
    supply.observe(end - 2 * tick, end - tick, BLOCK);
    supply.observe(end - tick, end, BLOCK);
    supply.observe(end, end + tick, BLOCK);
    assert_eq!(
        supply.finish(true)[..9],
        [BLOCK as u64, 0, 0, 2, 0, 0, 0, 0, 0]
    );

    let mut check = EndpointStudy::new(end - LOAD, [end]);
    check.observe(end - tick, end + tick, 0);
    assert_eq!(check.finish(false)[..9], [0, 0, 0, 0, 0, 0, 1, 0, 0]);
    let mut verified = VerifiedBytes::new([end]);
    verified.observe(end - tick, BLOCK);
    verified.observe(end, 2 * BLOCK);
    verified.observe(end + tick, 3 * BLOCK);
    assert_eq!(verified.finish(), [BLOCK]);
}

#[test]
fn download_study_splits_time_and_excludes_late_blocks() {
    let start = Instant::now();
    let (_, cutoffs) = segment_cutoffs(start, start + 3 * LOAD);
    let [first, second, last] = cutoffs;
    let tick = Duration::from_micros(1);
    let mut supply = EndpointStudy::new(start, cutoffs);
    supply.observe(first - tick, first, BLOCK);
    supply.observe(second - tick, second + tick, BLOCK);
    supply.observe(last - tick, last + tick, BLOCK);
    let b = BLOCK as u64;
    assert_eq!(supply.finish(true)[..9], [0, b, 2 * b, 1, 1, 2, 0, 0, 0]);

    let mut check = EndpointStudy::new(start, cutoffs);
    check.observe(first - tick, second + tick, 0);
    assert_eq!(
        check.finish(false)[..9],
        [0, 0, 0, 0, 0, 0, 1, LOAD.as_micros() as u64, 1]
    );
}

#[test]
fn short_load_uses_three_adjacent_intervals_and_distinct_first_reads() {
    let start = Instant::now();
    let (_, ends) = segment_cutoffs(start, start + LOAD);
    let tick = Duration::from_micros(1);
    assert_eq!(
        ends.map(|end| end.duration_since(start).as_nanos()),
        [466_666_666, 933_333_333, 1_400_000_000]
    );
    let mut sample = EndpointStudy::new(start, ends);
    sample.first = [Some(start), Some(start + tick), Some(start + tick * 2)];
    sample.observe(ends[0] - tick, ends[1] + tick, 0);
    assert_eq!(&sample.finish(false)[6..], &[1, 466_666, 1, 1, 1001, 2001]);
    assert_eq!(EndpointStudy::new(start, ends).finish(true), [0; 12]);
}

#[test]
fn verified_bytes_exclude_each_segment_boundary() {
    let start = Instant::now();
    let cutoffs = [start + LOAD, start + 2 * LOAD, start + 3 * LOAD];
    let mut counts = VerifiedBytes::new(cutoffs);
    counts.observe(start, BLOCK);
    counts.observe(cutoffs[0], 2 * BLOCK);
    counts.observe(cutoffs[1], 3 * BLOCK);
    counts.observe(cutoffs[2], 4 * BLOCK);
    assert_eq!(counts.finish(), [BLOCK, 2 * BLOCK, 3 * BLOCK]);

    // One read spans two cutoffs. EOF precedes the last cutoff.
    let mut counts = VerifiedBytes::new(cutoffs);
    counts.observe(start, BLOCK);
    counts.observe(cutoffs[1], 2 * BLOCK);
    assert_eq!(counts.finish(), [BLOCK, BLOCK, 2 * BLOCK]);
}

#[tokio::test]
async fn read_cutoff_is_independent_of_the_local_half_close() -> Result<()> {
    timeout(Duration::from_secs(5), async {
        for expected in [BLOCK, 0] {
            let (app, target) = local_pair().await?;
            let now = Instant::now();
            let end = now + Duration::from_secs(5);
            let cutoff = if expected == 0 { now } else { end };
            let (client, peer) = tokio::try_join!(
                transfer_until(app, now, cutoff, 0, false),
                transfer(target, end, 1, true)
            )?;
            assert_eq!(client, (0, BLOCK, expected));
            assert_eq!(peer, (BLOCK, 0));
        }
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[tokio::test]
async fn service_upload_verifies_a_late_block_after_the_target_half_closes() -> Result<()> {
    timeout(Duration::from_secs(5), async {
        let (mut app, target) = local_pair().await?;
        let end = Instant::now();
        let cutoffs = segment_cutoffs(end - LOAD, end);
        // All cutoffs have already passed. Force the empty reverse EOF
        // before the upload so this test does not depend on scheduling.
        let upload = async {
            ensure!(app.read(&mut [0]).await? == 0);
            let mut block = vec![10; BLOCK];
            block[..8].copy_from_slice(&0u64.to_be_bytes());
            app.write_all(&block).await?;
            app.shutdown().await?;
            Ok::<_, anyhow::Error>(())
        };
        let receive = transfer_study(target, end, cutoffs, 11);
        let ((), (sent, received, verified, [tx, rx])) = tokio::try_join!(upload, receive)?;
        assert_eq!((sent, received, verified), (0, BLOCK, [0; 3]));
        assert_eq!(tx, [0; 12]);
        assert!(rx[9] > LOAD.as_nanos() as u64 && rx[9..].is_sorted());
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

// Check that batching large responses leaves room for a short request
// on the same H2 pool. A slow host may finish the sample after the load.
pub(super) async fn h2_requests(socks: SocketAddr, tls: &Tls) -> Result<serde_json::Value> {
    let idle = short_requests("h2", socks, None).await?;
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
    let loaded = short_requests("h2", socks, Some(start + WARM)).await?;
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

// Stagger only the first deadline. A burst of N messages still recurs
// every N milliseconds, including when the producer is late.
#[derive(Clone, Copy)]
pub(super) struct Pace {
    burst: usize,
    offset: Duration,
    catch_up: bool,
}

impl Pace {
    pub(super) fn new(plan: Plan, peer: usize, targets: usize, catch_up: bool) -> Self {
        let micros = if plan.stagger {
            peer * plan.burst * 1000 / targets
        } else {
            0
        };
        Self {
            burst: plan.burst,
            offset: Duration::from_micros(micros as u64),
            catch_up,
        }
    }

    pub(super) fn due(self, start: Instant, index: usize) -> Instant {
        start + WARM + self.offset + Duration::from_millis((index / self.burst * self.burst) as u64)
    }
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
    let pace = Pace::new(Plan::STANDARD, 0, 4, true);
    let due = |start, i| pace.due(start, i);
    let sent = due(start, 400) + Duration::from_millis(155);
    let reply = sent + Duration::from_millis(3);
    assert_eq!(due(start, 409), due(start, 400));
    assert_eq!(due(start, 410) - due(start, 409), Duration::from_millis(10));
    assert_eq!(reply - due(start, 409), Duration::from_millis(158));
    assert_eq!(p95_us(&mut []), None);
    assert_eq!(p95_us(&mut [5, 1, 3]), Some(5));
}

#[test]
fn all_burst_sizes_hold_message_count_and_rate() {
    let start = Instant::now();
    for burst in [1, 5, 10] {
        for stagger in [false, true] {
            let plan = Plan {
                burst,
                stagger,
                ..Plan::STANDARD
            };
            let mut last = None;
            for peer in 0..16 {
                let pace = Pace::new(plan, peer, 16, false);
                let first = pace.due(start, 0);
                if let Some(previous) = last {
                    assert_eq!(first > previous, stagger);
                }
                last = Some(first);
                assert_eq!(first, pace.due(start, burst - 1));
                assert_eq!(pace.due(start, MESSAGES) - first, Duration::from_secs(1));
                assert!(pace.due(start, MESSAGES - 1) < start + WARM + Duration::from_secs(1));
            }
        }
    }
}

pub(super) const LATE_US: u64 = 100_000;

pub(super) fn us(a: Instant, b: Instant) -> u64 {
    a.saturating_duration_since(b).as_micros() as u64
}

#[derive(Default)]
struct Late {
    plan_only: u64,
    upload: u64,
    echo: u64,
    download: u64,
    combined: u64,
    unordered: u64,
}

fn legs_in_order(sent: Instant, at: Instant, back: Instant, reply: Option<Instant>) -> bool {
    sent <= at && at <= back && reply.is_none_or(|t| back <= t)
}

impl Late {
    // Classify each late response once. Include sender-only lateness
    // separately. A round trip can be late with no single leg over 100 ms.
    fn observe(&mut self, due: Instant, sent: Instant, at: Instant, back: Instant, reply: Instant) {
        // Tasks can record a receive before the sender returns. Keep a
        // valid end-to-end delay, but never assign its longest leg when
        // the clocks are out of order. Maintain the four-way CI sum.
        if reply < sent {
            return;
        }
        if us(reply, sent) <= LATE_US {
            self.plan_only += u64::from(us(reply, due) > LATE_US);
            return;
        }
        if !legs_in_order(sent, at, back, Some(reply)) {
            self.unordered += 1;
            self.combined += 1;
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
fn reversed_legs_keep_only_ordered_end_to_end_times() {
    let mut late = Late::default();
    let start = Instant::now();
    let t = |millis| start + Duration::from_millis(millis);
    for (sent, at, back, reply) in [(5, 1, 2, 130), (1, 125, 131, 130), (1, 130, 129, 131)] {
        assert!(!legs_in_order(t(sent), t(at), t(back), Some(t(reply))));
        late.observe(start, t(sent), t(at), t(back), t(reply));
    }
    assert_eq!((late.upload, late.echo, late.download), (0, 0, 0));
    assert_eq!((late.combined, late.unordered), (3, 3));
    late.observe(start, t(150), t(120), t(130), t(135));
    assert_eq!(late.plan_only, 0);
    assert!(legs_in_order(t(3), t(3), t(4), None));
    assert!(!legs_in_order(t(4), t(3), t(4), None));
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

// Keep the first eight inclusive ranges and always keep the longest,
// including the actual event times at its endpoints. Cap CI output for
// alternating loss. Measurements and all totals still cover every packet.
#[derive(Default)]
struct Runs(Vec<[usize; 2]>);

impl Runs {
    fn push(&mut self, index: usize) {
        if let Some(range) = self.0.last_mut().filter(|r| r[1] + 1 == index) {
            range[1] = index;
        } else {
            self.0.push([index, index]);
        }
    }

    fn longest(&self) -> Option<[usize; 2]> {
        self.0.iter().copied().max_by_key(|[a, b]| b - a)
    }

    fn describe(&self, stamp: impl Fn(usize) -> [Option<u64>; 5]) -> serde_json::Value {
        let Some([a, b]) = self.longest() else {
            return json!(null);
        };
        json!({"count":self.0.len(),"ranges":&self.0[..self.0.len().min(8)],
            "longest":[a,b],"start_us":stamp(a),"end_us":stamp(b)})
    }
}

#[test]
fn intervals_keep_local_sequence_numbers_and_late_incidents() {
    let mut ranges = Runs::default();
    for n in (0..16).step_by(2).chain(400..410).chain(980..1000) {
        ranges.push(n);
    }
    let record = ranges.describe(|n| [Some(n as u64); 5]);
    assert_eq!(record["count"], 10);
    assert_eq!(record["longest"], json!([980, 999]));
    assert_eq!(record["end_us"][0], 999);
    assert_eq!(record["ranges"][7], json!([14, 14]));
}

// A staggered plan can still produce a burst when the runtime wakes
// multiple senders together. Count actual sends over rolling intervals.
pub(super) fn peak_sends(sorted: &[Instant], width: Duration) -> usize {
    let mut first = 0;
    let mut peak = 0;
    for (i, &now) in sorted.iter().enumerate() {
        while now.duration_since(sorted[first]) >= width {
            first += 1;
        }
        peak = peak.max(i + 1 - first);
    }
    peak
}

#[test]
fn rolling_send_peak_uses_half_open_intervals() {
    let start = Instant::now();
    let times = [0, 800, 930, 1000, 1050, 1800].map(|us| start + Duration::from_micros(us));
    assert_eq!(peak_sends(&times, Duration::from_millis(1)), 4);
    assert_eq!(peak_sends(&times, Duration::from_millis(10)), 6);
}

// The fixture owns both sockets for one target and one window. Match
// their live IDs only, even when other exchanges run in this process.
#[cfg(any(target_os = "linux", test))]
fn endpoint_counts(table: impl std::io::BufRead, ids: [&str; 2]) -> Option<[u64; 2]> {
    let mut counts = [None; 2];
    for row in table.lines().skip(1) {
        let row = row.ok()?;
        let mut fields = row.split_whitespace();
        // Same IPv4 UDP columns as live_udp_drops. Never emit a row or ID.
        let Some(id) = fields.nth(9) else { continue };
        if let Some(i) = ids.iter().position(|&own| own == id) {
            counts[i] = Some(fields.next_back()?.parse::<u64>().ok()?);
            if let [Some(target), Some(app)] = counts {
                return Some([target, app]);
            }
        }
    }
    None
}

#[test]
fn endpoint_counts_exclude_other_windows_and_require_both_sockets() {
    let table = b"header\n\
        0: x x x x x x x x 300 1 x 99\n\
        1: x x x x x x x x 200 1 x 0\n\
        2: x x x x x x x x 100 1 x 17\n";
    assert_eq!(endpoint_counts(&table[..], ["100", "200"]), Some([17, 0]));
    assert_eq!(endpoint_counts(&table[..], ["100", "400"]), None);
}

#[cfg(target_os = "linux")]
pub(super) fn endpoint_drops(target: &UdpSocket, app: &UdpSocket) -> Option<serde_json::Value> {
    use std::os::{fd::AsRawFd, unix::fs::MetadataExt};

    let inode = |socket: &UdpSocket| {
        let path = format!("/proc/self/fd/{}", socket.as_raw_fd());
        std::fs::metadata(path)
            .ok()
            .map(|stat| stat.ino().to_string())
    };
    let ids = [inode(target)?, inode(app)?];
    let table = std::io::BufReader::new(std::fs::File::open("/proc/self/net/udp").ok()?);
    let [target, app] = endpoint_counts(table, [&ids[0], &ids[1]])?;
    Some(json!({"target":target,"app":app}))
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn fresh_pressure_endpoints_have_separate_live_counters() -> Result<()> {
    let target = UdpSocket::bind("127.0.0.1:0").await?;
    let app = UdpSocket::bind("127.0.0.1:0").await?;
    assert_eq!(
        endpoint_drops(&target, &app),
        Some(json!({"target":0,"app":0}))
    );
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub(super) fn endpoint_drops(_: &UdpSocket, _: &UdpSocket) -> Option<serde_json::Value> {
    None
}

async fn numbered(
    app: UdpSocket,
    target: UdpSocket,
    start: Instant,
    source: u32,
    packets: Vec<Vec<u8>>,
    pace: Pace,
) -> Result<(serde_json::Value, Vec<Instant>)> {
    // Separate target and application readers from the traffic source. Use
    // absolute deadlines, and count the packets actually sent under load.
    let cutoff = start + LOAD + REPLY_TAIL;
    let end = Deadline::from_std(cutoff);
    let echo = async {
        let mut buf = [0; 1201];
        let mut got = vec![None; MESSAGES];
        let mut n = 0;
        while let Ok(result) = tokio::time::timeout_at(end, target.recv_from(&mut buf)).await {
            let (len, peer) = result?;
            let arrived = Instant::now();
            ensure!(len >= 4);
            let seq = u32::from_be_bytes(buf[..4].try_into()?).wrapping_sub(source) as usize;
            ensure!(
                seq < MESSAGES && got[seq].is_none() && buf[..len] == packets[seq][10..],
                "bad UDP request"
            );
            // A ready socket can win timeout_at after the physical deadline.
            // Reject that observation before sending an out-of-window echo.
            ensure!(
                arrived < cutoff,
                "expired target read for source {source} packet {seq} at {} us",
                us(arrived, start)
            );
            ensure!(
                tokio::time::timeout_at(end, target.send_to(&buf[..len], peer))
                    .await
                    .context("UDP echo exceeded the receive cutoff")??
                    == len,
                "partial target reply"
            );
            let back = Instant::now();
            got[seq] = Some((arrived, back));
            n += 1;
            if n == MESSAGES || back >= cutoff {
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
            let received = Instant::now();
            ensure!(len >= 14);
            let seq = u32::from_be_bytes(buf[10..14].try_into()?).wrapping_sub(source) as usize;
            ensure!(
                seq < MESSAGES && got[seq].is_none() && buf[..len] == packets[seq],
                "bad UDP reply"
            );
            got[seq] = Some(received);
            n += 1;
            if received >= cutoff {
                break;
            }
        }
        Ok::<_, anyhow::Error>(got)
    };
    let send = async {
        let mut stamps = Vec::with_capacity(MESSAGES);
        for (i, packet) in packets.iter().enumerate() {
            if i.is_multiple_of(pace.burst) {
                sleep_until(pace.due(start, i).into()).await;
            }
            // Reproduce a late sender without delaying the echo or receive
            // futures. Keep all original deadlines after this one pause.
            if pace.catch_up && i == 400 {
                tokio::time::sleep(Duration::from_millis(155)).await;
            }
            ensure!(app.send(packet).await? == packet.len());
            stamps.push(Instant::now());
        }
        Ok::<_, anyhow::Error>(stamps)
    };
    let (sent, received, replies) = tokio::try_join!(send, echo, receive)?;
    let (mut row, stamps) = summarize(
        start,
        source,
        pace,
        || endpoint_drops(&target, &app),
        Trace {
            sent,
            received,
            replies,
        },
    )?;
    // Read the effective limits while these two fixture endpoints are
    // still alive. Neither is the proxy's own SOCKS or QUIC socket.
    row["app_buffer_bytes"] = json!(socket2::SockRef::from(&app).recv_buffer_size()?);
    row["target_buffer_bytes"] = json!(socket2::SockRef::from(&target).recv_buffer_size()?);
    Ok((row, stamps))
}

pub(super) struct Trace {
    pub sent: Vec<Instant>,
    pub received: Vec<Option<(Instant, Instant)>>,
    pub replies: Vec<Option<Instant>>,
}

// Both control drivers use the same clock, payload counts and lateness
// classification. All probes are removed before this comparison.
pub(super) fn summarize(
    start: Instant,
    source: u32,
    pace: Pace,
    lookup_drops: impl FnOnce() -> Option<serde_json::Value>,
    trace: Trace,
) -> Result<(serde_json::Value, Vec<Instant>)> {
    let Trace {
        sent,
        received,
        replies,
    } = trace;
    ensure!(sent.len() == MESSAGES && received.len() == MESSAGES && replies.len() == MESSAGES);
    let mut rtt = Vec::new();
    let mut lateness = Vec::new();
    let mut scheduled = Vec::new();
    let mut upload = Vec::new();
    let mut echo = Vec::new();
    let mut download = Vec::new();
    let mut late = Late::default();
    let mut unanswered = Runs::default();
    let mut upstream = Runs::default();
    let mut after_echo = Runs::default();
    let mut delayed = Runs::default();
    let mut inverted = Runs::default();
    let mut sender_late = Runs::default();
    let mut missing = [0usize; 4];
    let mut missed_upload = [0usize; 4];
    let end = start + LOAD;
    let cutoff = end + REPLY_TAIL;
    let mut in_load = 0;
    for (n, v) in replies.iter().enumerate() {
        let planned = pace.due(start, n);
        let slip = us(sent[n], planned);
        lateness.push(slip);
        if slip > LATE_US {
            sender_late.push(n);
        }
        if let Some((at, back)) = received[n] {
            ensure!(
                (start..cutoff).contains(&at) && (start..cutoff).contains(&back),
                "target outside window for source {source} packet {n}, read {} us, echo {} us",
                us(at, start),
                us(back, start)
            );
            if legs_in_order(sent[n], at, back, *v) {
                upload.push(us(at, sent[n]));
                echo.push(us(back, at));
                if let Some(t) = v {
                    download.push(us(*t, back));
                }
            } else {
                inverted.push(n);
            }
        }
        if let Some(t) = v {
            ensure!(
                (start..cutoff).contains(t),
                "reply outside window for source {source} packet {n} at {} us",
                us(*t, start)
            );
            in_load += usize::from(*t < end);
            let (at, back) = received[n].context("reply without target receipt")?;
            late.observe(planned, sent[n], at, back, *t);
            scheduled.push(us(*t, planned));
            if let Some(delta) = t.checked_duration_since(sent[n]) {
                let elapsed = delta.as_micros() as u64;
                rtt.push(elapsed);
                if elapsed > LATE_US {
                    delayed.push(n);
                }
            }
        } else {
            unanswered.push(n);
            missing[n % 4] += 1;
            if received[n].is_none() {
                upstream.push(n);
                missed_upload[n % 4] += 1;
            } else {
                after_echo.push(n);
            }
        }
    }
    // Clock order affects attribution only, never payload accounting.
    let at_target = received.iter().flatten().count();
    let delivered = replies.iter().flatten().count();
    let timing_samples = json!({"upload":upload.len(),"echo":echo.len(),"download":download.len(),
        "rtt":rtt.len(),"scheduled":scheduled.len(),"inverted":at_target-upload.len(),
        "inverted_rtt":delivered-rtt.len(),"unattributed_late":late.unordered});
    let longest_missing = unanswered
        .longest()
        .map_or(0, |[first, last]| last + 1 - first);
    // Microseconds from one common start. Keep the same five positions
    // when a datagram never makes it to the target or the application.
    let stamp = |n: usize| {
        [
            Some(pace.due(start, n)),
            Some(sent[n]),
            received[n].map(|v| v.0),
            received[n].map(|v| v.1),
            replies[n],
        ]
        .map(|v| v.map(|t| us(t, start)))
    };
    let intervals = json!({"first_us":stamp(0),"last_us":stamp(MESSAGES-1),
        "unanswered":unanswered.describe(stamp),"missing_up":upstream.describe(stamp),
        "missing_after_echo":after_echo.describe(stamp),
        "late":delayed.describe(stamp),"sender_late":sender_late.describe(stamp),
        "inverted":inverted.describe(stamp)});
    let mut arrivals: Vec<_> = replies.into_iter().flatten().collect();
    arrivals.sort_unstable();
    let reply_gap = arrivals.windows(2).map(|p| us(p[1], p[0])).max();
    let overlapped = sent.iter().filter(|&&t| (start..end).contains(&t)).count();
    let max_gap_us = sent
        .windows(2)
        .map(|p| (p[1] - p[0]).as_micros())
        .max()
        .unwrap_or(0);
    // Inspect only incomplete exchanges after the reply deadline, while
    // both endpoints are still open. A missing reading is not a zero.
    let drops = if delivered < MESSAGES {
        lookup_drops()
    } else {
        None
    };
    // If the sender misses the window entirely there may be no RTT samples.
    // Report both counts before rejecting either kind of incomplete trial.
    ensure!(
        overlapped == MESSAGES && !rtt.is_empty(),
        "incomplete pressure window for source {source}: {overlapped}/{MESSAGES} sent in time, \
         {at_target} at target, {} replies, first send {} us after start, max gap {max_gap_us} us, \
         elapsed {} ms, endpoint drops {drops:?}",
        delivered,
        sent[0].duration_since(start).as_micros(),
        start.elapsed().as_millis(),
    );
    rtt.sort_unstable();
    if pace.catch_up {
        ensure!(max_gap_us >= 150_000, "sender pause missing");
        ensure!(lateness[400] >= 150_000, "sender delay was omitted");
    }
    Ok((
        json!({"sizes":SIZES,"max_gap_us":max_gap_us,"sent_in_window":overlapped,"at_target":at_target,"replies":delivered,
        "in_load":in_load,"in_tail":delivered-in_load,"unanswered":MESSAGES-delivered,
        "timing_samples":timing_samples,
        "unanswered_by_size":missing,"missing_up_by_size":missed_upload,"p95_us":rtt[(rtt.len()*95).div_ceil(100)-1],
        "p99_us":rtt[(rtt.len()*99).div_ceil(100)-1],"over_100ms":rtt.iter().filter(|v|**v>LATE_US).count(),
        "send_late_p95_us":p95_us(&mut lateness),"upload_p95_us":p95_us(&mut upload),
        "target_p95_us":p95_us(&mut echo),"reply_p95_us":p95_us(&mut download),
        "scheduled_p95_us":p95_us(&mut scheduled),
        "scheduled_over_100ms":scheduled.iter().filter(|v|**v>LATE_US).count(),
        "target_sent":at_target,"sender_over_100ms":lateness.iter().filter(|v|**v>LATE_US).count(),
        "plan_only":late.plan_only,"late_upload":late.upload,"late_echo":late.echo,
        "late_download":late.download,"late_combined":late.combined,
        "endpoint_socket_drops":drops,
        "longest_missing_run":longest_missing,"max_inter_reply_us":reply_gap,"intervals":intervals}),
        sent,
    ))
}

pub(super) async fn run(
    proxies: &[(SocketAddr, Option<u32>)],
    controls: &mut Vec<TcpStream>,
    catch_up: bool,
    plan: Plan,
    pause: Option<&Cli>,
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
        let pace = Pace::new(plan, i, proxies.len(), catch_up);
        jobs.spawn(async move {
            // Keep the two bulk endpoints and the numbered UDP exchange
            // independently schedulable. Both TCP directions share one deadline.
            let mut bulk = JoinSet::new();
            for (stream, direction) in [(a, 2 * i as u8), (b, 2 * i as u8 + 1)] {
                bulk.spawn(async move {
                    // Match the short-request driver's directional workload.
                    // The small reverse transfer still checks half-close and integrity.
                    let one_block = matches!(
                        (plan.direction, direction & 1),
                        (controls::Direction::Upload, 1) | (controls::Direction::Download, 0)
                    );
                    let counts = transfer(stream, start + LOAD, direction, one_block)
                        .await
                        .with_context(|| format!("pressure window TCP client {i}"))?;
                    ensure!(
                        !one_block || counts.0 == BLOCK,
                        "missing reverse control block"
                    );
                    Ok::<_, anyhow::Error>((direction, counts, start.elapsed().as_secs_f64()))
                });
            }
            let tcp = async {
                let (first, left, t1) = bulk
                    .join_next()
                    .await
                    .context("missing first TCP endpoint")???;
                let (_, right, t2) = bulk
                    .join_next()
                    .await
                    .context("missing other TCP endpoint")???;
                ensure!(
                    left.0 == right.1 && left.1 == right.0 && left.0 > 0 && left.1 > 0,
                    "pressure window TCP client {i} sent/received {left:?} and {right:?}"
                );
                let (up, down) = if first & 1 == 0 { left } else { right };
                Ok::<_, anyhow::Error>((up, down, t1.max(t2)))
            };
            let (data, udp) =
                tokio::try_join!(tcp, numbered(app, target, start, source, packets, pace))?;
            let drops = pid.map(live_udp_drops).transpose()?.flatten();
            Ok::<_, anyhow::Error>((i, data, udp, drops))
        });
    }
    let mut by_client = vec![json!(null); proxies.len()];
    let mut sends = Vec::with_capacity(proxies.len() * MESSAGES);
    let mut others = SocketDrops::default();
    let mut bytes = 0;
    let mut elapsed = 0.0_f64;
    // A long wait for data need not imply a gap in the test task itself.
    // Sample only the task collecting results, off the data path.
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // Retain the due and observed times of the existing collector ticks
    // so a long completion gap can be aligned with the observer's delay.
    let mut ticks_us = Vec::with_capacity(16);
    let mut last = start;
    let mut max_gap = Duration::ZERO;
    // Only the manual comparison suspends its own child. Leave time for
    // recovery between stops and measure the actual signal intervals.
    let mut pauses_us = Vec::new();
    let mut stop_lag_us = Vec::new();
    let mut stop_offsets_us = Vec::new();
    let mut next_stop = start + WARM + Duration::from_millis(plan.pause_offset_ms);
    while !jobs.is_empty() {
        let event = tokio::select! {
            row = jobs.join_next() => row,
            due = tick.tick() => {
                let due = due.into_std();
                if due <= start + LOAD {
                    ticks_us.push([us(due, start), us(Instant::now(), start)]);
                }
                None
            },
            _ = sleep_until(Deadline::from_std(next_stop)), if pause.is_some() && pauses_us.len() < 8 => {
                let server = pause.unwrap();
                let ms = plan.pause_ms;
                server.signal("-STOP")?;
                let stopped = Instant::now();
                stop_lag_us.push(stopped.duration_since(next_stop).as_micros());
                stop_offsets_us.push(us(stopped,start));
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
        let (i, (up, down, t), (udp, sent), drops) = row?.with_context(|| {
            format!(
                "pressure window after {} ms, largest driver gap {} ms",
                start.elapsed().as_millis(),
                max_gap.as_millis(),
            )
        })?;
        sends.extend(sent);
        let n = up + down;
        bytes += n;
        elapsed = elapsed.max(t);
        by_client[i] = json!({"mbps":n as f64*8e-6/t,"upload_bytes":up,
            "download_bytes":down,"udp":udp});
        if let Some(drops) = drops {
            others.merge(drops);
            by_client[i]["socket_drops"] = drops.by_client();
        }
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
    sends.sort_unstable();
    Ok((
        json!({"peak_sends_1ms":peak_sends(&sends, Duration::from_millis(1)),
            "peak_sends_10ms":peak_sends(&sends, Duration::from_millis(10)),
            "bulk_mbps":bytes as f64*8e-6/elapsed,"samples":by_client,"driver_gap_us":max_gap.as_micros(),
            "collector_ticks_us":ticks_us,
            "requested_pause_ms":pause.map(|_|plan.pause_ms), "server_pauses_us":pauses_us,
            "server_stop_lag_us":stop_lag_us,"server_stop_offsets_us":stop_offsets_us}),
        others,
        start,
        start + LOAD,
    ))
}

#[test]
fn pressure_deadlines_separate_load_tail_and_unanswered() -> Result<()> {
    let start = Instant::now();
    let end = start + LOAD;
    let cutoff = end + REPLY_TAIL;
    let tick = Duration::from_nanos(1);
    let pace = Pace::new(Plan::STANDARD, 0, 1, false);
    let trace = || {
        let sent: Vec<_> = (0..MESSAGES).map(|i| pace.due(start, i)).collect();
        Trace {
            received: sent.iter().map(|&t| Some((t, t))).collect(),
            replies: sent.iter().copied().map(Some).collect(),
            sent,
        }
    };
    let check = |data| summarize(start, 0, pace, || None, data);
    let mut data = trace();
    data.replies[..4].copy_from_slice(&[Some(end - tick), Some(end), Some(cutoff - tick), None]);
    let (row, _) = check(data)?;
    ensure!(row["in_load"] == MESSAGES - 3 && row["in_tail"] == 2);
    ensure!(row["unanswered"] == 1 && row["replies"] == MESSAGES - 1);
    ensure!(row["over_100ms"] == 3 && row["scheduled_over_100ms"] == 3);
    ensure!(row["intervals"]["missing_after_echo"]["longest"] == json!([3, 3]));
    ensure!(row["intervals"]["missing_up"].is_null());

    // Adjacent missing sequence numbers can belong to different legs.
    let mut data = trace();
    data.replies[5..8].fill(None);
    data.received[6] = None;
    let (row, _) = check(data)?;
    let intervals = &row["intervals"];
    ensure!(intervals["unanswered"]["longest"] == json!([5, 7]));
    ensure!(intervals["missing_up"]["ranges"] == json!([[6, 6]]));
    ensure!(intervals["missing_after_echo"]["ranges"] == json!([[5, 5], [7, 7]]));
    ensure!(intervals["missing_after_echo"]["start_us"][3].is_number());
    ensure!(intervals["missing_after_echo"]["start_us"][4].is_null());

    let mut data = trace();
    data.replies[0] = Some(cutoff);
    ensure!(check(data).is_err());
    for at in [cutoff - tick, cutoff] {
        let mut data = trace();
        data.received[0] = Some((at, cutoff));
        data.replies[0] = None;
        ensure!(check(data).is_err());
    }
    let mut data = trace();
    data.sent[MESSAGES - 1] = end;
    ensure!(check(data).is_err());
    Ok(())
}

#[test]
fn reversed_samples_do_not_change_handoffs_or_enter_leg_percentiles() -> Result<()> {
    let start = Instant::now();
    let pace = Pace::new(Plan::STANDARD, 0, 1, false);
    let ms = Duration::from_millis;
    let sent: Vec<_> = (0..MESSAGES).map(|i| pace.due(start, i) + ms(10)).collect();
    let mut received: Vec<_> = sent
        .iter()
        .map(|&at| Some((at + ms(1), at + ms(2))))
        .collect();
    let mut replies: Vec<_> = sent.iter().map(|&at| Some(at + ms(3))).collect();
    let at = sent[0];
    received[0] = Some((at - ms(9), at - ms(8)));
    replies[0] = Some(at + ms(125));
    received[1] = Some((at + ms(110), at + ms(135)));
    replies[1] = Some(at + ms(120));
    received[2] = Some((at - ms(4), at - ms(3)));
    replies[2] = Some(at - ms(2));
    let (row, _) = summarize(
        start,
        0,
        pace,
        || None,
        Trace {
            sent,
            received,
            replies,
        },
    )?;
    ensure!(row["at_target"] == MESSAGES && row["replies"] == MESSAGES);
    ensure!(row["over_100ms"] == 2 && row["late_combined"] == 2);
    ensure!(row["late_upload"] == 0 && row["late_download"] == 0);
    let counts = &row["timing_samples"];
    ensure!(counts["rtt"] == MESSAGES - 1 && counts["scheduled"] == MESSAGES);
    ensure!(
        counts["inverted"] == 3 && counts["inverted_rtt"] == 1 && counts["unattributed_late"] == 2
    );
    for leg in ["upload", "echo", "download"] {
        ensure!(counts[leg] == MESSAGES - 3);
    }
    Ok(())
}
