//! Compare the released program with the same study build both silent
//! and observed. Keep the original workload and server role at each position.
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
    source_index: usize,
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

    fn turns(
        self,
        sample: &Value,
        enabled: bool,
        logs: &[Option<crate::TurnLog>],
    ) -> Result<Value> {
        let mut server = None;
        let mut clients = Vec::new();
        for log in logs {
            let log = log.as_ref().context("incomplete turn reader")?;
            ensure!(!log.invalid, "invalid or excess turn counters");
            let rows: Vec<_> = log.rows.iter().map(|row| row.as_slice()).collect();
            if log.server {
                ensure!(server.replace(rows).is_none(), "duplicate server reader");
            } else {
                clients.push(rows);
            }
        }
        let server = server.context("missing server reader")?;
        // Use the same client order as the admission reports. A dual
        // listener runs one H2-only peer, which must emit no H3 records.
        let expected: &[usize] = if self.kind == "dual" {
            if self.reverse() {
                clients.reverse();
            }
            ensure!(
                sample["clients"][0]["carrier"] == "h2" && sample["clients"][1]["carrier"] == "h3",
                "missing dual carrier evidence"
            );
            &[0, 1]
        } else if self.kind.ends_with("mixed") {
            ensure!(
                sample["pool"]["connections_created"] == 1,
                "missing mixed pool"
            );
            &[1]
        } else {
            let roles = sample["role_counts"]
                .as_array()
                .context("missing client pools")?;
            let count = if self.kind.ends_with("four") { 4 } else { 1 };
            ensure!(
                roles.len() == count && roles.iter().all(|role| role["connections_created"] == 1),
                "unexpected client pools"
            );
            if count == 4 {
                &[1; 4]
            } else {
                &[1]
            }
        };
        let observe = usize::from(enabled);
        ensure!(
            clients.len() == expected.len()
                && clients
                    .iter()
                    .zip(expected)
                    .all(|(rows, &n)| rows.len() == n * observe),
            "missing or unexpected client turn totals"
        );
        // A server record has no client identifier. Preserve its arrival
        // order without matching it to a particular client's connection.
        ensure!(
            server.len() == expected.iter().sum::<usize>() * observe,
            "missing or unexpected server turn totals"
        );
        Ok(json!({"enabled":enabled, "clients":clients, "server":server}))
    }
}

fn jobs(smoke: bool) -> Vec<Job> {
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
                    source_index: work.len(),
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
                source_index: work.len(),
                kind: "dual",
                round,
                role: 2 + (round + offset) % 2,
            });
        }
    }
    if smoke {
        work.retain(|job| matches!(job.source_index, 0 | 24 | 165 | 206));
    }
    work
}

