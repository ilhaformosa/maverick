//! Explicit ordering controls for bulk::startup_controls. Keep the same
//! shape and block number in both program positions. A logical stream owns
//! its payload markers regardless of when it opens or submits its tasks.
use super::*;
use rand::{rngs::StdRng, seq::SliceRandom, SeedableRng};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Order {
    Forward,
    Reverse,
    Shuffle,
}

const fn ordered(open: Order, spawn: Order) -> Case {
    Case {
        order: Some([open, spawn]),
        ..AUTO_ONE
    }
}

pub(super) const CASES: &[(&str, Case)] = {
    use Order::*;
    &[
        ("fair-forward", ordered(Forward, Forward)),
        ("fair-open", ordered(Reverse, Forward)),
        ("fair-spawn", ordered(Forward, Reverse)),
        ("fair-both", ordered(Reverse, Reverse)),
        ("fair-shuffle-open", ordered(Shuffle, Forward)),
        ("fair-shuffle-spawn", ordered(Forward, Shuffle)),
        ("fair-shuffle-both", ordered(Shuffle, Shuffle)),
        // Keep the offered short-request schedule independent of latency.
        (
            "fair-scheduled",
            ordered(Forward, Forward).requests(Short::Scheduled),
        ),
        (
            "fair-scheduled-open",
            ordered(Reverse, Forward).requests(Short::Scheduled),
        ),
        (
            "fair-scheduled-mixed",
            ordered(Shuffle, Shuffle).requests(Short::Scheduled),
        ),
    ]
};

#[derive(Clone, Copy)]
pub(super) struct Control {
    pub streams: usize,
    pub duration: Duration,
    pub udp: bool,
    pub send: [bool; 2],
}

pub(super) struct Layout {
    pub control: Control,
    // Logical IDs in order of opening and task submission, respectively.
    pub open: Vec<usize>,
    pub spawn: Vec<usize>,
}

impl Layout {
    pub fn spawn_rank(&self, id: usize) -> usize {
        self.spawn
            .iter()
            .position(|&i| i == id)
            .expect("complete task permutation")
    }
}

impl Control {
    pub fn selected(trials: &[Trial]) -> Result<Option<Self>> {
        if trials.iter().all(|t| t.case.order.is_none()) {
            return Ok(None);
        }
        ensure!(
            trials.iter().all(|t| t.case.order.is_some()),
            "run ordering controls separately from other startup windows"
        );
        let shape = std::env::var("MAVERICK_FAIRNESS")
            .context("provide MAVERICK_FAIRNESS, e.g. 16:1400:duplex:udp")?;
        let control = Self::parse(&shape)?;
        ensure!(
            control.duration * (trials.len() as u32) < TIME_LIMIT,
            "bulk time alone would exhaust the startup budget"
        );
        println!(
            "fairness_begin {}",
            json!({"shape":shape,"probe_window_ms":LOAD.as_millis()})
        );
        Ok(Some(control))
    }

    fn parse(shape: &str) -> Result<Self> {
        let mut fields = shape.split(':');
        let streams = fields.next().context("missing stream count")?.parse()?;
        ensure!(
            matches!(streams, 4 | 8 | 16 | 32),
            "expected 4, 8, 16 or 32 streams"
        );
        let duration = Duration::from_millis(fields.next().context("missing duration")?.parse()?);
        ensure!(
            (LOAD..=6 * LOAD).contains(&duration),
            "expected 1400 to 8400 ms"
        );
        let send = match fields.next() {
            Some("up") => [true, false],
            Some("down") => [false, true],
            Some("duplex") => [true; 2],
            _ => bail!("expected up, down or duplex"),
        };
        let udp = match fields.next() {
            Some("udp") => true,
            Some("tcp") => false,
            _ => bail!("expected udp or tcp"),
        };
        ensure!(fields.next().is_none(), "unexpected fairness option");
        Ok(Self {
            streams,
            duration,
            send,
            udp,
        })
    }

    pub fn layout(self, trial: Trial) -> Layout {
        let [open, spawn] = trial.case.order.expect("validated ordering control");
        let arrange = |order, axis: u64| {
            let mut ids: Vec<_> = (0..self.streams).collect();
            match order {
                Order::Forward => {}
                Order::Reverse => ids.reverse(),
                // Only test permutations use this repeatable seed.
                Order::Shuffle => {
                    ids.shuffle(&mut StdRng::seed_from_u64(2 * trial.block as u64 + axis))
                }
            }
            ids
        };
        Layout {
            control: self,
            open: arrange(open, 0),
            spawn: arrange(spawn, 1),
        }
    }
}

#[test]
fn only_explicit_orders_change_the_reference_workload() -> Result<()> {
    ensure!(Control::selected(&schedule("all", 1)?)?.is_none());
    ensure!(Control::selected(&schedule("fair-forward,one", 1)?).is_err());
    for (serial, scheduled) in [
        ("fair-forward", "fair-scheduled"),
        ("fair-open", "fair-scheduled-open"),
        ("fair-shuffle-both", "fair-scheduled-mixed"),
    ] {
        let before = schedule(serial, 1)?[0].case;
        let after = schedule(scheduled, 1)?[0].case;
        ensure!(before.short != Short::Scheduled && after == before.requests(Short::Scheduled));
    }
    for invalid in [
        "0:1400:down:tcp",
        "8:1399:up:udp",
        "16:8401:duplex:tcp",
        "4:1400:x:tcp",
        "32:1400:up:",
    ] {
        ensure!(Control::parse(invalid).is_err());
    }
    let c = Control::parse("4:1400:down:tcp")?;
    ensure!(!c.udp && c.send == [false, true]);
    for &(name, _) in CASES {
        let trials = schedule(name, 1)?;
        let layout = c.layout(trials[0]);
        for trial in trials {
            let pair = c.layout(trial);
            ensure!(pair.open == layout.open && pair.spawn == layout.spawn);
        }
        for mut ids in [layout.open, layout.spawn] {
            ids.sort_unstable();
            ensure!(ids == [0, 1, 2, 3]);
        }
    }
    let one = c.layout(schedule("fair-open", 1)?[0]);
    let two = c.layout(schedule("fair-spawn", 1)?[0]);
    ensure!(one.open == [3, 2, 1, 0] && one.spawn == [0, 1, 2, 3]);
    ensure!(one.spawn == two.open && one.open == two.spawn);
    Ok(())
}
