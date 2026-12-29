//! A paced download through one SOCKS connection. Only the application reader pauses.
use super::*;
use serde_json::{json, Value};
use tokio::time::{sleep, sleep_until};

const PARTS: usize = 64;
const SIZE: usize = 128 * 1024;

fn fill(block: &mut [u8], id: u8, part: usize) {
    block.fill(part as u8);
    for (offset, page) in block.as_chunks_mut::<4096>().0.iter_mut().enumerate() {
        page[..2].copy_from_slice(&[id, offset as u8]);
    }
}

// actual_us measures launch delay. All event timestamps use the actual SOCKS start.
pub(super) async fn read(socks: SocketAddr, start: Instant, pause: bool, id: u8) -> Result<Value> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let mut tx = Vec::with_capacity(PARTS);
    let mut rx = Vec::with_capacity(PARTS);
    let mut pause_at = None;
    let mut resumed = None;
    if start > Instant::now() {
        sleep_until(start.into()).await;
    }
    let began = Instant::now();
    let us = |at: Instant| at.duration_since(began).as_micros() as u64;
    let (mut app, status) = socks_connect(socks, address).await?;
    ensure!(status == 0, "download admission rejected");
    let connected_us = us(Instant::now());
    let (mut target, _) = listener.accept().await?;
    drop(listener);
    let (mut input, mut output) = target.split();
    let origin = Instant::now();

    let send = async {
        let mut block = vec![0; SIZE];
        for i in 0..PARTS {
            fill(&mut block, id, i);
            let due = origin + Duration::from_millis(25 * i as u64);
            if due > Instant::now() {
                sleep_until(due.into()).await;
            }
            let write = Instant::now();
            output.write_all(&block).await?;
            tx.push((us(due), us(write), us(Instant::now())));
        }
        output.shutdown().await?;
        Ok::<_, anyhow::Error>(us(Instant::now()))
    };
    let target_end = async {
        ensure!(input.read(&mut [0]).await? == 0, "unexpected upload");
        Ok::<_, anyhow::Error>(us(Instant::now()))
    };
    let receive = async {
        app.shutdown().await?;
        let mut expected = vec![0; SIZE];
        let mut block = vec![0; SIZE];
        for i in 0..PARTS {
            if pause && i == 16 {
                pause_at = Some(us(Instant::now()));
                sleep(Duration::from_millis(250)).await;
                resumed = Some(us(Instant::now()));
            }
            fill(&mut expected, id, i);
            // Time individual positive reads, excluding the intentional pause and checks.
            let mut offset = 0;
            let mut first = 0;
            let mut longest = 0;
            loop {
                let waiting = Instant::now();
                let n = app.read(&mut block[offset..]).await?;
                let at = Instant::now();
                ensure!(n > 0, "early download EOF at part {i}");
                if offset == 0 {
                    first = us(at);
                }
                longest = longest.max(at.duration_since(waiting).as_micros() as u64);
                offset += n;
                if offset == SIZE {
                    rx.push((first, us(at), longest));
                    break;
                }
            }
            ensure!(block == expected, "incorrect download part {i}");
        }
        ensure!(app.read(&mut [0]).await? == 0, "extra download data");
        Ok::<_, anyhow::Error>(us(Instant::now()))
    };
    let (shutdown_us, target_eof_us, app_eof_us) = tokio::try_join!(send, target_end, receive)?;
    let complete_us = shutdown_us.max(target_eof_us).max(app_eof_us);
    let events: Vec<_> = tx
        .into_iter()
        .zip(&rx)
        .enumerate()
        .map(|(index, ((due, write, sent), &(first, received, wait)))| {
            json!({
                "index":index, "due_us":due, "write_us":write, "sent_us":sent,
                "first_us":first, "received_us":received, "max_read_wait_us":wait
            })
        })
        .collect();
    Ok(json!({
        "id":id, "bytes":PARTS * SIZE, "actual_us":began.duration_since(start).as_micros() as u64,
        "connected_us":connected_us, "first_us":rx[0].0, "complete_us":complete_us,
        "mbps":(PARTS * SIZE * 8) as f64 / complete_us as f64,
        "max_read_wait_us":rx.iter().map(|item| item.2).max(),
        "pause_at_us":pause_at, "resumed_us":resumed,
        "paused_us":pause_at.zip(resumed).map_or(0, |(a,b)| b-a),
        "shutdown_us":shutdown_us, "target_eof_us":target_eof_us, "app_eof_us":app_eof_us,
        "events":events
    }))
}
