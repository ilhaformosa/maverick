//! Manual H2 upload study. Fresh loopback endpoints per position.
use super::*;
use serde_json::{json, Value};

#[path = "h2_direct.rs"]
mod h2_direct;
#[path = "h2_interval.rs"]
mod h2_interval;

// File-backed, idle interval in ms, require retirement before the final stream.
const CASES: [(bool, u64, bool); 6] = [
    (true, 500, false),
    (false, 500, false),
    (true, 0, false),
    (true, 125, false),
    (true, 2000, false),
    (true, 2000, true),
];

#[path = "h2_segment.rs"]
mod h2_segment;

// The reference uses the previous upload algorithm. The detail control
// changes only the driver. The other two H2 arms share a study binary.
const MODES: [&str; 5] = ["reference", "detail", "off", "on", "plain"];
const CLOCK: &str = "MAVERICK_H2_CLOCK_NS";

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
struct Position {
    wave: usize,
    case: usize,
    slot: usize,
    mode: &'static str,
}

fn schedule(smoke: bool) -> Vec<Position> {
    let mut list = Vec::new();
    for wave in 0..6 {
        for i in 0..CASES.len() {
            let reverse = wave % 2 == 1;
            let case = if reverse { CASES.len() - 1 - i } else { i };
            let mut modes = MODES.to_vec();
            modes.rotate_left((case + wave / 2) % MODES.len());
            // Keep the original sequence, pairing each plain control with
            // a copy using the same read probe as the observed H2 client.
            if case != 5 {
                let direct = modes.iter().position(|m| *m == "plain").unwrap();
                modes.insert(direct + 1, "bridge");
            }
            if reverse {
                modes.reverse();
            }
            // The three-pair forwarder has no retained outer connection.
            // There is no analogous forced H2 retirement for this control.
            for (slot, mode) in modes
                .into_iter()
                .filter(|m| case != 5 || *m != "plain")
                .enumerate()
            {
                if smoke
                    && (wave > 0
                        || !(case == 0 || mode == ["on", "on", "on", "plain", "off", "on"][case]))
                {
                    continue;
                }
                list.push(Position {
                    wave,
                    case,
                    slot,
                    mode,
                });
            }
        }
    }
    list
}

#[test]
fn h2_idle_schedule_preserves_program_and_connection_controls() {
    let jobs = schedule(false);
    assert_eq!(jobs.len(), 204);
    assert_eq!(schedule(true).len(), 11);
    for pair in jobs.as_chunks::<68>().0 {
        for (a, b) in pair[..34].iter().zip(pair[34..].iter().rev()) {
            assert_eq!((a.case, a.mode), (b.case, b.mode));
            assert_eq!(a.wave + 1, b.wave);
            assert_eq!(a.slot + b.slot, if a.case == 5 { 3 } else { 5 });
        }
    }
    for (i, position) in jobs.iter().enumerate().filter(|(_, x)| x.mode == "bridge") {
        let other = jobs[if position.wave % 2 == 0 { i - 1 } else { i + 1 }];
        assert_eq!(
            (other.wave, other.case, other.mode),
            (position.wave, position.case, "plain")
        );
        assert_ne!(position.case, 5);
    }
    assert_eq!(jobs.iter().filter(|x| x.mode == "bridge").count(), 30);
    for mode in MODES {
        assert_eq!(
            jobs.iter().filter(|p| p.mode == mode).count(),
            if mode == "plain" { 30 } else { 36 }
        );
    }
    assert_eq!(CASES[4].1, CASES[5].1);
    assert_ne!(CASES[4].2, CASES[5].2);
}

fn command(exe: &std::ffi::OsStr, origin: u64, observe: bool) -> Command {
    let mut cmd = Command::new(exe);
    if observe {
        cmd.env(CLOCK, origin.to_string());
    } else {
        cmd.env_remove(CLOCK);
    }
    cmd
}

type Copies = JoinSet<Result<Option<h2_direct::Record>>>;

