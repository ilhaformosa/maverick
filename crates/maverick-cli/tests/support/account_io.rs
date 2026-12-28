//! One bulk stream and one numbered UDP exchange series per loopback client.
//! Only the selected client opens the additional short TCP requests.
use super::*;
use crate::native_udp::{packet, socks_udp};
use serde_json::{json, Value};
use tokio::{net::UdpSocket, task::JoinSet, time::sleep_until};

const BLOCK: usize = 64 * 1024;
const REQUESTS: usize = 32;

fn elapsed(start: Instant) -> u64 {
    start.elapsed().as_micros() as u64
}

// The application and target independently construct the expected bytes.
// Domain tags distinguish directions and protocols even at the same offset.
fn payload(size: usize, id: usize, marker: u32, tag: u8, sequence: usize) -> Vec<u8> {
    let mut data = vec![tag; size];
    data[..8].copy_from_slice(&(sequence as u64).to_be_bytes());
    data[8..12].copy_from_slice(&marker.to_be_bytes());
    data[12..16].copy_from_slice(&(id as u32).to_be_bytes());
    data
}

async fn connect(proxy: SocketAddr, target: &TcpListener) -> Result<(TcpStream, TcpStream)> {
    let (app, status) = socks_connect(proxy, target.local_addr()?).await?;
    ensure!(status == 0, "account TCP open rejected");
    Ok((app, target.accept().await?.0))
}

async fn bulk_side(
    mut stream: TcpStream,
    id: usize,
    marker: u32,
    bytes: usize,
    start: Instant,
    app: bool,
) -> Result<u64> {
    let (mut reader, mut writer) = stream.split();
    let (tx, rx) = if app { (b'U', b'D') } else { (b'D', b'U') };
    let send = async {
        let mut block = payload(BLOCK, id, marker, tx, 0);
        for offset in (0..bytes).step_by(BLOCK) {
            block[..8].copy_from_slice(&(offset as u64).to_be_bytes());
            writer.write_all(&block).await?;
        }
        writer.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    };
    let receive = async {
        let mut expected = payload(BLOCK, id, marker, rx, 0);
        let mut block = vec![0; BLOCK];
        for offset in (0..bytes).step_by(BLOCK) {
            reader.read_exact(&mut block).await?;
            expected[..8].copy_from_slice(&(offset as u64).to_be_bytes());
            ensure!(block == expected, "wrong account, direction or bulk offset");
        }
        let verified = elapsed(start);
        ensure!(reader.read(&mut [0]).await? == 0, "trailing bulk data");
        Ok::<_, anyhow::Error>(verified)
    };
    let (_, verified) = tokio::try_join!(send, receive)?;
    Ok(verified)
}

async fn short(
    proxy: SocketAddr,
    id: usize,
    marker: u32,
    seq: usize,
    start: Instant,
    due: u64,
) -> Result<[u64; 5]> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let request = payload(4096, id, marker, b'Q', seq);
    let response = payload(4096, id, marker, b'R', seq);
    let began = elapsed(start);
    let (mut app, mut peer) = connect(proxy, &listener).await?;
    let admitted = elapsed(start);
    let mut buf = vec![0; request.len()];
    app.write_all(&request).await?;
    app.shutdown().await?;
    peer.read_exact(&mut buf).await?;
    ensure!(buf == request, "wrong short request");
    ensure!(peer.read(&mut [0]).await? == 0, "trailing short request");
    peer.write_all(&response).await?;
    peer.shutdown().await?;
    buf[0] = app.read_u8().await?;
    let first = elapsed(start);
    app.read_exact(&mut buf[1..]).await?;
    ensure!(buf == response, "wrong short reply");
    ensure!(app.read(&mut [0]).await? == 0, "trailing short reply");
    Ok([due, began, admitted, first, elapsed(start)])
}

// Issue the first request immediately. Keep later nominal starts even
// when previous replies arrive after their scheduled time.
pub(super) async fn series(
    proxy: SocketAddr,
    id: usize,
    marker: u32,
    start: Instant,
) -> Result<Vec<[u64; 5]>> {
    let mut times = Vec::with_capacity(REQUESTS);
    for i in 0..REQUESTS {
        let planned = if i == 0 { 0 } else { due(start, i - 1).await };
        times.push(short(proxy, id, marker, i, start, planned).await?);
    }
    Ok(times)
}

pub(super) async fn probe(proxy: SocketAddr, id: usize, marker: u32) -> Result<()> {
    short(proxy, id, marker, REQUESTS, Instant::now(), 0).await?;
    Ok(())
}

struct Datagrams {
    control: TcpStream,
    app: UdpSocket,
    target: UdpSocket,
}

impl Datagrams {
    async fn open(proxy: SocketAddr) -> Result<Self> {
        let (control, app) = socks_udp(proxy).await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        Ok(Self {
            control,
            app,
            target,
        })
    }

    async fn exchange(
        &self,
        id: usize,
        marker: u32,
        seq: usize,
        start: Instant,
    ) -> Result<[u64; 4]> {
        let address = self.target.local_addr()?;
        let request = payload(256, id, marker, b'P', seq);
        let response = payload(256, id, marker, b'A', seq);
        let wire = packet(address, &request);
        // One spare byte detects oversized packets instead of accepting a truncated prefix.
        let mut buf = [0; 267];
        let sent = elapsed(start);
        ensure!(self.app.send(&wire).await? == wire.len(), "short UDP send");
        let (n, peer) = self.target.recv_from(&mut buf).await?;
        let arrived = elapsed(start);
        ensure!(buf[..n] == request, "wrong UDP request");
        ensure!(
            self.target.send_to(&response, peer).await? == response.len(),
            "short UDP response"
        );
        let echoed = elapsed(start);
        let n = self.app.recv(&mut buf).await?;
        let received = elapsed(start);
        ensure!(buf[..n] == packet(address, &response), "wrong UDP response");
        Ok([sent, arrived, echoed, received])
    }

