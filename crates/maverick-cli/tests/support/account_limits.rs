//! Isolated flow-limit and cancellation checks against synthetic loopback peers.
use super::*;
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::io::ErrorKind;

struct Held {
    client: usize,
    ordinal: usize,
    local: TcpStream,
    target: TcpStream,
}

impl Held {
    async fn open(proxy: SocketAddr, client: usize, ordinal: usize, marker: u32) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let (local, status) = socks_connect(proxy, listener.local_addr()?).await?;
        ensure!(status == 0, "expected held connection to be admitted");
        let mut pair = Self {
            client,
            ordinal,
            local,
            target: listener.accept().await?.0,
        };
        pair.packet(marker, 0).await?;
        Ok(pair)
    }

    // Every round binds the payload to this original stream in both directions.
    async fn packet(&mut self, marker: u32, round: u8) -> Result<[Instant; 2]> {
        let tag = (u64::from(marker) << 32)
            | ((self.client as u64) << 24)
            | ((self.ordinal as u64) << 8)
            | u64::from(round);
        let start = Instant::now();
        self.local.write_u64(tag).await?;
        ensure!(self.target.read_u64().await? == tag, "held upload changed");
        self.target.write_u64(!tag).await?;
        ensure!(self.local.read_u64().await? == !tag, "held reply changed");
        Ok([start, Instant::now()])
    }

    async fn release(mut self) -> Result<()> {
        self.local.shutdown().await?;
        ensure!(
            self.target.read(&mut [0]).await? == 0,
            "unexpected upload bytes"
        );
        self.target.shutdown().await?;
        ensure!(
            self.local.read(&mut [0]).await? == 0,
            "unexpected reply bytes"
        );
        Ok(())
    }
}

async fn peers(held: &mut [Held], marker: u32, round: u8) -> Result<[[Instant; 2]; 3]> {
    let [a, b, c] = held else {
        bail!("expected three surviving clients")
    };
    let (a, b, c) = tokio::try_join!(
        a.packet(marker, round),
        b.packet(marker, round),
        c.packet(marker, round)
    )?;
    Ok([a, b, c])
}

async fn interrupted(stream: &mut TcpStream, start: Instant) -> Result<Value> {
    // Do not close either end from the driver before observing cancellation.
    let result = timeout(Duration::from_secs(3), stream.read(&mut [0]))
        .await
        .context("stopped client retained a TCP endpoint")?;
    let kind = match result {
        Ok(0) => "eof",
        Ok(_) => bail!("unexpected bytes after client stop"),
        Err(error) if error.kind() == ErrorKind::ConnectionReset => "reset",
        Err(error) if error.kind() == ErrorKind::ConnectionAborted => "aborted",
        Err(error) => return Err(error.into()),
    };
    Ok(json!({"end":kind,"at_us":start.elapsed().as_micros()}))
}

