//! Manual H2 upload study. Each position starts a new client and server.
use super::*;
use serde_json::{json, Value};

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

// First pair each program with itself, then exchange both comparison orders.
const WAVES: [[usize; 4]; 7] = [
    [0, 0, 0, 0],
    [1, 1, 1, 1],
    [2, 2, 2, 2],
    [0, 1, 1, 0],
    [1, 2, 2, 1],
    [1, 0, 0, 1],
    [2, 1, 1, 2],
];

fn schedule(smoke: bool) -> Vec<(usize, usize, usize, usize)> {
    if smoke {
        return vec![(0, 0, 0, 0), (1, 5, 0, 1), (2, 1, 0, 2)];
    }
    let mut list = Vec::new();
    for (wave, order) in WAVES.iter().enumerate() {
        for i in 0..CASES.len() {
            let case = if matches!(wave, 1 | 5 | 6) {
                CASES.len() - 1 - i
            } else {
                i
            };
            for (slot, &program) in order.iter().enumerate() {
                list.push((wave, case, slot, program));
            }
        }
    }
    list
}

#[test]
fn h2_idle_schedule_preserves_program_and_connection_controls() {
    let list = schedule(false);
    assert_eq!(list.len(), 168);
    for (case, _) in CASES.iter().enumerate() {
        let arms: Vec<_> = list.iter().filter(|t| t.1 == case).map(|t| t.3).collect();
        assert_eq!(&arms[..12], &[0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2]);
        assert_eq!(
            &arms[12..],
            &[0, 1, 1, 0, 1, 2, 2, 1, 1, 0, 0, 1, 2, 1, 1, 2]
        );
    }
    assert_eq!(CASES[4].1, CASES[5].1);
    assert_ne!(CASES[4].2, CASES[5].2);
}

async fn window(exe: &std::ffi::OsStr, case: usize, repeats: usize) -> Result<Value> {
    let (file, idle, expire) = CASES[case];
    let source = h2_interval::Source::prepare(file)?;
    let f = Fixture::for_transport(false, 16)?;
    let (mut server, metrics) =
        soak::prepare_routes(&f, [LoadRoute::H2; 2], true, None, Command::new(exe)).await?;
    let dir = f.directory.path();
    if expire {
        let path = dir.join("client.yaml");
        let text = std::fs::read_to_string(&path)?;
        let from = "  idle_timeout_secs: 10\n";
        ensure!(text.matches(from).count() == 1);
        std::fs::write(path, text.replace(from, "  idle_timeout_secs: 1\n"))?;
    }
    let mut client = Cli::spawn_command(
        Command::new(exe),
        dir,
        "client",
        "client.yaml",
        &["--report", "stats.json"],
        None,
    )?;
    let socks = client.ready(SOCKS_READY).await?;
    client.ready(HTTP_READY).await?;
    let ids = [client.child.id(), server.child.id(), std::process::id()];
    let mut phases = Vec::new();
    let mut previous = None;
    let mut active = None;
    let mut work = 0;
    for phase in 0..4 {
        if phase == 2 {
            exchange(socks_pair(socks).await?, 2 * MIB, 0, 0).await?;
            work += 1;
        }
        if phase == 3 {
            soak::wait_for_flows(metrics).await?;
            tokio::time::sleep(Duration::from_millis(idle)).await;
            let state = soak::metrics(metrics).await?;
            let n = state["active_connections"]
                .as_u64()
                .context("missing connections")?;
            ensure!(
                n == u64::from(!expire) && state["active_flows"] == 0,
                "unexpected idle state"
            );
            active = Some(n);
        }
        let mut batch = Vec::new();
        let before = soak::process_clocks(ids)?;
        let count = if phase == 2 { repeats } else { 1 };
        for _ in 0..count {
            let open = Instant::now();
            let gap = previous.map(|last| open.duration_since(last).as_micros());
            let (app, target) = socks_pair(socks).await?;
            let setup = open.elapsed().as_micros();
            let stats = source.upload(target, app).await?;
            let done = Instant::now();
            previous = Some(done);
            batch.push(json!({"gap_us":gap,"setup_us":setup,"full_us":done.duration_since(open).as_micros(),"io":stats}));
            work += 1;
        }
        let after = soak::process_clocks(ids)?;
        let cpu = [0, 1, 2].map(|i| after[i].elapsed_ms(before[i]));
        phases.push(json!({"phase":phase,"samples":batch,"cpu_ms":cpu}));
    }
    let state = soak::metrics(metrics).await?;
    ensure!(
        state["tcp_flows"] == work
            && state["active_connections"] == 1
            && state["h3_packet_queue_drops"] == 0
    );
    soak::wait_for_flows(metrics).await?;
    client.stop("-INT").await?;
    let pool = client
        .reader
        .take()
        .context("missing reader")?
        .join()
        .map_err(|_| anyhow::anyhow!("pool reader failed"))?
        .context("missing pool summary")?
        .counts;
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
    let report: Value = serde_json::from_slice(&std::fs::read(dir.join("stats.json"))?)?;
    let tcp = &report["tcp"];
    ensure!(tcp["h2_admitted"] == work && tcp["h3_admitted"] == 0 && tcp["open_failures"] == 0);
    soak::check_relay_ends(&report, work)?;
    Ok(
        json!({"file":file,"idle_ms":idle,"retire":expire,"active_before_resume":active,
        "phases":phases,"pool":pool,"flows":work}),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual interleaved H2 idle upload and connection controls"]
async fn ordered_h2_idle() -> Result<()> {
    let smoke = std::env::var_os("MAVERICK_H2_SMOKE").is_some();
    ensure!(smoke || !cfg!(debug_assertions), "release driver required");
    ensure!(std::env::var_os("TOKIO_WORKER_THREADS").is_none());
    let files = [
        std::env::var_os("MAVERICK_OLD_CLI").context("missing older CLI")?,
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
    ensure!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
    let list = schedule(smoke);
    let repeats = if smoke { 1 } else { 16 };
    println!(
        "h2idle_begin {}",
        json!({"programs":ids,"windows":list.len(),"smoke":smoke,"repeats":repeats})
    );
    for (index, (wave, case, slot, program)) in list.iter().copied().enumerate() {
        let before = host_context::sample()?;
        let sample = timeout(
            Duration::from_secs(20),
            window(&files[program], case, repeats),
        )
        .await
        .context("H2 position timed out")
        .and_then(|v| v)
        .inspect_err(|_| println!("h2idle_aborted {}", json!({"index":index})))?;
        let after = host_context::sample()?;
        println!(
            "h2idle_window {}",
            json!({"index":index,"wave":wave,"case":case,"slot":slot,"program":program,
            "before":before,"after":after,"sample":sample})
        );
    }
    ensure!(hashes()? == ids, "H2 programs changed");
    println!("h2idle_complete {}", json!({"windows":list.len()}));
    Ok(())
}
