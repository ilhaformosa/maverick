//! Single-server transfer and interaction controls with four loopback clients.
//! Both arms use released clients and the same study server.
use super::*;
use serde_json::{json, Value};
use std::ffi::OsStr;
#[path = "account_fixture.rs"]
mod account_fixture;
#[path = "account_io.rs"]
mod account_io;

const MIB: usize = 1024 * 1024;
const WAIT_STUDY: &str = "MAVERICK_WAIT_STUDY";
const SCENARIOS: [(&str, &str, usize, bool); 12] = [
    ("mixed", "down", 8, false),
    ("mixed", "down", 16, false),
    ("mixed", "down", 32, false),
    ("mixed", "up", 8, false),
    ("mixed", "duplex", 16, false),
    ("fast", "down", 16, false),
    ("fast", "duplex", 16, false),
    ("shared", "duplex", 16, false),
    ("mixed", "down", 16, true),
    ("fast", "down", 16, true),
    ("fast", "duplex", 16, true),
    ("shared", "duplex", 16, true),
];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Trial {
    group: usize,
    case: usize,
    slot: usize,
    mode: &'static str,
    kind: &'static str,
    rotation: usize,
    reverse: bool,
    shape: &'static str,
    bytes: usize,
    rates: [u64; 4],
    probe: bool,
}

fn schedule(smoke: bool) -> Vec<Trial> {
    let mut out = Vec::new();
    for rotation in 0..4 {
        let reverse = rotation % 2 == 1;
        for j in 0..SCENARIOS.len() {
            let case = if reverse { SCENARIOS.len() - 1 - j } else { j };
            if smoke && (rotation > 0 || !matches!(case, 0 | 3 | 6 | 8 | 11)) {
                continue;
            }
            let (kind, shape, mb, probe) = SCENARIOS[case];
            let mask = [0, 1, 3, 2][rotation];
            let caps = if kind == "mixed" {
                [8, 12, 20, 32]
            } else {
                [32; 4]
            };
            let rates = std::array::from_fn(|id| caps[id ^ mask] * MIB as u64);
            let group = out.len() / 4;
            for slot in 0..4 {
                let inner = slot == 1 || slot == 2;
                let mode = if inner ^ ((case + rotation) % 2 == 1) {
                    "trial"
                } else {
                    "control"
                };
                out.push(Trial {
                    group,
                    case,
                    slot,
                    mode,
                    kind,
                    rotation,
                    reverse,
                    shape,
                    bytes: if smoke { MIB / 4 } else { mb * MIB },
                    rates,
                    probe,
                });
            }
        }
    }
    out
}

impl Trial {
    fn programs(self, stable: &OsStr, candidate: &OsStr) -> (Command, [Command; 4]) {
        let mut server = Command::new(candidate);
        if self.mode == "trial" {
            server.env(WAIT_STUDY, "1");
        } else {
            server.env_remove(WAIT_STUDY);
        }
        let clients = std::array::from_fn(|_| {
            let mut client = Command::new(stable);
            client.env_remove(WAIT_STUDY);
            client
        });
        (server, clients)
    }

    fn check_helper(self, seen: usize) -> Result<()> {
        let allowed = self.mode == "trial" && self.shape != "up";
        ensure!(seen <= usize::from(allowed), "unexpected wait helper count");
        Ok(())
    }

    async fn run(
        self,
        stable: &OsStr,
        candidate: &OsStr,
        index: usize,
        stage: &mut u8,
    ) -> Result<Value> {
        let before = host_context::sample()?;
        let shared = self.kind == "shared";
        let limits = [if shared { 12 } else { 8 }; 4];
        let programs = self.programs(stable, candidate);
        let mut g =
            account_fixture::start(programs, shared, limits, self.rates, self.probe).await?;
        *stage = 1;
        let mut ids = [std::process::id(); 6];
        ids[1] = g.server.child.id();
        for (slot, client) in ids[2..].iter_mut().zip(&g.clients) {
            *slot = client.child.id();
        }
        let active = [self.shape != "down", self.shape != "up"];
        let begin = soak::process_clocks(ids)?;
        let (load, probes) = account_io::run(
            g.socks,
            1 + self.group as u32,
            self.bytes,
            active,
            self.reverse,
            self.probe,
        )
        .await?;
        let end = soak::process_clocks(ids)?;
        let cpu = std::array::from_fn::<_, 6, _>(|i| end[i].elapsed_ms(begin[i]));
        *stage = 2;
        soak::wait_for_flows(g.metrics).await?;
        let recovery = g.recover().await?;
        *stage = 3;
        // Inspect only after recovery. Still finish all normal shutdown
        // checks if the observation was unavailable or inconsistent.
        #[cfg(target_os = "linux")]
        let observation = g.wait_helpers();
        let reports = g.finish().await?;
        *stage = 4;
        #[cfg(target_os = "linux")]
        let helper_seen = observation?;
        #[cfg(not(target_os = "linux"))]
        let helper_seen = 0_usize;
        self.check_helper(helper_seen)?;
        let after = host_context::sample()?;
        Ok(
            json!({"index":index,"group":self.group,"case":self.case,"slot":self.slot,
  "kind":self.kind,"mode":self.mode,"rotation":self.rotation,"reverse":self.reverse,
  "shape":self.shape,"bytes":self.bytes,"rates":self.rates,"probe":self.probe,"helper_seen":helper_seen,
  "cpu_ms":cpu,"load":load,"probes":probes,"recovery":recovery,"reports":reports,"before":before,"after":after}),
        )
    }
}

