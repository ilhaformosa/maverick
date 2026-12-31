//! One fixed-size position per supervised process. Both programs use the
//! ordinary one-socket workload and retain all pressure and cleanup checks.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    NowTu,
    NowUt,
    NowT,
    NowU,
    IdleTu,
    IdleUt,
    PeerCold,
    PeerWarm,
}

const MODES: [Mode; 12] = [
    Mode::NowTu,
    Mode::NowUt,
    Mode::NowT,
    Mode::NowU,
    Mode::IdleTu,
    Mode::IdleUt,
    Mode::PeerCold,
    Mode::PeerWarm,
    Mode::NowTu,
    Mode::NowUt,
    Mode::IdleTu,
    Mode::IdleUt,
];

impl Mode {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::NowTu => "now-tu",
            Self::NowUt => "now-ut",
            Self::NowT => "now-t",
            Self::NowU => "now-u",
            Self::IdleTu => "idle-tu",
            Self::IdleUt => "idle-ut",
            Self::PeerCold => "peer-cold-ut",
            Self::PeerWarm => "peer-warm-ut",
        }
    }

    pub(super) fn idle(self) -> bool {
        matches!(self, Self::IdleTu | Self::IdleUt)
    }

    pub(super) fn tcp(self) -> bool {
        self != Self::NowU
    }

    pub(super) fn udp(self) -> bool {
        self != Self::NowT
    }
}

fn position(order: usize) -> Result<(Trial, Mode)> {
    let n = MODES.len();
    let block = order / (4 * n);
    ensure!(block < 2, "unexpected position");
    let pass = order / (2 * n) % 2;
    let i = order / 2 % n;
    let j = order % 2;
    let group = (block + if pass == 0 { i } else { n - 1 - i }) % n;
    let (name, case) = if group < 8 {
        ("auto-one", AUTO_ONE)
    } else {
        ("one", ONE)
    };
    Ok((
        Trial {
            name,
            case,
            block,
            slot: 2 * pass + j,
            candidate: !(block + group + pass + j).is_multiple_of(2),
        },
        MODES[group],
    ))
}

pub(in crate::bulk) async fn run() -> Result<()> {
    ensure!(
        cfg!(all(target_os = "macos", target_arch = "aarch64"))
            && std::env::var("RUNNER_ENVIRONMENT")? == "github-hosted"
            && std::env::var("MAVERICK_STAGE_RECOVERY")? == "true"
            && std::env::var_os("TOKIO_WORKER_THREADS").is_none()
    );
    let order = std::env::var("MAVERICK_RECOVERY_POSITION")?.parse::<usize>()?;
    let (plan, mode) = position(order)?;
    let exe = std::env::var_os("MAVERICK_RECOVERY_CLI").context("missing program")?;
    ensure!(Path::new(&exe).is_absolute());
    let digest = controls::executable_hash(&exe)?;
    ensure!(digest == std::env::var("MAVERICK_RECOVERY_HASH")?);
    plan.emit(
        "recovery_begin",
        order,
        &json!({"mode":mode.name(),"cli":digest,
        "debug_assertions":cfg!(debug_assertions),"workers":4}),
    );
    let result = timeout(
        Duration::from_secs(20),
        measure_with_recovery(&exe, plan, order, None, Some(mode)),
    )
    .await;
    ensure!(
        controls::executable_hash(&exe)? == digest,
        "program changed during recovery"
    );
    let sample = result
        .context("recovery window timed out")
        .and_then(|value| value)
        .inspect_err(|_| plan.emit("startup_aborted", order, &Value::Null))?;
    plan.emit("recovery_window", order, &sample);
    ensure!(sample["comparable"] == true, "incomplete pressure evidence");
    Ok(())
}

pub(super) struct Peer {
    pub client: Cli,
    pub socks: SocketAddr,
    pub held: Option<Held>,
}

pub(super) struct Held {
    pair: Pair,
    before: [Instant; 2],
    first: [u8; 2],
    active: [u64; 2],
}

// Split the previous 4096 bytes per direction across two distinct
// exchanges on the same stream. Neither marker runs during pressure.
const HALF: usize = 2048;

async fn mark((app, target): &mut Pair, id: u8) -> Result<[u8; 2]> {
    let mut request = [0; HALF];
    let mut reply = [0; HALF];
    app.write_all(&[id; HALF]).await?;
    target.read_exact(&mut request).await?;
    ensure!(request == [id; HALF], "incorrect held request");
    target.write_all(&[!id; HALF]).await?;
    app.read_exact(&mut reply).await?;
    ensure!(reply == [!id; HALF], "incorrect held reply");
    Ok([request[0], reply[0]])
}

