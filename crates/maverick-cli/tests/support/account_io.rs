//! One admitted TCP stream per client. Keep the send and receive tasks
//! independent so a busy writer cannot postpone polling its own verifier.
use super::*;
use serde_json::{json, Value};
use tokio::{task::JoinSet, time::sleep_until};

const BLOCK: usize = 64 * 1024;

fn elapsed(start: Instant) -> u64 {
    start.elapsed().as_micros() as u64
}

// Both endpoints construct their own copy. The first eight bytes change
// for every block and the remaining bytes identify this trial and stream.
fn payload(marker: u32, id: usize, tag: u8) -> Vec<u8> {
    let mut data = vec![tag; BLOCK];
    data[8..12].copy_from_slice(&marker.to_be_bytes());
    data[12..16].copy_from_slice(&(id as u32).to_be_bytes());
    data
}

struct Trace {
    start_us: u64,
    blocks: Vec<u64>,
    end_us: u64,
}

#[derive(Default)]
struct Direction {
    tx: Option<Trace>,
    rx: Option<Trace>,
}

impl Direction {
    fn report(self, bytes: usize) -> Result<Value> {
        let tx = self.tx.context("missing account writer")?;
        let rx = self.rx.context("missing account reader")?;
        ensure!(
            tx.blocks.len() == bytes / BLOCK && rx.blocks.len() == bytes / BLOCK,
            "incomplete account transfer"
        );
        // Even a disabled direction has a real half-close and peer EOF.
        // The final verified read records payload completion separately.
        Ok(
            json!({"bytes":bytes, "read_us":rx.blocks, "write_us":tx.blocks,
            "start_us":tx.start_us, "tx_end_us":tx.end_us, "eof_us":rx.end_us}),
        )
    }
}

pub(super) async fn run(
    socks: [SocketAddr; 4],
    marker: u32,
    bytes: usize,
    active: [bool; 2],
    reverse: bool,
) -> Result<Value> {
    ensure!(
        active.contains(&true) && bytes > 0 && bytes.is_multiple_of(BLOCK),
        "expected an active direction and whole account blocks"
    );
    let sizes = active.map(|enabled| if enabled { bytes } else { 0 });

    // Allocate distinct targets before starting the admission clock.
    let mut targets = Vec::new();
    for _ in &socks {
        targets.push(TcpListener::bind("127.0.0.1:0").await?);
    }
    let mut open_us = [[0; 2]; 4];
    let mut ready = Vec::new();
    let origin = Instant::now();
    for rank in 0..socks.len() {
        let id = if reverse {
            socks.len() - 1 - rank
        } else {
            rank
        };
        let target = &targets[id];
        open_us[id][0] = elapsed(origin);
        let (app, status) = socks_connect(socks[id], target.local_addr()?).await?;
        ensure!(status == 0, "account {id} TCP open rejected");
        let peer = target.accept().await?.0;
        open_us[id][1] = elapsed(origin);
        ready.push((id, app, peer));
    }
    drop(targets);

    // Reverse admission alone. Use the same submission order and scheduled
    // start for all writers and readers, including the half-close controls.
    ready.sort_unstable_by_key(|row| row.0);
    let mut jobs = JoinSet::new();
    let start = Instant::now() + Duration::from_millis(20);
    for (id, app, peer) in ready {
        let (app_rx, app_tx) = app.into_split();
        let (peer_rx, peer_tx) = peer.into_split();
        let paths = [(app_tx, peer_rx, b'U'), (peer_tx, app_rx, b'D')];
        for (lane, (mut writer, mut reader, tag)) in paths.into_iter().enumerate() {
            let size = sizes[lane];
            jobs.spawn(async move {
                let mut block = payload(marker, id, tag);
                let mut blocks = Vec::with_capacity(size / BLOCK);
                sleep_until(start.into()).await;
                let start_us = elapsed(start);
                for offset in (0..size).step_by(BLOCK) {
                    block[..8].copy_from_slice(&(offset as u64).to_be_bytes());
                    writer
                        .write_all(&block)
                        .await
                        .with_context(|| format!("account {id} lane {lane} writing at {offset}"))?;
                    blocks.push(elapsed(start));
                }
                writer.shutdown().await?;
                let trace = Trace {
                    start_us,
                    blocks,
                    end_us: elapsed(start),
                };
                Ok::<_, anyhow::Error>((id, lane, true, trace))
            });
            jobs.spawn(async move {
                let mut expected = payload(marker, id, tag);
                let mut block = vec![0; BLOCK];
                let mut blocks = Vec::with_capacity(size / BLOCK);
                sleep_until(start.into()).await;
                let start_us = elapsed(start);
                for offset in (0..size).step_by(BLOCK) {
                    expected[..8].copy_from_slice(&(offset as u64).to_be_bytes());
                    reader
                        .read_exact(&mut block)
                        .await
                        .with_context(|| format!("account {id} lane {lane} reading at {offset}"))?;
                    ensure!(
                        block == expected,
                        "wrong account {id}, lane {lane} or offset {offset}"
                    );
                    blocks.push(elapsed(start));
                }
                ensure!(
                    reader.read(&mut [0]).await? == 0,
                    "extra account {id} lane {lane} data"
                );
                let trace = Trace {
                    start_us,
                    blocks,
                    end_us: elapsed(start),
                };
                Ok::<_, anyhow::Error>((id, lane, false, trace))
            });
        }
    }

    // Defer JSON allocation until the slowest reader has observed EOF.
    let mut results: [[Direction; 2]; 4] = Default::default();
    while let Some(job) = jobs.join_next().await {
        let (id, lane, sending, trace) = job??;
        let direction = &mut results[id][lane];
        if sending {
            direction.tx = Some(trace);
        } else {
            direction.rx = Some(trace);
        }
    }
    let mut rows = Vec::new();
    for (id, [up, down]) in results.into_iter().enumerate() {
        let up = up.report(sizes[0])?;
        let down = down.report(sizes[1])?;
        rows.push(json!({"id":id, "open_us":open_us[id], "up":up, "down":down}));
    }
    Ok(Value::Array(rows))
}

#[test]
fn account_trace_keeps_verified_reads_and_half_closes_separate() -> Result<()> {
    let direction = |writes, reads| Direction {
        tx: Some(Trace {
            start_us: 5,
            blocks: writes,
            end_us: 30,
        }),
        rx: Some(Trace {
            start_us: 4,
            blocks: reads,
            end_us: 90,
        }),
    };
    let full = direction(vec![10, 15], vec![45, 70]).report(2 * BLOCK)?;
    ensure!(
        full == json!({"bytes": 2 * BLOCK, "start_us": 5, "write_us": [10, 15],
        "read_us": [45, 70], "tx_end_us": 30, "eof_us": 90})
    );
    let idle = direction(vec![], vec![]).report(0)?;
    ensure!(idle["bytes"] == 0 && idle["read_us"] == json!([]) && idle["write_us"] == json!([]));
    ensure!(idle["tx_end_us"] == 30 && idle["eof_us"] == 90);
    ensure!(direction(vec![10], vec![]).report(BLOCK).is_err());
    ensure!(Direction::default().report(0).is_err());
    Ok(())
}
