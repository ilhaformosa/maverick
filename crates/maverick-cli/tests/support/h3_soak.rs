use super::*;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use tokio::time::{interval, sleep, sleep_until, Instant as Deadline, MissedTickBehavior};

#[path = "h2_paced.rs"]
mod h2_paced;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LoadRoute {
    H2,
    H2Rustls,
    H3,
    Auto,
}

impl LoadRoute {
    pub(super) fn uses_h3(self) -> bool {
        matches!(self, Self::H3 | Self::Auto)
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::H2 => "h2",
            Self::H2Rustls => "h2-rustls",
            Self::H3 => "h3",
            Self::Auto => "auto",
        }
    }
}

pub(super) struct ObservedPair {
    pub server: Cli,
    pub client: Cli,
    pub socks: SocketAddr,
    pub http: SocketAddr,
    pub metrics: SocketAddr,
}

pub(super) async fn start_observed_pair(
    fixture: &Fixture,
    route: LoadRoute,
    report: bool,
) -> Result<ObservedPair> {
    start_with_pool(fixture, route, report, None).await
}

pub(super) async fn start_with_pool(
    fixture: &Fixture,
    route: LoadRoute,
    report: bool,
    pool_size: Option<u8>,
) -> Result<ObservedPair> {
    let exe = tested_cli();
    start_programs(
        fixture,
        route,
        report,
        report || pool_size.is_some() || matches!(route, LoadRoute::Auto | LoadRoute::H2Rustls),
        pool_size,
        Command::new(&exe),
        Command::new(&exe),
    )
    .await
}

pub(super) async fn start_programs(
    fixture: &Fixture,
    route: LoadRoute,
    report: bool,
    reliable: bool,
    pool_size: Option<u8>,
    client: Command,
    server: Command,
) -> Result<ObservedPair> {
    start_routes(
        fixture, [route; 2], report, reliable, pool_size, client, server,
    )
    .await
}

pub(super) async fn start_routes(
    fixture: &Fixture,
    routes: [LoadRoute; 2],
    report: bool,
    reliable: bool,
    pool_size: Option<u8>,
    client: Command,
    server: Command,
) -> Result<ObservedPair> {
    let (server, metrics) = prepare_routes(fixture, routes, reliable, pool_size, server).await?;
    let dir = fixture.directory.path();
    let flags: &[&str] = if report {
        &["--report", "stats.json"]
    } else {
        &[]
    };
    let mut client = Cli::spawn_command(client, dir, "client", "client.yaml", flags, None)?;
    let socks = client.ready(SOCKS_READY).await?;
    let http = client.ready(HTTP_READY).await?;
    Ok(ObservedPair {
        server,
        client,
        socks,
        http,
        metrics,
    })
}

pub(super) async fn prepare_routes(
    fixture: &Fixture,
    [route, listener]: [LoadRoute; 2],
    reliable: bool,
    pool_size: Option<u8>,
    server: Command,
) -> Result<(Cli, SocketAddr)> {
    let dir = fixture.directory.path();
    fixture.server_config_with_metrics(true)?;
    if listener == LoadRoute::Auto {
        let path = dir.join("server.yaml");
        let yaml = std::fs::read_to_string(&path)?;
        std::fs::write(
            &path,
            yaml.replace("  quiche_h3: true", "  dual_h2_h3: true"),
        )?;
    }
    let mut server = Cli::spawn_command(server, dir, "server", "server.yaml", &[], None)?;
    let address = server
        .ready(match listener {
            LoadRoute::H2 | LoadRoute::H2Rustls => H2_SERVER_READY,
            LoadRoute::H3 => SERVER_READY,
            LoadRoute::Auto => DUAL_SERVER_READY,
        })
        .await?;
    let metrics = server.ready(METRICS_READY).await?;
    fixture.client_config("client.yaml", address, true, Fault::None)?;
    if reliable || pool_size.is_some() || matches!(route, LoadRoute::Auto | LoadRoute::H2Rustls) {
        let path = dir.join("client.yaml");
        let mut yaml = std::fs::read_to_string(&path)?;
        if route == LoadRoute::Auto {
            yaml = yaml.replace("  quiche_h3: true", "  auto_h3: true");
            ensure!(
                yaml.contains("  auto_h3: true"),
                "missing automatic test policy"
            );
        }
        if route == LoadRoute::H2Rustls {
            yaml = yaml.replace(
                "tls_fingerprint: browser_mimic",
                "tls_fingerprint: rustls_default",
            );
            ensure!(yaml.contains("tls_fingerprint: rustls_default"));
        }
        if let Some(size) = pool_size {
            yaml.push_str(&format!("  h3_pool_size: {size}\n"));
        }
        if reliable {
            yaml.push_str("  udp_policy: allow_reliable\n");
        }
        std::fs::write(&path, yaml)?;
    }
    Ok((server, metrics))
}

