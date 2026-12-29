//! Compare the verified CLI with the same study build both with and
//! without timing counters. Each position starts five fresh processes.
use super::*;
use serde_json::{json, Value};
use std::ffi::OsStr;
#[path = "account_fixture.rs"]
mod account_fixture;
#[path = "account_io.rs"]
mod account_io;

const MIB: usize = 1024 * 1024;
const SHAPES: [&str; 3] = ["up", "down", "duplex"];
const MODES: [&str; 3] = ["stable", "off", "on"];
const CONTROLS: [&str; 3] = ["equal", "fast", "shared"];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Trial {
    group: usize,
    mode: &'static str,
    kind: &'static str,
    rotation: usize,
    reverse: bool,
    shape: &'static str,
    bytes: usize,
    rates: [u64; 4],
}

fn schedule(smoke: bool) -> Vec<Trial> {
    let mut out = Vec::new();
    for rotation in 0..4 {
        for j in 0..12 {
            let k = if rotation % 2 == 0 { j } else { 11 - j };
            if smoke && (rotation > 0 || !matches!(k, 0 | 4 | 8 | 11)) {
                continue;
            }
            let (kind, shape, bytes, rates) = if k < 9 {
                (
                    "mixed",
                    SHAPES[k % 3],
                    [8, 16, 32][k / 3] * MIB,
                    [8, 12, 20, 32],
                )
            } else {
                (
                    CONTROLS[k - 9],
                    "duplex",
                    16 * MIB,
                    [if k == 9 { 8 } else { 32 }; 4],
                )
            };
            // Cover each quota at all four client indices and all four
            // admission ranks even after reversing the odd rounds.
            let mask = [0, 1, 3, 2][rotation];
            let rates: [u64; 4] = std::array::from_fn(|id| rates[id ^ mask]);
            let mut modes = MODES;
            modes.rotate_left((k + rotation / 2) % 3);
            if rotation % 2 == 1 {
                modes.reverse();
            }
            let group = out.len() / 3;
            for mode in modes {
                out.push(Trial {
                    group,
                    mode,
                    kind,
                    rotation,
                    reverse: rotation % 2 == 1,
                    shape,
                    bytes: if smoke { MIB / 4 } else { bytes },
                    rates: rates.map(|n| n * MIB as u64),
                });
            }
        }
    }
    out
}
impl Trial {
    fn active(self) -> [bool; 2] {
        [self.shape != "down", self.shape != "up"]
    }

    fn check_pace(self, pace: &Value) -> Result<()> {
        let rows = pace.as_array().context("missing account records")?;
        let shared = self.kind == "shared";
        if self.mode != "on" {
            ensure!(rows.is_empty(), "counters in a control");
            return Ok(());
        }
        ensure!(
            rows.len() == if shared { 1 } else { 4 },
            "incomplete user counters"
        );
        for (i, row) in rows.iter().enumerate() {
            ensure!(
                row[0] == i && row[1] == self.rates[i] && row[2] == 0,
                "wrong policy or truncated series"
            );
            let mut sums = [0u64; 2];
            for v in row[3].as_array().context("missing reservation events")? {
                // The fixture accepts only integer records of length seven.
                let direction = v[0].as_u64().context("missing direction")? as usize;
                let bytes = v[1].as_u64().context("missing reservation")?;
                ensure!(
                    direction < 2 && bytes > 0 && v[6].as_u64().is_some_and(|t| t > 0),
                    "incomplete reservation"
                );
                sums[direction] += bytes;
            }
            let total = self.bytes as u64 * if shared { 4 } else { 1 };
            ensure!(
                sums == self.active().map(|on| if on { total } else { 0 }),
                "incorrect reservation totals"
            );
        }
        Ok(())
    }

