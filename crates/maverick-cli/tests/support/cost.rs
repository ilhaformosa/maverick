//! Measure one verified executable, keeping the client settings fixed
//! within each set of four server configurations.
use super::*;
use fairness::Order::{Forward, Reverse};
use std::io::Write;

const KINDS: [&str; 6] = [
    "packed",
    "four",
    "mixed",
    "auto-packed",
    "auto-four",
    "auto-mixed",
];

#[derive(Clone, Copy)]
struct Job {
    kind: &'static str,
    round: usize,
    role: usize,
}

impl Job {
    fn routes(self) -> [LoadRoute; 2] {
        [
            if self.kind.starts_with("auto-") {
                LoadRoute::Auto
            } else {
                LoadRoute::H3
            },
            if self.role < 2 {
                LoadRoute::H3
            } else {
                LoadRoute::Auto
            },
        ]
    }

    fn workers(self) -> usize {
        if self.role.is_multiple_of(2) {
            2
        } else {
            4
        }
    }

    fn reverse(self) -> bool {
        self.round >= 4 && !self.kind.ends_with("four")
    }

    fn scheduled(self) -> bool {
        self.kind.ends_with("mixed") && matches!(self.round, 1 | 2 | 4 | 7)
    }

    async fn sample(self, exe: &OsStr, index: usize, smoke: bool) -> Result<Value> {
        let routes = self.routes();
        let reverse = self.reverse();
        let threads = self.workers();
        let workers = [None, Some(threads)];
        match self.kind {
            "packed" | "auto-packed" => {
                cost_parallel::measure(exe, routes, threads, reverse, smoke).await
            }
            "four" | "auto-four" => {
                measure_pressure(exe, true, workers, 4, Pressure::Role, Some(routes)).await
            }
            "dual" => cost_dual::measure(exe, threads, reverse, smoke).await,
            "mixed" | "auto-mixed" => {
                let trial = Trial {
                    name: "mixed",
                    case: Case {
                        workers,
                        automatic: routes[0] == LoadRoute::Auto,
                        dual: routes[1] == LoadRoute::Auto,
                        short: if self.scheduled() {
                            Short::Scheduled
                        } else {
                            Short::Serial
                        },
                        order: Some([Forward, if reverse { Reverse } else { Forward }]),
                        ..COLD
                    },
                    block: self.round,
                    slot: index,
                    candidate: false,
                };
                let control = fairness::Control {
                    streams: TARGETS,
                    duration: LOAD,
                    udp: true,
                    send: [true; 2],
                };
                measure_trial(exe, trial, index, Some(control), true).await
            }
            _ => bail!("unknown workload"),
        }
    }
}