impl Held {
    pub(super) async fn finish(mut self, start: Instant) -> Result<Value> {
        let began = Instant::now();
        ensure!(self.before[1] < start && began >= start + LOAD);
        let last = mark(&mut self.pair, 5).await?;
        let verified = Instant::now();
        let (app, target) = &mut self.pair;
        app.shutdown().await?;
        let app_closed = Instant::now();
        target.shutdown().await?;
        let target_closed = Instant::now();
        let app_end = app.read(&mut [0]).await?;
        let app_done = Instant::now();
        let target_end = target.read(&mut [0]).await?;
        let target_done = Instant::now();
        ensure!(
            app_end == 0 && target_end == 0,
            "extra bytes on held stream"
        );
        let lead_ns = self.before.map(|at| start.duration_since(at).as_nanos());
        let after_ns = [
            began,
            verified,
            app_closed,
            target_closed,
            app_done,
            target_done,
        ]
        .map(|at| at.duration_since(start).as_nanos());
        Ok(
            json!({"markers":[self.first,last],"bytes_each_way_per_marker":HALF,
            "active_before":self.active,"eof_bytes":[app_end,target_end],
            "lead_ns":lead_ns,"after_ns":after_ns}),
        )
    }
}

// A second client uses a separate pool and a separate report. A completed
// warm-up could leave that pool idle for longer than its retirement timer.
pub(super) async fn peer(
    mode: Option<Mode>,
    exe: &OsStr,
    fixture: &Fixture,
    pair: &ObservedPair,
) -> Result<Option<Peer>> {
    if !matches!(mode, Some(Mode::PeerCold | Mode::PeerWarm)) {
        return Ok(None);
    }
    let mut other = Cli::spawn_binary(
        exe,
        fixture.directory.path(),
        "client",
        "client.yaml",
        &["--report", "peer.json"],
        None,
    )?;
    let socks = other.ready(SOCKS_READY).await?;
    other.ready(HTTP_READY).await?;
    soak::wait_for_flows(pair.metrics).await?;
    let held = if mode == Some(Mode::PeerWarm) {
        let mut stream = socks_pair(socks).await?;
        let began = Instant::now();
        let first = mark(&mut stream, 4).await?;
        let before = [began, Instant::now()];
        let state = soak::metrics(pair.metrics).await?;
        let active = [
            state["active_connections"]
                .as_u64()
                .context("missing connections")?,
            state["active_flows"].as_u64().context("missing flows")?,
        ];
        if active != [2, 1] {
            println!(
                "startup_peer_state {}",
                json!({"sample":{"study":{"server_active":
                [active[0],active[1],state["active_pre_auth"].as_u64()]}}})
            );
            bail!("expected a single held stream on the second connection");
        }
        Some(Held {
            pair: stream,
            before,
            first,
            active,
        })
    } else {
        ensure!(
            soak::metrics(pair.metrics).await?["active_connections"] == 1,
            "unexpected connection count before pressure"
        );
        None
    };
    Ok(Some(Peer {
        client: other,
        socks,
        held,
    }))
}

pub(super) fn report(stats: &Value) -> Value {
    json!({"tcp":stats["tcp"],"pool":stats["h3_pool"],"udp":stats["udp"],
        "datagrams":stats["h3_datagrams"]})
}

pub(super) fn check_peer(stats: &Value) -> Result<()> {
    for field in [
        "received",
        "queued",
        "target_replies",
        "delivered_to_socket",
    ] {
        ensure!(stats["udp"][field] == 1, "missing peer UDP handoff");
    }
    for field in ["datagrams_sent", "datagrams_received"] {
        ensure!(
            stats["h3_datagrams"][field] == 1,
            "missing peer transport handoff"
        );
    }
    Ok(())
}

// Match the original SOCKS exchange in delivery::verify_recovery. Keep
// timestamps in the driver's domain. Successful send is not remote receipt.
async fn datagram(socks: SocketAddr) -> Result<[Instant; 7]> {
    let begin = Instant::now();
    let (_lease, app) = native_udp::socks_udp(socks).await?;
    let associated = Instant::now();
    let target = UdpSocket::bind("127.0.0.1:0").await?;
    let data = b"after-pressure";
    let wire = native_udp::packet(target.local_addr()?, data);
    let prepared = Instant::now();
    ensure!(app.send(&wire).await? == wire.len());
    let submitted = Instant::now();
    let mut buf = [0; 128];
    let (n, peer) = target.recv_from(&mut buf).await?;
    let received = Instant::now();
    ensure!(&buf[..n] == data, "invalid recovery datagram");
    ensure!(target.send_to(data, peer).await? == data.len());
    let returned = Instant::now();
    let n = app.recv(&mut buf).await?;
    let read = Instant::now();
    ensure!(buf[..n] == wire, "invalid recovery reply");
    Ok([
        begin, associated, prepared, submitted, received, returned, read,
    ])
}