fn positions(smoke: bool) -> Vec<(Job, &'static str)> {
    let mut work = Vec::new();
    for job in jobs(smoke)
        .into_iter()
        .filter(|job| matches!(job.round, 0 | 1 | 6 | 7))
    {
        // Use a stable workload/role number independent of its slot.
        // Reverse 0 vs 6 and 1 vs 7 within each short-request schedule.
        let h = if job.kind == "dual" {
            KINDS.len() * 4 + job.role - 2
        } else {
            let kind = KINDS
                .iter()
                .position(|&name| name == job.kind)
                .expect("known workload");
            4 * kind + job.role
        };
        let mut arms = ["stable", "off", "on"];
        arms.rotate_left((h + job.round % 2) % 3);
        let odd = !(h + job.round).is_multiple_of(2);
        if odd ^ (job.round >= 6) {
            arms.reverse();
        }
        work.extend(arms.map(|arm| (job, arm)));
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
    for name in [
        "TOKIO_WORKER_THREADS",
        "MAVERICK_ROLE_COMPARISON",
        "MAVERICK_COUNT_TURNS",
    ] {
        ensure!(std::env::var_os(name).is_none(), "unexpected role override");
    }
    let stable = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline")?;
    let exe = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing CLI")?;
    ensure!(
        Path::new(&stable).is_absolute() && Path::new(&exe).is_absolute(),
        "use absolute CLI paths"
    );
    let baseline = controls::executable_hash(&stable)?;
    let digest = controls::executable_hash(&exe)?;
    ensure!(
        baseline != digest,
        "expected distinct release and study builds"
    );
    let work = positions(smoke);
    let windows = work.len();
    println!(
        "cost_begin {}",
        json!({"executable":digest,"baseline":baseline,"mode":mode.to_str(),
        "windows":windows,"host":host_context::sample()?,"debug_assertions":cfg!(debug_assertions),
        "driver_workers":4})
    );
    std::io::stdout().flush()?;
    for (index, (job, arm)) in work.into_iter().enumerate() {
        let program = if arm == "stable" { &stable } else { &exe };
        let study = crate::TurnStudy {
            enabled: arm == "on",
            ..Default::default()
        };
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
        let position = json!({"index":index, "source_index":job.source_index, "arm":arm,
            "kind":job.kind, "round":job.round, "role":job.role});
        println!("cost_ready {position}");
        std::io::stdout().flush()?;
        let limit = Duration::from_secs(32);
        let began = Instant::now();
        // Keep the readers alive across cancellation of the transfer.
        let (result, logs) = crate::TURN_STUDY
            .scope(study, async {
                let result = timeout(limit, job.sample(program, index, smoke)).await;
                (result, crate::TURN_STUDY.with(crate::TurnStudy::finished))
            })
            .await;
        let expired = result.is_err() || began.elapsed() >= limit;
        let abort = |step: &str, timed_out: bool, sample: Option<Value>| {
            let readers: Vec<_> = logs
                .iter()
                .map(|log| match log {
                    Some(log) => json!({
                        "server": log.server, "rows": log.rows.len(), "invalid": log.invalid
                    }),
                    None => Value::Null,
                })
                .collect();
            let mut failed = position;
            failed["step"] = json!(step);
            failed["timed_out"] = json!(timed_out);
            failed["readers"] = json!(readers);
            if let Some(sample) = sample {
                failed["sample"] = sample;
            }
            println!("cost_aborted {failed}");
        };
        let Ok(Ok(sample)) = result else {
            abort("transfer", expired, None);
            bail!("cost transfer failed at position {index}");
        };
        let turns = job.turns(&sample, arm == "on", &logs);
        let late = began.elapsed() >= limit;
        if late || turns.is_err() {
            abort(
                if expired { "transfer" } else { "telemetry" },
                late,
                Some(sample),
            );
            bail!("cost observation failed at position {index}");
        }
        let turns = turns?;
        println!(
            "cost_window {}",
            json!({"index":index,"source_index":job.source_index,"arm":arm,"turns":turns,
            "kind":job.kind,"round":job.round,
            "role":job.role,"client":client,"listener":listener,"workers":job.workers(),
            "reverse":job.reverse(),"scheduled":job.scheduled(),"sample":sample})
        );
        std::io::stdout().flush()?;
    }
    ensure!(
        digest == controls::executable_hash(&exe)?
            && baseline == controls::executable_hash(&stable)?,
        "CLI changed during measurement"
    );
    println!(
        "cost_complete {}",
        json!({"windows":windows,"host":host_context::sample()?})
    );
    Ok(())
}

#[test]
fn cost_turn_positions_balance_all_orders() {
    let orders = [
        ["stable", "off", "on"],
        ["on", "off", "stable"],
        ["off", "on", "stable"],
        ["stable", "on", "off"],
        ["on", "stable", "off"],
        ["off", "stable", "on"],
    ];
    let original = jobs(false);
    let full = positions(false);
    assert_eq!(full.len(), 312);
    let mut counts = [0; 6];
    let mut pairs = std::collections::BTreeMap::new();
    for (k, triple) in full.as_chunks::<3>().0.iter().enumerate() {
        let source = if k < 52 { k } else { k + 104 };
        let before = original[source];
        for &(job, _) in triple {
            assert_eq!(job.source_index, source);
            assert_eq!(
                (job.kind, job.round, job.role),
                (before.kind, before.round, before.role)
            );
        }
        let arms = triple.map(|(_, arm)| arm);
        counts[orders.iter().position(|&order| order == arms).unwrap()] += 1;
        let key = (
            before.kind,
            before.role,
            before.scheduled(),
            before.round % 2,
        );
        if before.round < 6 {
            assert!(pairs.insert(key, arms).is_none());
        } else {
            let mut previous = pairs.remove(&key).unwrap();
            previous.reverse();
            assert_eq!(arms, previous);
        }
    }
    assert!(pairs.is_empty());
    assert_eq!(counts, [17, 17, 18, 18, 17, 17]);
    let smoke = positions(true);
    assert_eq!(smoke.len(), 12);
    for (k, (source, kind, role, order)) in [
        (0, "packed", 0, 0),
        (24, "dual", 2, 0),
        (165, "auto-packed", 3, 0),
        (206, "dual", 3, 5),
    ]
    .into_iter()
    .enumerate()
    {
        for j in 0..3 {
            let (job, arm) = smoke[k * 3 + j];
            assert_eq!((job.source_index, job.kind, job.role), (source, kind, role));
            assert_eq!(arm, orders[order][j]);
        }
    }
}

#[test]
fn cost_turn_totals_match_each_connection_and_the_h2_exception() -> Result<()> {
    let work = jobs(false);
    let logs = |server: usize, clients: &[usize]| {
        std::iter::once(server)
            .chain(clients.iter().copied())
            .enumerate()
            .map(|(i, n)| {
                let mut row = [0; crate::TURN_WIDTH];
                row[0] = u64::from(i == 0);
                row[1] = (i + 1) as u64;
                Some(crate::TurnLog {
                    server: i == 0,
                    rows: vec![row; n],
                    invalid: false,
                })
            })
            .collect::<Vec<_>>()
    };
    let four = work[4];
    let sample = json!({"role_counts":vec![json!({"connections_created":1}); 4]});
    let data = four.turns(&sample, true, &logs(4, &[1; 4]))?;
    assert_eq!(data["clients"][3][0][1], 5);
    assert_eq!(data["server"].as_array().unwrap().len(), 4);
    assert!(four.turns(&sample, true, &logs(4, &[2, 0, 1, 1])).is_err());
    assert!(four.turns(&sample, true, &logs(3, &[1; 4])).is_err());
    assert!(four.turns(&sample, false, &logs(0, &[0; 3])).is_err());
    assert!(four.turns(&sample, false, &logs(1, &[0; 4])).is_err());
    four.turns(&sample, false, &logs(0, &[0; 4]))?;
    let mut incomplete = logs(0, &[0; 4]);
    incomplete[2] = None;
    assert!(four.turns(&sample, false, &incomplete).is_err());

    let packed = json!({"role_counts":[{"connections_created":1}]});
    let mixed = json!({"pool":{"connections_created":1}});
    for (source, sample) in [(0, packed), (8, mixed)] {
        let result = work[source].turns(&sample, true, &logs(1, &[1]))?;
        assert_eq!(result["server"][0][63], 0);
        assert!(work[source].turns(&sample, true, &logs(1, &[0])).is_err());
    }
    let dual = json!({"clients":[{"carrier":"h2"},{"carrier":"h3"}]});
    for (source, ordered, swapped) in [(24, [0, 1], [1, 0]), (206, [1, 0], [0, 1])] {
        let result = work[source].turns(&dual, true, &logs(1, &ordered))?;
        assert_eq!(result["clients"][0], json!([]));
        assert_eq!(result["clients"][1][0][0], 0);
        assert!(work[source].turns(&dual, true, &logs(1, &swapped)).is_err());
    }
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