fn jobs(smoke: bool) -> Vec<Job> {
    if smoke {
        return [("packed", 0), ("auto-packed", 3), ("dual", 2), ("dual", 3)]
            .into_iter()
            .enumerate()
            .map(|(i, (kind, role))| Job {
                kind,
                role,
                round: if i.is_multiple_of(2) { 0 } else { 4 },
            })
            .collect();
    }
    let mut work = Vec::new();
    for round in 0..8 {
        let mut kinds = KINDS;
        kinds.rotate_left(round * 2 % KINDS.len());
        if round >= 4 {
            kinds.reverse();
        }
        for kind in kinds {
            // Every configuration occupies each slot twice and follows
            // every other configuration twice. Repeat the design with the
            // other transfer order and the other short-request schedule.
            for offset in [0, 1, 3, 2] {
                work.push(Job {
                    kind,
                    round,
                    role: (round + offset) % 4,
                });
            }
        }
        // Both protocols carry data on the same listener. Balance which
        // runtime runs first separately for each endpoint submission order.
        for offset in 0..2 {
            work.push(Job {
                kind: "dual",
                round,
                role: 2 + (round + offset) % 2,
            });
        }
    }
    work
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
    let work = jobs(smoke);
    let windows = work.len();
    println!(
        "cost_begin {}",
        json!({"executable":digest,"mode":mode.to_str(),
        "windows":windows,"host":host_context::sample()?,"debug_assertions":cfg!(debug_assertions),
        "driver_workers":4})
    );
    std::io::stdout().flush()?;
    for (index, job) in work.into_iter().enumerate() {
        let [route, listener] = job.routes();
        let client = if job.kind == "dual" {
            "h2-h3"
        } else {
            route.label()
        };
        let listener = if listener == LoadRoute::Auto {
            "dual"
        } else {
            "h3"
        };
        println!(
            "cost_ready {}",
            json!({"index":index,"kind":job.kind,"round":job.round,"role":job.role})
        );
        std::io::stdout().flush()?;
        let result = timeout(Duration::from_secs(32), job.sample(&exe, index, smoke)).await;
        let sample = result
            .context("cost window timed out")
            .and_then(|v| v)
            .inspect_err(|_| {
                println!(
                    "cost_aborted {}",
                    json!({"index":index,"kind":job.kind,"round":job.round,"role":job.role})
                );
            })?;
        println!(
            "cost_window {}",
            json!({"index":index,"kind":job.kind,"round":job.round,
            "role":job.role,"client":client,"listener":listener,"workers":job.workers(),
            "reverse":job.reverse(),"scheduled":job.scheduled(),"sample":sample})
        );
        std::io::stdout().flush()?;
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
fn role_quartets_balance_positions_and_preceding_configs() {
    let smoke = jobs(true);
    assert_eq!(smoke.len(), 4);
    let work = jobs(false);
    assert_eq!(work.len(), 208);
    for (round, group) in work.as_chunks::<26>().0.iter().enumerate() {
        let pair = &group[24..];
        assert!(pair
            .iter()
            .all(|j| j.kind == "dual" && j.role >= 2 && j.round == round));
        assert_eq!(
            pair[0].workers(),
            if round.is_multiple_of(2) { 2 } else { 4 }
        );
        assert_eq!(pair[0].workers() + pair[1].workers(), 6);
    }
    let work = work
        .into_iter()
        .filter(|j| j.kind != "dual")
        .collect::<Vec<_>>();
    for kind in KINDS {
        let mut slots = [[0; 4]; 4];
        let mut predecessors = [[0; 4]; 4];
        let mut orders = [[[0; 2]; 2]; 4];
        let mut rounds = [0; 8];
        for batch in work
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|batch| batch[0].kind == kind)
        {
            let first = batch[0];
            rounds[first.round] += 1;
            let mut seen = [false; 4];
            for (i, job) in batch.iter().enumerate() {
                assert_eq!((job.kind, job.round), (kind, first.round));
                let r = job.role;
                assert!(!seen[r]);
                seen[r] = true;
                let [client, listener] = job.routes();
                assert_eq!(client == LoadRoute::Auto, kind.starts_with("auto-"));
                assert_eq!(job.workers(), [2, 4, 2, 4][r]);
                assert_eq!(listener == LoadRoute::Auto, r >= 2);
                slots[r][i] += 1;
                orders[r][usize::from(job.reverse())][usize::from(job.scheduled())] += 1;
                if i > 0 {
                    predecessors[r][batch[i - 1].role] += 1;
                }
            }
        }
        assert_eq!(rounds, [1; 8]);
        assert_eq!(slots, [[2; 4]; 4]);
        for (i, row) in predecessors.into_iter().enumerate() {
            for (j, count) in row.into_iter().enumerate() {
                assert_eq!(count, if i == j { 0 } else { 2 });
            }
        }
        if kind.ends_with("mixed") {
            assert_eq!(orders, [[[2; 2]; 2]; 4]);
        } else if !kind.ends_with("four") {
            assert_eq!(orders, [[[4, 0]; 2]; 4]);
        }
    }
}
