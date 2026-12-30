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

// The optional comparison changes only the client selection and offered
// short requests. Both positions still select their own server executable.
#[derive(Clone, Copy)]
enum FairClient<'a> {
    Fixed(&'a OsStr),
    Matching,
}

impl<'a> FairClient<'a> {
    fn selected(
        trials: &mut [Trial],
        control: Option<fairness::Control>,
        client: Option<&'a OsStr>,
        short: Option<&OsStr>,
    ) -> Result<Option<Self>> {
        if client.is_none() && short.is_none() {
            return Ok(None);
        }
        let client = client.context("missing fairness client")?;
        let selection = if client == OsStr::new("matching") {
            Self::Matching
        } else {
            ensure!(
                Path::new(client).is_absolute(),
                "expected an absolute client path or matching"
            );
            Self::Fixed(client)
        };
        let requests = match short.and_then(OsStr::to_str) {
            Some("serial") => Short::Serial,
            Some("none") => Short::None,
            _ => bail!("expected serial or none for fairness short requests"),
        };
        let c = control.context("missing fairness control")?;
        let download = c.send == [false, true] && !c.udp;
        let mixed = c.udp && requests == Short::Serial;
        let supported = match (c.send, c.udp) {
            ([false, true], false) => c.duration == LOAD || c.duration == 3 * LOAD,
            ([true, false], false) | ([true, true], _) => c.duration == LOAD,
            _ => false,
        };
        ensure!(
            supported
                && c.streams == TARGETS
                && !trials.is_empty()
                && trials.iter().all(|t| t.block == 0
                    && t.case.automatic
                    && t.case.dual
                    && t.case.one_association
                    && (matches!(
                        t.name,
                        "fair-forward" | "fair-open" | "fair-spawn" | "fair-both"
                    ) || (download && t.name == "fair-shuffle-spawn")
                        || (mixed
                            && matches!(t.name, "fair-shuffle-open" | "fair-shuffle-spawn")))),
            "expected one 16-stream automatic fairness block"
        );
        for trial in trials {
            trial.case.short = requests;
        }
        Ok(Some(selection))
    }

    fn identity(self) -> Result<String> {
        match self {
            Self::Fixed(exe) => controls::executable_hash(exe),
            Self::Matching => Ok("matching".into()),
        }
    }

