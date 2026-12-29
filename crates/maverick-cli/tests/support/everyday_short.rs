//! Fixed-time groups of independent short transfers through both listeners.
use super::*;
use serde_json::{json, Value};
use tokio::task::JoinSet;

const SIZES: [(usize, usize); 4] = [(32, 128), (128, 1024), (512, 8192), (2048, 32768)];

pub(super) async fn batches(
    socks: SocketAddr,
    http: SocketAddr,
    start: Instant,
    rounds: usize,
) -> Result<Vec<Value>> {
    let mut jobs = JoinSet::new();
    let mut rows = vec![Value::Null; rounds * SIZES.len()];
    for round in 0..rounds {
        // Bind all four before launching any request so their ports differ.
        let mut targets = Vec::with_capacity(SIZES.len());
        for _ in SIZES {
            targets.push(TcpListener::bind("127.0.0.1:0").await?);
        }
        // A slow request must not postpone the next group's scheduled time.
        let planned = Duration::from_millis(100 * round as u64);
        tokio::time::sleep_until((start + planned).into()).await;
        for (slot, target) in targets.into_iter().enumerate() {
            let id = round * SIZES.len() + slot;
            jobs.spawn(async move {
                let row = request(id, socks, http, target, start, planned)
                    .await
                    .with_context(|| format!("short transfer {id}"))?;
                Ok::<_, anyhow::Error>((id, row))
            });
        }
    }
    while let Some(done) = jobs.join_next().await {
        let (id, row) = done??;
        rows[id] = row;
    }
    Ok(rows)
}

async fn request(
    id: usize,
    socks: SocketAddr,
    http: SocketAddr,
    target: TcpListener,
    start: Instant,
    planned: Duration,
) -> Result<Value> {
    // Rotate sizes so each listener sees each request/response pair.
    let round = id / SIZES.len();
    let (sent, bytes) = SIZES[(id + round) % SIZES.len()];
    let payload = |len, tag| {
        let mut body = vec![tag; len];
        body[..8].copy_from_slice(&(id as u64).to_be_bytes());
        body
    };
    let request = payload(sent, id as u8);
    let response = payload(bytes, !(id as u8));
    let mut incoming = vec![0; sent];
    let mut received = vec![0; bytes];
    let address = target.local_addr()?;
    let actual = Instant::now();
    let (listener, mut app) = if id.is_multiple_of(2) {
        let (stream, status) = socks_connect(socks, address).await?;
        ensure!(status == 0, "SOCKS CONNECT rejected");
        ("socks5", stream)
    } else {
        ("http_connect", http_connect(http, address).await?)
    };
    let serve = async {
        let (mut peer, _) = target.accept().await?;
        peer.read_exact(&mut incoming).await?;
        ensure!(incoming == request, "short request mismatch");
        ensure!(peer.read(&mut [0]).await? == 0, "extra request bytes");
        peer.write_all(&response).await?;
        peer.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    };
    let receive = async {
        app.write_all(&request).await?;
        app.shutdown().await?;
        received[0] = app.read_u8().await?;
        let first = actual.elapsed();
        app.read_exact(&mut received[1..]).await?;
        let full = actual.elapsed();
        ensure!(app.read(&mut [0]).await? == 0, "extra response bytes");
        let complete = actual.elapsed();
        ensure!(received == response, "short response mismatch");
        Ok::<_, anyhow::Error>((first, full, complete))
    };
    let ((), (first, full, complete)) = tokio::try_join!(serve, receive)?;
    Ok(json!({
        "id": id, "listener": listener, "sent": sent, "bytes": bytes,
        "planned_us": planned.as_micros(), "actual_us": actual.duration_since(start).as_micros(),
        "first_us": first.as_micros(), "data_us": full.as_micros(),
        "complete_us": complete.as_micros(),
    }))
}