async fn pair(
    proxy: Option<SocketAddr>,
    tasks: &mut Copies,
    observe: Option<maverick_core::grpc::StudyClock>,
) -> Result<(TcpStream, TcpStream)> {
    if let Some(proxy) = proxy {
        return socks_pair(proxy).await;
    }
    let (app, left) = local_pair().await?;
    let (a, b) = local_pair().await?;
    let (right, target) = local_pair().await?;
    tasks.spawn(async move {
        if let Some(clock) = observe {
            Ok(Some(h2_direct::observed(left, a, clock).await?))
        } else {
            forward(left, a).await?;
            Ok(None)
        }
    });
    tasks.spawn(async move {
        forward(right, b).await?;
        Ok(None)
    });
    Ok((app, target))
}

async fn finish_forwarding(
    tasks: &mut Copies,
    readings: &mut Vec<h2_direct::Record>,
) -> Result<()> {
    while let Some(r) = tasks.join_next().await {
        if let Some(record) = r?? {
            readings.push(record);
        }
    }
    Ok(())
}

fn check_paths(rows: &mut [Value], work: usize, width: usize) -> Result<()> {
    ensure!(rows.len() == work, "missing H2 path");
    rows.sort_unstable_by_key(|v| v[0].as_u64());
    for (i, record) in rows.iter().enumerate() {
        let events = record[4].as_array().context("missing frame series")?;
        let expected = if i == 2 { 2 * MIB } else { 4 * MIB };
        let mut prev = 0;
        for row in events {
            let bytes = row[0].as_u64().context("missing payload length")?;
            ensure!(
                bytes > prev && row.as_array().is_some_and(|x| x.len() == width),
                "invalid H2 byte boundary"
            );
            prev = bytes;
        }
        ensure!(prev == expected as u64, "wrong H2 byte total");
    }
    Ok(())
}

#[test]
fn h2_path_requires_the_warmup_and_each_full_payload() {
    let mut rows =
        [4, 2, 4].map(|n| json!([if n == 2 { 2 } else { 1 }, 3, 0, 0, [[n * MIB, 1, 1, 1, 2]]]));
    assert!(check_paths(&mut rows, 3, 5).is_ok());
    assert!(check_paths(&mut rows, 3, 8).is_err());
    rows[2][4][0][0] = json!(4 * MIB);
    assert!(check_paths(&mut rows, 3, 5).is_err());
}

#[tokio::test]
async fn direct_read_probe_preserves_both_directions_and_close() -> Result<()> {
    use maverick_core::grpc::StudyClock;
    let origin = StudyClock::origin().context("missing host reference")?;
    let clock = StudyClock::at(origin).context("invalid driver timing")?;
    let mut jobs = Copies::new();
    let mut records = Vec::new();
    for observe in [None, Some(clock)] {
        timeout(Duration::from_secs(5), async {
            let sockets = pair(None, &mut jobs, observe).await?;
            exchange(sockets, 4 * MIB, BLOCK + 1, 0).await?;
            finish_forwarding(&mut jobs, &mut records).await
        })
        .await??;
        assert_eq!(records.len(), usize::from(observe.is_some()));
    }
    let mut rows = [records.pop().unwrap().json()];
    check_paths(&mut rows, 1, 24)?;
    for block in rows[0][4].as_array().unwrap() {
        assert_eq!(block[1], block[12]);
        assert_eq!(block[2], block[17]);
        assert_eq!(block[8].as_u64().unwrap(), block[9].as_u64().unwrap() + 1);
        assert!((3..8).all(|i| block[i] == 0));
    }
    Ok(())
}

