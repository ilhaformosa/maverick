//! Manual matched controls for first UDP use on an existing H3 connection.
//! Use the same checked executable in both positions before comparing builds.
use super::*;
use serde_json::Value;
use tokio::time::sleep_until;
use window::{us, LOAD, WARM};

#[path = "startup_fairness.rs"]
mod fairness;
#[path = "startup_udp.rs"]
mod udp;
#[cfg(unix)]
pub(in crate::bulk) use udp::process::run as isolated_endpoint;

const TARGETS: usize = 16;
const PROBE_BYTES: usize = 4 * MIB;
const TIME_LIMIT: Duration = Duration::from_secs(240);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opening {
    Cold,
    Warm,
    Together,
    Staged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bulk {
    Duplex,
    Paced,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Short {
    Serial,
    Scheduled,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Driver {
    Standard,
    Local,
    Reader,
    Split,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Case {
    opening: Opening,
    one_association: bool,
    automatic: bool,
    dual: bool,
    workers: Workers,
    pause: bool,
    bulk: Bulk,
    short: Short,
    driver: Driver,
    spread: bool,
    order: Option<[fairness::Order; 2]>,
}

const COLD: Case = Case {
    opening: Opening::Cold,
    one_association: false,
    automatic: false,
    dual: false,
    workers: [None; 2],
    pause: false,
    bulk: Bulk::Duplex,
    short: Short::Serial,
    driver: Driver::Standard,
    spread: false,
    order: None,
};
const ONE: Case = Case {
    one_association: true,
    ..COLD
};
const AUTO: Case = Case {
    automatic: true,
    dual: true,
    ..COLD
};
const AUTO_ONE: Case = Case {
    one_association: true,
    ..AUTO
};
const PAUSE: Case = Case {
    pause: true,
    ..COLD
};
impl Case {
    const fn prime(self, opening: Opening) -> Self {
        Self { opening, ..self }
    }
    const fn requests(self, short: Short) -> Self {
        Self { short, ..self }
    }
    const fn traffic(self, bulk: Bulk) -> Self {
        Self { bulk, ..self }
    }
    const fn app(self, driver: Driver, spread: bool) -> Self {
        Self {
            driver,
            spread,
            ..self
        }
    }
}
const CASES: &[(&str, Case)] = &[
    ("cold", COLD),
    ("warm", COLD.prime(Opening::Warm)),
    ("together", COLD.prime(Opening::Together)),
    ("staged", COLD.prime(Opening::Staged)),
    ("one", ONE),
    ("one-warm", ONE.prime(Opening::Warm)),
    ("one-together", ONE.prime(Opening::Together)),
    ("one-staged", ONE.prime(Opening::Staged)),
    ("scheduled", COLD.requests(Short::Scheduled)),
    (
        "scheduled-warm",
        COLD.prime(Opening::Warm).requests(Short::Scheduled),
    ),
    ("no-short", COLD.requests(Short::None)),
    ("no-bulk", COLD.traffic(Bulk::None)),
    ("paced", COLD.traffic(Bulk::Paced)),
    ("auto", AUTO),
    ("fixed-dual", Case { dual: true, ..COLD }),
    (
        "auto-fixed",
        Case {
            dual: false,
            ..AUTO
        },
    ),
    (
        "fixed-single",
        Case {
            workers: [Some(1); 2],
            ..COLD
        },
    ),
    (
        "auto-single",
        Case {
            workers: [Some(1); 2],
            ..AUTO
        },
    ),
    ("auto-warm", AUTO.prime(Opening::Warm)),
    ("auto-one", AUTO_ONE),
    ("pause", PAUSE),
    ("pause-warm", PAUSE.prime(Opening::Warm)),
    ("pause-together", PAUSE.prime(Opening::Together)),
    ("pause-staged", PAUSE.prime(Opening::Staged)),
];

// These cases require explicit selection. Both native package jobs run
// the same executable in all three layouts, apart from the version matrix.
const APP_CASES: &[(&str, Case)] = &[
    ("one-local", ONE.app(Driver::Local, false)),
    ("one-reader", ONE.app(Driver::Reader, false)),
    ("one-split", ONE.app(Driver::Split, false)),
    ("one-local-spread", ONE.app(Driver::Local, true)),
    ("one-reader-spread", ONE.app(Driver::Reader, true)),
    ("one-split-spread", ONE.app(Driver::Split, true)),
    ("auto-one-local", AUTO_ONE.app(Driver::Local, false)),
    ("auto-one-reader", AUTO_ONE.app(Driver::Reader, false)),
    ("auto-one-split", AUTO_ONE.app(Driver::Split, false)),
    ("auto-one-local-spread", AUTO_ONE.app(Driver::Local, true)),
    ("auto-one-reader-spread", AUTO_ONE.app(Driver::Reader, true)),
    ("auto-one-split-spread", AUTO_ONE.app(Driver::Split, true)),
];

#[derive(Clone, Copy)]
struct Trial {
    name: &'static str,
    case: Case,
    block: usize,
    slot: usize,
    candidate: bool,
}

fn schedule(names: &str, repeats: usize) -> Result<Vec<Trial>> {
    let selected = match names {
        "all" => CASES.to_vec(),
        _ => {
            let names = if names == "compact" {
                "cold,warm,together,staged,one,scheduled,auto"
            } else {
                names
            };
            let mut selected = Vec::new();
            for name in names.split(',') {
                let choice = CASES
                    .iter()
                    .chain(APP_CASES)
                    .chain(fairness::CASES)
                    .chain(&[("buffer-one", AUTO_ONE), ("buffer-many", AUTO)])
                    .find(|(label, _)| *label == name)
                    .context("unknown startup case")?;
                ensure!(
                    cfg!(unix) || !matches!(choice.1.driver, Driver::Reader | Driver::Split),
                    "isolated endpoints require Unix"
                );
                ensure!(!selected.contains(choice), "duplicate startup case");
                selected.push(*choice);
            }
            selected
        }
    };
    let count = selected.len();
    ensure!(
        count > 0 && (1..=24 / count).contains(&repeats),
        "expected 1 to 24 startup case blocks"
    );
    let mut trials = Vec::new();
    // Reverse both case order and program order in the second half. Rotate
    // the first case and swap the outside program on subsequent blocks.
    for block in 0..repeats {
        for pass in 0..2 {
            for i in 0..count {
                let index = (block + if pass == 0 { i } else { count - 1 - i }) % count;
                let (name, case) = selected[index];
                for j in 0..2 {
                    trials.push(Trial {
                        name,
                        case,
                        block,
                        slot: 2 * pass + j,
                        candidate: !(block + index + pass + j).is_multiple_of(2),
                    });
                }
            }
        }
    }
    Ok(trials)
}

impl Trial {
    // Compare two requested receive limits on the application only. Both
    // positions must use the same proxy. Record the actual kernel limits.
    fn app_buffer(self) -> Option<usize> {
        match self.name {
            "buffer-one" | "buffer-many" => Some(if self.candidate { 1_048_576 } else { 212_992 }),
            _ => None,
        }
    }

    fn emit(self, label: &str, order: usize, sample: &Value) {
        println!(
            "{label} {}",
            json!({"order":order,"case":self.name,"block":self.block,
                "slot":self.slot,"candidate":self.candidate,"sample":sample})
        );
    }
}

#[derive(Clone, Copy)]
struct Study {
    mode: &'static str,
    route: LoadRoute,
    pool_size: u8,
    delay_ms: u64,
    cold: bool,
    many: bool,
}

impl Study {
    fn selected(
        trials: &[Trial],
        control: Option<fairness::Control>,
        same: bool,
    ) -> Result<Option<Self>> {
        let Some(mode) = std::env::var_os("MAVERICK_EARLY_MODE") else {
            return Ok(None);
        };
        let mode = match mode.to_str() {
            Some("off") => "off",
            Some("forward") => "forward",
            Some("reverse") => "reverse",
            _ => bail!("invalid observation mode"),
        };
        ensure!(
            same && trials
                .iter()
                .all(|t| t.block == 0 && matches!(t.name, "fair-forward" | "fair-scheduled"))
                && control.is_some_and(|c| matches!(c.streams, 16 | 32)
                    && c.duration == LOAD
                    && c.send == [true; 2]),
            "expected identical programs and a single block of duplex ordering controls"
        );
        let route = match std::env::var("MAVERICK_EARLY_ROUTE")?.as_str() {
            "h3" => LoadRoute::H3,
            "auto" => LoadRoute::Auto,
            _ => bail!("invalid study route"),
        };
        let pool_size = match std::env::var("MAVERICK_EARLY_POOL")?.as_str() {
            "1" => 1,
            "2" => 2,
            _ => bail!("invalid study pool"),
        };
        let delay_ms = match std::env::var("MAVERICK_EARLY_DELAY")?.as_str() {
            "0" => 0,
            "150" => 150,
            "300" => 300,
            _ => bail!("invalid first arrival"),
        };
        let cold = match std::env::var("MAVERICK_EARLY_COLD")?.as_str() {
            "0" => false,
            "1" => true,
            _ => bail!("invalid bulk preparation"),
        };
        let many = match std::env::var("MAVERICK_EARLY_LAYOUT")?.as_str() {
            "one" => false,
            "many" => true,
            _ => bail!("invalid socket layout"),
        };
        Ok(Some(Self {
            many,
            mode,
            route,
            pool_size,
            delay_ms,
            cold,
        }))
    }

    fn observed(self, candidate: bool) -> bool {
        (self.mode == "forward" && candidate) || (self.mode == "reverse" && !candidate)
    }
}

pub(in crate::bulk) async fn compare() -> Result<()> {
    let old = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline")?;
    let new = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing candidate")?;
    ensure!(
        std::env::var_os("TOKIO_WORKER_THREADS").is_none(),
        "use default workers"
    );
    let names = std::env::var("MAVERICK_STARTUP_CASES").unwrap_or_else(|_| "compact".into());
    let blocks = std::env::var("MAVERICK_STARTUP_BLOCKS")
        .unwrap_or_else(|_| "1".into())
        .parse()?;
    let trials = schedule(&names, blocks)?;
    let control = fairness::Control::selected(&trials)?;
    let count = trials.len();
    ensure!(
        Path::new(&old).is_absolute() && Path::new(&new).is_absolute(),
        "use absolute CLI paths"
    );
    let hashes = || -> Result<[String; 2]> {
        Ok([
            controls::executable_hash(&old)?,
            controls::executable_hash(&new)?,
        ])
    };
    let initial = hashes()?;
    let comparison = if initial[0] == initial[1] {
        "same"
    } else {
        "different"
    };
    if trials.iter().any(|p| p.app_buffer().is_some()) {
        ensure!(
            comparison == "same" && trials.iter().all(|p| p.app_buffer().is_some()),
            "run receive-buffer controls separately with identical programs"
        );
    }
    if let Some(expected) = std::env::var_os("MAVERICK_STARTUP_PAIR") {
        ensure!(
            expected == OsStr::new(comparison),
            "unexpected executable comparison"
        );
    }
    let study = Study::selected(&trials, control, comparison == "same")?;
    let mut begin = json!({"baseline":initial[0],"candidate":initial[1],
        "comparison":comparison,"debug_assertions":cfg!(debug_assertions),
        "windows":count,"blocks":blocks,"cases":names,"workers":4});
    if let Some(s) = study {
        begin["study_mode"] = json!(s.mode);
        begin["study_route"] = json!(s.route.label());
        begin["study_pool"] = json!(s.pool_size);
        begin["study_delay_ms"] = json!(s.delay_ms);
        begin["study_cold"] = json!(s.cold);
        begin["study_many"] = json!(s.many);
    }
    println!("startup_begin {begin}");
    let budget = if study.is_some() {
        Duration::from_secs(36)
    } else {
        TIME_LIMIT
    };
    let result = timeout(budget, async {
        let mut comparable = 0;
        for (order, plan) in trials.into_iter().enumerate() {
            if order.is_multiple_of(2) {
                println!("startup_before {}", host_context::sample()?);
            }
            let exe = if plan.candidate { &new } else { &old };
            let sample = timeout(
                Duration::from_secs(20),
                measure(exe, plan, order, control, study),
            )
            .await
            .context("startup window exceeded 20 seconds")
            .and_then(|result| result)
            .inspect_err(|_| plan.emit("startup_aborted", order, &Value::Null))
            .with_context(|| format!("startup window {order}, {} slot {}", plan.name, plan.slot))?;
            comparable += usize::from(sample["comparable"] == true);
            let label = if plan.app_buffer().is_some() {
                "buffer_window"
            } else {
                "startup_window"
            };
            plan.emit(label, order, &sample);
            if !order.is_multiple_of(2) {
                println!("startup_after {}", host_context::sample()?);
            }
        }
        Ok::<_, anyhow::Error>(comparable)
    })
    .await;
    ensure!(
        hashes()? == initial,
        "program changed during startup controls"
    );
    let comparable = result.context("H3 startup controls exceeded their time limit")??;
    println!(
        "startup_complete {}",
        json!({"windows":count,"comparable":comparable})
    );
    Ok(())
}

// A is the normal configuration. Test each single-role override both
// before and after A, then exchange the two roles in the next job.
fn role_order(direction: &str) -> Result<[Workers; 8]> {
    let default = [None; 2];
    let server = [None, Some(1)];
    let client = [Some(1), None];
    let (first, second) = match direction {
        "forward" => (server, client),
        "reverse" => (client, server),
        _ => bail!("expected forward or reverse worker comparison"),
    };
    Ok([
        default, first, first, default, second, default, default, second,
    ])
}

pub(in crate::bulk) async fn compare_roles() -> Result<()> {
    let exe = std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing candidate")?;
    let direction = std::env::var("MAVERICK_ROLE_COMPARISON")?;
    let order = role_order(&direction)?;
    ensure!(Path::new(&exe).is_absolute(), "use an absolute CLI path");
    ensure!(
        std::env::var_os("TOKIO_WORKER_THREADS").is_none(),
        "use default driver workers"
    );
    let digest = controls::executable_hash(&exe)?;
    println!(
        "role_begin {}",
        json!({"executable":digest,"direction":direction,"debug_assertions":cfg!(debug_assertions),
            "driver_workers":4,"host":host_context::sample()?})
    );
    let result = timeout(Duration::from_secs(150), async {
        for (slot, workers) in order.into_iter().enumerate() {
            println!("package trial: role slot={slot} workers={workers:?}");
            pressure(&exe, true, workers, 4, Pressure::Role).await?;
            let profile = measure_profile(&exe, LoadRoute::H3, true, workers, false).await?;
            println!("role_profile {profile}");
            for (name, base) in [("fixed", COLD), ("auto", AUTO)] {
                let trial = Trial {
                    name,
                    case: Case {
                        workers,
                        ..base.requests(Short::Scheduled)
                    },
                    block: 0,
                    slot,
                    candidate: true,
                };
                let mut sample = timeout(
                    Duration::from_secs(20),
                    measure(&exe, trial, slot, None, None),
                )
                .await
                .context("worker startup window exceeded 20 seconds")??;
                sample["workers"] = json!(workers);
                println!("role_{name} {sample}");
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await;
    ensure!(
        controls::executable_hash(&exe)? == digest,
        "program changed during worker comparison"
    );
    result.context("worker comparison exceeded 150 seconds")??;
    println!(
        "role_complete {}",
        json!({"executable":digest,"host":host_context::sample()?})
    );
    Ok(())
}

fn check_admissions(
    report: &Value,
    end: &Value,
    tcp: usize,
    udp: usize,
    connections: usize,
) -> Result<()> {
    let pool = &report["h3_pool"];
    ensure!(
        end["tcp_flows"] == tcp
            && report["tcp"]["h3_admitted"] == tcp
            && report["tcp"]["h2_admitted"] == 0
            && report["tcp"]["open_failures"] == 0
            && report["udp"]["h3_native_admitted"] == udp
            && report["udp"]["h2_reliable_admitted"] == 0
            && report["udp"]["open_failures"] == 0
            && report["h3_datagrams"]["finished_traffic"] == true,
        "missing H3 evidence, fallback or unexpected admission"
    );
    soak::check_relay_ends(report, tcp)?;
    ensure!(
        matches!(connections, 1 | 2)
            && pool["connections_created"] == connections
            && pool["streams_reused"] == tcp + udp - connections
            && pool["idle_replacements"] == 0,
        "pressure or recovery did not use exactly {connections} H3 connections"
    );
    Ok(())
}

// A failed study can end before either CLI reports its final counters.
// Keep each snapshot independent. Never export the report or infer a zero
// from a missing field. Counts from the proxies still include probes.
fn joint_snapshot(order: usize, stage: &str, values: Value) {
    println!(
        "joint_snapshot {}",
        json!({"order":order,"stage":stage,"values":values})
    );
}

fn copy_counts(out: &mut Value, source: &Value, prefix: &str, fields: &str) {
    for field in fields.split_ascii_whitespace() {
        out[format!("{prefix}{field}")] = json!(source[field].as_u64());
    }
}

fn server_counts(metrics: &Value) -> Value {
    let mut counts = json!({"metrics_ok":metrics.is_object()});
    copy_counts(&mut counts, metrics, "", "authenticated_sessions unauthenticated_rejections
        tcp_flows active_flows active_connections active_pre_auth flow_limit_rejections
        connection_limit_rejections source_connection_limit_rejections pre_auth_admission_rejections
        auth_rate_limit_rejections h3_packet_queue_drops h3_packet_queue_peak h3_to_target h3_from_target
        h3_finished_datagrams_received h3_finished_datagrams_sent h3_finished_datagrams_lost
        h3_finished_datagrams_evicted h3_finished_datagrams_unread h3_inbound_datagram_drops
        h3_outbound_datagram_drops h3_outbound_datagram_waits");
    counts
}

fn client_counts(report: &Value, stopped: bool) -> Value {
    let mut counts = json!({"report_ok":report.is_object(), "stop_ok":stopped,
        "finished_traffic":report["h3_datagrams"]["finished_traffic"].as_bool()});
    let mut copy =
        |source: &Value, prefix, fields| copy_counts(&mut counts, source, prefix, fields);
    copy(
        &report["local"],
        "",
        "capacity udp_invalid udp_receive_errors udp_send_errors",
    );
    copy(
        &report["tcp"],
        "tcp_",
        "requests active_relays h2_admitted h3_admitted flows_with_reply open_failures",
    );
    copy(
        &report["tcp"]["relay_ends"],
        "tcp_end_",
        "graceful reset interrupted idle_timeouts cancelled failures_after_reply",
    );
    copy(&report["udp"], "udp_", "h3_native_admitted h2_reliable_admitted h2_legacy_admitted open_failures
        received queued oversize queue_full ingress_queue_full ingress_slots_full ingress_bytes_full
        session_queue_full session_limit session_closed target_replies delivered_to_socket reply_oversize");
    copy(
        &report["h3_datagrams"],
        "",
        "datagrams_sent datagrams_received datagrams_lost datagrams_evicted
        datagrams_unread inbound_datagram_drops outbound_datagram_drops",
    );
    copy(
        &report["h3_pool"],
        "",
        "connections_created streams_reused idle_replacements single_stream_peers",
    );
    copy(
        &report["automatic_selection"],
        "",
        "h3_unavailable h3_cooldown_skips h3_udp_unsupported",
    );
    counts
}

fn add_target_counts(counts: &mut Value, coverage: &[Value]) {
    counts["targets"] = json!(coverage.len());
    if coverage.is_empty() {
        return; // TCP-only pressure has no numbered datagrams.
    }
    for key in [
        "sent_in_window",
        "at_target",
        "target_sent",
        "in_load",
        "in_tail",
    ] {
        counts[key] = json!(coverage
            .iter()
            .map(|row| row[key].as_u64())
            .sum::<Option<u64>>());
    }
    for outcome in [
        "verified",
        "missing_target",
        "missing_reply",
        "expired",
        "missing_send",
        "early",
    ] {
        let matching = coverage
            .iter()
            .map(|row| row["retained"].as_str().map(|s| u64::from(s == outcome)));
        counts[format!("retained_{outcome}")] = json!(matching.sum::<Option<u64>>());
    }
}

async fn open_bulk(
    socks: SocketAddr,
    count: usize,
    load: Bulk,
    layout: Option<&fairness::Layout>,
    mut opened: Option<&mut [[Instant; 2]]>,
) -> Result<(Vec<(usize, Pair)>, Vec<[Option<usize>; 2]>)> {
    let mut pairs = Vec::new();
    for index in 0..count {
        let id = layout.map_or(index, |l| l.open[index]);
        if let Some(stamps) = &mut opened {
            stamps[id][0] = Instant::now();
        }
        // Keep the per-writer buffer fixed at the 16-stream reference.
        pairs.push((id, pressure_pair(socks, TARGETS).await?));
        if let Some(stamps) = &mut opened {
            stamps[id][1] = Instant::now();
        }
    }
    if let Some(l) = layout {
        pairs.sort_unstable_by_key(|(id, _)| l.spawn_rank(*id));
    }
    // Keep the endpoint limits with the logical stream across permutations.
    let mut send_buffers = vec![[None; 2]; pairs.len()];
    if load == Bulk::Duplex {
        for (id, (app, target)) in &pairs {
            send_buffers[*id] =
                [app, target].map(|s| socket2::SockRef::from(s).send_buffer_size().ok());
        }
    }
    Ok((pairs, send_buffers))
}

async fn measure(
    exe: &OsStr,
    plan: Trial,
    order: usize,
    control: Option<fairness::Control>,
    study: Option<Study>,
) -> Result<Value> {
    let mut case = plan.case;
    if let Some(s) = study {
        case.automatic = s.route == LoadRoute::Auto;
        case.dual = case.automatic;
        case.one_association = !s.many;
        println!("joint_stage {}", json!([order, 0]));
    }
    let layout = control.map(|setting| setting.layout(plan));
    let with_udp = control.is_none_or(|setting| setting.udp);
    let fixture = Fixture::for_transport(true, 64)?;
    let route = if case.automatic {
        LoadRoute::Auto
    } else {
        LoadRoute::H3
    };
    let listener = if case.dual {
        LoadRoute::Auto
    } else {
        LoadRoute::H3
    };
    let [client, server] = case.workers;
    let pool_size = study.map(|s| s.pool_size);
    let connections = usize::from(pool_size.unwrap_or(1));
    let command = |workers| {
        let mut child = program(exe, workers);
        if let Some(s) = study {
            if s.observed(plan.candidate) {
                child.env("MAVERICK_EARLY_CAPTURE", "1");
            } else {
                child.env_remove("MAVERICK_EARLY_CAPTURE");
            }
        }
        child
    };
    let mut p = soak::start_routes(
        &fixture,
        [route, listener],
        true,
        true,
        pool_size,
        command(client),
        command(server),
    )
    .await?;
    let tls = identity()?;
    let socks = p.socks;
    // Match the existing warm outer connection and idle reference.
    let mut setup_ms = Vec::with_capacity(TARGETS);
    for _ in 0..TARGETS {
        let (ms, _) = trial("h3", Some(socks), &tls, BLOCK, BLOCK, 0).await?;
        setup_ms.push(ms);
    }
    let idle = short_requests("h3", socks, None).await?;
    let reference = trial("h3", Some(socks), &tls, PROBE_BYTES, PROBE_BYTES, 0).await?;
    let mut retained = socks_pair(socks).await?;
    marker(&mut retained, 1).await?;
    let count = if case.bulk == Bulk::None {
        0
    } else {
        control.map_or(TARGETS, |setting| setting.streams)
    };
    let cold = study.is_some_and(|s| s.cold);
    let mut opened = study.map(|_| vec![[Instant::now(); 2]; count]);
    let prepared = if cold {
        None
    } else {
        Some(
            open_bulk(
                socks,
                count,
                case.bulk,
                layout.as_ref(),
                opened.as_deref_mut(),
            )
            .await?,
        )
    };
    // Warm-up, idle series, reference transfer, retained stream, pressure and fresh recovery.
    let loaded = if case.short == Short::None { 0 } else { SHORT };
    let tcp = TARGETS + SHORT + 2 + count + loaded + 1;
    let mut endpoints = if with_udp {
        Some(udp::Endpoints::prepare(socks, case, plan.app_buffer()).await?)
    } else {
        None
    };
    let host = delivery::Host::sample();
    let ids = [std::process::id(), p.server.child.id(), p.client.child.id()];
    let before = soak::process_clocks(ids)?;
    if study.is_some() {
        println!("joint_stage {}", json!([order, 1]));
    }
    let measured = Instant::now();
    let bulk_start = measured + Duration::from_millis(20);
    let end = bulk_start + control.map_or(LOAD, |setting| setting.duration);
    // Keep all short, UDP and recovery probes aligned to the final 1.4 s,
    // including when the long streams have already been active for a while.
    let start = end - LOAD;
    let fresh = async {
        sleep_until(end.into()).await;
        let began = Instant::now();
        let result = delivery::verify_recovery(socks, &tls).await?;
        Ok::<_, anyhow::Error>(
            json!({"start_us":us(began,start),"end_us":us(Instant::now(),start),"result":result}),
        )
    };
    // A missing probe must leave the numbered evidence intact. Wait for
    // the other probes even if one fails, including the final resume.
    let udp = async {
        let Some(endpoints) = endpoints.as_mut() else {
            return Ok((true, Vec::new(), Vec::new(), Vec::new()));
        };
        let (records, workers) = endpoints.measure(start).await?;
        let (valid, coverage) = endpoints.audit(&records, start)?;
        if !valid {
            plan.emit("startup_failure", order, &json!({"targets":coverage}));
            if study.is_some() {
                let metrics = timeout(Duration::from_millis(250), soak::metrics(p.metrics))
                    .await
                    .ok()
                    .and_then(Result::ok);
                let mut counts = server_counts(metrics.as_ref().unwrap_or(&Value::Null));
                add_target_counts(&mut counts, &coverage);
                joint_snapshot(order, "live", counts);
            }
        }
        Ok::<_, anyhow::Error>((valid, coverage, records, workers))
    };
    // Only the bulk admission changes. The outer transport is warm in both
    // cases. Admission consumes part of the same fixed load window.
    let bulk = async {
        let (pairs, buffers) = match prepared {
            Some(ready) => ready,
            None => {
                sleep_until(bulk_start.into()).await;
                open_bulk(
                    socks,
                    count,
                    case.bulk,
                    layout.as_ref(),
                    opened.as_deref_mut(),
                )
                .await?
            }
        };
        transfers(
            bulk_start,
            pairs,
            case.bulk,
            layout.as_ref(),
            &buffers,
            study.is_some(),
        )
        .await
    };
    let (observed, files, requests, old_tcp, new_paths, pauses, lag) = tokio::join!(
        udp,
        bulk,
        short_series(socks, start, case.short, study),
        check_stream(retained, start),
        fresh,
        interrupt(start, case.pause, &p.server),
        timer_lag(start)
    );
    let after = soak::process_clocks(ids)?;
    let elapsed_us = measured.elapsed().as_micros();
    let cpu = std::array::from_fn::<_, 3, _>(|i| after[i].elapsed_ms(before[i]));
    let requests = requests.and_then(|observations| {
        let (times, extra): (Vec<_>, Vec<_>) = observations.into_iter().unzip();
        if case.short == Short::None {
            Ok(Value::Null)
        } else if let Some(stamps) = opened.as_deref() {
            delivery::study_progress(&times, &extra, start, end, stamps)
        } else {
            delivery::short_progress(&times, start, end, true)
        }
    });
    if study.is_some() {
        println!("joint_stage {}", json!([order, 2]));
    }
    let (valid, coverage, records, workers) = observed?;
    let complete = valid
        && files.is_ok()
        && requests.is_ok()
        && old_tcp.is_ok()
        && new_paths.is_ok()
        && pauses.is_ok()
        && lag.is_ok();
    let failed_study = study.is_some() && !complete;
    if failed_study {
        let mut counts = json!({"markers":valid,"bulk":files.is_ok(),"short":requests.is_ok(),
            "retained_tcp":old_tcp.is_ok(),"fresh":new_paths.is_ok(),"pauses":pauses.is_ok(),"lag":lag.is_ok()});
        add_target_counts(&mut counts, &coverage);
        joint_snapshot(order, "joined", counts);
    }
    let sockets = live_udp_drops(p.client.child.id())?.zip(live_udp_drops(p.server.child.id())?);
    let delta = host.delta(delivery::Host::sample());
    let resumption = pauses
        .as_ref()
        .ok()
        .map(|stops| udp::resumption(&records, stops));
    // The pressure clocks have stopped. Combine records only for a single
    // application socket, including the ordinary fixed and automatic cases.
    let app_driver = (with_udp && case.one_association)
        .then(|| udp::app_evidence(start, &records, case, workers));
    let datagrams = if study.is_some() && with_udp && valid {
        Some(udp::study_udp(&records, start, case)?)
    } else {
        None
    };
    let mut sample = if let Some(endpoints) = endpoints.as_ref().filter(|_| complete) {
        endpoints.summarize(records, start)?
    } else {
        json!({})
    };
    if let Some(bytes) = plan.app_buffer() {
        sample["app_buffer_goal"] = json!(bytes);
    }
    if let Some(trace) = datagrams {
        sample["study_udp"] = trace;
    }
    sample["coverage"] = json!(coverage);
    if let Some(evidence) = app_driver {
        sample["app_driver"] = evidence;
    }
    sample["host_delta"] = delta;
    record_sockets(
        &mut sample,
        sockets,
        connections,
        if with_udp && !case.one_association {
            TARGETS
        } else {
            1
        },
        if with_udp { TARGETS } else { 1 },
    );
    sample["cpu_including_recovery_ms"] =
        json!({"driver":cpu[0],"server":cpu[1],"client":cpu[2],"elapsed_us":elapsed_us});
    let probes = endpoints
        .as_ref()
        .filter(|_| complete)
        .map(udp::Endpoints::verified_probe_count);
    drop(endpoints);
    // Keep the transfer out of the pressure and first-reply measurements.
    // The preceding tail may be longer than usual when a packet is missing.
    let recovery_start = us(Instant::now(), end);
    let recovery = if complete {
        Some(trial("h3", Some(socks), &tls, PROBE_BYTES, PROBE_BYTES, 0).await)
    } else {
        None
    };
    if recovery.as_ref().is_some_and(Result::is_ok) {
        // Both retained TCP halves and all UDP leases have closed.
        soak::wait_for_flows(p.metrics).await?;
        sample["flows_observed_idle_us"] = json!(us(Instant::now(), start));
    }
    if study.is_some() {
        println!("joint_stage {}", json!([order, 3]));
    }
    let read_report = || -> Result<Value> {
        Ok(serde_json::from_slice(&std::fs::read(
            fixture.directory.path().join("stats.json"),
        )?)?)
    };
    let stopped = p.client.stop("-INT").await;
    let report = failed_study.then(|| {
        let report = read_report();
        joint_snapshot(
            order,
            "client",
            client_counts(report.as_ref().unwrap_or(&Value::Null), stopped.is_ok()),
        );
        report
    });
    stopped?;
    let ended = async {
        soak::wait_for_drained(p.metrics, true).await?;
        soak::metrics(p.metrics).await
    }
    .await;
    if failed_study {
        joint_snapshot(
            order,
            "server",
            server_counts(ended.as_ref().unwrap_or(&Value::Null)),
        );
    }
    let ended = ended?;
    p.server.stop("-INT").await?;
    let stats = report.unwrap_or_else(read_report)?;
    let local = &stats["local"];
    sample["local_errors"] = json!({"udp_invalid":local["udp_invalid"],
        "udp_receive_errors":local["udp_receive_errors"],"udp_send_errors":local["udp_send_errors"]});
    sample["quic"] = transport_metrics(&ended);
    sample["pool"] = stats["h3_pool"].clone();
    if let Some(s) = study {
        println!("joint_stage {}", json!([order, 4]));
        let observed = s.observed(plan.candidate);
        let client = p.client.take_early()?;
        let server = p.server.take_early()?;
        ensure!(
            client.is_empty() != observed && server.is_empty() != observed,
            "unexpected study capture state"
        );
        sample["study_observed"] = json!(observed);
        sample["study_rows"] = json!({"client":client,"server":server});
        println!("joint_stage {}", json!([order, 5]));
        sample["study_pool"] = json!(connections);
        sample["study_delay_ms"] = json!(s.delay_ms);
        sample["study_cold"] = json!(s.cold);
        sample["tcp"] = stats["tcp"].clone();
        let automatic = &stats["automatic_selection"];
        ensure!(
            stats["configured"]["tcp_preference"] == route.label()
                && stats["tcp"]["websocket_admitted"] == 0
                && stats["udp"]["h2_legacy_admitted"] == 0
                && stats["h3_pool"]["single_stream_peers"] == 0
                && automatic["h3_unavailable"] == 0
                && automatic["h3_cooldown_skips"] == 0
                && automatic["h3_udp_unsupported"] == 0,
            "study transport policy or H3 selection mismatch"
        );
        sample["automatic_selection"] = automatic.clone();
    }
    sample["udp"] = stats["udp"].clone();
    sample["client_datagrams"] = stats["h3_datagrams"].clone();
    sample["route"] = json!(route.label());
    sample["listener"] = json!(if case.dual { "dual" } else { "h3" });
    if client == server {
        sample["requested_workers_per_process"] = json!(client);
    }
    sample["comparable"] = json!(false);
    // If an earlier check failed, a skipped transfer is not a failed admission.
    let transfer_ok = recovery.as_ref().map(Result::is_ok);
    let expected = tcp + usize::from(transfer_ok.is_some());
    // Even the TCP-only pressure control verifies one fresh UDP exchange
    // after the end of the timed load.
    let admission = check_admissions(
        &stats,
        &ended,
        expected,
        if with_udp { TARGETS + 1 } else { 1 },
        connections,
    );
    if transfer_ok != Some(true) || admission.is_err() {
        if let Ok(short) = &requests {
            sample["short"] = short.clone();
        }
        sample["complete"] = json!({"markers":valid,"bulk":files.is_ok(),"short":requests.is_ok(),"transfer":transfer_ok,
            "retained_tcp":old_tcp.is_ok(),"fresh":new_paths.is_ok(),"pauses":pauses.is_ok(),"admission":admission.is_ok()});
        plan.emit("startup_failure_end", order, &sample);
    }
    ensure!(valid, "invalid target startup or recovery evidence");
    sample["initial_tcp_setup_ms"] = json!(setup_ms);
    sample["udp_after_resume"] = json!(resumption);
    sample["server_pauses"] = json!(pauses?
        .into_iter()
        .map(|r| r.map(|t| us(t, start)))
        .collect::<Vec<_>>());
    sample["timer_lag_us"] = json!(lag?);
    sample["idle_duplex_p95_ms"] = json!(idle.p95_ms);
    sample["bulk"] = files?;
    if let Some(stamps) = opened {
        let signed = |at: Instant| {
            if at >= bulk_start {
                us(at, bulk_start) as i64
            } else {
                -(us(bulk_start, at) as i64)
            }
        };
        for (id, bounds) in stamps.into_iter().enumerate() {
            ensure!(
                bounds[0] <= bounds[1]
                    && bounds[1] < end
                    && if cold {
                        bounds[0] >= bulk_start
                    } else {
                        bounds[1] <= bulk_start
                    },
                "bulk admission outside preparation interval"
            );
            sample["bulk"]["streams"][id]["open_us"] = json!(bounds.map(signed));
        }
    }
    sample["short"] = requests?;
    let (stamps, progress) = old_tcp?;
    sample["retained_tcp"] = stamps;
    sample["retained_progress"] = progress;
    sample["fresh"] = new_paths?;
    let recovered = recovery.context("incomplete startup measurement")??;
    admission?;
    sample["duplex_probe"] = json!({"bytes_each_way":PROBE_BYTES,"after_load_us":recovery_start,
        "setup_ms":[reference.0,recovered.0],"seconds":[reference.1,recovered.1]});
    if with_udp {
        let probes = probes.context("unverified probes")?;
        let rows = sample["samples"]
            .as_array()
            .context("missing target evidence")?;
        sample["delivery"] = delivery::account_with_probes(
            rows,
            std::slice::from_ref(&stats),
            Some(&ended),
            probes,
        )?;
        sample["excluded_udp_exchanges"] = json!(probes);
    } else {
        sample["associations"] = json!(0);
        sample["excluded_udp_exchanges"] = json!(1);
    }
    if control.is_some() {
        // Keep valid but slow samples. Timing success is separate from
        // integrity, admission and post-load recovery.
        sample["tcp_in_window"] = json!(
            sample["short"]["in_window"] == SHORT
                && sample["retained_progress"]["completed_in_load"] == true
        );
    }
    // This flag describes delivery accounting and retained TCP progress.
    // Consult app_driver for uncertainty on cross-process timestamps.
    // A probe started under load is still timing evidence if its reply
    // finished late. Only an in-window completion proves progress there.
    sample["comparable"] = json!(
        (!with_udp || sample["delivery"]["ordered"] == true)
            && sample["retained_progress"]["started_in_load"] == true
            && sample["retained_progress"]["recovery_after_load"] == true
    );
    Ok(sample)
}

// One already-established TCP stream stays open across the load boundary.
// Distinct payloads in both directions rule out old bytes and a fresh open.
type Pair = (TcpStream, TcpStream);

async fn marker((app, target): &mut Pair, id: u8) -> Result<()> {
    let mut bytes = [0; 64];
    app.write_all(&[id; 64]).await?;
    target.read_exact(&mut bytes).await?;
    ensure!(bytes == [id; 64], "changed request on retained stream");
    target.write_all(&[!id; 64]).await?;
    app.read_exact(&mut bytes).await?;
    ensure!(bytes == [!id; 64], "changed response on retained stream");
    Ok(())
}

fn stream_progress(start: Instant, first: Instant, done: Instant, recovery: Instant) -> Value {
    let end = start + LOAD;
    let started = (start..end).contains(&first);
    let status = if !started {
        "started_late"
    } else if done >= end {
        "completed_late"
    } else {
        "in_load"
    };
    json!({"midpoint":status,"started_in_load":started,"completed_in_load":status=="in_load",
        "recovery_after_load":recovery>=end})
}

async fn check_stream(mut pair: Pair, start: Instant) -> Result<(Value, Value)> {
    let mut stamps = Vec::new();
    for (id, at) in [(2, LOAD / 2), (3, LOAD)] {
        let due = start + at;
        sleep_until(due.into()).await;
        let began = Instant::now();
        marker(&mut pair, id).await?;
        stamps.push([due, began, Instant::now()]);
    }
    let progress = stream_progress(start, stamps[0][1], stamps[0][2], stamps[1][1]);
    let times: Vec<_> = stamps
        .into_iter()
        .map(|row| row.map(|at| us(at, start)))
        .collect();
    pair.0.shutdown().await?;
    pair.1.shutdown().await?;
    ensure!(
        pair.0.read(&mut [0]).await? == 0 && pair.1.read(&mut [0]).await? == 0,
        "extra data on retained stream"
    );
    Ok((json!(times), progress))
}

// A 100 ms interval between two wakeups is normal. Measure the excess
// over each absolute deadline, including any missed ticks.
async fn timer_lag(start: Instant) -> Result<[u64; 14]> {
    let mut lag = [0; 14];
    for (i, delay) in lag.iter_mut().enumerate() {
        let due = start + Duration::from_millis((i as u64 + 1) * 100);
        sleep_until(due.into()).await;
        *delay = us(Instant::now(), due);
    }
    Ok(lag)
}

async fn interrupt(start: Instant, pause: bool, server: &Cli) -> Result<Vec<[Instant; 3]>> {
    let mut stops = Vec::new();
    if pause {
        let mut due = start + WARM;
        for _ in 0..8 {
            sleep_until(due.into()).await;
            server.signal("-STOP")?;
            let stopped = Instant::now();
            tokio::time::sleep(Duration::from_millis(60)).await;
            server.signal("-CONT")?;
            let resumed = Instant::now();
            stops.push([due, stopped, resumed]);
            due = resumed + Duration::from_millis(45);
        }
        ensure!(due <= start + LOAD, "incomplete pauses in startup control");
    }
    Ok(stops)
}

// Use the same request and echo in both modes. Record every timestamp,
// including time spent waiting before a scheduled task actually ran.
async fn short_series(
    socks: SocketAddr,
    start: Instant,
    mode: Short,
    study: Option<Study>,
) -> Result<Vec<efficiency::EchoObservation>> {
    if mode == Short::None {
        return Ok(Vec::new());
    }
    let first = start + Duration::from_millis(study.map_or(150, |s| s.delay_ms));
    let mut jobs = JoinSet::new();
    let mut times = Vec::with_capacity(SHORT);
    for i in 0..SHORT {
        let due = if mode == Short::Scheduled {
            first + Duration::from_millis(i as u64 * 35)
        } else if i == 0 {
            first
        } else {
            Instant::now()
        };
        if Instant::now() < due {
            sleep_until(due.into()).await;
        }
        let id = i as u64 + 1;
        let task = async move {
            (
                id,
                efficiency::observed_echo(socks, id, due, study.is_some()).await,
            )
        };
        if mode == Short::Scheduled {
            jobs.spawn(task);
        } else {
            let (_, result) = task.await;
            times.push(result.inspect_err(|_| delivery::short_failure("echo", id, i))?);
        }
    }
    while let Some(done) = jobs.join_next().await {
        let (id, result) = done?;
        let request = result.inspect_err(|_| delivery::short_failure("echo", id, times.len()))?;
        times.push(request);
    }
    times.sort_unstable_by_key(|(request, _)| request.id);
    Ok(times)
}

// Keep both endpoints independently schedulable. The paced control sends
// 112 blocks over 1.4 seconds per direction on each of the 16 streams.
async fn transfers(
    start: Instant,
    pairs: Vec<(usize, Pair)>,
    load: Bulk,
    layout: Option<&fairness::Layout>,
    send_buffers: &[[Option<usize>; 2]],
    trace: bool,
) -> Result<Value> {
    if load == Bulk::None {
        return Ok(Value::Null);
    }
    let count = layout.map_or(TARGETS, |l| l.control.streams);
    ensure!(pairs.len() == count, "missing admitted TCP stream");
    let active = layout.map_or([true; 2], |l| l.control.send);
    let deadline = start + layout.map_or(LOAD, |l| l.control.duration);
    let mut jobs = JoinSet::new();
    for (i, (a, b)) in pairs {
        for (stream, direction) in [(a, 2 * i), (b, 2 * i + 1)] {
            let send = active[direction % 2];
            let mut readings = trace.then(|| Vec::with_capacity(2048));
            jobs.spawn(async move {
                sleep_until(start.into()).await;
                let began = Instant::now();
                let counts = if load == Bulk::Paced {
                    let sender = if direction.is_multiple_of(2) {
                        i as u8
                    } else {
                        !(i as u8)
                    };
                    let n = 7 * MIB;
                    let side = if direction.is_multiple_of(2) {
                        "application"
                    } else {
                        "target"
                    };
                    endpoint(stream, n, n, 5 * MIB as u64, BLOCK, start, sender)
                        .await
                        .with_context(|| format!("paced stream {i}, {side}"))?;
                    (n, n, None)
                } else {
                    // An expired write deadline half-closes this endpoint
                    // immediately. Its reader still verifies every peer block.
                    let until = if send { deadline } else { began };
                    let (sent, received, in_load) = window::transfer_recorded(
                        stream,
                        until,
                        deadline,
                        direction as u8,
                        false,
                        readings.as_mut(),
                    )
                    .await?;
                    (sent, received, Some(in_load))
                };
                Ok::<_, anyhow::Error>((direction, counts, began, Instant::now(), readings))
            });
        }
    }
    let mut results = Vec::new();
    while let Some(done) = jobs.join_next().await {
        results.push(done??);
    }
    ensure!(results.len() == count * 2);
    results.sort_unstable_by_key(|r| r.0);
    let mut rows = Vec::new();
    let mut bytes = 0;
    let mut end = start;
    for (id, pair) in results.as_chunks::<2>().0.iter().enumerate() {
        let (app, (up, down, down_in_load), a, sent, _) = pair[0];
        let (target, (sent_back, received, up_in_load), b, back, _) = pair[1];
        ensure!(
            app == id * 2
                && target == app + 1
                && up == received
                && down == sent_back
                && [up > 0, down > 0] == active,
            "incomplete TCP transfer"
        );
        let stopped = sent.max(back);
        bytes += up + down;
        end = end.max(stopped);
        let mut row = json!({"up":up,"down":down,
            "up_verified_in_load":up_in_load,"down_verified_in_load":down_in_load,
            "app_send_buffer_bytes":send_buffers[id][0],"target_send_buffer_bytes":send_buffers[id][1],
            "started_us":[us(a,start),us(b,start)], "ended_us":us(stopped,start),
            "mbps":(up+down) as f64*8e-6/stopped.duration_since(start).as_secs_f64()});
        if let Some(l) = layout {
            ensure!(
                (start..deadline).contains(&a) && (start..deadline).contains(&b),
                "TCP endpoint missed its load window"
            );
            row["id"] = json!(id);
            row["opened"] = json!(l
                .open
                .iter()
                .position(|&n| n == id)
                .context("missing stream")?);
            row["spawned"] = json!(l.spawn_rank(id));
            row["finished_us"] = json!([us(sent, start), us(back, start)]);
            if trace {
                for (name, receiver, volume) in [("up", 1, up), ("down", 0, down)] {
                    let times = pair[receiver]
                        .4
                        .as_ref()
                        .context("missing transfer observations")?;
                    ensure!(
                        times.len() == (volume / BLOCK).min(8192) && times.is_sorted(),
                        "invalid block receipt trace"
                    );
                    row[format!("{name}_blocks_us")] =
                        json!(times.iter().map(|t| us(*t, start)).collect::<Vec<_>>());
                    row[format!("{name}_omitted")] = json!(volume / BLOCK - times.len());
                }
            }
        }
        rows.push(row);
    }
    let mut result =
        json!({"streams":rows,"mbps":bytes as f64*8e-6/end.duration_since(start).as_secs_f64()});
    if load == Bulk::Duplex {
        result["load_us"] = json!(us(deadline, start));
        result["drain_us"] = json!(us(end, deadline));
    }
    if let Some(l) = layout {
        result["probe_start_us"] = json!(us(deadline - LOAD, start));
        result["udp_pressure"] = json!(l.control.udp);
    }
    Ok(result)
}

#[test]
fn worker_comparison_balances_each_role() -> Result<()> {
    let a = [None; 2];
    let s = [None, Some(1)];
    let c = [Some(1), None];
    assert_eq!(role_order("forward")?, [a, s, s, a, c, a, a, c]);
    assert_eq!(role_order("reverse")?, [a, c, c, a, s, a, a, s]);
    assert!(role_order("both").is_err());
    Ok(())
}

#[test]
fn all_target_controls_have_both_orders_and_bounded_selection() -> Result<()> {
    let buffers = schedule("buffer-one,buffer-many", 1)?;
    for shared in [true, false] {
        let sizes = buffers
            .iter()
            .filter(|t| t.case.one_association == shared)
            .map(|t| t.app_buffer().unwrap())
            .collect::<Vec<_>>();
        ensure!(
            sizes
                == if shared {
                    [212_992, 1_048_576, 1_048_576, 212_992]
                } else {
                    [1_048_576, 212_992, 212_992, 1_048_576]
                }
        );
    }
    let full = schedule("all", 1)?;
    ensure!(full.iter().all(|t| t.app_buffer().is_none()));
    ensure!(full.len() == CASES.len() * 4);
    ensure!(full.iter().all(|t| t.case.driver == Driver::Standard));
    for &(name, case) in APP_CASES {
        ensure!(case.one_association && case.opening == Opening::Cold);
        if cfg!(unix) || case.driver == Driver::Local {
            let trials = schedule(name, 1)?;
            ensure!(trials.len() == 4 && trials.iter().all(|t| t.case == case));
        }
    }
    for &(name, case) in CASES {
        let trials: Vec<_> = full.iter().filter(|t| t.name == name).collect();
        ensure!(trials.len() == 4 && trials.iter().all(|t| t.case == case));
        let order: Vec<_> = trials.iter().map(|t| t.candidate).collect();
        ensure!(order == [false, true, true, false] || order == [true, false, false, true]);
        ensure!(trials.iter().enumerate().all(|(index, t)| t.slot == index));
    }
    for bad in ["", "typo", "cold,cold", "cold,"] {
        ensure!(schedule(bad, 1).is_err());
    }
    ensure!(schedule("all", 2).is_err() && schedule("compact", 0).is_err());
    let repeated = schedule("cold,warm", 2)?;
    ensure!(
        repeated.len() == 16
            && repeated[8].name == "warm"
            && repeated[10].candidate != repeated[0].candidate
    );
    Ok(())
}

#[test]
fn failed_study_keeps_only_known_counts_and_marks_missing_evidence() {
    let report = json!({"udp":{"received":16017,"queued":"invalid","extra":42},
        "tcp":{"open_failures":1,"relay_ends":{"cancelled":2}},
        "h3_datagrams":{"finished_traffic":false,"datagrams_sent":-1}});
    let client = client_counts(&report, true);
    assert_eq!(client["udp_received"], 16017);
    assert_eq!(client["tcp_open_failures"], 1);
    assert_eq!(client["tcp_end_cancelled"], 2);
    assert_eq!(client["finished_traffic"], false);
    assert!(client.get("udp_extra").is_none());
    for key in ["udp_queued", "udp_open_failures", "datagrams_sent"] {
        assert_eq!(client.get(key), Some(&Value::Null));
    }
    let mut live = server_counts(&Value::Null);
    add_target_counts(
        &mut live,
        &[
            json!({"sent_in_window":1000,"at_target":0,"retained":"missing_target"}),
            json!({"sent_in_window":1000,"at_target":1,"retained":"verified"}),
        ],
    );
    assert_eq!(live["metrics_ok"], false);
    assert_eq!(live.get("h3_to_target"), Some(&Value::Null));
    assert_eq!(live["sent_in_window"], 2000);
    assert_eq!(live["at_target"], 1);
    assert_eq!(live["retained_verified"], 1);
    assert_eq!(live["retained_missing_target"], 1);
    assert_eq!(live.get("in_tail"), Some(&Value::Null));
}

#[test]
fn automatic_controls_require_native_admission_and_original_pool() -> Result<()> {
    let ended = json!({"tcp_flows":100});
    let mut report = json!({
        "version":"1.12.0",
        "tcp":{"h3_admitted":100,"h2_admitted":0,"open_failures":0,"active_relays":0,"idle_timeouts":0,"requests":100},
        "udp":{"h3_native_admitted":17,"h2_reliable_admitted":0,"open_failures":0},
        "h3_datagrams":{"finished_traffic":true},
        "h3_pool":{"connections_created":1,"streams_reused":116,"idle_replacements":0}
    });
    check_admissions(&report, &ended, 100, 17, 1)?;
    ensure!(check_admissions(&report, &ended, 100, 17, 2).is_err());
    report["udp"]["h2_reliable_admitted"] = json!(1);
    ensure!(check_admissions(&report, &ended, 100, 17, 1).is_err());
    report["udp"]["h2_reliable_admitted"] = json!(0);
    report["h3_pool"]["connections_created"] = json!(2);
    ensure!(check_admissions(&report, &ended, 100, 17, 1).is_err());
    ensure!(check_admissions(&report, &ended, 100, 17, 2).is_err());
    report["h3_pool"]["streams_reused"] = json!(115);
    check_admissions(&report, &ended, 100, 17, 2)?;
    report["h3_pool"]["idle_replacements"] = json!(1);
    ensure!(check_admissions(&report, &ended, 100, 17, 2).is_err());
    report["h3_pool"]["idle_replacements"] = json!(0);
    report["h3_pool"]["connections_created"] = json!(1);
    report["udp"]["h3_native_admitted"] = json!(1);
    report["h3_pool"]["streams_reused"] = json!(100);
    check_admissions(&report, &ended, 100, 1, 1)?;
    ensure!(check_admissions(&report, &ended, 100, 17, 1).is_err());
    Ok(())
}

#[test]
fn late_stream_checks_separate_bytes_from_progress() {
    let start = Instant::now();
    let end = start + LOAD;
    let before = end - Duration::from_nanos(1);
    let timely = stream_progress(start, start, before, end);
    assert_eq!(timely["midpoint"], "in_load");
    let delayed = stream_progress(start, before, end, end);
    assert_eq!(delayed["midpoint"], "completed_late");
    assert_eq!(delayed["started_in_load"], true);
    assert_eq!(delayed["completed_in_load"], false);
    let late = stream_progress(start, end, end, end);
    assert_eq!(late["midpoint"], "started_late");
    assert_eq!(late["started_in_load"], false);
    assert_eq!(
        stream_progress(start, start, before, before)["recovery_after_load"],
        false
    );
}

// Exercise the capture and its shutdown path without a transfer window.
#[tokio::test]
async fn study_reads_each_role_after_a_numbered_exchange() -> Result<()> {
    timeout(Duration::from_secs(20), async {
        let fixture = Fixture::for_transport(true, 16)?;
        let child = || {
            let mut cmd = program(OsStr::new(env!("CARGO_BIN_EXE_maverick")), Some(2));
            cmd.env("MAVERICK_EARLY_CAPTURE", "1");
            cmd
        };
        let mut p = soak::start_routes(
            &fixture,
            [LoadRoute::Auto; 2],
            true,
            true,
            Some(1),
            child(),
            child(),
        )
        .await?;
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        let (lease, app) = native_udp::socks_udp(p.socks).await?;
        let wire = native_udp::packet(socket.local_addr()?, &[0; 4]);
        ensure!(app.send(&wire).await? == wire.len());
        let mut buf = [0; 64];
        let (n, peer) = socket.recv_from(&mut buf).await?;
        ensure!(n == 4 && buf[..4] == [0; 4]);
        ensure!(socket.send_to(&buf[..4], peer).await? == 4);
        let n = app.recv(&mut buf).await?;
        ensure!(buf[..n] == wire);
        drop(lease);
        let (_, item) = efficiency::observed_echo(p.socks, 1, Instant::now(), true).await?;
        let key = item.context("missing echo identity")?.key;
        soak::wait_for_flows(p.metrics).await?;
        p.client.stop("-INT").await?;
        soak::wait_for_drained(p.metrics, true).await?;
        p.server.stop("-INT").await?;
        let local = p.client.take_early()?;
        let remote = p.server.take_early()?;
        for records in [&local, &remote] {
            ensure!(
                records.iter().any(|r| r[0] == "e" && r[2] == key),
                "missing echo event"
            );
            ensure!(
                records.iter().any(|r| r[0] == "q" && r[2] == key),
                "missing echo stream"
            );
        }
        ensure!(
            local
                .iter()
                .any(|r| r[0] == "u" && r[3][0][0] == 0 && r[4][1][0] == 1 && r[5] == 0),
            "missing single datagram"
        );
        ensure!(!remote.iter().any(|r| r[0] == "u"));
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("capture fixture timed out")?
}
