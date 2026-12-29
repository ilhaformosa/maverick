//! Independent, bounded progress observations for the manual Mac pressure study.
//! The ordinary comparison does not start the observer or allocate its counters.
use super::*;
use std::sync::atomic::{
    AtomicBool, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::OnceLock;
use std::thread;

const WINDOW: Duration = Duration::from_secs(20);

#[derive(Clone, Copy)]
pub(super) struct Selection {
    pub auto: bool,
    pub split: bool,
    pub half: bool,
    pub joint: bool,
}

impl Selection {
    pub fn select(
        control: Option<fairness::Control>,
        names: &str,
        blocks: usize,
        same: bool,
        trials: &mut Vec<Trial>,
    ) -> Result<Option<Self>> {
        let Some(mode) = std::env::var_os("MAVERICK_PRESSURE_PROBE") else {
            ensure!(
                std::env::var_os("MAVERICK_PRESSURE_ROUTE").is_none(),
                "pressure route without a study"
            );
            return Ok(None);
        };
        ensure!(
            cfg!(target_os = "macos") && blocks == 1 && same,
            "expected one Mac block with the same executable"
        );
        let auto = match std::env::var("MAVERICK_PRESSURE_ROUTE")?.as_str() {
            "auto" => true,
            "h3" => false,
            _ => bail!("invalid pressure route"),
        };
        let c = control.context("expected explicit ordering controls")?;
        let mode = mode.to_str().context("invalid pressure mode")?;
        let paired = names == "fair-forward,fair-scheduled";
        ensure!(
            paired || names == "fair-forward",
            "unexpected pressure cases"
        );
        ensure!(
            c.duration == LOAD && matches!(c.streams, 16 | 32),
            "unexpected pressure shape"
        );
        let full = c.send == [true; 2];
        let fixed = full && c.streams == 32 && !auto && !c.udp;
        let valid = match mode {
            "joint" => paired && full && c.streams == 32 && auto && c.udp,
            "fixed" => paired && fixed,
            "split" | "half" => fixed,
            "single" => {
                (full && (c.streams == 32 || auto == c.udp))
                    || (c.send == [true, false] && c.streams == 32 && !auto && !c.udp)
            }
            _ => false,
        };
        ensure!(valid, "unplanned pressure position");
        if !matches!(mode, "joint" | "fixed") {
            trials.truncate(1);
        }
        Ok(Some(Self {
            auto,
            split: mode == "split",
            half: mode == "half",
            joint: mode == "joint",
        }))
    }

    fn active(self, id: usize, normal: [bool; 2]) -> [bool; 2] {
        if self.split {
            [id < 16, id >= 16]
        } else {
            normal
        }
    }
}

// Each entry has one writer. Snapshots are samples, not atomic transactions
// across streams. The completed delivery checks remain authoritative.
#[derive(Default)]
struct Lane {
    first: AtomicU64,
    last: AtomicU64,
    amount: AtomicU64,
}

#[derive(Default)]
struct Series([Lane; 32]);

impl Series {
    fn add(&self, id: usize, at: u64, amount: u64) {
        let lane = &self.0[id];
        if lane.first.load(Relaxed) == 0 {
            lane.first.store(at, Relaxed);
        }
        lane.last.store(at, Relaxed);
        lane.amount
            .store(lane.amount.load(Relaxed) + amount, Release);
    }

    fn sample(&self) -> [u64; 4] {
        let (mut n, mut mask, mut first, mut last) = (0, 0, u64::MAX, 0);
        for (i, lane) in self.0.iter().enumerate() {
            let amount = lane.amount.load(Acquire);
            if amount != 0 {
                n += amount;
                mask |= 1 << i;
                first = first.min(lane.first.load(Relaxed));
                last = last.max(lane.last.load(Relaxed));
            }
        }
        [n, mask, if n == 0 { 0 } else { first }, last]
    }
}

#[derive(Default)]
struct Counters {
    bulk: [Series; 4],
    udp: [Series; 4],
    retained: [Series; 4],
    short: [Series; 8],
    started: [Series; 2],
    udp_ready: [Series; 3],
    ends: [AtomicU64; 4],
    branches: [AtomicU64; 7],
    stop: AtomicBool,
}

pub(in crate::bulk) struct Progress {
    pub(super) selection: Selection,
    order: usize,
    origin: Instant,
    ids: OnceLock<[u32; 3]>,
    phase: AtomicU64,
    start_us: AtomicU64,
    counters: Counters,
    pub(super) warm: AtomicU64,
    pub(super) opened: AtomicU64,
    pub(super) ticks: AtomicU64,
    pub(super) marker: AtomicU64,
}

pub(super) type Probe<'a> = Option<&'a Arc<Progress>>;

pub(super) fn directions(probe: Probe<'_>, id: usize, active: [bool; 2]) -> [bool; 2] {
    probe.map_or(active, |p| p.selection.active(id, active))
}

// Endpoint 2i sends up and reads down. Endpoint 2i+1 does the opposite.
fn column(direction: u8, read: bool) -> usize {
    2 * usize::from((direction & 1) ^ u8::from(read)) + usize::from(read)
}

impl Progress {
    fn stamp(&self, at: Instant) -> u64 {
        us(at, self.origin).max(1)
    }

    pub(super) fn ready(&self, ids: [u32; 3]) {
        let _ = self.ids.set(ids);
        self.phase(1);
        self.snapshot();
    }

    pub(super) fn phase(&self, step: u64) {
        self.phase.store(step, Relaxed);
    }

    pub(super) fn arm(&self, start: Instant) {
        self.start_us.store(self.stamp(start), Relaxed);
        self.phase(5);
    }

    pub(in crate::bulk) fn joint(&self) -> bool {
        self.selection.joint
    }

    pub(super) fn started(&self, direction: usize, at: Instant) {
        self.counters.started[direction % 2].add(direction / 2, self.stamp(at), 1);
    }

    pub(super) fn udp_ready(&self, step: usize, id: usize) {
        self.counters.udp_ready[step].add(id, self.stamp(Instant::now()), 1);
    }

    pub(in crate::bulk) fn short(&self, step: usize, id: u64, at: Instant) {
        self.counters.short[step].add(id as usize - 1, self.stamp(at), 1);
    }

    pub(super) fn packet(&self, step: usize, id: usize, seq: usize, at: Instant) {
        let column = if seq < window::MESSAGES {
            &self.counters.udp
        } else {
            &self.counters.retained
        };
        column[step].add(id, self.stamp(at), 1);
    }

    pub(in crate::bulk) fn block(&self, direction: u8, read: bool, at: Instant) {
        let slot = column(direction, read);
        self.counters.bulk[slot].add(usize::from(direction / 2), self.stamp(at), BLOCK as u64);
    }

    pub(in crate::bulk) fn end(&self, direction: u8, read: bool) {
        let slot = column(direction, read);
        self.counters.ends[slot].fetch_or(1 << (direction / 2), Relaxed);
    }

    pub(super) fn snapshot(&self) {
        let ids = self
            .ids
            .get()
            .copied()
            .unwrap_or([std::process::id(), 0, 0]);
        let phase = self.phase.load(Relaxed);
        let c = &self.counters;
        // The initial process clock read caches the Mach frequency. Do not
        // launch another helper or sample an ID after shutdown has started.
        let cpu = ids.map(|id| {
            if !(5..8).contains(&phase) || id == 0 {
                return -1;
            }
            soak::process_times([id]).map_or(-1, |[t]| (t * 1e6) as i64)
        });
        let mut event = json!({
            "order":self.order,"kind":1,"phase":phase,"ids":ids,
            "start_us":self.start_us.load(Relaxed),"warm":self.warm.load(Relaxed),
            "opened":self.opened.load(Relaxed),"ticks":self.ticks.load(Relaxed),
            "marker":self.marker.load(Relaxed),"cpu_us":cpu,
            "started":c.started.each_ref().map(Series::sample),
            "udp_ready":c.udp_ready.each_ref().map(Series::sample),
            "bulk":c.bulk.each_ref().map(Series::sample),
            "udp":c.udp.each_ref().map(Series::sample),
            "retained":c.retained.each_ref().map(Series::sample),
            "short":c.short.each_ref().map(Series::sample),
            "ends":c.ends.each_ref().map(|v|v.load(Relaxed)),
            "branches":c.branches.each_ref().map(|v|v.load(Relaxed))
        });
        let elapsed = self.origin.elapsed();
        event["us"] = json!(elapsed.as_micros());
        event["deadline"] = json!(elapsed >= WINDOW);
        println!("pressure_event {event}");
    }

    pub(super) fn check(&self, sample: &Value, with_udp: bool) -> Result<()> {
        let c = &self.counters;
        let flows = sample["bulk"]["streams"]
            .as_array()
            .context("missing pressure rows")?;
        let mask = (1_u64 << flows.len()) - 1;
        ensure!(
            self.opened.load(Relaxed) == flows.len() as u64
                && self.marker.load(Relaxed) == 6
                && self.ticks.load(Relaxed) == 14
                && c.branches.iter().all(|b| b.load(Relaxed) == 1)
                && c.started.iter().all(|s| s.sample()[1] == mask)
                && c.ends.iter().all(|v| v.load(Relaxed) == mask)
                && c.short.iter().all(|s| s.sample()[1] == u64::from(u32::MAX)),
            "incomplete pressure task evidence"
        );
        for (id, stream) in flows.iter().enumerate() {
            for (i, key) in ["up", "up", "down", "down"].into_iter().enumerate() {
                ensure!(
                    stream[key] == c.bulk[i].0[id].amount.load(Relaxed),
                    "pressure block observations disagree"
                );
            }
        }
        if with_udp {
            ensure!(
                c.udp_ready.each_ref().map(|s| s.sample()[0]) == [16, 16, 1],
                "missing UDP worker evidence"
            );
            for (i, key) in ["sent", "at_target", "target_sent", "at_app"]
                .into_iter()
                .enumerate()
            {
                ensure!(
                    sample["delivery"]["counts"][key] == c.udp[i].sample()[0]
                        && c.retained[i].sample()[1] == (1 << TARGETS) - 1,
                    "pressure datagram observations disagree"
                );
            }
        }
        Ok(())
    }

    pub(super) async fn failed_udp(&self, address: SocketAddr) {
        self.counters.branches[0].store(3, Relaxed);
        self.snapshot();
        let (status, m) = match timeout(Duration::from_millis(250), soak::metrics(address)).await {
            Ok(Ok(v)) if v.is_object() => (1, v),
            Err(_) => (2, Value::Null),
            Ok(Err(e)) if e.is::<std::io::Error>() => (3, Value::Null),
            Ok(Err(e)) if e.is::<serde_json::Error>() => (4, Value::Null),
            _ => (5, Value::Null),
        };
        let mut event = json!({"order":self.order,"kind":4,"us":self.origin.elapsed().as_micros(),
            "status":status});
        for key in [
            "authenticated_sessions",
            "active_connections",
            "tcp_flows",
            "active_flows",
            "active_pre_auth",
            "flow_limit_rejections",
            "auth_rate_limit_rejections",
            "h3_packet_queue_drops",
            "h3_to_target",
            "h3_from_target",
            "h3_inbound_datagram_drops",
            "h3_outbound_datagram_drops",
        ] {
            event[key] = json!(m[key].as_i64().unwrap_or(-1));
        }
        println!("pressure_event {event}");
    }

    fn outcome(&self, kind: u8, status: u8) {
        println!(
            "pressure_event {}",
            json!({"order":self.order,"kind":kind,
            "us":self.origin.elapsed().as_micros(),"outcome":status})
        );
    }
}

pub(super) async fn branch<T>(
    probe: Probe<'_>,
    i: usize,
    job: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    let result = job.await;
    if let Some(p) = probe {
        p.counters.branches[i].fetch_max(if result.is_ok() { 1 } else { 2 }, Relaxed);
    }
    result
}

// Keep sampling through cancellation and synchronous child cleanup. A parent
// process enforces the independent outer bound even if this thread stalls.
struct Monitor {
    data: Arc<Progress>,
    worker: Option<thread::JoinHandle<()>>,
    status: u8,
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.data.counters.stop.store(true, Relaxed);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            if worker.join().is_err() {
                return; // No final marker: the supervisor must reject this window.
            }
        }
        self.data.snapshot();
        self.data.outcome(3, self.status);
    }
}

