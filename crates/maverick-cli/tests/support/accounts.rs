//! Four loopback clients, a single verified program and one server.
//! This study changes the synthetic account policies, never the relay.
use super::*;
use serde_json::{json, Value};
use std::ffi::OsStr;

#[path = "account_fixture.rs"]
mod account_fixture;
#[path = "account_io.rs"]
mod account_io;
#[path = "account_limits.rs"]
mod account_limits;

use account_fixture::Group;
use account_io::probe;

const MIB: usize = 1024 * 1024;
const KINDS: [&str; 6] = ["shared", "independent", "equal", "unequal", "stop", "full"];

#[derive(Clone, Copy)]
struct Trial {
    kind: &'static str,
    owner: usize,
    reverse: bool,
}

fn schedule(smoke: bool) -> Vec<Trial> {
    if smoke {
        return KINDS
            .into_iter()
            .enumerate()
            .map(|(i, kind)| Trial {
                kind,
                owner: i % 4,
                reverse: false,
            })
            .collect();
    }
    let mut trials = Vec::new();
    for owner in 0..4 {
        let mut kinds = KINDS;
        kinds.rotate_left(owner);
        trials.extend(kinds.into_iter().map(|kind| Trial {
            kind,
            owner,
            reverse: false,
        }));
    }
    let back: Vec<_> = trials
        .iter()
        .rev()
        .map(|t| Trial {
            reverse: true,
            ..*t
        })
        .collect();
    trials.extend(back);
    trials
}

impl Trial {
    fn policies(self) -> ([usize; 4], [u64; 4]) {
        let (limits, rates) = match self.kind {
            "shared" | "independent" => ([12; 4], [0; 4]),
            "equal" => ([6; 4], [16; 4]),
            "unequal" => ([6, 7, 8, 9], [8, 12, 20, 32]),
            "stop" | "full" => ([6; 4], [0; 4]),
            _ => unreachable!(),
        };
        (limits, rates.map(|r| r * MIB as u64))
    }

    fn subject(self) -> usize {
        if matches!(self.kind, "shared" | "stop") {
            3
        } else {
            (self.owner + usize::from(self.reverse)) % 4
        }
    }

    fn short_peer(self) -> Option<usize> {
        matches!(self.kind, "stop" | "full").then(|| (self.subject() + 1 + self.owner % 3) % 4)
    }

    async fn run(self, exe: &OsStr, index: usize, smoke: bool, stage: &mut u8) -> Result<Value> {
        let shared = self.kind == "shared";
        let (limits, rates) = self.policies();
        let bytes = if smoke { MIB / 4 } else { 16 * MIB };
        let marker = 16 * (index as u32 + 1);
        let mut group = account_fixture::start(exe, shared, limits, rates).await?;
        *stage = 1;
        for (id, proxy) in group.socks.into_iter().enumerate() {
            probe(proxy, id, marker).await?;
        }
        soak::wait_for_flows(group.metrics).await?;
        *stage = 2;
        let load = account_io::run(group.socks, self.owner, marker + 1, bytes, rates).await?;
        soak::wait_for_flows(group.metrics).await?;
        let measured = soak::metrics(group.metrics).await?;
        // One warm TCP per client, then one bulk flow each and 32
        // short requests. The four UDP associations carry 32 probes each.
        ensure!(
            measured["tcp_flows"] == 40
                && measured["authenticated_sessions"] == 44
                && measured["h3_to_target"] == 128
                && measured["h3_from_target"] == 128
                && measured["flow_limit_rejections"] == 0,
            "incomplete application phase"
        );
        *stage = 3;
        // Use the identical surviving client for the pre-event requests.
        // Finish that reference series before reserving any challenge slots.
        let reference_short = if let Some(id) = self.short_peer() {
            let samples =
                account_io::series(group.socks[id], id, marker + 6, Instant::now()).await?;
            soak::wait_for_flows(group.metrics).await?;
            Some(samples)
        } else {
            None
        };
        let challenge = account_limits::challenge(&mut group, exe, self, marker + 2).await?;
        soak::wait_for_flows(group.metrics).await?;
        *stage = 4;
        for (id, proxy) in group.socks.into_iter().enumerate() {
            probe(proxy, id, marker + 8).await?;
            account_io::recovery_udp(proxy, id, marker + 9).await?;
        }
        soak::wait_for_flows(group.metrics).await?;
        *stage = 5;
        let reports = group.finish().await?;
        *stage = 6;
        self.check(&challenge, &reports)?;
        Ok(json!({"limits":limits,"rates":rates,"load":load,
         "reference_short":reference_short,"challenge":challenge,"reports":reports,"warm":4,"tcp_recovery":4,"udp_recovery":4}))
    }

