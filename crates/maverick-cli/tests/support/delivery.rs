//! Endpoints count unique payloads, peers count socket and QUIC handoffs.
//! Differences locate a boundary, not the cause or a particular packet.
use super::*;
use serde_json::Value;

#[derive(Default)]
pub(super) struct Host {
    denied: Option<u64>,
    receive_full: Option<u64>,
    send_full: Option<u64>,
}

impl Host {
    pub(super) fn sample() -> Self {
        #[cfg(target_os = "macos")]
        {
            let read = |args: &[&str]| {
                let out = Command::new("netstat")
                    .env("LC_ALL", "C")
                    .args(args)
                    .output()
                    .ok()?;
                out.status
                    .success()
                    .then(|| String::from_utf8(out.stdout).ok())
                    .flatten()
            };
            let memory = read(&["-m"]);
            let udp = read(&["-s", "-p", "udp"]);
            Self::darwin(
                memory.as_deref().unwrap_or(""),
                udp.as_deref().unwrap_or(""),
            )
        }
        #[cfg(target_os = "linux")]
        {
            Self::linux(&std::fs::read_to_string("/proc/net/snmp").unwrap_or_default())
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        Self::default()
    }

    #[cfg(any(target_os = "macos", test))]
    fn darwin(memory: &str, udp: &str) -> Self {
        fn count(text: &str, suffix: &str) -> Option<u64> {
            text.lines()
                .find(|line| line.trim_end().ends_with(suffix))?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        }
        Self {
            denied: count(memory, " for memory denied"),
            receive_full: count(udp, " dropped due to full socket buffers"),
            send_full: None,
        }
    }

    #[cfg(any(target_os = "linux", test))]
    fn linux(text: &str) -> Self {
        let mut lines = text.lines().filter_map(|line| line.strip_prefix("Udp:"));
        let keys = lines.next().unwrap_or_default();
        let values = lines.next().unwrap_or_default();
        let field = |name| {
            keys.split_whitespace()
                .zip(values.split_whitespace())
                .find_map(|(key, value)| (key == name).then(|| value.parse::<u64>().ok()).flatten())
        };
        Self {
            denied: field("MemErrors"),
            receive_full: field("RcvbufErrors"),
            send_full: field("SndbufErrors"),
        }
    }

    pub(super) fn delta(self, after: Self) -> Value {
        let change = |old: Option<u64>, new: Option<u64>| new?.checked_sub(old?);
        json!({"memory_denied":change(self.denied,after.denied),
               "receive_full":change(self.receive_full,after.receive_full),
               "send_full":change(self.send_full,after.send_full)})
    }
}

/// Each report includes exactly one verified UDP recovery exchange. Subtract
/// those only from successful handoffs. Server counters span every connection
/// and cannot be assigned to individual clients.
fn account(rows: &[Value], reports: &[Value], quic: Option<&Value>) -> Result<Value> {
    account_with_probes(rows, reports, quic, 1)
}

// Every excluded message must already have a verified round trip. Keep
// failures in their original counters, even on a shared connection.
pub(super) fn account_with_probes(
    rows: &[Value],
    reports: &[Value],
    quic: Option<&Value>,
    probes_per_client: u64,
) -> Result<Value> {
    ensure!(!rows.is_empty() && !reports.is_empty());
    let required = |object: &Value, key: &str| {
        object[key]
            .as_u64()
            .with_context(|| format!("missing UDP field {key}"))
    };
    let sum =
        |key: &str| -> Result<u64> { rows.iter().map(|row| required(&row["udp"], key)).sum() };
    let pressure = |v: u64, recovery: u64, key: &str| {
        v.checked_sub(recovery)
            .with_context(|| format!("missing verified handoff {key}"))
    };
    let clients = |group: &str, key: &str, recovery: u64| -> Result<u64> {
        reports
            .iter()
            .map(|report| pressure(required(&report[group], key)?, recovery, key))
            .sum()
    };
    let mut steps = vec![
        ("sent", sum("sent_in_window")?),
        (
            "local_received",
            clients("udp", "received", probes_per_client)?,
        ),
        ("local_queued", clients("udp", "queued", probes_per_client)?),
        (
            "client_sent",
            clients("h3_datagrams", "datagrams_sent", probes_per_client)?,
        ),
    ];
    let server = |data: &Value, key: &str| {
        pressure(
            required(data, key)?,
            reports.len() as u64 * probes_per_client,
            key,
        )
    };
    if let Some(q) = quic {
        steps.push((
            "server_received",
            server(q, "h3_finished_datagrams_received")?,
        ));
        steps.push(("server_to_target", server(q, "h3_to_target")?));
    }
    steps.push(("at_target", sum("at_target")?));
    steps.push(("target_sent", sum("target_sent")?));
    if let Some(q) = quic {
        steps.push(("server_from_target", server(q, "h3_from_target")?));
        steps.push(("server_sent", server(q, "h3_finished_datagrams_sent")?));
    }
    steps.extend([
        (
            "client_received",
            clients("h3_datagrams", "datagrams_received", probes_per_client)?,
        ),
        (
            "client_replies",
            clients("udp", "target_replies", probes_per_client)?,
        ),
        (
            "local_delivered",
            clients("udp", "delivered_to_socket", probes_per_client)?,
        ),
        ("at_app", sum("replies")?),
    ]);
    let mut out = boundaries(&steps);
    out["recovery_replies"] = json!(reports.len());
    out["late"] = json!({
        "from_send":sum("over_100ms")?,"from_plan":sum("scheduled_over_100ms")?,
        "plan_only":sum("plan_only")?, "sender_over_100ms":sum("sender_over_100ms")?,
        "upload":sum("late_upload")?, "echo":sum("late_echo")?,
        "download":sum("late_download")?, "combined":sum("late_combined")?,
    });
    out["transport"] = json!({"client_loss":clients("h3_datagrams","datagrams_lost",0)?,
        "client_queue_full":clients("udp","queue_full",0)?});
    if let Some(q) = quic {
        out["transport"]["server_loss"] = json!(required(q, "h3_finished_datagrams_lost")?);
        out["transport"]["server_queue_full"] = json!(required(q, "h3_packet_queue_drops")?);
    }
    Ok(out)
}

// Warm-up and pressure streams use every target. The idle and loaded
// short series can use different pools in the manual comparison.
pub(super) fn annotate(
    sample: &mut Value,
    reports: &[Value],
    ended: &Value,
    plan: Plan,
    count: usize,
) -> Result<()> {
    let rows = sample["samples"]
        .as_array()
        .context("missing pressure samples")?;
    ensure!(rows.len() == count && reports.len() == if plan.shared { 1 } else { count });
    let all = account(rows, reports, Some(ended))?;
    sample["delivery"] = all;

    for (i, report) in reports.iter().enumerate() {
        let targets = if plan.shared { count } else { 1 };
        let idle = if i == plan.idle { 32 } else { 0 };
        let loaded = if plan.short == Some(i) { 32 } else { 0 };
        let tcp = 2 * targets + idle + loaded + 1;
        let udp = targets + 1;
        let pool = &report["h3_pool"];
        ensure!(
            report["h3_datagrams"]["finished_traffic"] == true
                && report["udp"]["h3_native_admitted"] == udp
                && report["tcp"]["h3_admitted"] == tcp
                && report["tcp"]["open_failures"] == 0,
            "incomplete transport evidence or failed setup for client {i}, expected {tcp} TCP and {udp} UDP admissions"
        );
        soak::check_relay_ends(report, tcp).with_context(|| format!("pressure client {i}"))?;
        // Require one original connection, including the fresh TCP and
        // UDP replies. A successful reconnect would not establish reuse.
        ensure!(
            pool["connections_created"] == 1 && pool["streams_reused"] == tcp + udp - 1,
            "unexpected H3 reuse for client {i}, expected {} reuses",
            tcp + udp - 1
        );
        let entry = if plan.shared {
            &mut *sample
        } else {
            let row = &mut sample["samples"][i];
            let measured = account(
                std::slice::from_ref(row),
                std::slice::from_ref(report),
                None,
            )?;
            row["delivery"] = measured;
            let raw = &report["udp"];
            row["client"] = json!({"index":i, "received":raw["received"], "queued":raw["queued"],
                "queue_full":raw["queue_full"],"ingress_queue_full":raw["ingress_queue_full"],
                "ingress_bytes_full":raw["ingress_bytes_full"],"ingress_slots_full":raw["ingress_slots_full"],
                "session_queue_full":raw["session_queue_full"],"target_replies":raw["target_replies"],
                "delivered":raw["delivered_to_socket"], "quic":report["h3_datagrams"]});
            row
        };
        let local = &report["local"];
        entry["local_errors"] = json!({"udp_invalid":local["udp_invalid"],
            "udp_receive_errors":local["udp_receive_errors"],"udp_send_errors":local["udp_send_errors"]});
        entry["pool"] = pool.clone();
    }
    Ok(())
}

fn boundaries(steps: &[(&str, u64)]) -> Value {
    let mut totals = json!({});
    let mut gaps = json!({});
    for &(name, count) in steps {
        totals[name] = count.into();
    }
    for pair in steps.windows(2) {
        let (name, a) = pair[0];
        let (next, b) = pair[1];
        if a != b {
            gaps[format!("{name}_to_{next}")] = json!(i128::from(a) - i128::from(b));
        }
    }
    json!({"counts":totals,"differences":gaps,"ordered":steps.windows(2).all(|p|p[0].1>=p[1].1)})
}

pub(super) fn progress(times: &[(Instant, Instant)], start: Instant, end: Instant) -> Value {
    let mut completions = [0usize; 14];
    let due = start + Duration::from_millis(150);
    let mut previous = due;
    let mut longest = Duration::ZERO;
    let mut interval = None;
    for &(_, done) in times {
        let gap = done.saturating_duration_since(previous);
        if gap > longest {
            longest = gap;
            interval =
                Some([previous, done].map(|t| t.saturating_duration_since(start).as_micros()));
        }
        previous = done;
        if (start..end).contains(&done) {
            let index = (done.duration_since(start).as_millis() / 100) as usize;
            if let Some(n) = completions.get_mut(index) {
                *n += 1;
            }
        }
    }
    json!({"completed_per_100ms":completions,"completed":times.len(),
        "first_start_lag_us":times.first().map(|(a,_)|a.saturating_duration_since(due).as_micros()),
        "longest_completion_gap_us":longest.as_micros(),"longest_gap_interval_us":interval,
        "tail_after_load_us":previous.saturating_duration_since(end).as_micros()})
}

pub(super) async fn verify_recovery(socks: SocketAddr, tls: &Tls) -> Result<Value> {
    timeout(Duration::from_secs(8), async {
        let started = Instant::now();
        trial("h3", Some(socks), tls, 4096, 4096, 0)
            .await
            .context("TCP after pressure")?;
        let tcp = started.elapsed().as_micros();
        let start = Instant::now();
        let (_lease, app) = native_udp::socks_udp(socks).await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let data = b"after-pressure";
        let wire = native_udp::packet(target.local_addr()?, data);
        ensure!(app.send(&wire).await? == wire.len());
        let mut buf = [0; 128];
        let (n, peer) = target.recv_from(&mut buf).await?;
        ensure!(&buf[..n] == data, "invalid post-load UDP request");
        ensure!(target.send_to(data, peer).await? == data.len());
        let n = app.recv(&mut buf).await?;
        ensure!(buf[..n] == wire, "invalid post-load UDP reply");
        Ok(json!({"tcp_us":tcp,"udp_us":start.elapsed().as_micros(),"udp_replies":1}))
    })
    .await
    .context("post-load reply timed out")?
}

#[test]
fn pressure_counters_require_evidence() {
    let mac = Host::darwin("no counter", "  3 dropped due to full socket buffers");
    let after = Host::darwin(
        "0 requests for memory denied",
        "  5 dropped due to full socket buffers",
    );
    let delta = mac.delta(after);
    assert_eq!(delta["receive_full"], 2);
    assert!(delta["memory_denied"].is_null());
    let linux = |n| {
        Host::linux(&format!(
            "Udp: InErrors SndbufErrors RcvbufErrors MemErrors\nUdp: 3 5 {n} 0"
        ))
    };
    let delta = linux(8).delta(linux(3));
    assert!(delta["receive_full"].is_null());
    assert_eq!(delta["send_full"], 0);
    let inconsistent = boundaries(&[("ingress", 1), ("egress", 2)]);
    assert_eq!(inconsistent["ordered"], false);
    assert_eq!(inconsistent["differences"]["ingress_to_egress"], -1);
}

// Replay the observed handoff counts, including the extra successful
// recovery request in raw counters. Keep the two failure locations separate.
fn counters(
    sent: u64,
    local: u64,
    target: u64,
    replies: u64,
    queued: u64,
) -> (Value, Value, Value) {
    let events = json!({"udp":{"sent_in_window":sent,"at_target":target,
        "target_sent":target,"replies":replies,"over_100ms":0,"scheduled_over_100ms":0,
        "plan_only":0,"sender_over_100ms":0,"late_upload":0,"late_echo":0,
        "late_download":0,"late_combined":0}});
    let client = json!({"udp":{"received":local+1,"queued":queued+1,
        "target_replies":replies+1,"delivered_to_socket":replies+1,"queue_full":local-queued},
        "h3_datagrams":{"datagrams_sent":queued+1,"datagrams_received":replies+1,"datagrams_lost":queued-target}});
    let server = json!({"h3_finished_datagrams_received":target+1,"h3_to_target":target+1,
        "h3_from_target":target+1,"h3_finished_datagrams_sent":target+1,
        "h3_finished_datagrams_lost":target-replies,"h3_packet_queue_drops":0});
    (events, client, server)
}

fn replay(local: u64, target: u64, replies: u64, queued: u64) -> Result<Value> {
    let (events, client, server) = counters(16000, local, target, replies, queued);
    account(&[events], &[client], Some(&server))
}

#[test]
fn remove_only_verified_target_and_recovery_probes() -> Result<()> {
    // Two targets, each primed once and checked once, plus one fresh UDP
    // exchange. The fixture above already includes the fresh exchange.
    let (mut event, client, server) = counters(1004, 1004, 1002, 1000, 1003);
    for name in ["sent_in_window", "at_target", "target_sent", "replies"] {
        let slot = &mut event["udp"][name];
        *slot = json!(slot.as_u64().unwrap() - 4);
    }
    let all = account_with_probes(&[event], &[client], Some(&server), 5)?;
    ensure!(all["counts"]["sent"] == 1000 && all["counts"]["at_app"] == 996);
    ensure!(
        all["differences"]
            == json!({"local_received_to_local_queued": 1, "client_sent_to_server_received": 1,
               "server_sent_to_client_received": 2})
    );
    ensure!(all["transport"]["client_queue_full"] == 1);
    Ok(())
}

#[test]
fn independent_recovery_is_subtracted_once_per_connection() -> Result<()> {
    let (normal, complete, _) = counters(1000, 1000, 1000, 1000, 1000);
    let (loss, incomplete, _) = counters(1000, 999, 979, 979, 999);
    let peer = account(
        std::slice::from_ref(&loss),
        std::slice::from_ref(&incomplete),
        None,
    )?;
    ensure!(
        peer["differences"] == json!({"sent_to_local_received":1, "client_sent_to_at_target":20})
    );
    ensure!(peer["counts"].get("server_received").is_none());
    let rows = [normal.clone(), loss, normal.clone(), normal];
    let mut reports = [complete.clone(), incomplete, complete.clone(), complete];
    let mut server = json!({"h3_finished_datagrams_received":3983,"h3_to_target":3983,
        "h3_from_target":3983,"h3_finished_datagrams_sent":3983,
        "h3_finished_datagrams_lost":0,"h3_packet_queue_drops":4});
    let all = account(&rows, &reports, Some(&server))?;
    ensure!(all["counts"]["at_app"] == 3979 && all["counts"]["sent"] == 4000);
    ensure!(
        all["differences"]
            == json!({"sent_to_local_received":1, "client_sent_to_server_received":20})
    );
    ensure!(all["transport"]["client_loss"] == 20 && all["transport"]["server_queue_full"] == 4);
    let plan = Plan {
        short: Some(2),
        ..Plan::STANDARD
    };
    for (i, report) in reports.iter_mut().enumerate() {
        let tcp = if i == 0 || i == 2 { 35 } else { 3 };
        report["version"] = json!("1.12.0");
        report["tcp"] = json!({"h3_admitted":tcp,"open_failures":0,"active_relays":0,"idle_timeouts":0,"requests":tcp});
        report["udp"]["h3_native_admitted"] = json!(2);
        report["h3_datagrams"]["finished_traffic"] = json!(true);
        report["h3_pool"] = json!({"connections_created":1,"streams_reused":tcp+1});
    }
    let mut sample = json!({"samples":rows});
    annotate(&mut sample, &reports, &server, plan, 4)?;
    ensure!(sample["delivery"] == all);
    ensure!(sample["samples"][1]["delivery"] == peer);
    reports[2]["h3_pool"]["connections_created"] = json!(2);
    ensure!(annotate(&mut sample, &reports, &server, plan, 4).is_err());
    reports[2]["h3_pool"]["connections_created"] = json!(1);
    // A missing post-load handoff cannot be compensated by another client.
    reports[0]["udp"]["received"] = json!(0);
    ensure!(account(&rows, &reports, Some(&server)).is_err());
    reports[0]["udp"]["received"] = json!(1001);
    server["h3_to_target"] = json!(3);
    ensure!(account(&rows, &reports, Some(&server)).is_err());
    Ok(())
}

#[test]
fn unpaused_missing_input_is_distinct_from_queue_pressure() -> Result<()> {
    let observed = replay(15998, 15998, 15998, 15998)?;
    assert_eq!(observed["differences"], json!({"sent_to_local_received":2}));
    assert_eq!(observed["transport"]["client_loss"], 0);
    let queued = replay(16000, 15998, 15998, 15998)?;
    assert_eq!(
        queued["differences"],
        json!({"local_received_to_local_queued":2})
    );
    assert_eq!(queued["transport"]["client_queue_full"], 2);
    Ok(())
}

#[test]
fn paused_both_directions_match_separate_transport_counters() -> Result<()> {
    let observed = replay(16000, 15676, 15100, 16000)?;
    assert_eq!(
        observed["differences"],
        json!({"client_sent_to_server_received":324,"server_sent_to_client_received":576})
    );
    assert_eq!(
        observed["transport"],
        json!({"client_loss":324,"server_loss":576,"client_queue_full":0,"server_queue_full":0})
    );
    Ok(())
}