// On batch cancellation this guard drops before the pinned business future,
// so even a blocked synchronous child destructor cannot hide the interruption.
struct Awaiting<'a>(&'a mut Monitor);

impl Drop for Awaiting<'_> {
    fn drop(&mut self) {
        self.0.data.outcome(2, self.0.status);
    }
}

pub(super) async fn observed(
    exe: &OsStr,
    trial: Trial,
    order: usize,
    control: Option<fairness::Control>,
    selection: Selection,
) -> Result<Value> {
    let data = Arc::new(Progress {
        selection,
        order,
        origin: Instant::now(),
        ids: OnceLock::new(),
        phase: 0.into(),
        start_us: 0.into(),
        counters: Counters::default(),
        warm: 0.into(),
        opened: 0.into(),
        ticks: 0.into(),
        marker: 0.into(),
    });
    println!(
        "pressure_event {}",
        json!({"order":order,"kind":0,"us":data.origin.elapsed().as_micros(),
        "driver":std::process::id(),"auto":selection.auto,"joint":selection.joint,
        "split":selection.split,"half":selection.half})
    );
    let watcher = Arc::clone(&data);
    let worker = thread::Builder::new().spawn(move || {
        for n in 0..64 {
            thread::park_timeout(if n < 15 {
                Duration::from_millis(200)
            } else {
                Duration::from_secs(1)
            });
            if watcher.counters.stop.load(Relaxed) {
                break;
            }
            watcher.snapshot();
        }
    })?;
    let mut monitor = Monitor {
        data: Arc::clone(&data),
        worker: Some(worker),
        status: 4,
    };
    let task = std::pin::pin!(measure(exe, trial, order, control, Some(&data)));
    let awaiting = Awaiting(&mut monitor);
    let result = tokio::time::timeout_at((data.origin + WINDOW).into(), task).await;
    awaiting.0.status = match &result {
        Ok(Ok(_)) if data.origin.elapsed() < WINDOW => 1,
        Ok(Err(_)) => 2,
        _ => 3,
    };
    drop(awaiting);
    ensure!(monitor.status != 3, "startup window exceeded 20 seconds");
    result.context("startup window exceeded 20 seconds")?
}

#[test]
fn pressure_records_direction_and_last_stream_without_aliasing() {
    assert_eq!(
        [
            column(62, false),
            column(63, true),
            column(63, false),
            column(62, true)
        ],
        [0, 1, 2, 3]
    );
    let s = Series::default();
    assert_eq!(s.sample(), [0; 4]);
    s.add(31, 10, 64);
    s.add(0, 14, 32);
    s.add(31, 18, 64);
    assert_eq!(s.sample(), [160, 1 + (1 << 31), 10, 18]);
}

#[test]
fn pressure_split_keeps_one_writer_on_every_stream() {
    let split = Selection {
        auto: false,
        split: true,
        half: false,
        joint: false,
    };
    let half = Selection {
        split: false,
        half: true,
        ..split
    };
    for i in 0..32 {
        assert_eq!(
            split.active(i, [true; 2]),
            if i < 16 { [true, false] } else { [false, true] }
        );
        assert_eq!(half.active(i, [true; 2]), [true; 2]);
        assert_eq!(directions(None, i, [true, false]), [true, false]);
    }
}