    fn check(self, challenge: &Value, reports: &Value) -> Result<()> {
        let stopped = &challenge["stopped"];
        ensure!(
            stopped.is_null() != (self.kind == "stop"),
            "missing or unexpected restart"
        );
        let server = &reports["server"];
        let mut accepted = 0;
        let mut refused = 0;
        for id in 0..4 {
            let peer = &reports["clients"][id];
            let expected_user = if self.kind == "shared" { 0 } else { id };
            let mut tcp = 0;
            let mut errors = 0;
            let mut messages = 0;
            let mut associations = 0;
            let mut returned = 0;
            let restarts = self.kind == "stop" && id == 3;
            for process in [Some(peer), restarts.then_some(stopped)]
                .into_iter()
                .flatten()
            {
                ensure!(
                    process["id"] == id && process["user"] == expected_user,
                    "unexpected role {id}"
                );
                let counts = &process["tcp"];
                let udp = &process["udp"];
                let count = |v: &Value| v.as_u64().context("missing client count");
                let denied = count(&counts["open_failures"])?;
                if denied > 0 {
                    ensure!(
                        denied == 1
                            && process["socks_failure"] == "remote_capacity"
                            && counts["last_failure"] == "remote_capacity",
                        "incorrect rejection on role {id}"
                    );
                } else {
                    ensure!(
                        process["socks_failure"].is_null() && counts["last_failure"].is_null(),
                        "unexpected failure on role {id}"
                    );
                }
                let delivered = count(&udp["delivered_to_socket"])?;
                ensure!(
                    udp["received"] == delivered
                        && udp["queued"] == delivered
                        && udp["target_replies"] == delivered,
                    "UDP accounting on role {id}"
                );
                tcp += count(&counts["h3_admitted"])?;
                errors += denied;
                returned += count(&counts["flows_with_reply"])?;
                messages += delivered;
                associations += count(&udp["h3_native_admitted"])?;
            }
            let held = challenge["successes"][id]
                .as_u64()
                .context("missing accepted challenge count")?;
            let expected = 3
                + 32 * u64::from(id == self.owner)
                + 32 * u64::from(Some(id) == self.short_peer())
                + held;
            ensure!(
                tcp == expected
                    && returned == tcp
                    && challenge["rejections"][id] == errors
                    && messages == 33
                    && associations == 2,
                "unexpected client counts for role {id}"
            );
            accepted += tcp;
            refused += errors;
        }
        ensure!(
            refused == u64::from(self.kind != "stop")
                && server["flow_limit_rejections"] == refused
                && server["tcp_flows"] == accepted
                && server["authenticated_sessions"] == accepted + refused + 8
                && server["h3_to_target"] == 132
                && server["h3_from_target"] == 132,
            "server, clients and application targets disagree"
        );
        Ok(())
    }
}
fn executable_hash(exe: &OsStr) -> Result<String> {
    use std::fmt::Write as _;
    let mut hex = String::new();
    for byte in Sha256::digest(std::fs::read(exe)?) {
        write!(&mut hex, "{byte:02x}")?;
    }
    Ok(hex)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the verified candidate on a local study host"]
async fn account_isolation() -> Result<()> {
    let mode = std::env::var("MAVERICK_ACCOUNT_STUDY")?;
    let smoke = mode == "smoke";
    ensure!(
        (smoke && cfg!(target_os = "macos")) || (mode == "linux" && cfg!(target_os = "linux")),
        "unexpected study mode"
    );
    ensure!(
        std::env::var_os("TOKIO_WORKER_THREADS").is_none(),
        "use default workers"
    );
    let exe = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing candidate")?;
    ensure!(Path::new(&exe).is_absolute(), "absolute path required");
    let digest = executable_hash(&exe)?;
    let jobs = schedule(smoke);
    let windows = jobs.len();
    println!(
        "accounts_begin {}",
        json!({"executable":digest,"mode":mode,
        "windows":windows,"driver_workers":4,"debug_assertions":cfg!(debug_assertions),
        "host":host_context::sample()?})
    );
    std::io::stdout().flush()?;
    for (index, trial) in jobs.into_iter().enumerate() {
        let mut stage = 0;
        let result = timeout(
            Duration::from_secs(32),
            trial.run(&exe, index, smoke, &mut stage),
        )
        .await;
        let sample = result
            .context("account window timed out")
            .and_then(|v| v)
            .inspect_err(|_| {
                println!(
                    "accounts_aborted {}",
                    json!({"index":index,
                    "kind":trial.kind,"owner":trial.owner,"reverse":trial.reverse,"stage":stage})
                )
            })?;
        println!(
            "accounts_window {}",
            json!({"index":index,"kind":trial.kind,
            "owner":trial.owner,"reverse":trial.reverse,"sample":sample})
        );
        std::io::stdout().flush()?;
    }
    ensure!(executable_hash(&exe)? == digest, "candidate changed");
    println!(
        "accounts_complete {}",
        json!({"windows":windows,"host":host_context::sample()?})
    );
    Ok(())
}

#[test]
fn account_matrix_moves_the_short_workload_and_quota_check() {
    assert_eq!(schedule(true).len(), 6);
    let jobs = schedule(false);
    assert_eq!(jobs.len(), 48);
    for (a, b) in jobs[..24].iter().zip(jobs[24..].iter().rev()) {
        assert_eq!((a.kind, a.owner), (b.kind, b.owner));
        assert!(!a.reverse && b.reverse);
    }
    for kind in KINDS {
        let mut short = [0; 4];
        let mut quotas = [0; 4];
        let mut peers = [0; 4];
        for job in jobs.iter().filter(|j| j.kind == kind) {
            short[job.owner] += 1;
            let subject = job.subject();
            let survivor = (subject + 1 + job.owner % 3) % 4;
            assert_ne!(subject, survivor);
            if matches!(job.kind, "stop" | "full") {
                assert_eq!(job.short_peer(), Some(survivor));
            } else {
                assert_eq!(job.short_peer(), None);
            }
            peers[survivor] += 1;
            quotas[subject] += 1;
            let (caps, rates) = job.policies();
            assert!(caps.iter().all(|c| *c >= 6));
            match kind {
                "equal" => assert_eq!(rates, [16 * MIB as u64; 4]),
                "unequal" => assert!(rates.windows(2).all(|w| w[0] < w[1])),
                _ => assert_eq!(rates, [0; 4]),
            }
        }
        assert_eq!(short, [2; 4]);
        if matches!(kind, "stop" | "shared") {
            assert_eq!(quotas, [0, 0, 0, 8]);
            assert!(peers[..3].iter().all(|&v| v > 0));
        } else {
            assert_eq!(quotas, [2; 4]);
        }
    }
}