pub(super) async fn probe(
    mode: Mode,
    socks: SocketAddr,
    tls: &Tls,
    start: Instant,
) -> Result<Value> {
    timeout(Duration::from_secs(8), async {
        let begin = Instant::now();
        let mut udp = None;
        let mut tcp = None;
        let udp_first = !matches!(mode, Mode::NowTu | Mode::IdleTu | Mode::NowT);
        if udp_first {
            udp = Some(datagram(socks).await?);
        }
        if mode.tcp() {
            let at = Instant::now();
            let (setup_ms, _) = trial("h3", Some(socks), tls, 4096, 4096, 0).await?;
            tcp = Some((at, Instant::now(), setup_ms));
        }
        if !udp_first && mode.udp() {
            udp = Some(datagram(socks).await?);
        }
        let end = Instant::now();
        let ns = |t: Instant| t.duration_since(start).as_nanos() as u64;
        Ok::<_, anyhow::Error>(json!({
            "start_us":us(begin,start),"end_us":us(end,start),
            "start_ns":ns(begin),"end_ns":ns(end),
            "tcp_ns":tcp.map(|(a,b,_)|[ns(a),ns(b)]),
            "tcp_setup_ms":tcp.map(|(_,_,setup)|setup),
            "udp_ns":udp.map(|times|times.map(ns)),
            "result":{"tcp_us":tcp.map(|(a,b,_)|us(b,a)),
                "udp_us":udp.map(|times|us(times[6],times[0])),
                "udp_replies":usize::from(udp.is_some())}
        }))
    })
    .await
    .context("recovery reply timed out")?
}

// A stream has ended only when both endpoint tasks have finished.
// Equal stamps are listed separately instead of inventing their order.
pub(super) fn overlap(sample: &mut Value) -> Result<()> {
    let mut ends = Vec::new();
    for stream in sample["bulk"]["streams"]
        .as_array()
        .context("missing bulk records")?
    {
        let pair = stream["finished_ns"]
            .as_array()
            .context("missing endpoints")?;
        ensure!(pair.len() == 2);
        let end = pair[0]
            .as_u64()
            .context("application clock")?
            .max(pair[1].as_u64().context("target clock")?);
        ensure!(stream["ended_us"] == end / 1000);
        ends.push(end);
    }
    ensure!(ends.len() == TARGETS);
    let count = |stamp: &Value| -> Result<[usize; 2]> {
        let t = stamp.as_u64().context("missing clock")?;
        Ok([
            ends.iter().filter(|&&n| n > t).count(),
            ends.iter().filter(|&&n| n == t).count(),
        ])
    };
    let events = |list: &Value| -> Result<Vec<_>> {
        list.as_array().into_iter().flatten().map(count).collect()
    };
    let fresh = &sample["fresh"];
    let before = count(&fresh["start_ns"])?;
    if sample["study"].get("idle_us").is_some() {
        ensure!(before == [0, 0], "bulk not drained");
    }
    let overlap = json!({"start":before,"tcp":events(&fresh["tcp_ns"])?,
        "udp":events(&fresh["udp_ns"])?,"end":count(&fresh["end_ns"])?});
    sample["study"]["overlap"] = overlap;
    Ok(())
}

#[test]
fn mirrored_recovery_keeps_the_same_pressure_and_two_program_orders() -> Result<()> {
    for (group, mode) in MODES.iter().enumerate() {
        let mut order = Vec::new();
        for index in 0..96 {
            let (p, m) = position(index)?;
            if *mode == m && p.case.automatic == (group < 8) {
                ensure!(p.case == AUTO_ONE || p.case == ONE);
                ensure!(p.slot == order.len() % 4 && p.block == order.len() / 4);
                order.push(p.candidate);
            }
        }
        ensure!(
            order.len() == 8
                && order[0] != order[1]
                && order[1] == order[2]
                && order[0] == order[3]
                && order[..4].iter().zip(&order[4..]).all(|(a, b)| a != b)
        );
    }
    ensure!(position(96).is_err());
    Ok(())
}

#[test]
fn overlap_uses_the_last_endpoint_and_preserves_ties() -> Result<()> {
    let rows = vec![json!({"finished_ns":[49,51],"ended_us":0}); TARGETS];
    let mut sample = json!({"study":{}, "bulk":{"streams":rows},
        "fresh":{"start_ns":49,"tcp_ns":[50,51],"udp_ns":null,"end_ns":52}});
    overlap(&mut sample)?;
    let result = &sample["study"]["overlap"];
    ensure!(
        result["start"] == json!([16, 0])
            && result["tcp"] == json!([[16, 0], [0, 16]])
            && result["end"] == json!([0, 0])
            && result["udp"] == json!([])
    );
    sample["study"]["idle_us"] = json!(0);
    ensure!(overlap(&mut sample).is_err());
    Ok(())
}