    async fn run(self, exe: &OsStr, index: usize, stage: &mut u8) -> Result<Value> {
        let before = host_context::sample()?;
        let g = account_fixture::start(
            exe,
            self.kind == "shared",
            [8; 4],
            self.rates,
            self.mode == "on",
        )
        .await?;
        *stage = 1;
        let mut ids = [std::process::id(); 6];
        ids[1] = g.server.child.id();
        for (slot, client) in ids[2..].iter_mut().zip(&g.clients) {
            *slot = client.child.id();
        }
        let begin = soak::process_clocks(ids)?;
        let load = account_io::run(
            g.socks,
            1 + self.group as u32,
            self.bytes,
            self.active(),
            self.reverse,
        )
        .await?;
        let end = soak::process_clocks(ids)?;
        let cpu = std::array::from_fn::<_, 6, _>(|i| end[i].elapsed_ms(begin[i]));
        *stage = 2;
        soak::wait_for_flows(g.metrics).await?;
        *stage = 3;
        let mut reports = g.finish().await?;
        *stage = 4;
        let pace = reports
            .as_object_mut()
            .context("missing reports")?
            .remove("pace")
            .context("missing pace counters")?;
        self.check_pace(&pace)?;
        let after = host_context::sample()?;
        Ok(
            json!({"index":index,"group":self.group,"kind":self.kind,"mode":self.mode,"rotation":self.rotation,
  "reverse":self.reverse,"shape":self.shape,"bytes":self.bytes,"rates":self.rates,
  "cpu_ms":cpu,"load":load,"pace":pace,"reports":reports,"before":before,"after":after}),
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
        std::env::var_os("MAVERICK_ACCOUNT_PACING").is_none()
            && std::env::var_os("TOKIO_WORKER_THREADS").is_none(),
        "unexpected account settings"
    );
    let stable = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline")?;
    let observed = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing study CLI")?;
    let a = digest(&stable)?;
    let b = digest(&observed)?;
    ensure!(a != b, "missing separate control");
    let plan = schedule(smoke);
    let windows = plan.len();
    println!(
        "accounts_begin {}",
        json!({"stable":a,"observed":b,"mode":mode,"workers":4,"windows":windows,"debug_assertions":cfg!(debug_assertions)})
    );
    std::io::stdout().flush()?;
    for (index, trial) in plan.into_iter().enumerate() {
        let mut stage = 0;
        let exe = if trial.mode == "stable" {
            &stable
        } else {
            &observed
        };
        let result = timeout(Duration::from_secs(30), trial.run(exe, index, &mut stage)).await;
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
        digest(&stable)? == a && digest(&observed)? == b,
        "account programs changed"
    );
    println!("accounts_complete {}", json!({"windows":windows}));
    Ok(())
}

#[test]
fn rotates_rates_and_reverses_the_same_account_controls() {
    let plan = schedule(false);
    assert_eq!(plan.len(), 144);
    assert_eq!(schedule(true).len(), 12);
    for (group, trials) in plan.as_chunks::<3>().0.iter().enumerate() {
        let mut modes = trials.map(|v| v.mode);
        modes.sort();
        assert_eq!(modes, ["off", "on", "stable"]);
        for v in trials {
            assert_eq!(v.group, group);
            assert_eq!(
                *v,
                Trial {
                    mode: v.mode,
                    ..trials[0]
                }
            );
        }
    }
    for i in 0..2 {
        let left = &plan[i * 72..i * 72 + 36];
        for (a, b) in left
            .iter()
            .zip(plan[i * 72 + 36..(i + 1) * 72].iter().rev())
        {
            assert_eq!(
                (a.kind, a.bytes, a.shape, a.mode),
                (b.kind, b.bytes, b.shape, b.mode)
            );
            assert!(!a.reverse && b.reverse);
        }
    }
    for id in 0..4 {
        for mb in [8, 12, 20, 32] {
            assert_eq!(
                plan.iter()
                    .filter(|v| v.kind == "mixed"
                        && v.rates[if v.reverse { 3 - id } else { id }] == mb * MIB as u64)
                    .count(),
                27
            );
            assert_eq!(
                plan.iter()
                    .filter(|v| v.kind == "mixed" && v.rates[id] == mb * MIB as u64)
                    .count(),
                27
            );
        }
    }
}

#[test]
fn a_cancelled_or_truncated_reservation_cannot_verify_delivery() -> Result<()> {
    let t = schedule(true).into_iter().find(|v| v.mode == "on").unwrap();
    let mut pace = json!(t
        .rates
        .into_iter()
        .enumerate()
        .map(|(i, rate)| json!([i, rate, 0, [[0, t.bytes, 0, 1, 2, 3, 4]]]))
        .collect::<Vec<_>>());
    t.check_pace(&pace)?;
    let mut bad = pace.clone();
    bad[3][2] = json!(1);
    ensure!(t.check_pace(&bad).is_err());
    pace[1][3][0][6] = json!(0);
    ensure!(t.check_pace(&pace).is_err());
    ensure!(Trial { mode: "off", ..t }.check_pace(&pace).is_err());
    Ok(())
}
