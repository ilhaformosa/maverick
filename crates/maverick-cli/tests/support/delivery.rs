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

/// All successful handoff counters include exactly one verified post-load
/// exchange. The raw snapshots retain it. No loss counter is subtracted.
pub(super) fn account(sample: &Value, stats: &Value, quic: &Value) -> Result<Value> {
    let rows = sample["samples"]
        .as_array()
        .context("missing pressure samples")?;
    let sum = |key: &str| -> Result<u64> {
        rows.iter()
            .map(|row| {
                row["udp"][key]
                    .as_u64()
                    .with_context(|| format!("missing UDP field {key}"))
            })
            .sum()
    };
    let pressure = |values: &Value, key: &str| {
        values[key]
            .as_u64()
            .and_then(|v| v.checked_sub(1))
            .with_context(|| format!("missing post-load handoff {key}"))
    };
    let udp = &stats["udp"];
    let client = &stats["h3_datagrams"];
    let steps = [
        ("sent", sum("sent_in_window")?),
        ("local_received", pressure(udp, "received")?),
        ("local_queued", pressure(udp, "queued")?),
        ("client_sent", pressure(client, "datagrams_sent")?),
        (
            "server_received",
            pressure(quic, "h3_finished_datagrams_received")?,
        ),
        ("server_to_target", pressure(quic, "h3_to_target")?),
        ("at_target", sum("at_target")?),
        ("target_sent", sum("target_sent")?),
        ("server_from_target", pressure(quic, "h3_from_target")?),
        ("server_sent", pressure(quic, "h3_finished_datagrams_sent")?),
        ("client_received", pressure(client, "datagrams_received")?),
        ("client_replies", pressure(udp, "target_replies")?),
        ("local_delivered", pressure(udp, "delivered_to_socket")?),
        ("at_app", sum("replies")?),
    ];
    let mut out = boundaries(&steps);
    out["late"] = json!({
        "from_send":sum("over_100ms")?,"from_plan":sum("scheduled_over_100ms")?,
        "plan_only":sum("plan_only")?, "sender_over_100ms":sum("sender_over_100ms")?,
        "upload":sum("late_upload")?, "echo":sum("late_echo")?,
        "download":sum("late_download")?, "combined":sum("late_combined")?,
    });
    out["transport"] = json!({"client_loss":client["datagrams_lost"],"server_loss":quic["h3_finished_datagrams_lost"],
        "client_queue_full":udp["queue_full"],"server_queue_full":quic["h3_packet_queue_drops"]});
    Ok(out)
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
    for &(_, done) in times {
        longest = longest.max(done.saturating_duration_since(previous));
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
        "longest_completion_gap_us":longest.as_micros(),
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
fn replay(local: u64, target: u64, replies: u64, queued: u64) -> Result<Value> {
    let events = json!({"samples":[{"udp":{"sent_in_window":16000,"at_target":target,
        "target_sent":target,"replies":replies,"over_100ms":0,"scheduled_over_100ms":0,
        "plan_only":0,"sender_over_100ms":0,"late_upload":0,"late_echo":0,
        "late_download":0,"late_combined":0}}]});
    let client = json!({"udp":{"received":local+1,"queued":queued+1,
        "target_replies":replies+1,"delivered_to_socket":replies+1,"queue_full":local-queued},
        "h3_datagrams":{"datagrams_sent":queued+1,"datagrams_received":replies+1,"datagrams_lost":queued-target}});
    let server = json!({"h3_finished_datagrams_received":target+1,"h3_to_target":target+1,
        "h3_from_target":target+1,"h3_finished_datagrams_sent":target+1,
        "h3_finished_datagrams_lost":target-replies,"h3_packet_queue_drops":0});
    account(&events, &client, &server)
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