fn digest(exe: &OsStr) -> Result<String> {
    ensure!(Path::new(exe).is_absolute(), "absolute path required");
    use std::fmt::Write as _;
    let mut hex = String::new();
    for byte in Sha256::digest(std::fs::read(exe)?) {
        write!(&mut hex, "{byte:02x}")?;
    }
    Ok(hex)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "uses two verified command-line programs and isolated loopback fixtures"]
async fn account_delivery() -> Result<()> {
    let mode = std::env::var("MAVERICK_ACCOUNT_STUDY")?;
    let smoke = mode == "smoke";
    ensure!(
        (smoke && cfg!(target_os = "macos")) || (mode == "linux" && cfg!(target_os = "linux")),
        "unexpected account mode"
    );
    ensure!(
        std::env::var_os("TOKIO_WORKER_THREADS").is_none()
            && std::env::var_os(WAIT_STUDY).is_none(),
        "unexpected account settings"
    );
    let stable = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline")?;
    let candidate = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing study CLI")?;
    let a = digest(&stable)?;
    let b = digest(&candidate)?;
    ensure!(a != b, "expected distinct client and server builds");
    let plan = schedule(smoke);
    let windows = plan.len();
    println!(
        "accounts_begin {}",
        json!({"stable":a,"candidate":b,"mode":mode,"workers":4,"windows":windows,"debug_assertions":cfg!(debug_assertions)})
    );
    std::io::stdout().flush()?;
    for (index, trial) in plan.into_iter().enumerate() {
        let mut stage = 0;
        let result = timeout(
            Duration::from_secs(30),
            trial.run(&stable, &candidate, index, &mut stage),
        )
        .await;
        let row = result
            .context("account window timed out")
            .and_then(|v| v)
            .inspect_err(|_| {
                println!("accounts_aborted {}", json!({"index":index,"stage":stage}));
            })?;
        println!("accounts_window {row}");
        std::io::stdout().flush()?;
    }
    ensure!(
        digest(&stable)? == a && digest(&candidate)? == b,
        "account programs changed"
    );
    println!("accounts_complete {}", json!({"windows":windows}));
    Ok(())
}

#[test]
fn delivery_keeps_clients_fixed_and_enables_only_the_trial_server() {
    let stable = OsStr::new("release");
    let candidate = OsStr::new("study");
    let check = |child: &Command, exe: &OsStr, enabled: bool| {
        assert_eq!(child.get_program(), exe);
        let setting = child
            .get_envs()
            .find(|(key, _)| *key == OsStr::new(WAIT_STUDY))
            .expect("the switch must be explicitly set or removed");
        assert_eq!(setting.1, enabled.then_some(OsStr::new("1")));
    };
    for smoke in [false, true] {
        for (index, row) in schedule(smoke).into_iter().enumerate() {
            let order = if (row.case + row.rotation).is_multiple_of(2) {
                ["control", "trial", "trial", "control"]
            } else {
                ["trial", "control", "control", "trial"]
            };
            assert_eq!(row.mode, order[index % 4]);
            if smoke {
                assert_eq!(row.case, [0, 3, 6, 8, 11][index / 4]);
                assert_eq!((row.rotation, row.bytes), (0, MIB / 4));
            } else {
                assert_eq!(row.bytes, SCENARIOS[row.case].2 * MIB);
            }
            let (server, clients) = row.programs(stable, candidate);
            check(&server, candidate, row.mode == "trial");
            for client in clients {
                check(&client, stable, false);
            }
            assert!(row.check_helper(0).is_ok());
            assert_eq!(
                row.check_helper(1).is_ok(),
                row.mode == "trial" && matches!(row.shape, "down" | "duplex")
            );
            assert!(row.check_helper(2).is_err());
        }
    }
}

#[test]
fn delivery_orders_pair_each_rate_and_admission_rank() {
    let plan = schedule(false);
    assert_eq!(plan.len(), 192);
    assert_eq!(schedule(true).len(), 20);
    for (i, group) in plan.as_chunks::<4>().0.iter().enumerate() {
        assert_eq!(group[0].mode, group[3].mode);
        assert_eq!(group[1].mode, group[2].mode);
        assert_ne!(group[0].mode, group[1].mode);
        for (slot, &trial) in group.iter().enumerate() {
            assert_eq!(trial.group, i);
            assert_eq!(trial.slot, slot);
            assert_eq!(
                trial,
                Trial {
                    slot,
                    mode: trial.mode,
                    ..group[0]
                }
            );
        }
    }
    for (case, (kind, _, _, probe)) in SCENARIOS.iter().enumerate() {
        let rows: Vec<_> = plan
            .iter()
            .filter(|v| v.case == case && v.slot == 0)
            .collect();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows.iter().filter(|t| t.mode == "control").count(), 2);
        assert!(rows.iter().all(|v| v.probe == *probe));
        if *kind == "mixed" {
            for id in 0..4 {
                for mb in [8_u64, 12, 20, 32] {
                    let rate = mb * MIB as u64;
                    assert_eq!(rows.iter().filter(|x| x.rates[id] == rate).count(), 1);
                    assert_eq!(
                        rows.iter()
                            .filter(|x| x.rates[if x.reverse { 3 - id } else { id }] == rate)
                            .count(),
                        1
                    );
                }
            }
        }
    }
}