    fn executable(self, server: &'a OsStr) -> &'a OsStr {
        match self {
            Self::Fixed(client) => client,
            Self::Matching => server,
        }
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
    let mut trials = schedule(&names, blocks)?;
    let control = fairness::Control::selected(&trials)?;
    let client = std::env::var_os("MAVERICK_FAIR_CLIENT");
    let study = FairClient::selected(
        &mut trials,
        control,
        client.as_deref(),
        std::env::var_os("MAVERICK_FAIR_SHORT").as_deref(),
    )?;
    ensure!(
        study.is_none() || cfg!(target_os = "linux"),
        "fair client study requires Linux"
    );
    let count = trials.len();
    ensure!(
        Path::new(&old).is_absolute() && Path::new(&new).is_absolute(),
        "use absolute CLI paths"
    );
    let hashes = || -> Result<([String; 2], Option<String>)> {
        Ok((
            [
                controls::executable_hash(&old)?,
                controls::executable_hash(&new)?,
            ],
            study.map(FairClient::identity).transpose()?,
        ))
    };
    let (initial, client_hash) = hashes()?;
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
    let mut begin = json!({"baseline":initial[0],"candidate":initial[1],
        "comparison":comparison,"debug_assertions":cfg!(debug_assertions),
        "windows":count,"blocks":blocks,"cases":names,"workers":4});
    if let Some(hash) = &client_hash {
        begin["client"] = json!(hash);
        begin["fair_short"] = json!(if trials[0].case.short == Short::None {
            "none"
        } else {
            "serial"
        });
    }
    println!("startup_begin {begin}");
    let result = timeout(TIME_LIMIT, async {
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
        hashes()? == (initial, client_hash),
        "program changed during startup controls"
    );
    let comparable = result.context("H3 startup controls exceeded four minutes")??;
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

fn check_admissions(report: &Value, end: &Value, tcp: usize, udp: usize) -> Result<()> {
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
        pool["connections_created"] == 1
            && pool["streams_reused"] == tcp + udp - 1
            && pool["idle_replacements"] == 0,
        "pressure or recovery did not use the original H3 connection"
    );
    Ok(())
}

fn study_counts(source: &Value, fields: &[&str]) -> Result<Value> {
    let mut result = json!({});
    for &key in fields {
        result[key] = Value::from(
            source[key]
                .as_u64()
                .with_context(|| format!("missing study count {key}"))?,
        );
    }
    Ok(result)
}

// Report the terminal gauges already read for admission, without another
// request. Never export arbitrary diagnostics or the entire CLI report.
fn study_outcomes(sample: &mut Value, report: &Value, ended: &Value) -> Result<()> {
    let tcp = &report["tcp"];
    sample["tcp"] = study_counts(
        tcp,
        &[
            "requests",
            "active_relays",
            "flows_with_reply",
            "h3_admitted",
            "h2_admitted",
            "websocket_admitted",
            "open_failures",
            "idle_timeouts",
        ],
    )?;
    sample["tcp"]["relay_ends"] = study_counts(
        &tcp["relay_ends"],
        &[
            "graceful",
            "reset",
            "interrupted",
            "idle_timeouts",
            "cancelled",
            "failures_after_reply",
        ],
    )?;
    sample["ended"] = study_counts(
        ended,
        &[
            "tcp_flows",
            "active_flows",
            "active_connections",
            "active_pre_auth",
        ],
    )?;
    ensure!(
        ended["active_flows"] == 0
            && ended["active_connections"] == 0
            && ended["active_pre_auth"] == 0,
        "fairness study did not drain"
    );
    Ok(())
}

async fn measure<'a>(
    exe: &'a OsStr,
    plan: Trial,
    order: usize,
    control: Option<fairness::Control>,
    study: Option<FairClient<'a>>,
) -> Result<Value> {
    let case = plan.case;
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
    let mut p = soak::start_routes(
        &fixture,
        [route, listener],
        true,
        true,
        None,
        program(study.map_or(exe, |mode| mode.executable(exe)), client),
        program(exe, server),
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
    let mut pairs = Vec::new();
    if case.bulk != Bulk::None {
        for index in 0..control.map_or(TARGETS, |setting| setting.streams) {
            let id = layout.as_ref().map_or(index, |l| l.open[index]);
            // Keep the per-writer buffer fixed at the 16-stream reference.
            pairs.push((id, pressure_pair(socks, TARGETS).await?));
        }
    }
    if let Some(l) = &layout {
        pairs.sort_unstable_by_key(|(id, _)| l.spawn_rank(*id));
    }
    // Keep the endpoint limits with the logical stream across permutations.
    let mut send_buffers = vec![[None; 2]; pairs.len()];
    if case.bulk == Bulk::Duplex {
        for (id, (app, target)) in &pairs {
            send_buffers[*id] =
                [app, target].map(|s| socket2::SockRef::from(s).send_buffer_size().ok());
        }
    }
    // Warm-up, idle series, reference transfer, retained stream, pressure and fresh recovery.
    let loaded = if case.short == Short::None { 0 } else { SHORT };
    let tcp = TARGETS + SHORT + 2 + pairs.len() + loaded + 1;
    let mut endpoints = if with_udp {
        Some(udp::Endpoints::prepare(socks, case, plan.app_buffer()).await?)
    } else {
        None
    };
    let host = delivery::Host::sample();
    let ids = [std::process::id(), p.server.child.id(), p.client.child.id()];
    let before = soak::process_clocks(ids)?;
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
        }
        Ok::<_, anyhow::Error>((valid, coverage, records, workers))
    };
    let (observed, files, requests, old_tcp, new_paths, pauses, lag) = tokio::join!(
        udp,
        transfers(
            bulk_start,
            pairs,
            case.bulk,
            layout.as_ref(),
            &send_buffers,
            study.is_some()
        ),
        short_series(socks, start, case.short),
        check_stream(retained, start),
        fresh,
        interrupt(start, case.pause, &p.server),
        timer_lag(start)
    );
    let after = soak::process_clocks(ids)?;
    let elapsed_us = measured.elapsed().as_micros();
    let cpu = std::array::from_fn::<_, 3, _>(|i| after[i].elapsed_ms(before[i]));
    let requests = requests.and_then(|times| {
        if case.short == Short::None {
            Ok(Value::Null)
        } else {
            delivery::short_progress(&times, start, end, true)
        }
    });
    let (valid, coverage, records, workers) = observed?;
    let complete = valid
        && files.is_ok()
        && requests.is_ok()
        && old_tcp.is_ok()
        && new_paths.is_ok()
        && pauses.is_ok()
        && lag.is_ok();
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
    let mut sample = if let Some(endpoints) = endpoints.as_ref().filter(|_| complete) {
        endpoints.summarize(records, start)?
    } else {
        json!({})
    };
    if let Some(bytes) = plan.app_buffer() {
        sample["app_buffer_goal"] = json!(bytes);
    }
    sample["coverage"] = json!(coverage);
    if let Some(evidence) = app_driver {
        sample["app_driver"] = evidence;
    }
    sample["host_delta"] = delta;
    record_sockets(
        &mut sample,
        sockets,
        1,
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
    p.client.stop("-INT").await?;
    soak::wait_for_drained(p.metrics, true).await?;
    let ended = soak::metrics(p.metrics).await?;
    p.server.stop("-INT").await?;
    let stats: Value =
        serde_json::from_slice(&std::fs::read(fixture.directory.path().join("stats.json"))?)?;
    let local = &stats["local"];
    sample["local_errors"] = json!({"udp_invalid":local["udp_invalid"],
        "udp_receive_errors":local["udp_receive_errors"],"udp_send_errors":local["udp_send_errors"]});
    sample["quic"] = transport_metrics(&ended);
    sample["pool"] = stats["h3_pool"].clone();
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
    )
    .and_then(|()| {
        if study.is_some() {
            ensure!(
                stats["configured"]["tcp_preference"] == route.label()
                    && stats["tcp"]["websocket_admitted"] == 0
                    && stats["udp"]["h2_legacy_admitted"] == 0
                    && stats["h3_pool"]["single_stream_peers"] == 0
                    && stats["automatic_selection"]["h3_unavailable"] == 0
                    && stats["automatic_selection"]["h3_cooldown_skips"] == 0
                    && stats["automatic_selection"]["h3_udp_unsupported"] == 0,
                "unexpected study route or fallback"
            );
            study_outcomes(&mut sample, &stats, &ended)?;
            if !with_udp {
                ensure!(
                    stats["udp"]["received"] == 1
                        && stats["udp"]["queued"] == 1
                        && stats["udp"]["target_replies"] == 1
                        && stats["udp"]["delivered_to_socket"] == 1
                        && stats["h3_datagrams"]["datagrams_sent"] == 1
                        && stats["h3_datagrams"]["datagrams_received"] == 1
                        && ended["h3_finished_datagrams_received"] == 1
                        && ended["h3_to_target"] == 1
                        && ended["h3_from_target"] == 1
                        && ended["h3_finished_datagrams_sent"] == 1,
                    "missing or additional UDP recovery traffic"
                );
            }
        }
        Ok(())
    });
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
        if study.is_some() {
            ensure!(
                sample["associations"] == 1
                    && rows.len() == TARGETS
                    && probes == (TARGETS + 1) as u64
                    && rows.iter().enumerate().all(|(id, row)| row["target"] == id
                        && row["app"] == 0
                        && row["udp"]["sent_in_window"] == window::MESSAGES),
                "missing numbered pressure or recovery probes"
            );
        }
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
            (case.short == Short::None || sample["short"]["in_window"] == SHORT)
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
async fn short_series(socks: SocketAddr, start: Instant, mode: Short) -> Result<Vec<ShortRequest>> {
    if mode == Short::None {
        return Ok(Vec::new());
    }
    let first = start + Duration::from_millis(150);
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
        let task = async move { (id, efficiency::observed_echo(socks, id, due).await) };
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
    times.sort_unstable_by_key(|t| t.id);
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
    study: bool,
) -> Result<Value> {
    if load == Bulk::None {
        return Ok(Value::Null);
    }
    let count = layout.map_or(TARGETS, |l| l.control.streams);
    ensure!(pairs.len() == count, "missing admitted TCP stream");
    let active = layout.map_or([true; 2], |l| l.control.send);
    let deadline = start + layout.map_or(LOAD, |l| l.control.duration);
    let mut jobs = JoinSet::new();
    for (rank, (i, (a, b))) in pairs.into_iter().enumerate() {
        if let Some(l) = layout.filter(|_| study) {
            ensure!(l.spawn[rank] == i, "unexpected task submission order");
        }
        for (stream, direction) in [(a, 2 * i), (b, 2 * i + 1)] {
            let send = active[direction % 2];
            jobs.spawn(async move {
                sleep_until(start.into()).await;
                let began = Instant::now();
                let counts = if study {
                    let until = if send { deadline } else { began };
                    let (sent, received, verified) = window::transfer_at(
                        stream,
                        until,
                        window::segment_cutoffs(start, deadline),
                        direction as u8,
                        false,
                    )
                    .await?;
                    (sent, received, Some(verified[2]), Some(verified))
                } else if load == Bulk::Paced {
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
                    (n, n, None, None)
                } else {
                    // An expired write deadline half-closes this endpoint
                    // immediately. Its reader still verifies every peer block.
                    let until = if send { deadline } else { began };
                    let (sent, received, in_load) =
                        window::transfer_until(stream, until, deadline, direction as u8, false)
                            .await?;
                    (sent, received, Some(in_load), None)
                };
                Ok::<_, anyhow::Error>((direction, counts, began, Instant::now()))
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
        let (app, (up, down, down_in_load, down_cuts), a, sent) = pair[0];
        let (target, (sent_back, received, up_in_load, up_cuts), b, back) = pair[1];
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
            if study {
                let up_cuts = up_cuts.context("missing upload cutoffs")?;
                let down_cuts = down_cuts.context("missing download cutoffs")?;
                ensure!(
                    up_cuts.is_sorted()
                        && up_cuts[2] <= up
                        && down_cuts.is_sorted()
                        && down_cuts[2] <= down,
                    "inconsistent verified bytes at cutoff"
                );
                row["up_verified_cutoffs"] = json!(up_cuts);
                row["down_verified_cutoffs"] = json!(down_cuts);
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
fn fair_study_pins_the_client_or_matches_each_server() -> Result<()> {
    let old = OsStr::new("old");
    let new = OsStr::new("new");
    let fixed = OsStr::new(if cfg!(windows) { r"C:\fixed" } else { "/fixed" });
    let original = schedule("fair-forward,fair-open,fair-spawn,fair-both", 1)?;
    for (send, udp, duration) in [
        ([false, true], false, 3 * LOAD),
        ([false, true], false, LOAD),
        ([true, false], false, LOAD),
        ([true; 2], false, LOAD),
        ([true; 2], true, LOAD),
    ] {
        let control = fairness::Control {
            streams: TARGETS,
            send,
            udp,
            duration,
        };
        for (client, short, requests) in [
            (fixed, "serial", Short::Serial),
            (fixed, "none", Short::None),
            (OsStr::new("matching"), "serial", Short::Serial),
            (OsStr::new("matching"), "none", Short::None),
        ] {
            let mut trials = original.clone();
            let study = FairClient::selected(
                &mut trials,
                Some(control),
                Some(client),
                Some(OsStr::new(short)),
            )?
            .context("missing fairness study")?;
            for (a, b) in original.iter().zip(&trials) {
                assert_eq!((a.name, a.slot, a.candidate), (b.name, b.slot, b.candidate));
                assert_eq!(b.case, a.case.requests(requests));
                let server = if b.candidate { new } else { old };
                assert_eq!(
                    study.executable(server),
                    if client == fixed { fixed } else { server }
                );
            }
        }
    }
    assert_eq!(FairClient::Matching.identity()?, "matching");
    Ok(())
}

#[test]
fn fair_study_rejects_incomplete_or_unrelated_controls() -> Result<()> {
    let client = Some(OsStr::new("matching"));
    let serial = Some(OsStr::new("serial"));
    let mixed = fairness::Control {
        streams: TARGETS,
        send: [true; 2],
        udp: true,
        duration: LOAD,
    };
    let mut plain = schedule("one,auto,auto-one", 1)?;
    ensure!(FairClient::selected(&mut plain, None, None, None)?.is_none());
    ensure!(FairClient::selected(&mut plain, None, client, serial).is_err());
    let mut trials = schedule("fair-forward", 1)?;
    ensure!(FairClient::selected(&mut trials, Some(mixed), None, None)?.is_none());
    for (path, short) in [
        (None, serial),
        (client, None),
        (Some(OsStr::new("relative")), serial),
        (client, Some(OsStr::new("scheduled"))),
    ] {
        ensure!(FairClient::selected(&mut trials, Some(mixed), path, short).is_err());
    }
    for (name, blocks, control) in [
        ("fair-forward", 2, mixed),
        (
            "fair-forward",
            1,
            fairness::Control {
                streams: 32,
                ..mixed
            },
        ),
        (
            "fair-forward",
            1,
            fairness::Control {
                duration: 3 * LOAD,
                ..mixed
            },
        ),
        ("fair-scheduled", 1, mixed),
    ] {
        let mut trials = schedule(name, blocks)?;
        ensure!(FairClient::selected(&mut trials, Some(control), client, serial).is_err());
    }
    let mut mixed_shuffle = schedule("fair-shuffle-open,fair-shuffle-spawn", 1)?;
    ensure!(FairClient::selected(&mut mixed_shuffle, Some(mixed), client, serial)?.is_some());
    Ok(())
}

#[test]
fn fair_study_requires_reported_clean_ends_and_drained_peers() -> Result<()> {
    let mut ended =
        json!({"tcp_flows":68,"active_flows":0,"active_connections":0,"active_pre_auth":0});
    // The sixteen upload-only relays have no application reply.
    let mut report = json!({
        "version":"1.16.0",
        "tcp":{"requests":68,"flows_with_reply":52,"h3_admitted":68,"h2_admitted":0,
            "websocket_admitted":0,"open_failures":0,"idle_timeouts":0,"active_relays":0,
            "last_failure":"excluded",
            "relay_ends":{"graceful":68,"reset":0,"cancelled":0,"idle_timeouts":0,
            "interrupted":0,"failures_after_reply":0}},
        "udp":{"h3_native_admitted":1,"h2_reliable_admitted":0,"open_failures":0},
        "h3_datagrams":{"finished_traffic":true},
        "h3_pool":{"connections_created":1,"streams_reused":68,"idle_replacements":0}
    });
    let mut evidence = json!({});
    check_admissions(&report, &ended, 68, 1)?;
    study_outcomes(&mut evidence, &report, &ended)?;
    ensure!(evidence["tcp"].get("last_failure").is_none() && evidence["ended"] == ended);
    let mut broken = report.clone();
    broken["tcp"].as_object_mut().unwrap().remove("relay_ends");
    ensure!(study_outcomes(&mut evidence, &broken, &ended).is_err());
    for end in ["reset", "cancelled", "interrupted"] {
        let mut broken = report.clone();
        broken["tcp"]["relay_ends"]["graceful"] = json!(67);
        broken["tcp"]["relay_ends"][end] = json!(1);
        ensure!(check_admissions(&broken, &ended, 68, 1).is_err());
    }
    for field in ["active_flows", "active_connections", "active_pre_auth"] {
        ended[field] = json!(1);
        ensure!(study_outcomes(&mut evidence, &report, &ended).is_err());
        ended[field] = json!(0);
    }
    report["tcp"]["flows_with_reply"] = json!("52");
    ensure!(study_outcomes(&mut evidence, &report, &ended).is_err());
    Ok(())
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
fn automatic_controls_require_native_admission_and_original_pool() -> Result<()> {
    let ended = json!({"tcp_flows":100});
    let mut report = json!({
        "version":"1.12.0",
        "tcp":{"h3_admitted":100,"h2_admitted":0,"open_failures":0,"active_relays":0,"idle_timeouts":0,"requests":100},
        "udp":{"h3_native_admitted":17,"h2_reliable_admitted":0,"open_failures":0},
        "h3_datagrams":{"finished_traffic":true},
        "h3_pool":{"connections_created":1,"streams_reused":116,"idle_replacements":0}
    });
    check_admissions(&report, &ended, 100, 17)?;
    report["udp"]["h2_reliable_admitted"] = json!(1);
    ensure!(check_admissions(&report, &ended, 100, 17).is_err());
    report["udp"]["h2_reliable_admitted"] = json!(0);
    report["h3_pool"]["connections_created"] = json!(2);
    ensure!(check_admissions(&report, &ended, 100, 17).is_err());
    report["h3_pool"]["connections_created"] = json!(1);
    report["udp"]["h3_native_admitted"] = json!(1);
    report["h3_pool"]["streams_reused"] = json!(100);
    check_admissions(&report, &ended, 100, 1)?;
    ensure!(check_admissions(&report, &ended, 100, 17).is_err());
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
