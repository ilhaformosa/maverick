//! Add matched controls without replacing the synchronized release workload.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    Duplex,
    Upload,
    Download,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub shared: bool,
    pub idle: usize,
    pub short: Option<usize>,
    pub burst: usize,
    pub stagger: bool,
    pub direction: Direction,
    pub pause_ms: u64,
    pub pause_offset_ms: u64,
    pub slot: Option<usize>,
}

impl Plan {
    pub const STANDARD: Self = Self {
        shared: false,
        idle: 0,
        short: Some(0),
        burst: 10,
        stagger: false,
        direction: Direction::Duplex,
        pause_ms: 0,
        pause_offset_ms: 0,
        slot: None,
    };

    pub fn describe(self, targets: usize) -> serde_json::Value {
        let direction = match self.direction {
            Direction::Duplex => "duplex",
            Direction::Upload => "upload",
            Direction::Download => "download",
        };
        let reverse = (self.direction != Direction::Duplex).then_some(BLOCK);
        json!({"targets":targets,"idle_client":self.idle,"short_client":self.short,"burst":self.burst,
            "reverse_bytes_per_flow":reverse,
            "stagger":self.stagger,"direction":direction,"pause_offset_ms":self.pause_offset_ms,
            "slot":self.slot})
    }
}

fn cases() -> Vec<(usize, Plan)> {
    let four = Plan::STANDARD;
    let shared = Plan {
        shared: true,
        ..four
    };
    let paused = Plan {
        pause_ms: 20,
        ..shared
    };
    let mut cases = vec![];
    for short in [Some(0), Some(1), Some(2), Some(3), None] {
        cases.push((4, Plan { short, ..four }));
    }
    // Client zero normally gets the first launch and the idle requests.
    // Move only the idle work to distinguish those two effects.
    for short in [Some(0), Some(2), None] {
        cases.push((
            4,
            Plan {
                idle: 2,
                short,
                ..four
            },
        ));
    }
    // Match four targets on four pools to four targets on one pool.
    cases.push((4, shared));
    for (targets, base) in [(4, four), (16, paused)] {
        if base.shared {
            cases.push((targets, base));
        }
        for burst in [1, 5] {
            cases.push((targets, Plan { burst, ..base }));
        }
        cases.push((
            targets,
            Plan {
                stagger: true,
                ..base
            },
        ));
        for direction in [Direction::Upload, Direction::Download] {
            cases.push((targets, Plan { direction, ..base }));
        }
    }
    cases.push((16, shared));
    cases.push((
        16,
        Plan {
            pause_offset_ms: 35,
            ..paused
        },
    ));
    for stagger in [false, true] {
        cases.push((
            16,
            Plan {
                pause_ms: 60,
                stagger,
                ..shared
            },
        ));
    }
    cases
}

// Each condition gets both executable orders. Reverse the condition order
// on pass two. The second-in-pair position no longer identifies a version.
fn schedule() -> Vec<(usize, Plan, bool)> {
    let mut trials = Vec::new();
    let cases = cases();
    for (i, &(count, plan)) in cases.iter().enumerate() {
        for slot in 0..2 {
            trials.push((
                count,
                Plan {
                    slot: Some(slot),
                    ..plan
                },
                !(i + slot).is_multiple_of(2),
            ));
        }
    }
    for i in (0..trials.len()).rev() {
        let (count, mut plan, candidate) = trials[i];
        plan.slot = Some(3 - i % 2);
        trials.push((count, plan, candidate));
    }
    trials
}

pub(super) fn executable_hash(exe: &OsStr) -> Result<String> {
    use std::fmt::Write as _;
    let mut hex = String::new();
    for byte in Sha256::digest(std::fs::read(exe)?) {
        write!(&mut hex, "{byte:02x}")?;
    }
    Ok(hex)
}

pub(in crate::bulk) async fn compare() -> Result<()> {
    let old = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline")?;
    let new = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing candidate")?;
    ensure!(
        std::env::var_os("TOKIO_WORKER_THREADS").is_none(),
        "use default workers"
    );
    let trials = schedule();
    println!(
        "native_control_start {}",
        json!({"baseline":executable_hash(&old)?,
        "candidate":executable_hash(&new)?,"windows":trials.len()})
    );
    timeout(Duration::from_secs(300), async {
        for (index, (count, plan, candidate)) in trials.into_iter().enumerate() {
            let exe = if candidate { &new } else { &old };
            if index.is_multiple_of(2) {
                println!("native_control_before {}", host_context::sample()?);
            }
            pressure(exe, candidate, [None; 2], count, Pressure::Control(plan))
                .await
                .with_context(|| {
                    format!("delivery control {index} candidate={candidate} {plan:?}")
                })?;
            if !index.is_multiple_of(2) {
                println!("native_control_after {}", host_context::sample()?);
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("H3 delivery controls exceeded five minutes")?
}

#[test]
fn every_control_has_both_orders_and_equal_load() {
    let trials = schedule();
    assert_eq!(trials.len(), 96);
    assert_eq!(trials.iter().map(|(n, _, _)| n).sum::<usize>(), 864);
    for (targets, plan) in cases() {
        let mut order = Vec::new();
        for &(count, actual, candidate) in &trials {
            if targets == count
                && (Plan {
                    slot: None,
                    ..actual
                }) == plan
            {
                assert_eq!(actual.slot, Some(order.len()));
                order.push(candidate);
            }
        }
        assert!(order == [false, true, true, false] || order == [true, false, false, true]);
        assert!(plan.idle < if plan.shared { 1 } else { targets });
        assert!(plan
            .short
            .is_none_or(|index| index < if plan.shared { 1 } else { targets }));
        assert!(matches!(plan.burst, 1 | 5 | 10));
    }
}