    fn finish(self) -> Result<()> {
        for socket in [&self.app, &self.target] {
            ensure!(
                matches!(socket.try_recv_from(&mut [0]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
                "unexpected queued UDP data"
            );
        }
        drop(self.control);
        Ok(())
    }
}

pub(super) async fn recovery_udp(proxy: SocketAddr, id: usize, marker: u32) -> Result<()> {
    let udp = Datagrams::open(proxy).await?;
    udp.exchange(id, marker, REQUESTS, Instant::now()).await?;
    udp.finish()
}

// Preserve the original schedule even when an earlier reply arrived late.
// There is never a second request outstanding in the same series.
async fn due(start: Instant, seq: usize) -> u64 {
    let offset = Duration::from_millis(5 * (seq as u64 + 1));
    sleep_until((start + offset).into()).await;
    offset.as_micros() as u64
}

pub(super) async fn run(
    socks: [SocketAddr; 4],
    who: usize,
    marker: u32,
    bytes: usize,
    rates: [u64; 4],
) -> Result<Value> {
    ensure!(who < socks.len() && bytes > 0 && bytes.is_multiple_of(BLOCK));
    let mut ready = Vec::new();
    for proxy in socks {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let (app, target) = connect(proxy, &listener).await?;
        // Retain all four listeners through setup so no target can reuse another one's port.
        ready.push((listener, app, target, Datagrams::open(proxy).await?));
    }
    let mut jobs = JoinSet::new();
    let start = Instant::now() + Duration::from_millis(10);
    for (id, (_, app, target, udp)) in ready.into_iter().enumerate() {
        jobs.spawn(async move {
            sleep_until(start.into()).await;
            let bulk = async {
                let began = elapsed(start);
                let (down, up) = tokio::try_join!(
                    bulk_side(app, id, marker, bytes, start, true),
                    bulk_side(target, id, marker, bytes, start, false)
                )?;
                Ok::<_, anyhow::Error>([began, up, down, elapsed(start)])
            };
            let numbered = async {
                let mut times = Vec::with_capacity(REQUESTS);
                for seq in 0..REQUESTS {
                    due(start, seq).await;
                    times.push(udp.exchange(id, marker, seq, start).await?);
                }
                udp.finish()?;
                Ok::<_, anyhow::Error>(times)
            };
            let (bulk, packets) = tokio::try_join!(bulk, numbered)?;
            Ok::<_, anyhow::Error>((id, bulk, packets))
        });
    }
    let traffic = async {
        let mut users = Vec::new();
        while let Some(job) = jobs.join_next().await {
            users.push(job??);
        }
        users.sort_unstable_by_key(|row| row.0);
        Ok::<_, anyhow::Error>(users)
    };
    let short_requests = async {
        let mut times = Vec::with_capacity(REQUESTS);
        for seq in 0..REQUESTS {
            let planned = due(start, seq).await;
            times.push(short(socks[who], who, marker, seq, start, planned).await?);
        }
        Ok::<_, anyhow::Error>(times)
    };
    let (rows, events) = tokio::try_join!(traffic, short_requests)?;
    let elapsed_us = elapsed(start);
    ensure!(rows.len() == socks.len());
    // The two directions share a user's byte allowance. Use verified
    // payloads only, without EOF time or the additional UDP and short work.
    for (id, [began, up, down, _], _) in &rows {
        let rate = rates[*id];
        if rate != 0 {
            // Each endpoint instant was truncated to microseconds.
            let us = up.max(down) - began;
            ensure!(
                u128::from(us + 1) * u128::from(rate) >= 2_000_000 * bytes as u128,
                "verified bulk exceeds the account allowance on role {id}"
            );
        }
    }
    let first = rows
        .iter()
        .map(|r| r.1[0])
        .max()
        .context("missing bulk start")?;
    let last = rows
        .iter()
        .map(|r| r.1[3])
        .min()
        .context("missing bulk end")?;
    ensure!(first < last, "no common bulk interval");
    let own = rows[who].1;
    let in_bulk = events
        .iter()
        .filter(|t| own[0] <= t[1] && t[4] <= own[3])
        .count();
    let in_all = events
        .iter()
        .filter(|t| first <= t[1] && t[4] <= last)
        .count();
    let users: Vec<_> = rows
        .into_iter()
        .map(|(id, bulk, udp)| {
            let within = udp
                .iter()
                .filter(|t| bulk[0] <= t[0] && t[3] <= bulk[3])
                .count();
            json!({"id":id,"up":bytes,"down":bytes,"bulk_us":bulk,
               "udp_sent":udp.len(),"udp_at_target":udp.len(),"udp_replies":udp.len(),
               "udp_us":udp,"udp_in_bulk":within})
        })
        .collect();
    Ok(
        json!({"who":who,"bytes_each_way":bytes,"elapsed_us":elapsed_us,
              "overlap_us":[first,last],"users":users,
              "short":{"completed":events.len(),"events_us":events,"in_bulk":in_bulk,"in_all":in_all}}),
    )
}
