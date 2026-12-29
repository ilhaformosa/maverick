//! Two independent targets on a single, paced SOCKS UDP association.
use super::native_udp::{packet, socks_udp};
use super::*;
use serde_json::{json, Value};
use tokio::net::UdpSocket;

struct Event {
    planned_us: u64,
    started_us: u64,
    sent_us: u64,
    target_us: Option<u64>,
    reply_us: Option<u64>,
}

// Leave an extra byte in each receive buffer so truncation cannot pass
// the exact length check. The low bit of each number identifies its target.
async fn request(socket: &UdpSocket) -> Result<(usize, SocketAddr)> {
    let mut data = [0; 9];
    let (n, peer) = socket.recv_from(&mut data).await?;
    ensure!(n == 8 && peer.ip().is_loopback(), "invalid UDP request");
    Ok((
        usize::try_from(u64::from_be_bytes(data[..8].try_into()?))?,
        peer,
    ))
}

pub(super) async fn paired(socks: SocketAddr, start: Instant, rounds: usize) -> Result<Value> {
    let (control, app) = socks_udp(socks).await?;
    let targets = [
        UdpSocket::bind("127.0.0.1:0").await?,
        UdpSocket::bind("127.0.0.1:0").await?,
    ];
    let addresses = [targets[0].local_addr()?, targets[1].local_addr()?];
    let us = |at: Instant| at.saturating_duration_since(start).as_micros() as u64;
    let mut due = start;
    let mut events: Vec<Event> = Vec::with_capacity(2 * rounds);
    let mut received = 0;
    let mut reply = [0; 19];
    while received < 2 * rounds {
        let (target, (id, peer)) = tokio::select! {
            _ = tokio::time::sleep_until(due.into()) => {
                if events.len() == 2 * rounds {
                    break;
                }
                let planned_us = us(due);
                let send = async |id: usize| -> Result<Event> {
                    let wire = packet(addresses[id % 2], &(id as u64).to_be_bytes());
                    let started_us = us(Instant::now());
                    ensure!(app.send(&wire).await? == wire.len(), "short SOCKS UDP send");
                    Ok(Event { planned_us, started_us, sent_us: us(Instant::now()),
                        target_us: None, reply_us: None })
                };
                let first = events.len();
                let (a, b) = tokio::try_join!(send(first), send(first + 1))?;
                events.extend([a, b]);
                // Stay on the planned clock even if an earlier reply is late.
                if events.len() == 2 * rounds {
                    due = Instant::now() + Duration::from_secs(1);
                } else {
                    due += Duration::from_millis(40);
                }
                continue;
            }
            result = request(&targets[0]) => (0, result?),
            result = request(&targets[1]) => (1, result?),
            result = app.recv(&mut reply) => {
                let n = result?;
                let at = us(Instant::now());
                ensure!(n == 18, "changed UDP reply length");
                let id = usize::try_from(!u64::from_be_bytes(reply[10..18].try_into()?))?;
                let event = events.get_mut(id).context("unissued UDP reply")?;
                ensure!(event.target_us.is_some() && event.reply_us.is_none(),
                    "premature or duplicate UDP reply");
                ensure!(reply[..n] == packet(addresses[id % 2], &reply[10..n]),
                    "wrong SOCKS UDP reply target");
                event.reply_us = Some(at);
                received += 1;
                continue;
            }
        };
        let event = events.get_mut(id).context("unissued UDP request")?;
        ensure!(
            id % 2 == target && event.target_us.is_none(),
            "misrouted or duplicate UDP request"
        );
        event.target_us = Some(us(Instant::now()));
        // Transform the number so that a reflected request cannot be a reply.
        let payload = (!(id as u64)).to_be_bytes();
        ensure!(targets[target].send_to(&payload, peer).await? == payload.len());
    }
    drop(control);
    let target_received = events.iter().filter(|e| e.target_us.is_some()).count();
    let first_reply_us = events.iter().filter_map(|e| e.reply_us).min();
    let events: Vec<_> = events
        .into_iter()
        .enumerate()
        .map(|(id, e)| {
            json!({
                "id":id, "target":id % 2, "planned_us":e.planned_us, "started_us":e.started_us,
                "sent_us":e.sent_us, "target_us":e.target_us, "reply_us":e.reply_us,
                "sent_bytes":8, "received_bytes":if e.reply_us.is_some() { 8 } else { 0 }
            })
        })
        .collect();
    Ok(json!({
        "sent":events.len(), "sent_bytes":events.len() * 8, "target_received":target_received,
        "received":received, "bytes":received * 8, "first_reply_us":first_reply_us, "events":events
    }))
}