pub(super) async fn metrics(address: SocketAddr) -> Result<Value> {
    timeout(Duration::from_secs(3), async {
        let mut stream = TcpStream::connect(address).await?;
        stream
            .write_all(b"GET /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await?;
        let mut response = String::new();
        stream.take(16 * 1024).read_to_string(&mut response).await?;
        ensure!(
            response.starts_with("HTTP/1.1 200 "),
            "metrics request failed"
        );
        let (_, body) = response
            .split_once("\r\n\r\n")
            .context("missing metrics body")?;
        Ok(serde_json::from_str(body)?)
    })
    .await
    .context("metrics request timed out")?
}

pub(super) async fn wait_for_drained(
    address: SocketAddr,
    require_closed_connections: bool,
) -> Result<()> {
    wait_for_idle(address, (!require_closed_connections).then_some(1)).await
}

pub(super) async fn wait_for_idle(
    address: SocketAddr,
    permits_per_connection: Option<u64>,
) -> Result<()> {
    // A protected H2 connection holds an outer and an inner permit
    // while pooled. Every request permit must still be released.
    wait_for_release(
        address,
        |connections, admission| match permits_per_connection {
            None => connections == 0 && admission == 0,
            Some(0) => connections <= 1 && admission == 0,
            Some(layers) => admission == layers * connections,
        },
    )
    .await
}

// Wait outside the transfer clock, before signalling a reporting client.
// Several idle connections may still be pooled. Their release is checked
// separately after shutdown. Only the final client report proves how TCP ended.
pub(super) async fn wait_for_flows(address: SocketAddr) -> Result<()> {
    wait_for_release(address, |_, _| true).await
}

async fn wait_for_release(address: SocketAddr, released: impl Fn(u64, u64) -> bool) -> Result<()> {
    let mut last_observed = None;
    timeout(Duration::from_secs(3), async {
        loop {
            let state = metrics(address).await?;
            let connections = state["active_connections"]
                .as_u64()
                .context("missing connection gauge")?;
            let admission = state["active_pre_auth"]
                .as_u64()
                .context("missing admission gauge")?;
            last_observed = Some((state["active_flows"].clone(), connections, admission));
            if state["active_flows"] == 0 && released(connections, admission) {
                return Ok::<_, anyhow::Error>(());
            }
            sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .with_context(|| format!("completed flows retained server admission; last (flows, connections, admission): {last_observed:?}"))?
}

// An application can observe EOF before a proxy receives its trailers.
// Only fault-free runs are expected to end every admitted relay normally.
pub(super) fn check_relay_ends(report: &Value, expected: usize) -> Result<()> {
    check_tcp_outcomes(report, expected, 0)
}

fn check_tcp_outcomes(report: &Value, clean: usize, fault_probes: usize) -> Result<()> {
    let tcp = &report["tcp"];
    let total = clean + fault_probes;
    ensure!(
        tcp["open_failures"] == 0 && tcp["idle_timeouts"] == 0,
        "unexpected TCP open failure, idle timeout or missing counts"
    );
    if tcp.get("relay_ends").is_none() {
        let minor = report["version"]
            .as_str()
            .and_then(|s| s.strip_prefix("1."))
            .and_then(|s| s.split_once('.'))
            .and_then(|(minor, _)| minor.parse::<u32>().ok())
            .context("missing TCP outcomes without a legacy CLI version")?;
        ensure!(minor < 13, "missing TCP outcomes on a current CLI");
        ensure!(
            tcp["requests"] == total || (minor < 10 && tcp.get("requests").is_none()),
            "unexpected or missing TCP request count on a legacy CLI"
        );
        ensure!(
            tcp["active_relays"] == 0 || (minor < 9 && tcp.get("active_relays").is_none()),
            "missing or active TCP relays on a legacy CLI"
        );
        eprintln!("TCP completion unknown for legacy report without relay outcomes");
        return Ok(());
    }
    let ends = &tcp["relay_ends"];
    let accounted = [
        "graceful",
        "reset",
        "interrupted",
        "idle_timeouts",
        "cancelled",
    ]
    .into_iter()
    .try_fold(0u64, |sum, key| sum.checked_add(ends[key].as_u64()?));
    // No test induces an idle timeout. Only one probe is held through
    // shutdown. Its task can be cancelled or observe the driver closing.
    // The other one-way probes may finish with a normal TCP half-close.
    let shutdown = usize::from(fault_probes != 0);
    ensure!(
        tcp["active_relays"] == 0
            && tcp["requests"] == total
            && accounted == Some(total as u64)
            && ends["graceful"].as_u64().is_some_and(|n| (clean as u64..=(total - shutdown) as u64).contains(&n))
            && ends["idle_timeouts"] == 0
            && ends["cancelled"].as_u64().is_some_and(|n| n <= shutdown as u64)
            && ends["failures_after_reply"] == 0,
        "incomplete TCP outcomes for {clean} clean flows and {fault_probes} fault probes: active {:?}, graceful {:?}, reset {:?}, interrupted {:?}, idle {:?}, cancelled {:?}, failed after reply {:?}",
        tcp["active_relays"].as_u64(), ends["graceful"].as_u64(), ends["reset"].as_u64(),
        ends["interrupted"].as_u64(), ends["idle_timeouts"].as_u64(), ends["cancelled"].as_u64(),
        ends["failures_after_reply"].as_u64()
    );
    Ok(())
}

#[test]
fn relay_completion_distinguishes_legacy_missing_and_failed_ends() -> Result<()> {
    let mut report = json!({"version":"1.8.0","tcp":{"open_failures":0,"idle_timeouts":0}});
    check_relay_ends(&report, 2)?;
    report["version"] = json!("1.12.0");
    report["tcp"]["active_relays"] = json!(0);
    ensure!(check_relay_ends(&report, 2).is_err());
    report["tcp"]["requests"] = json!(2);
    check_relay_ends(&report, 2)?;
    ensure!(check_relay_ends(&report, 1).is_err());
    report["tcp"]["idle_timeouts"] = json!(1);
    ensure!(check_relay_ends(&report, 2).is_err());
    report["tcp"]["idle_timeouts"] = json!(0);
    report["version"] = json!("1.13.0");
    ensure!(check_relay_ends(&report, 2).is_err());
    report["tcp"]["relay_ends"] = json!({"graceful":2,"reset":0,"interrupted":0,"idle_timeouts":0,
        "cancelled":0,"failures_after_reply":0});
    check_relay_ends(&report, 2)?;
    report["tcp"]["active_relays"] = json!(1);
    ensure!(check_relay_ends(&report, 2).is_err());
    report["tcp"]["active_relays"] = json!(0);
    for key in ["reset", "interrupted", "idle_timeouts", "cancelled"] {
        let mut failed = report.clone();
        failed["tcp"]["relay_ends"]["graceful"] = json!(1);
        failed["tcp"]["relay_ends"][key] = json!(1);
        ensure!(check_relay_ends(&failed, 2).is_err());
        if key == "idle_timeouts" {
            ensure!(check_tcp_outcomes(&failed, 1, 1).is_err());
        } else {
            check_tcp_outcomes(&failed, 1, 1)?;
        }
        failed["tcp"]["relay_ends"]["failures_after_reply"] = json!(1);
        ensure!(check_tcp_outcomes(&failed, 1, 1).is_err());
    }
    ensure!(check_tcp_outcomes(&report, 1, 1).is_err());
    let mut excess = report.clone();
    excess["tcp"]["requests"] = json!(8);
    excess["tcp"]["relay_ends"]["graceful"] = json!(6);
    excess["tcp"]["relay_ends"]["cancelled"] = json!(2);
    ensure!(check_tcp_outcomes(&excess, 2, 6).is_err());
    excess["tcp"]["relay_ends"]["cancelled"] = json!(1);
    excess["tcp"]["relay_ends"]["interrupted"] = json!(1);
    check_tcp_outcomes(&excess, 2, 6)?;
    report["tcp"]["relay_ends"]["cancelled"] = Value::Null;
    ensure!(check_relay_ends(&report, 2).is_err());
    Ok(())
}

pub(super) fn cpu_seconds(text: &str) -> Result<f64> {
    text.split(':').try_fold(0.0, |seconds, component| {
        Ok(seconds * 60.0 + component.parse::<f64>()?)
    })
}

#[derive(Clone, Copy, Default)]
pub(super) struct ProcessTime {
    pub total: f64,
    system: Option<f64>,
    // macOS returns these task-wide counts with the CPU observation.
    counters: Option<[i32; 3]>,
}

impl ProcessTime {
    pub fn elapsed_ms(self, before: Self) -> Value {
        let total = (self.total - before.total) * 1000.0;
        let system = self
            .system
            .zip(before.system)
            .map(|(end, start)| (end - start) * 1000.0);
        let counters = self.counters.zip(before.counters).map(|(end, start)| {
            let delta = |i: usize| (start[i] >= 0 && end[i] >= start[i]).then(|| end[i] - start[i]);
            json!({"unix_calls":delta(0),"mach_calls":delta(1),"context_switches":delta(2)})
        });
        json!({"total":total,"user":system.map(|t| (total-t).max(0.0)),"system":system,
            "task_counts":counters})
    }
}

pub(super) fn process_times<const N: usize>(ids: [u32; N]) -> Result<[f64; N]> {
    Ok(process_clocks(ids)?.map(|time| time.total))
}

#[test]
fn task_counts_keep_unavailable_samples_distinct_from_zero() {
    let sample = |values| ProcessTime {
        counters: Some(values),
        ..ProcessTime::default()
    };
    let before = sample([5, 3, 7]);
    let end = sample([5, 4, 6]);
    assert_eq!(
        end.elapsed_ms(before)["task_counts"],
        json!({"unix_calls":0,"mach_calls":1,"context_switches":null})
    );
    assert_eq!(
        end.elapsed_ms(ProcessTime::default()).get("task_counts"),
        Some(&Value::Null)
    );
}

// Query the scale once per driver. Starting an extra process for every
// subsecond upload or download would perturb the following observation.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn ticks_per_second() -> Result<f64> {
    static HZ: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    if let Some(hz) = HZ.get() {
        return Ok(*hz as f64);
    }
    #[cfg(target_os = "linux")]
    let result = Command::new("getconf").arg("CLK_TCK").output()?;
    #[cfg(target_os = "macos")]
    let result = Command::new("sysctl")
        .args(["-n", "hw.tbfrequency"])
        .output()?;
    ensure!(result.status.success(), "cannot read process clock scale");
    let hz = std::str::from_utf8(&result.stdout)?.trim().parse::<u64>()?;
    ensure!(hz > 0);
    Ok(*HZ.get_or_init(|| hz) as f64)
}

// Linux ps rounds short process CPU times to whole seconds. Read just the
// two process tick counts from /proc (stat fields 14 and 15).
#[cfg(target_os = "linux")]
fn process_clock(pid: u32, hz: f64) -> Result<ProcessTime> {
    let raw = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
    let (_, fields) = raw.rsplit_once(')').context("missing process counters")?;
    let mut counters = fields.split_whitespace().skip(11);
    let user = counters
        .next()
        .context("missing user time")?
        .parse::<u64>()?;
    let sys = counters
        .next()
        .context("missing system time")?
        .parse::<u64>()?;
    Ok(ProcessTime {
        total: (user + sys) as f64 / hz,
        system: Some(sys as f64 / hz),
        counters: None,
    })
}

// libproc gives the whole task's user and system time in Mach ticks.
// The task-only flavor avoids reading arguments or filesystem paths.
#[cfg(target_os = "macos")]
fn process_clock(pid: u32, hz: f64) -> Result<ProcessTime> {
    use proc_pidinfo::{proc_pidinfo, Pid, ProcTaskInfo};
    let t = proc_pidinfo::<ProcTaskInfo>(Pid(pid))?.context("missing task CPU counters")?;
    Ok(ProcessTime {
        total: (t.pti_total_user + t.pti_total_system) as f64 / hz,
        system: Some(t.pti_total_system as f64 / hz),
        counters: Some([t.pti_syscalls_unix, t.pti_syscalls_mach, t.pti_csw]),
    })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn process_clocks<const N: usize>(ids: [u32; N]) -> Result<[ProcessTime; N]> {
    let hz = ticks_per_second()?;
    let mut measured = [ProcessTime::default(); N];
    for (pid, time) in ids.into_iter().zip(&mut measured) {
        *time = process_clock(pid, hz)?;
    }
    Ok(measured)
}

#[cfg(target_os = "macos")]
#[test]
fn mach_cpu_matches_independent_process_accounting() -> Result<()> {
    // ps rounds to hundredths. Other tests can be using this same process,
    // so bracket its observation rather than expecting an exact match.
    let pid = std::process::id();
    // Include enough CPU work to distinguish the clock scale from the
    // rounding tolerance, even when running only this one test.
    let mut block = [0_u8; 8192];
    for n in 0..4096 {
        block[..4].copy_from_slice(&(n as u32).to_le_bytes());
        std::hint::black_box(Sha256::digest(block.as_slice()));
    }
    let [first] = process_clocks([pid])?;
    let out = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "time="])
        .output()?;
    let [last] = process_clocks([pid])?;
    ensure!(out.status.success());
    let counts = last.elapsed_ms(first);
    for key in ["unix_calls", "mach_calls", "context_switches"] {
        ensure!(
            counts["task_counts"][key].is_u64(),
            "missing task count for {key}"
        );
    }
    let (before, after) = (first.total, last.total);
    let rounded = cpu_seconds(std::str::from_utf8(&out.stdout)?.trim())?;
    ensure!(
        before > 0.0 && before <= after && before - 0.011 <= rounded && rounded <= after + 0.011
    );
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn process_clocks<const N: usize>(ids: [u32; N]) -> Result<[ProcessTime; N]> {
    // Read all CPU clocks together. Running lsof between them was
    // appreciable next to a short single-stream sample.
    let selection = ids.map(|pid| pid.to_string()).join(",");
    let out = Command::new("ps")
        .args(["-p", &selection, "-o", "pid=,time="])
        .output()?;
    ensure!(out.status.success());
    let mut times = [None; N];
    for line in std::str::from_utf8(&out.stdout)?.lines() {
        let mut fields = line.split_whitespace();
        let pid = fields.next().context("missing PID")?.parse::<u32>()?;
        let index = ids
            .iter()
            .position(|id| *id == pid)
            .context("unexpected process")?;
        times[index] = Some(cpu_seconds(fields.next().context("missing CPU time")?)?);
    }
    ensure!(
        times.iter().all(Option::is_some),
        "missing process CPU sample"
    );
    Ok(times.map(|t| ProcessTime {
        total: t.unwrap(),
        system: None,
        counters: None,
    }))
}

pub(super) fn process_usage(pid: u32) -> Result<Value> {
    let [cpu] = process_times([pid])?;
    resources_at(pid, cpu)
}

fn resources_at(pid: u32, cpu: f64) -> Result<Value> {
    // Read only numeric process data; never collect command lines or file names.
    let ps = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "rss="])
        .output()?;
    ensure!(ps.status.success(), "measured process is no longer running");
    let rss_kib: u64 = std::str::from_utf8(&ps.stdout)?.trim().parse()?;
    let files = Command::new("lsof")
        .args(["-nP", "-a", "-p", &pid.to_string(), "-F", "f"])
        .output()?;
    ensure!(
        files.status.success(),
        "could not read process descriptor count"
    );
    let descriptors = std::str::from_utf8(&files.stdout)?
        .lines()
        .filter_map(|line| line.strip_prefix('f'))
        .filter(|value| value.parse::<u32>().is_ok())
        .count();
    Ok(json!({"rss_kib": rss_kib, "cpu_seconds": cpu, "descriptors": descriptors}))
}

async fn snapshot(
    route: LoadRoute,
    phase: &str,
    started: Instant,
    server: &Cli,
    client: Option<&Cli>,
    address: SocketAddr,
    resources: bool,
) -> Result<()> {
    let state = metrics(address).await?;
    let mut row = json!({
        "carrier": route.label(), "phase": phase,
        "elapsed_seconds": started.elapsed().as_secs_f64(),
        "active_connections": state["active_connections"], "active_flows": state["active_flows"],
        "active_pre_auth": state["active_pre_auth"], "tcp_flows": state["tcp_flows"],
        "h3_packet_queue_drops": state["h3_packet_queue_drops"],
    });
    if resources {
        let server_pid = server.child.id();
        let client_pid = client.map(|c| c.child.id());
        let (server_usage, client_usage, tool_cpu, host) = tokio::task::spawn_blocking(move || {
            // Read all clocks before the slower descriptor and memory checks.
            let tool = std::process::id();
            let (server_cpu, client_cpu, tool_cpu) = if let Some(pid) = client_pid {
                let [s, c, t] = process_times([server_pid, pid, tool])?;
                (s, Some((pid, c)), t)
            } else {
                let [s, t] = process_times([server_pid, tool])?;
                (s, None, t)
            };
            Ok::<_, anyhow::Error>((
                resources_at(server_pid, server_cpu)?,
                client_cpu
                    .map(|(pid, cpu)| resources_at(pid, cpu))
                    .transpose()?,
                tool_cpu,
                host_context::sample().context("read host benchmark context")?,
            ))
        })
        .await??;
        row["generator_cpu_seconds"] = json!(tool_cpu);
        row["server"] = server_usage;
        row["client"] = client_usage.unwrap_or(Value::Null);
        row["host"] = host;
    }
    println!("soak {row}");
    Ok(())
}

// Equal byte counts can produce very different work when individual timers
// drift apart. Observe write starts without changing the send schedule.
#[derive(Default)]
struct Pacing {
    writes: AtomicU64,
    groups: AtomicU64,
    late: AtomicU64,
    last_us: AtomicU64,
    // Keep only counts, never payloads. One slot per ms of the bounded
    // trial lets us see starts closer together than the old 1.5 ms gap.
    starts: Vec<AtomicU32>,
    late_us: [AtomicU64; 24],
    write_us: [AtomicU64; 24],
    received: AtomicU64,
    reads: AtomicU64,
}

fn bucket(time: Duration) -> usize {
    let us = time.as_micros();
    (u128::BITS - us.leading_zeros()).min(23) as usize
}

// Bucket n covers [2^(n-1), 2^n) microseconds. Zero is sub-microsecond.
// Return the bucket's lower edge, including for the last open bucket.
fn percentile_us(bins: &[AtomicU64; 24], percentile: u64) -> Option<u64> {
    let mut rank =
        (bins.iter().map(|b| b.load(Ordering::Relaxed)).sum::<u64>() * percentile).div_ceil(100);
    if rank == 0 {
        return None;
    }
    for (n, bin) in bins.iter().enumerate() {
        let count = bin.load(Ordering::Relaxed);
        if rank <= count {
            return Some((1_u64 << n) >> 1);
        }
        rank -= count;
    }
    None
}

impl Pacing {
    fn observe(&self, elapsed: Duration, late: Duration) {
        if let Some(slot) = self.starts.get(elapsed.as_millis() as usize) {
            slot.fetch_add(1, Ordering::Relaxed);
        }
        self.late_us[bucket(late)].fetch_add(1, Ordering::Relaxed);
        let us = elapsed.as_micros() as u64 + 1;
        let previous = self.last_us.fetch_max(us, Ordering::Relaxed);
        if previous == 0 || us.saturating_sub(previous) > 1_500 {
            self.groups.fetch_add(1, Ordering::Relaxed);
        }
        if late > Duration::from_millis(5) {
            self.late.fetch_add(1, Ordering::Relaxed);
        }
        self.writes.fetch_add(1, Ordering::Relaxed);
    }

    fn summary(&self, block_bytes: usize, delivered: u64) -> Result<Value> {
        let mut active = 0;
        let mut peak = 0;
        let mut recorded = 0;
        for ms in &self.starts {
            let count = ms.load(Ordering::Relaxed);
            active += usize::from(count > 0);
            peak = peak.max(count);
            recorded += u64::from(count);
        }
        let writes = self.writes.load(Ordering::Relaxed);
        ensure!(
            recorded == writes
                && writes * block_bytes as u64 == delivered
                && self.received.load(Ordering::Relaxed) == delivered,
            "incomplete paced transfer accounting"
        );
        let percentiles = |bins| [50, 95, 99].map(|q| percentile_us(bins, q));
        Ok(json!({"active_ms":active,"peak_writes_per_ms":peak,
            "reads":self.reads.load(Ordering::Relaxed),
            "lateness_us_lower":percentiles(&self.late_us),
            "write_us_lower":percentiles(&self.write_us)}))
    }

    fn report(&self, route: LoadRoute, cycle: usize, start: Instant, short_flows: usize) {
        println!(
            "pacing {}",
            json!({"carrier":route.label(), "cycle":cycle, "seconds":start.elapsed().as_secs_f64(),
                "writes":self.writes.load(Ordering::Relaxed), "groups":self.groups.load(Ordering::Relaxed),
                "over_5ms":self.late.load(Ordering::Relaxed), "short_flows":short_flows,
                "received_bytes":self.received.load(Ordering::Relaxed)})
        );
    }
}

#[derive(Clone, Copy)]
enum Schedule {
    Natural,
    Fixed,
    Staggered,
    Split,
    Clusters,
}

impl Schedule {
    // Compare equal *offered* rates. The natural soak still uses independent
    // 100 ms timers. A fixed run never extends its end to replace missed data.
    fn ticks(
        self,
        start: Instant,
        index: usize,
        count: usize,
        bytes: usize,
        download: bool,
    ) -> tokio::time::Interval {
        if matches!(self, Self::Natural) {
            let mut ticks = interval(Duration::from_millis(100));
            ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
            return ticks;
        }
        let period = Duration::from_millis(100) * bytes as u32 / (64 * 1024);
        let phase = match self {
            Self::Staggered => period * index as u32 / count as u32,
            // A paired offset hides the cost of waking twice. Give each
            // direction its own deadline at the same offered byte rate.
            Self::Split => period * (2 * index as u32 + u32::from(download)) / (2 * count as u32),
            // Four uneven groups, fixed across programs and repetitions.
            Self::Clusters => period * [0, 0, 1, 3, 0, 7, 1, 0][index % 8] / 8,
            _ => Duration::ZERO,
        };
        tokio::time::interval_at((start + phase).into(), period)
    }
}

#[tokio::test]
async fn fixed_reference_preserves_original_deadlines_and_rate() {
    // Poll late deliberately. No actual sleeps or host timing thresholds.
    let start = Instant::now() - Duration::from_secs(1);
    for kib in [4, 16, 64, 128] {
        let period = Duration::from_micros(100_000 * kib as u64 / 64);
        let mut aligned = Schedule::Fixed.ticks(start, 8, 16, kib * 1024, false);
        let mut staggered = Schedule::Staggered.ticks(start, 8, 16, kib * 1024, true);
        let mut clustered = Schedule::Clusters.ticks(start, 5, 16, kib * 1024, true);
        let mut upload = Schedule::Split.ticks(start, 8, 16, kib * 1024, false);
        let mut download = Schedule::Split.ticks(start, 8, 16, kib * 1024, true);
        for n in 0..3 {
            let deadline = start + period * n;
            assert_eq!(clustered.tick().await.into_std(), deadline + period * 7 / 8);
            assert_eq!(aligned.tick().await.into_std(), deadline);
            assert_eq!(staggered.tick().await.into_std(), deadline + period / 2);
            assert_eq!(upload.tick().await.into_std(), deadline + period / 2);
            assert_eq!(
                download.tick().await.into_std(),
                deadline + period * 17 / 32
            );
        }
    }
}

async fn paced_transfer(
    stream: TcpStream,
    end: Deadline,
    (send_byte, receive_byte): (u8, u8),
    block_bytes: usize,
    start: Instant,
    pacing: &Pacing,
    mut ticks: tokio::time::Interval,
) -> Result<(u64, u64)> {
    let (mut reader, mut writer) = stream.into_split();
    let send = async {
        let bytes = vec![send_byte; block_bytes];
        let mut sent = 0;
        while Deadline::now() < end {
            let due = ticks.tick().await;
            let now = Deadline::now();
            if now >= end {
                break;
            }
            // Derive the time slot and the deadline check from the same
            // clock reading, including writes very close to the end.
            pacing.observe(
                now.into_std().saturating_duration_since(start),
                now.saturating_duration_since(due),
            );
            writer.write_all(&bytes).await?;
            pacing.write_us[bucket(now.elapsed())].fetch_add(1, Ordering::Relaxed);
            sent += bytes.len() as u64;
        }
        writer.shutdown().await?;
        Ok::<_, anyhow::Error>(sent)
    };
    let receive = async {
        let mut bytes = [0; 64 * 1024];
        let mut received = 0;
        loop {
            let count = reader.read(&mut bytes).await?;
            if count == 0 {
                break;
            }
            ensure!(
                bytes[..count].iter().all(|byte| *byte == receive_byte),
                "long-flow payload corruption"
            );
            pacing.received.fetch_add(count as u64, Ordering::Relaxed);
            pacing.reads.fetch_add(1, Ordering::Relaxed);
            received += count as u64;
        }
        Ok::<_, anyhow::Error>(received)
    };
    Ok(tokio::try_join!(send, receive)?)
}

async fn cancelled_local_flow(proxy: SocketAddr) -> Result<()> {
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let (mut local, status) = socks_connect(proxy, target.local_addr()?).await?;
    ensure!(status == 0, "cancellation setup rejected");
    let (mut peer, _) = target.accept().await?;
    local.write_all(b"cancel").await?;
    let mut bytes = [0; 6];
    peer.read_exact(&mut bytes).await?;
    drop(local);
    let mut rest = Vec::new();
    timeout(Duration::from_secs(3), peer.read_to_end(&mut rest))
        .await
        .context("local cancellation did not reach target")??;
    Ok(())
}

async fn exercise(
    route: LoadRoute,
    seconds: u64,
    cycles: usize,
    concurrency: usize,
    block_bytes: usize,
    resources: bool,
    schedule: Schedule,
) -> Result<()> {
    // Keep room for short flows while all sustained H3 connections are active.
    let h3 = route.uses_h3();
    let fixture = Fixture::for_transport(h3, concurrency.max(16) * 2)?;
    let ObservedPair {
        server,
        mut client,
        socks: proxy,
        metrics: address,
        ..
    } = start_observed_pair(&fixture, route, route == LoadRoute::Auto).await?;
    let target = Arc::new(TcpListener::bind("127.0.0.1:0").await?);
    let started = Instant::now();
    snapshot(
        route,
        "baseline",
        started,
        &server,
        Some(&client),
        address,
        resources,
    )
    .await?;
    let mut clean_flows = 0;
    for cycle in 0..cycles {
        let setup_started = Instant::now();
        let mut pairs = Vec::with_capacity(concurrency);
        for _ in 0..concurrency {
            // Pair all peers before starting the common payload window or churn.
            let (local, status) = socks_connect(proxy, target.local_addr()?).await?;
            ensure!(status == 0, "long-flow setup rejected");
            let (origin, _) = target.accept().await?;
            pairs.push((local, origin));
        }
        let setup_seconds = setup_started.elapsed().as_secs_f64();
        let mut long = tokio::task::JoinSet::new();
        let pacing = Arc::new(Pacing {
            starts: (0..seconds * 1000).map(|_| AtomicU32::new(0)).collect(),
            ..Default::default()
        });
        // The historical CPU interval includes setup, cancellation and
        // recovery. Keep that series and measure the transfer separately.
        let ids = [client.child.id(), server.child.id(), std::process::id()];
        let cpu_before = resources.then(|| process_clocks(ids)).transpose()?;
        let load_started = Instant::now();
        let end = Deadline::from_std(load_started) + Duration::from_secs(seconds);
        for (i, (local, origin)) in pairs.into_iter().enumerate() {
            let pacing = Arc::clone(&pacing);
            long.spawn(async move {
                let ticks =
                    |download| schedule.ticks(load_started, i, concurrency, block_bytes, download);
                let (local, origin) = tokio::try_join!(
                    paced_transfer(
                        local,
                        end,
                        (0x35, 0x6a),
                        block_bytes,
                        load_started,
                        &pacing,
                        ticks(false)
                    ),
                    paced_transfer(
                        origin,
                        end,
                        (0x6a, 0x35),
                        block_bytes,
                        load_started,
                        &pacing,
                        ticks(true)
                    )
                )?;
                ensure!(
                    local.0 == origin.1 && local.1 == origin.0,
                    "long-flow byte counts differ"
                );
                Ok::<_, anyhow::Error>(local.0 + local.1)
            });
        }
        let mut churn = interval(Duration::from_secs(1));
        churn.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut samples = interval(Duration::from_secs(30));
        samples.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut short_flows = 0;
        let mut long_bytes = 0;
        loop {
            tokio::select! {
                _ = sleep_until(end) => break,
                joined = long.join_next(), if !long.is_empty() => {
                    long_bytes += joined.context("missing long-flow result")???;
                    ensure!(Deadline::now() >= end, "long flow ended before its scheduled finish");
                }
                _ = churn.tick() => {
                    // The last interval tick can be ready together with the
                    // stop timer. Never add four requests after the window.
                    if Deadline::now() >= end {
                        break;
                    }
                    checked_stage(
                        flow_batch(proxy, &target, 4, 16 * 1024).await,
                        address,
                        &format!("{} short-flow churn, cycle {cycle}, completed {short_flows}, elapsed {:.3}s", route.label(), load_started.elapsed().as_secs_f64()),
                    ).await?;
                    short_flows += 4;
                }
                _ = samples.tick() => {
                    if Deadline::now() >= end {
                        break;
                    }
                    pacing.report(route, cycle, load_started, short_flows);
                    snapshot(route, &format!("load-{cycle}"), started, &server, Some(&client), address, resources).await?;
                }
            }
        }
        timeout(Duration::from_secs(15), async {
            while let Some(result) = long.join_next().await {
                long_bytes += result??;
            }
            Ok::<_, anyhow::Error>(())
        })
        .await
        .context("long-flow completion timed out")??;
        let transfer_seconds = load_started.elapsed().as_secs_f64();
        let transfer_cpu_ms = if let Some(before) = cpu_before {
            let after = process_clocks(ids)?;
            Some([0, 1, 2].map(|i| after[i].elapsed_ms(before[i])))
        } else {
            None
        };
        pacing.report(route, cycle, load_started, short_flows);
        let timing = pacing.summary(block_bytes, long_bytes)?;
        cancelled_local_flow(proxy).await?;
        interrupt_flows(proxy, 4).await?;
        flow_batch(proxy, &target, 8, 64 * 1024).await?;
        clean_flows += concurrency + short_flows + 8;
        wait_for_drained(address, h3).await?;
        snapshot(
            route,
            &format!("drained-{cycle}"),
            started,
            &server,
            Some(&client),
            address,
            resources,
        )
        .await?;
        println!(
            "soak {}",
            json!({"carrier":route.label(), "cycle":cycle, "load_seconds":seconds, "setup_seconds":setup_seconds, "transfer_seconds":transfer_seconds, "transfer_cpu_ms":transfer_cpu_ms, "concurrency":concurrency, "block_bytes":block_bytes, "long_bytes":long_bytes, "short_flows":short_flows, "timing":timing, "recovery":"passed"})
        );
        if resources {
            sleep(Duration::from_secs(15)).await;
            snapshot(
                route,
                &format!("idle-{cycle}"),
                started,
                &server,
                Some(&client),
                address,
                true,
            )
            .await?;
        }
    }
    let target_at_exit = TcpListener::bind("127.0.0.1:0").await?;
    let (mut held, status) = socks_connect(proxy, target_at_exit.local_addr()?).await?;
    ensure!(status == 0, "client-exit setup rejected");
    let (mut peer, _) = target_at_exit.accept().await?;
    held.write_all(b"active").await?;
    let mut bytes = [0; 6];
    peer.read_exact(&mut bytes).await?;
    snapshot(
        route,
        "before-client-stop",
        started,
        &server,
        Some(&client),
        address,
        resources,
    )
    .await?;
    if route == LoadRoute::Auto {
        client.stop("-TERM").await?;
        let report: Value =
            serde_json::from_slice(&std::fs::read(fixture.directory.path().join("stats.json"))?)?;
        let tcp = &report["tcp"];
        let total = metrics(address).await?["tcp_flows"]
            .as_u64()
            .context("missing server flow count")?;
        ensure!(
            tcp["open_failures"] == 0 && tcp["h2_admitted"] == 0 && tcp["h3_admitted"] == total,
            "healthy automatic path did not admit all TCP flows through H3"
        );
        // A client drop and four target drops per cycle can look orderly
        // on TCP. The last probe stays active through client shutdown.
        let fault_probes = cycles * 5 + 1;
        ensure!(
            total == (clean_flows + fault_probes) as u64 && tcp["flows_with_reply"] == clean_flows,
            "unexpected automatic probe or reply count"
        );
        check_tcp_outcomes(&report, clean_flows, fault_probes)?;
        println!(
            "soak {}",
            json!({"carrier":"auto","h3_admitted":total,
            "h2_admitted":tcp["h2_admitted"], "flows_with_reply":tcp["flows_with_reply"],
            "fault_probes":fault_probes,"relay_ends":tcp["relay_ends"]})
        );
    }
    drop(client);
    // Keep the same 15-second deadline, but continue as soon as cleanup
    // reaches the target. H2 need not wait for the QUIC idle timeout.
    let mut rest = Vec::new();
    timeout(Duration::from_secs(15), peer.read_to_end(&mut rest))
        .await
        .context("client exit did not release target")??;
    drop(held);
    wait_for_drained(address, true).await?;
    snapshot(
        route,
        "client-stopped",
        started,
        &server,
        None,
        address,
        resources,
    )
    .await?;
    let mut restarted = Cli::start(fixture.directory.path(), "client", "client.yaml")?;
    let proxy = restarted.ready(SOCKS_READY).await?;
    restarted.ready(HTTP_READY).await?;
    flow_batch(proxy, &target, 8, 64 * 1024).await?;
    wait_for_drained(address, h3).await?;
    snapshot(
        route,
        "restarted",
        started,
        &server,
        Some(&restarted),
        address,
        resources,
    )
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn active_carriers_outlive_idle_timeout_and_release_admission() -> Result<()> {
    timeout(Duration::from_secs(90), async {
        for route in [LoadRoute::H2, LoadRoute::H3] {
            // Preserve the former eight-flow aggregate rate (10 MiB/s) while
            // checking 32 sessions. Release measurements retain 64 KiB blocks.
            exercise(route, 12, 1, 32, 16 * 1024, false, Schedule::Natural).await?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("active-flow lifecycle test timed out")?
}

// Reserve time for setup, idle observations, recovery and shutdown. Check
// the bound before multiplying the caller's requested duration.
pub(super) fn load_budget(
    requested: Option<u64>,
    units: u64,
    reserve: u64,
) -> Result<(u64, Duration)> {
    let max = (VALIDATION_LIMIT.as_secs() - reserve) / units;
    let seconds = requested.unwrap_or(max);
    ensure!(
        (1..=max).contains(&seconds),
        "use 1 to {max} seconds per unit to fit all stages within one hour"
    );
    Ok((seconds, Duration::from_secs(seconds * units + reserve)))
}

fn soak_seconds() -> Result<Option<u64>> {
    Ok(std::env::var("MAVERICK_SOAK_SECONDS")
        .ok()
        .map(|value| value.parse::<u64>())
        .transpose()?)
}

fn soak_parameters(units: u64) -> Result<(u64, usize, Duration)> {
    ensure!(
        !cfg!(debug_assertions),
        "run long resource measurement with --release"
    );
    let (seconds, budget) = load_budget(soak_seconds()?, units, 240)?;
    let concurrency = std::env::var("MAVERICK_SOAK_CONCURRENCY")
        .ok()
        .map(|value| value.parse::<usize>())
        .transpose()?
        .unwrap_or(8);
    // Stay below the existing 256-flow/stream defaults, including short flows.
    ensure!(
        (1..=128).contains(&concurrency),
        "soak concurrency must be between 1 and 128"
    );
    Ok((seconds, concurrency, budget))
}

async fn paced_reference(route: LoadRoute) -> Result<()> {
    let study = std::env::var_os("MAVERICK_H2_PACED_STUDY");
    // A local format check runs a single full-sized H2 window. It cannot
    // enter the Linux measurement script or the ordinary reference path.
    let smoke = cfg!(target_os = "macos")
        && route == LoadRoute::H2
        && study.as_deref() == Some(std::ffi::OsStr::new("smoke"))
        && std::env::var_os("MAVERICK_H2_SMOKE").is_some_and(|v| v == "1");
    ensure!(smoke || !cfg!(debug_assertions), "use --release");
    // H2 and H3 for both programs in each order. Keep the original
    // 30-second sample and 45 seconds for setup and cleanup by default.
    let requested = soak_seconds()?.unwrap_or(30);
    ensure!(requested >= 30, "paced samples require at least 30 seconds");
    let (seconds, budget) = load_budget(Some(requested), 8, 8 * 45)?;
    let shape = std::env::var("MAVERICK_PACED_SHAPE").unwrap_or_else(|_| "natural".into());
    let schedule = match shape.as_str() {
        "natural" => Schedule::Natural,
        "fixed" => Schedule::Fixed,
        "staggered" => Schedule::Staggered,
        "split" => Schedule::Split,
        "clusters" => Schedule::Clusters,
        _ => bail!("expected natural, fixed, staggered, split or clusters pacing"),
    };
    let kib = std::env::var("MAVERICK_PACED_KIB")
        .unwrap_or_else(|_| "64".into())
        .parse::<usize>()?;
    ensure!(
        matches!(kib, 4 | 16 | 64 | 128) && (kib == 64 || shape != "natural"),
        "unsupported reference write size"
    );
    println!(
        "paced_reference {}",
        json!({"shape":shape, "kib":kib,"planned_mib":20*seconds})
    );
    // Only this ignored manual test can enable per-request observations.
    if let Some(flag) = study {
        ensure!(
            (smoke || (flag == "1" && cfg!(target_os = "linux")))
                && route == LoadRoute::H2
                && seconds == 30
                && kib == 64
                && !matches!(schedule, Schedule::Natural)
                && std::env::var_os("MAVERICK_CANDIDATE_CLI")
                    .is_some_and(|exe| Path::new(&exe).is_absolute()),
            "expected the fixed-size H2 study with an explicit CLI"
        );
        return timeout(budget / 8, h2_paced::run(schedule))
            .await
            .context("paced H2 study timed out")?;
    }
    timeout(
        budget / 8,
        exercise(route, seconds, 1, 16, kib * 1024, true, schedule),
    )
    .await
    .context("paced comparison timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "paced H2 CPU comparison at the same fixed load as priority_load"]
async fn paced_h2_reference() -> Result<()> {
    paced_reference(LoadRoute::H2).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "paced H3 CPU comparison at the same fixed load as priority_load"]
async fn paced_h3_reference() -> Result<()> {
    paced_reference(LoadRoute::H3).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "part of scripts/check.sh load, requires release mode, ps and lsof"]
async fn priority_load() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "use --release");
    timeout(Duration::from_secs(1_860), async {
        for (route, seconds) in [
            (LoadRoute::H3, 720),
            (LoadRoute::Auto, 600),
            (LoadRoute::H2, 360),
        ] {
            exercise(route, seconds, 1, 16, 64 * 1024, true, Schedule::Natural).await?;
            println!("load_complete {}", route.label());
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("sustained load exceeded its allowance")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "manual release-mode automatic path endurance test with ps and lsof"]
async fn long_running_automatic() -> Result<()> {
    let (seconds, concurrency, budget) = soak_parameters(1)?;
    timeout(
        budget,
        exercise(
            LoadRoute::Auto,
            seconds,
            1,
            concurrency,
            64 * 1024,
            true,
            Schedule::Natural,
        ),
    )
    .await
    .context("automatic path endurance test timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "manual release-mode long run; requires ps and lsof"]
async fn long_running_carrier_resources() -> Result<()> {
    // Three H2 thirds and three H3 phases share a single deadline.
    let (seconds, concurrency, budget) = soak_parameters(4)?;
    timeout(budget, async {
        exercise(
            LoadRoute::H3,
            seconds,
            3,
            concurrency,
            64 * 1024,
            true,
            Schedule::Natural,
        )
        .await?;
        exercise(
            LoadRoute::H2,
            (seconds / 3).max(1),
            3,
            concurrency,
            64 * 1024,
            true,
            Schedule::Natural,
        )
        .await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("long resource measurement timed out")?
}

#[test]
fn pacing_counts_groups_and_late_ticks_without_rewinding() {
    let pacing = Pacing::default();
    for (us, late_ms) in [(0, 0), (1_500, 5), (1_200, 6), (3_000, 0), (4_501, 9)] {
        pacing.observe(Duration::from_micros(us), Duration::from_millis(late_ms));
    }
    assert_eq!(pacing.writes.load(Ordering::Relaxed), 5);
    assert_eq!(pacing.groups.load(Ordering::Relaxed), 2);
    assert_eq!(pacing.late.load(Ordering::Relaxed), 2);
}

#[test]
fn timing_separates_bursts_from_total_volume() -> Result<()> {
    let p = Pacing {
        starts: (0..5).map(|_| AtomicU32::new(0)).collect(),
        ..Default::default()
    };
    assert_eq!(percentile_us(&p.late_us, 95), None);
    for (start, late) in [(0, 0), (390, 3), (780, 5), (1_170, 10), (3_100, 10_000)] {
        p.observe(Duration::from_micros(start), Duration::from_micros(late));
    }
    assert!(p.summary(4096, 20480).is_err());
    p.received.store(20480, Ordering::Relaxed);
    let row = p.summary(4096, 20480)?;
    assert_eq!(row["active_ms"], 3);
    assert_eq!(row["peak_writes_per_ms"], 3);
    assert_eq!(row["lateness_us_lower"], json!([4, 8192, 8192]));
    assert!(p.summary(4096, 20479).is_err());
    Ok(())
}

#[test]
fn load_budget_caps_the_entire_run_before_startup() -> Result<()> {
    for (units, reserve, maximum) in [(1, 240, 3360), (4, 240, 840), (3, 60, 1180), (8, 360, 405)] {
        assert_eq!(
            load_budget(None, units, reserve)?,
            (maximum, VALIDATION_LIMIT)
        );
        assert_eq!(
            load_budget(Some(maximum), units, reserve)?.1,
            VALIDATION_LIMIT
        );
        for invalid in [0, maximum + 1, u64::MAX] {
            assert!(load_budget(Some(invalid), units, reserve).is_err());
        }
    }
    assert_eq!(load_budget(Some(5), 3, 60)?.1.as_secs(), 75);
    Ok(())
}

#[test]
fn reads_cpu_time_in_macos_and_linux_formats() -> Result<()> {
    assert_eq!(cpu_seconds("0:01.25")?, 1.25);
    assert_eq!(cpu_seconds("00:02:03")?, 123.0);
    Ok(())
}