// A successful new request is the final proof of permit reuse. Sample an
// actual release first so the test never retries a rejected request.
async fn state(metrics: SocketAddr, active: usize) -> Result<Value> {
    timeout(Duration::from_secs(3), async {
        loop {
            let s = soak::metrics(metrics).await?;
            for key in [
                "connection_limit_rejections",
                "source_connection_limit_rejections",
                "pre_auth_admission_rejections",
                "auth_rate_limit_rejections",
                "unauthenticated_rejections",
                "rejected_client_hellos",
                "target_connect_failures",
                "target_connect_timeouts",
                "target_resolution_failures",
                "target_resolution_timeouts",
            ] {
                ensure!(s[key] == 0, "unexpected or missing server count {key}");
            }
            if s["active_flows"] == active && s["active_pre_auth"] == 0 {
                let mut evidence = json!({});
                for key in [
                    "active_flows",
                    "active_connections",
                    "active_pre_auth",
                    "tcp_flows",
                    "authenticated_sessions",
                    "flow_limit_rejections",
                    "connection_limit_rejections",
                    "source_connection_limit_rejections",
                ] {
                    evidence[key] = json!(s[key].as_u64().context("missing server count")?);
                }
                return Ok::<_, anyhow::Error>(evidence);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .context("unexpected active flow count")?
}

fn delta(before: &Value, after: &Value, accepted: usize, rejected: usize) -> Result<()> {
    for (key, increase) in [
        ("tcp_flows", accepted),
        ("authenticated_sessions", accepted + rejected),
        ("flow_limit_rejections", rejected),
    ] {
        let base = before[key].as_u64().context("missing initial counter")?;
        ensure!(
            after[key] == base + increase as u64,
            "unexpected server delta {key}"
        );
    }
    Ok(())
}

async fn event(
    proxy: SocketAddr,
    survivor: usize,
    marker: u32,
    at: Instant,
) -> Result<Vec<[u64; 5]>> {
    let rows = account_io::series(proxy, survivor, marker + 1, at).await?;
    ensure!(
        rows.len() == 32
            && rows
                .iter()
                .enumerate()
                .all(|(i, row)| row[0] == i as u64 * 5_000 && row.is_sorted()),
        "incomplete or unordered short request series"
    );
    Ok(rows)
}

pub(super) async fn challenge(
    g: &mut Group,
    exe: &OsStr,
    trial: Trial,
    marker: u32,
) -> Result<Value> {
    let who = trial.owner;
    let subject = trial.subject();
    ensure!(subject < 4);
    let cap = trial.policies().0[subject];
    let shared = trial.kind == "shared";
    let stop = trial.kind == "stop";
    ensure!((2..128).contains(&cap));
    if stop || shared {
        ensure!(subject == 3);
    }
    let survivor = (subject + 1 + who % 3) % 4;
    let start = Instant::now();
    let before = state(g.metrics, 0).await?;
    let mut owners = Vec::new();
    if shared {
        owners.extend((0..cap).map(|i| i % 4));
    } else {
        owners.extend((0..4).filter(|&i| i != subject));
        owners.extend(std::iter::repeat_n(subject, if stop { 1 } else { cap }));
    }
    let n = owners.len();
    let mut per_client = [0usize; 4];
    let mut held = Vec::with_capacity(n);
    for (ordinal, client) in owners.into_iter().enumerate() {
        let pair = Held::open(g.socks[client], client, ordinal, marker).await?;
        held.push(pair);
        per_client[client] += 1;
    }
    let full = state(g.metrics, n).await?;
    delta(&before, &full, n, 0)?;
    let mut states = json!({"before":before,"full":full});
    let mut successes = per_client;
    let mut rejections = [0usize; 4];
    let mut stopped = Value::Null;
    let mut endings = Value::Null;
    let mut status = None;
    let mut rejected_target = None;
    let mut event_short = None;
    let proxy = g.socks[survivor];
    if stop {
        let mut retiring = held.pop().context("missing interrupted flow")?;
        ensure!(retiring.client == subject);
        let at = Instant::now();
        let restart = async {
            let old = g.stop_restart(exe, subject).await?;
            // Timestamp the restart itself, independently of later replies.
            Ok::<_, anyhow::Error>((old, Instant::now()))
        };
        // Start cancellation before submitting traffic on the surviving clients.
        let (result, during, local, target, short) = tokio::join!(biased;
            restart,
            peers(&mut held, marker, 1),
            interrupted(&mut retiring.local, at),
            interrupted(&mut retiring.target, at),
            event(proxy, survivor, marker, at)
        );
        let (old, done) = result?;
        stopped = old;
        let short = short?;
        ensure!(
            u128::from(short[0][1]) < (done - at).as_micros(),
            "first short request missed the restart interval"
        );
        successes[survivor] += short.len();
        event_short = Some(short);
        let during = during?;
        ensure!(
            during.iter().all(|times| times[0] < done),
            "missing overlap with client restart"
        );
        let (local, target) = (local?, target?);
        let after = peers(&mut held, marker, 2).await?;
        let us = |point: Instant| (point - at).as_micros();
        endings = json!({"local":local,"target":target,"restart_us":us(done),
            "during_us":during.map(|pair|pair.map(us)),"after_us":after.map(|pair|pair.map(us))});
        states["released"] = state(g.metrics, n - 1).await?;
        delta(&before, &states["released"], successes.iter().sum(), 0)?;
        probe(g.socks[survivor], survivor, marker).await?;
        successes[survivor] += 1;
        probe(g.socks[subject], subject, marker).await?;
        successes[subject] += 1;
        states["restored"] = state(g.metrics, n - 1).await?;
        delta(&before, &states["restored"], successes.iter().sum(), 0)?;
    } else {
        ensure!(if shared {
            per_client[subject] < cap && n == cap
        } else {
            per_client[subject] == cap
        });
        let blocked = TcpListener::bind("127.0.0.1:0").await?;
        let addr = blocked.local_addr()?;
        let (local, code) = tokio::select! {
            biased;
            _ = blocked.accept() => bail!("overflow reached the target"),
            reply = socks_connect(g.socks[subject],addr) => reply?,
        };
        // SOCKS general failure alone does not identify a per-user limit.
        ensure!(code == 1, "expected a refused overflow");
        drop(local);
        status = Some(code);
        rejections[subject] += 1;
        states["refused"] = state(g.metrics, n).await?;
        delta(&full, &states["refused"], 0, 1)?;
        if trial.kind == "full" {
            // Keep every permit occupied from the refusal through the last
            // verified reply. Exercise each original flow again before release.
            let short = event(proxy, survivor, marker, Instant::now()).await?;
            successes[survivor] += short.len();
            event_short = Some(short);
        }
        for pair in &mut held {
            pair.packet(marker, 1).await?;
        }
        if !shared {
            probe(g.socks[survivor], survivor, marker).await?;
            successes[survivor] += 1;
            states["isolated"] = state(g.metrics, n).await?;
            delta(&before, &states["isolated"], successes.iter().sum(), 1)?;
        }
        // With shared access, release another client's flow and reacquire
        // that exact account slot from the previously rejected client.
        let owner = if shared { survivor } else { subject };
        let slot = held
            .iter()
            .position(|p| p.client == owner)
            .context("missing held permit")?;
        held.swap_remove(slot).release().await?;
        states["released"] = state(g.metrics, n - 1).await?;
        let replacement = Held::open(g.socks[subject], subject, n, marker).await?;
        successes[subject] += 1;
        states["restored"] = state(g.metrics, n).await?;
        delta(&states["released"], &states["restored"], 1, 0)?;
        for pair in &mut held {
            pair.packet(marker, 2).await?;
        }
        replacement.release().await?;
        if shared {
            // All four clients share the same ceiling. A fresh request
            // cannot succeed until one slot has actually been returned.
            states["available"] = state(g.metrics, n - 1).await?;
            probe(g.socks[survivor], survivor, marker).await?;
            successes[survivor] += 1;
        }
        rejected_target = Some(blocked);
    }
    for pair in held {
        pair.release().await?;
    }
    states["after"] = state(g.metrics, 0).await?;
    delta(
        &before,
        &states["after"],
        successes.iter().sum(),
        rejections.iter().sum(),
    )?;
    if let Some(blocked) = rejected_target {
        // A connection queued before a refusal would still be accepted here.
        ensure!(
            timeout(Duration::from_millis(10), blocked.accept())
                .await
                .is_err(),
            "a refused request connected to the target"
        );
    }
    Ok(json!({
        "subject":subject,"survivor":survivor,"shared":shared,"cap":cap,
        "held":per_client,"successes":successes,"rejections":rejections,
        "overflow_client":status.map(|_|subject),"socks_status":status,
        "target_accepts":status.map(|_|0),"stopped":stopped,"interrupted":endings,
        "states":states,"event_short":event_short,"elapsed_us":start.elapsed().as_micros()
    }))
}
