// Decode one four-client loopback window. Event labels and driver text
// are temporary inputs. Only synthetic ordinals and counters leave here.
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

const QUEUE: u8 = 1;
const EMIT: u8 = 2;
const SINGLE: u8 = 3;
const BATCH: u8 = 4;
const READ: u8 = 5;
const TAKE: u8 = 6;
const QUIC: u8 = 8;

type Counts = BTreeMap<&'static str, u64>;
type Attempt = (&'static str, u32, u32, i64);

fn count(value: &Value) -> Result<u64> {
    value
        .as_u64()
        .filter(|&n| n <= u64::from(u32::MAX))
        .context("invalid fixture count")
}

fn missing(runs: &Value, delivered: u64) -> Result<BTreeSet<usize>> {
    let mut gaps = BTreeSet::new();
    if !runs.is_null() {
        let ranges = runs["ranges"].as_array().context("missing ranges")?;
        // The driver retains only the first eight runs. Never extrapolate.
        ensure!(
            ranges.len() <= 8 && runs["count"] == ranges.len(),
            "truncated ranges"
        );
        for range in ranges {
            let start = count(&range[0])?;
            let end = count(&range[1])?;
            ensure!(start <= end && end < 1000, "invalid gap");
            for n in start..=end {
                ensure!(gaps.insert(n as usize), "overlapping gaps");
            }
        }
    }
    ensure!(
        gaps.len() as u64 + delivered == 1000,
        "endpoint count mismatch"
    );
    Ok(gaps)
}

fn events(path: PathBuf) -> Result<impl Iterator<Item = (u8, u64, u32, u32)>> {
    let data = std::fs::read(path).ok().context("missing observation")?;
    ensure!(
        data.len() >= 32 && data.ends_with(b"INGRESS1"),
        "missing footer"
    );
    let n = data.len() / 16 - 1;
    let (words, _) = data.as_chunks::<8>();
    ensure!(
        data.len().is_multiple_of(16) && n <= 2_000_000 && u64::from_le_bytes(words[0]) == n as u64,
        "invalid record count"
    );
    Ok((0..n).map(move |i| {
        let (words, _) = data.as_chunks::<8>();
        let key = u64::from_le_bytes(words[1 + 2 * i]);
        let word = u64::from_le_bytes(words[2 + 2 * i]);
        (
            (word >> 56) as u8,
            key,
            (word >> 32) as u32 & 0xff_ffff,
            word as u32,
        )
    }))
}

#[derive(Default)]
struct Segment {
    members: u32,
    attempts: Vec<Attempt>,
    steps: Vec<(u32, u32)>,
    read_event: usize,
    processed_event: usize,
    ahead: u32,
}

#[derive(Default)]
struct Trace {
    // One FIFO per client. Keep generation rank among bulk and control
    // packets too. Exclude non-unique labels from all order comparisons.
    ranks: HashMap<u64, Option<(usize, u32, usize)>>,
    packets: HashMap<u64, Segment>,
    messages: HashMap<usize, u64>,
    sends: Counts,
}

impl Trace {
    fn sender(&mut self, root: &Path, client: usize, expected: u64) -> Result<()> {
        let mut queued = Vec::new();
        let (mut rank, mut sent, mut left, mut result) = (0, 0, 0, 0);
        for (kind, key, a, b) in events(root.join(format!("c{client}.bin")))? {
            match kind {
                QUEUE => {
                    ensure!(
                        key / 1000 == client as u64 && a as usize == queued.len() + 1 && a <= 1000,
                        "invalid queue order"
                    );
                    queued.push(key as usize);
                }
                EMIT => {
                    ensure!(sent == a && a <= b && b <= 1001, "invalid emission order");
                    rank += 1;
                    if self.ranks.insert(key, Some((client, rank, 0))).is_some() {
                        ensure!(
                            a == b && !self.packets.contains_key(&key),
                            "ambiguous segment"
                        );
                        self.ranks.insert(key, None);
                    }
                    if b > a {
                        self.packets.entry(key).or_default().members = b - a;
                        for index in a..b {
                            if let Some(&id) = queued.get(index as usize) {
                                ensure!(
                                    self.messages.insert(id, key).is_none(),
                                    "duplicate message"
                                );
                            }
                        }
                    }
                    sent = b;
                }
                SINGLE | BATCH => {
                    let (unit, size, pos) = if kind == BATCH {
                        let (size, pos) = ((a >> 8) & 255, a & 255);
                        ensure!((1..=32).contains(&size) && pos < size, "invalid batch size");
                        if pos == 0 {
                            ensure!(left == 0, "incomplete batch");
                            left = size;
                            result = b;
                            *self.sends.entry("batches").or_default() += 1;
                            *self.sends.entry("interrupts").or_default() += u64::from(a >> 16);
                            *self.sends.entry("requested").or_default() += u64::from(size);
                            *self.sends.entry("errors").or_default() += u64::from(b == u32::MAX);
                            *self.sends.entry("partial").or_default() +=
                                u64::from(b > 0 && b < size);
                            if b != u32::MAX {
                                *self.sends.entry("returned").or_default() += u64::from(b);
                            }
                        }
                        ensure!(left == size - pos && result == b, "invalid batch position");
                        left -= 1;
                        ("batch", size, pos)
                    } else {
                        ensure!(left == 0 && a > 0, "invalid single send");
                        *self.sends.entry("single").or_default() += 1;
                        *self.sends.entry("single_full").or_default() += u64::from(a == b);
                        ("bytes", a, 0)
                    };
                    ensure!(b == u32::MAX || b <= size, "invalid socket result");
                    if let Some(packet) = self.packets.get_mut(&key) {
                        ensure!(
                            matches!(self.ranks.get(&key), Some(Some((i, ..))) if *i == client),
                            "wrong sender"
                        );
                        let value = if b == u32::MAX { -1 } else { i64::from(b) };
                        packet.attempts.push((unit, size, pos, value));
                    }
                }
                _ => bail!("invalid sender record"),
            }
        }
        // The last, unnumbered datagram is a verified recovery exchange.
        ensure!(
            left == 0 && u64::from(sent) == expected && sent as usize == queued.len() + 1,
            "incomplete sender records"
        );
        Ok(())
    }

    fn receiver(&mut self, root: &Path, expected: u64) -> Result<()> {
        let mut furthest = [[0u32; 3]; 4];
        let mut received = 0u64;
        for (index, (kind, key, a, b)) in events(root.join("server.bin"))?.enumerate() {
            ensure!((READ..=QUIC).contains(&kind), "invalid server record");
            if kind == QUIC {
                received += u64::from(b);
            }
            let Some(Some((client, rank, input))) = self.ranks.get_mut(&key) else {
                continue;
            };
            if kind == READ {
                ensure!((1..=2).contains(&a), "unknown input");
                *input = a as usize;
            }
            if let Some(packet) = self.packets.get_mut(&key) {
                ensure!(
                    kind == READ + packet.steps.len() as u8,
                    "inconsistent receive order"
                );
                if kind == READ {
                    packet.read_event = index + 1;
                }
                if kind == TAKE {
                    ensure!(a as usize == *input, "input changed");
                }
                if kind == QUIC {
                    packet.processed_event = index + 1;
                    packet.ahead = furthest[*client][3 - *input].saturating_sub(*rank);
                }
                packet.steps.push((a, b));
            }
            if kind == QUIC && *input != 0 {
                let last = &mut furthest[*client][*input];
                *last = (*last).max(*rank);
            }
        }
        ensure!(received == expected + 4, "server counter mismatch");
        Ok(())
    }

    fn summarize(&self, lost: &[BTreeSet<usize>], summary: &mut Value) -> Result<()> {
        let mut first = Counts::new();
        let mut gaps = Counts::new();
        let mut examples = Vec::new();
        let mut start = Vec::new();
        for (client, absent) in lost.iter().enumerate() {
            for seq in 0..1000 {
                let id = client * 1000 + seq;
                let missing = absent.contains(&seq);
                let keep = missing && (seq < 10 || examples.len() < 4);
                let mut detail = Value::Null;
                let boundary = if let Some(key) = self.messages.get(&id) {
                    let packet = self.packets.get(key).context("unknown emission")?;
                    let full = packet
                        .attempts
                        .iter()
                        .filter(|&&(_, n, _, r)| i64::from(n) == r)
                        .count();
                    ensure!(
                        !packet.attempts.is_empty() && full <= 1,
                        "ambiguous socket result"
                    );
                    // A positive partial batch does not identify which members succeeded.
                    let partial = packet
                        .attempts
                        .iter()
                        .any(|&(unit, n, _, r)| unit == "batch" && r > 0 && r < i64::from(n));
                    let sent = match (partial, full) {
                        (true, _) => "partial_batch",
                        (_, 1) => "full",
                        _ => "not_full",
                    };
                    let input = match packet.steps.first() {
                        Some((1, _)) => "primary",
                        Some((2, _)) => "companion",
                        _ => "unread",
                    };
                    if seq < 10 {
                        // Synthetic number, client generation rank, socket, server
                        // read and processing event ranks, and cross-input lead.
                        // Zero means the corresponding step was not observed.
                        let (_, rank, source) = self.ranks[key].context("unmatched packet")?;
                        start.push([
                            id,
                            rank as usize,
                            source,
                            packet.read_event,
                            packet.processed_event,
                            packet.ahead as usize,
                        ]);
                        *first.entry(sent).or_default() += 1;
                        *first.entry(input).or_default() += 1;
                    }
                    if keep {
                        detail = json!({"send":sent, "members":packet.members, "attempts":packet.attempts});
                        if input != "unread" {
                            detail["input"] = json!(input);
                        }
                    }
                    ensure!(missing || full == 1 || partial, "unconfirmed send");
                    match packet.steps.as_slice() {
                        [] => "before_socket_read",
                        [_] => "before_take",
                        [_, _] => "before_route",
                        [_, _, (0, _)] => "before_quic",
                        [_, _, (1, _)] => "route_slots",
                        [_, _, (2, _)] => "route_bytes",
                        [_, _, (3, _)] => "route_closed",
                        [_, _, (0, _), (status, delta)] => {
                            let (result, advanced) = (*status >> 8, *status & 255);
                            ensure!(result <= 3, "invalid receive result");
                            if seq < 10 {
                                *first.entry("at_quic").or_default() += 1;
                                let max = first.entry("max_other_input_ahead").or_default();
                                *max = (*max).max(u64::from(packet.ahead));
                            }
                            if keep {
                                detail["other_input_ahead"] = json!(packet.ahead);
                                detail["packet_advance"] = json!(advanced);
                                detail["result"] = json!(result);
                                detail["datagrams"] = json!(delta);
                            }
                            if *delta == 0 {
                                "no_datagram_advance"
                            } else {
                                ensure!(
                                    *delta == packet.members && result == 0 && advanced != 0,
                                    "inconsistent QUIC admission"
                                );
                                "after_quic"
                            }
                        }
                        _ => bail!("invalid receive path"),
                    }
                } else {
                    if seq < 10 {
                        *first.entry("before_quic_queue").or_default() += 1;
                    }
                    "before_quic_queue"
                };
                if missing {
                    *gaps.entry(boundary).or_default() += 1;
                    if keep {
                        detail["client"] = json!(client);
                        detail["number"] = json!(seq);
                        detail["boundary"] = json!(boundary);
                        examples.push(detail);
                    }
                } else {
                    ensure!(boundary == "after_quic", "unconfirmed target receipt");
                }
            }
        }
        summary["client_sends"] = json!(self.sends);
        summary["first_ten"] = json!(first);
        summary["startup"] = json!(start);
        summary["gaps"] = json!(gaps);
        summary["examples"] = json!(examples);
        Ok(())
    }
}

fn report(root: &Path, observed: bool) -> Result<Value> {
    let log = std::fs::read_to_string(root.join("window.log"))
        .ok()
        .context("missing window")?;
    let mut windows = log
        .lines()
        .filter_map(|line| line.split_once("native_window "));
    let (_, line) = windows.next().context("missing window report")?;
    ensure!(windows.next().is_none(), "multiple windows");
    let sample: Value = serde_json::from_str(line)
        .ok()
        .context("invalid window report")?;
    let plan = &sample["workload"];
    let rows = sample["samples"].as_array().context("missing clients")?;
    let delivery = &sample["delivery"];
    let counts = &delivery["counts"];
    ensure!(
        sample["clients"] == 4
            && rows.len() == 4
            && plan["targets"] == 4
            && plan["stagger"].is_boolean()
            && matches!(sample["requested"].as_str(), Some("h3" | "auto"))
            && plan["direction"] == "duplex"
            && plan["burst"] == 10
            && plan["short_client"] == 0
            && plan["idle_client"] == 0
            && sample["workers"] == json!([null, null])
            && sample["server_pauses_us"] == json!([])
            && sample["short_progress"]["completed"] == 32
            && delivery["recovery_replies"] == 4
            && counts["sent"] == 4000,
        "unexpected workload"
    );
    let mut trace = Trace::default();
    let mut clients = Vec::new();
    let mut lost = Vec::new();
    let (mut targets, mut apps) = (0u64, 0u64);
    for (i, row) in rows.iter().enumerate() {
        let udp = &row["udp"];
        let client = &row["client"];
        ensure!(
            udp["sent_in_window"] == 1000
                && row["pool"]["connections_created"] == 1
                && row["recovery"]["udp_replies"] == 1
                && client["index"] == i,
            "incomplete client window"
        );
        let target = count(&udp["at_target"])?;
        let replies = count(&udp["replies"])?;
        let intervals = &udp["intervals"];
        let up = missing(&intervals["missing_up"], target)?;
        let all = missing(&intervals["unanswered"], replies)?;
        ensure!(up.is_subset(&all), "reply without target receipt");
        targets += target;
        apps += replies;
        clients.push(json!({
            "at_target":target, "replies":replies,
            "first_due_us":count(&intervals["first_us"][0])?,
            "first_sent_us":count(&intervals["first_us"][1])?,
            "up":count(&row["upload_bytes"])?, "down":count(&row["download_bytes"])?,
            "queue_full":count(&client["queue_full"])?,
            "kbps":(row["mbps"].as_f64().context("missing client rate")? * 1000.0).round(),
            "quic_loss":count(&client["quic"]["datagrams_lost"])?,
            "first_missing":up.range(..10).copied().collect::<Vec<_>>()
        }));
        lost.push(up);
        if observed {
            trace.sender(root, i, count(&client["quic"]["datagrams_sent"])?)?;
        }
    }
    ensure!(
        counts["at_target"] == targets && counts["at_app"] == apps,
        "endpoint totals disagree"
    );
    let submitted = count(&counts["client_sent"])?;
    let received = count(&counts["server_received"])?;
    let mut summary = json!({
        "clients":clients, "local":count(&counts["local_received"])?,
        "queued":count(&counts["local_queued"])?, "submitted":submitted, "received":received,
        "to_target":count(&counts["server_to_target"])?,
        "from_target":count(&counts["server_from_target"])?,
        "server_sent":count(&counts["server_sent"])?,
        "client_received":count(&counts["client_received"])?,
        "client_replies":count(&counts["client_replies"])?,
        "local_delivered":count(&counts["local_delivered"])?,
        "short_p95_us":count(&sample["short_progress"]["from_start"]["p95_us"])?,
        "short_p99_us":count(&sample["short_progress"]["from_start"]["p99_us"])?,
        "short_over_100ms":count(&sample["short_progress"]["from_start"]["over_100ms"])?,
        "late":count(&delivery["late"]["from_send"])?, "short":count(&sample["short_in_window"])?,
        "kbps":(sample["bulk_mbps"].as_f64().context("missing rate")? * 1000.0).round(),
        "drops":count(&sample["queue_drops"])?,
        "recovery":4
    });
    if observed {
        ensure!(
            trace.messages.len() as u64 == submitted,
            "sender counter mismatch"
        );
        trace.receiver(root, received)?;
        trace.summarize(&lost, &mut summary)?;
    }
    Ok(summary)
}

pub(super) fn run() -> Result<()> {
    let root = PathBuf::from(std::env::var_os("MAVERICK_INGRESS_INPUT").context("missing input")?);
    ensure!(root.is_absolute(), "expected absolute input");
    let observed = match std::env::var("MAVERICK_OBSERVED").as_deref() {
        Ok("0") => false,
        Ok("1") => true,
        _ => bail!("invalid observation mode"),
    };
    // Start a separate line even when libtest has already printed its test name.
    println!("\ningress {}", report(&root, observed)?);
    Ok(())
}
