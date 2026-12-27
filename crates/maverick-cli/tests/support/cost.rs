//! Measure the work done by one installed release. Neither side uses a
//! thread override. The changed send buffer belongs to the test target.
use super::*;
use fairness::Order::{Forward, Reverse};

const GROUPS: [&str; 12] = [
    "file_h3",
    "file_auto",
    "file_fallback",
    "packed",
    "down14",
    "down42",
    "fixed_serial",
    "fixed_scheduled",
    "auto_serial",
    "auto_scheduled",
    "auto_32",
    "four",
];

#[derive(Clone, Copy)]
struct Job {
    kind: &'static str,
    round: usize,
    reverse: bool,
    writer: Option<usize>,
}

fn jobs(rounds: usize) -> Vec<Job> {
    let mut work = Vec::new();
    for round in 0..rounds {
        let mut groups = GROUPS;
        groups.rotate_left(round * 5 % GROUPS.len());
        if !round.is_multiple_of(2) {
            groups.reverse();
        }
        // Cross the two submission orders with both orders of the
        // application's send-buffer setting. Keep each pair adjacent.
        let reverse = !round.is_multiple_of(2) ^ (round >= 4);
        for kind in groups {
            let mut job = Job {
                kind,
                round,
                reverse,
                writer: None,
            };
            if matches!(kind, "down14" | "down42" | "packed") {
                let mut writers = [None, Some(32 * 1024)];
                if matches!(round % 4, 1 | 2) {
                    writers.reverse();
                }
                for writer in writers {
                    job.writer = writer;
                    work.push(job);
                }
            } else {
                work.push(job);
            }
        }
    }
    work
}

impl Job {
    async fn sample(self, exe: &OsStr, index: usize, smoke: bool) -> Result<Value> {
        let file = |route| cost_files::measure(exe, route, self.reverse, smoke);
        match self.kind {
            "file_h3" => return file(LoadRoute::H3).await,
            "file_auto" => return file(LoadRoute::Auto).await,
            "file_fallback" => return file(LoadRoute::H2).await,
            "packed" => return cost_parallel::measure(exe, self.writer, self.reverse, smoke).await,
            "four" => return measure_pressure(exe, true, [None; 2], 4, Pressure::Role, true).await,
            _ => {}
        }
        let (base, short) = match self.kind {
            "fixed_serial" => (COLD, Short::Serial),
            "fixed_scheduled" => (COLD, Short::Scheduled),
            "auto_serial" | "down14" | "down42" => (AUTO, Short::Serial),
            "auto_scheduled" | "auto_32" => (AUTO, Short::Scheduled),
            _ => bail!("unknown measurement"),
        };
        let download = matches!(self.kind, "down14" | "down42");
        let layout = fairness::Control {
            streams: if self.kind == "auto_32" { 32 } else { TARGETS },
            duration: if self.kind == "down42" {
                3 * LOAD
            } else {
                LOAD
            },
            udp: !download,
            send: [!download, true],
        };
        let trial = Trial {
            name: self.kind,
            case: Case {
                order: Some([Forward, if self.reverse { Reverse } else { Forward }]),
                short,
                ..base
            },
            block: self.round,
            slot: index,
            candidate: false,
        };
        measure_trial(exe, trial, index, Some(layout), true, self.writer).await
    }
}

pub(super) async fn run(mode: &OsStr) -> Result<()> {
    let smoke = mode == OsStr::new("smoke");
    ensure!(
        (smoke && cfg!(target_os = "macos"))
            || (mode == OsStr::new("linux") && cfg!(target_os = "linux")),
        "invalid study mode"
    );
    for name in ["TOKIO_WORKER_THREADS", "MAVERICK_ROLE_COMPARISON"] {
        ensure!(std::env::var_os(name).is_none(), "unexpected role override");
    }
    let exe = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing CLI")?;
    ensure!(Path::new(&exe).is_absolute(), "use an absolute CLI path");
    let digest = controls::executable_hash(&exe)?;
    let work = jobs(if smoke { 1 } else { 8 });
    let windows = work.len();
    println!(
        "cost_begin {}",
        json!({"executable":digest,"mode":mode.to_str(),
        "windows":windows,"host":host_context::sample()?,"debug_assertions":cfg!(debug_assertions),
        "driver_workers":4})
    );
    for (index, job) in work.into_iter().enumerate() {
        let result = timeout(Duration::from_secs(32), job.sample(&exe, index, smoke)).await;
        let sample = result
            .context("cost window timed out")
            .and_then(|v| v)
            .inspect_err(|_| {
                println!(
                    "cost_aborted {}",
                    json!({"index":index,"kind":job.kind,"round":job.round})
                );
            })?;
        println!(
            "cost_window {}",
            json!({"index":index,"kind":job.kind,"round":job.round,
            "reverse":job.reverse,"writer":job.writer,"sample":sample})
        );
    }
    ensure!(
        digest == controls::executable_hash(&exe)?,
        "CLI changed during measurement"
    );
    println!(
        "cost_complete {}",
        json!({"windows":windows,"host":host_context::sample()?})
    );
    Ok(())
}

#[test]
fn work_pairs_preserve_the_load_and_cross_both_orders() {
    let v = jobs(8);
    assert_eq!(v.len(), 120);
    for label in GROUPS {
        let entries: Vec<_> = v
            .iter()
            .enumerate()
            .filter(|(_, j)| j.kind == label)
            .collect();
        if !matches!(label, "down14" | "down42" | "packed") {
            assert_eq!(entries.len(), 8);
            assert_eq!(entries.iter().filter(|(_, j)| j.reverse).count(), 4);
            assert!(entries.iter().all(|(_, j)| j.writer.is_none()));
            continue;
        }
        assert_eq!(entries.len(), 16);
        let mut combinations = [[0; 2]; 2];
        for [(a, x), (b, y)] in entries.as_chunks::<2>().0 {
            assert_eq!(*b, *a + 1);
            assert_eq!((x.round, x.reverse), (y.round, y.reverse));
            assert_ne!(x.writer, y.writer);
            assert_eq!(x.writer.or(y.writer), Some(32768));
            combinations[usize::from(x.reverse)][usize::from(x.writer.is_some())] += 1;
        }
        assert_eq!(combinations, [[2; 2]; 2]);
    }
}