async fn window(
    exe: &std::ffi::OsStr,
    at: Position,
    repeats: usize,
    stage: &mut usize,
) -> Result<Value> {
    use maverick_core::grpc::StudyClock;
    let (file, idle, expire) = CASES[at.case];
    let source = h2_interval::Source::prepare(file)?;
    let origin = StudyClock::origin().context("missing host reference")?;
    let clock = StudyClock::at(origin).context("invalid driver timing")?;
    let on = at.mode == "on";
    let bridge = (at.mode == "bridge").then_some(clock);
    let mut readings = Vec::new();
    let mut processes = if at.mode == "plain" || bridge.is_some() {
        None
    } else {
        let f = Fixture::for_transport(false, 16)?;
        let (server, metrics) =
            soak::prepare_routes(&f, [LoadRoute::H2; 2], true, None, command(exe, origin, on))
                .await?;
        let dir = f.directory.path();
        if expire {
            let path = dir.join("client.yaml");
            let text = std::fs::read_to_string(&path)?;
            let from = "  idle_timeout_secs: 10\n";
            ensure!(text.matches(from).count() == 1);
            std::fs::write(path, text.replace(from, "  idle_timeout_secs: 1\n"))?;
        }
        let mut client = Cli::spawn_command(
            command(exe, origin, on),
            dir,
            "client",
            "client.yaml",
            &["--report", "stats.json"],
            None,
        )?;
        let socks = client.ready(SOCKS_READY).await?;
        client.ready(HTTP_READY).await?;
        Some((client, server, socks, metrics, f))
    };
    let socks = processes.as_ref().map(|v| v.2);
    let mut jobs = JoinSet::new();
    let mut phases = Vec::new();
    let mut previous = None;
    let mut active = None;
    let mut work = 0;
    for phase in 0..4 {
        *stage = 1 + phase;
        if phase == 2 {
            exchange(pair(socks, &mut jobs, bridge).await?, 2 * MIB, 0, 0).await?;
            finish_forwarding(&mut jobs, &mut readings).await?;
            work += 1;
        }
        if phase == 3 {
            if let Some(v) = &processes {
                soak::wait_for_flows(v.3).await?;
            }
            tokio::time::sleep(Duration::from_millis(idle)).await;
            if let Some(v) = &processes {
                let state = soak::metrics(v.3).await?;
                let n = state["active_connections"]
                    .as_u64()
                    .context("missing connections")?;
                ensure!(
                    n == u64::from(!expire) && state["active_flows"] == 0,
                    "unexpected idle state"
                );
                active = Some(n);
            }
        }
        let mut batch = Vec::new();
        let cpu = || -> Result<Vec<soak::ProcessTime>> {
            if let Some(v) = &processes {
                Ok(
                    soak::process_clocks([v.0.child.id(), v.1.child.id(), std::process::id()])?
                        .to_vec(),
                )
            } else {
                Ok(soak::process_clocks([std::process::id()])?.to_vec())
            }
        };
        let before = cpu()?;
        let count = if phase == 2 { repeats } else { 1 };
        for _ in 0..count {
            let open = Instant::now();
            let gap = previous.map(|last| open.duration_since(last).as_micros());
            let (app, target) = pair(socks, &mut jobs, bridge).await?;
            let setup = open.elapsed().as_micros();
            let stats = if at.mode == "reference" {
                source.upload(target, app).await?
            } else {
                h2_segment::upload(&source, target, app, &clock).await?
            };
            let done = Instant::now();
            previous = Some(done);
            finish_forwarding(&mut jobs, &mut readings).await?;
            batch.push(json!({"gap_us":gap,"setup_us":setup,"full_us":done.duration_since(open).as_micros(),"io":stats}));
            work += 1;
        }
        let cpu: Vec<_> = cpu()?
            .into_iter()
            .zip(before)
            .map(|(a, b)| a.elapsed_ms(b))
            .collect();
        phases.push(json!({"phase":phase,"samples":batch,"cpu_ms":cpu}));
    }
    *stage = 5;
    let (pool, client_rows, server_rows) = if let Some((mut client, mut server, _, metrics, f)) =
        processes.take()
    {
        let dir = f.directory.path();
        let state = soak::metrics(metrics).await?;
        ensure!(
            state["tcp_flows"] == work
                && state["active_connections"] == 1
                && state["h3_packet_queue_drops"] == 0
        );
        soak::wait_for_flows(metrics).await?;
        client.stop("-INT").await?;
        let (summary, mut client_rows) = client.study_rows()?;
        let pool = summary.context("missing pool summary")?.counts;
        let created = if expire { 2 } else { 1 };
        ensure!(
            pool["connections_created"] == created
                && pool["streams_opened"] == work
                && pool["streams_reused"] == work - created
                && pool["reconnects"] == created - 1
                && pool["idle_retirements"] == created - 1,
            "unexpected H2 pool history"
        );
        for key in [
            "stream_open_failures",
            "readiness_failures",
            "handshake_timeouts",
            "timeout_retirements",
            "closed_retirements",
        ] {
            ensure!(pool[key] == 0, "unexpected H2 failure");
        }
        soak::wait_for_drained(metrics, true).await?;
        server.stop("-INT").await?;
        let (_, mut server_rows) = server.study_rows()?;
        let report: Value = serde_json::from_slice(&std::fs::read(dir.join("stats.json"))?)?;
        let tcp = &report["tcp"];
        ensure!(tcp["h2_admitted"] == work && tcp["h3_admitted"] == 0 && tcp["open_failures"] == 0);
        soak::check_relay_ends(&report, work)?;
        *stage = 6;
        let goal = if on { work } else { 0 };
        check_paths(&mut client_rows, goal, 24)?;
        check_paths(&mut server_rows, goal, 5)?;
        (pool, client_rows, server_rows)
    } else {
        let mut local: Vec<_> = readings.into_iter().map(h2_direct::Record::json).collect();
        check_paths(&mut local, if bridge.is_some() { work } else { 0 }, 24)?;
        (Value::Null, local, vec![])
    };
    Ok(
        json!({"file":file,"idle_ms":idle,"retire":expire,"active_before_resume":active,
        "phases":phases,"pool":pool,"flows":work,"clock":clock.finish(),
        "client":client_rows,"server":server_rows}),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual interleaved H2 idle upload and connection controls"]
async fn ordered_h2_idle() -> Result<()> {
    let smoke = std::env::var_os("MAVERICK_H2_SMOKE").is_some();
    ensure!(smoke || !cfg!(debug_assertions), "release driver required");
    ensure!(
        std::env::var_os("TOKIO_WORKER_THREADS").is_none() && std::env::var_os(CLOCK).is_none()
    );
    let files = [
        std::env::var_os("MAVERICK_BASELINE_CLI").context("missing stable CLI")?,
        std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing candidate CLI")?,
    ];
    let hashes = || -> Result<Vec<String>> {
        files
            .iter()
            .map(|p| {
                ensure!(Path::new(p).is_absolute());
                use std::fmt::Write as _;
                let mut hash = String::new();
                for byte in Sha256::digest(std::fs::read(p)?) {
                    write!(&mut hash, "{byte:02x}")?;
                }
                Ok(hash)
            })
            .collect()
    };
    let ids = hashes()?;
    ensure!(ids[0] != ids[1]);
    let list = schedule(smoke);
    let repeats = if smoke { 1 } else { 16 };
    println!(
        "h2idle_begin {}",
        json!({"programs":ids,"windows":list.len(),"smoke":smoke,"repeats":repeats})
    );
    std::io::stdout().flush()?;
    for (index, at) in list.iter().copied().enumerate() {
        let before = host_context::sample()?;
        let study = usize::from(matches!(at.mode, "off" | "on"));
        let mut stage = 0;
        let sample = timeout(
            Duration::from_secs(20),
            window(&files[study], at, repeats, &mut stage),
        )
        .await
        .context("H2 position timed out")
        .and_then(|v| v)
        .inspect_err(|_| println!("h2idle_aborted {}", json!({"index":index,"stage":stage})))?;
        let after = host_context::sample()?;
        println!(
            "h2idle_window {}",
            json!({"index":index,"wave":at.wave,"case":at.case,"slot":at.slot,
            "mode":at.mode,"before":before,"after":after,"sample":sample})
        );
        std::io::stdout().flush()?;
    }
    ensure!(hashes()? == ids, "H2 programs changed");
    println!("h2idle_complete {}", json!({"windows":list.len()}));
    Ok(())
}
