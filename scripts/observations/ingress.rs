//! Loopback fixture only. Store event order, counters and disposable equality
//! labels in memory until the runtime exits. No packet bytes or addresses.
use std::{
    hash::{DefaultHasher, Hasher},
    io::{self, Write},
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
        OnceLock,
    },
};

const QUEUE: u8 = 1;
pub(crate) const EMIT: u8 = 2;
pub(crate) const SINGLE: u8 = 3;
const BATCH: u8 = 4;
pub(crate) const READ: u8 = 5;
pub(crate) const TAKE: u8 = 6;
pub(crate) const ROUTE: u8 = 7;
pub(crate) const QUIC: u8 = 8;

struct Events {
    client: bool,
    salt: u64,
    used: AtomicUsize,
    rows: Box<[[AtomicU64; 2]]>,
}

static EVENTS: OnceLock<Events> = OnceLock::new();

pub struct Dump(std::fs::File);

pub fn start(role: &str) -> io::Result<Dump> {
    let bad = || io::Error::other("invalid loopback fixture");
    let dir = std::path::PathBuf::from(std::env::var_os("MAVERICK_INGRESS_DIR").ok_or_else(bad)?);
    let salt = std::env::var("MAVERICK_INGRESS_SALT")
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or_else(bad)?;
    let capacity = match role {
        "server" => 2_000_000,
        "c0" | "c1" | "c2" | "c3" => 600_000,
        _ => return Err(bad()),
    };
    let file = std::fs::File::create_new(dir.join(format!("{role}.bin")))?;
    let rows = (0..capacity)
        .map(|_| std::array::from_fn(|_| AtomicU64::new(0)))
        .collect();
    EVENTS
        .set(Events {
            client: role != "server",
            salt,
            used: AtomicUsize::new(0),
            rows,
        })
        .map_err(|_| bad())?;
    Ok(Dump(file))
}

fn log() -> &'static Events {
    EVENTS.get().expect("missing loopback fixture")
}

impl Drop for Dump {
    fn drop(&mut self) {
        let n = log().used.load(Relaxed);
        if n > log().rows.len() {
            return;
        }
        let mut out = io::BufWriter::new(&self.0);
        let mut save = || -> io::Result<()> {
            out.write_all(&(n as u64).to_le_bytes())?;
            for row in &log().rows[..n] {
                for item in row {
                    out.write_all(&item.load(Relaxed).to_le_bytes())?;
                }
            }
            out.write_all(b"INGRESS1")?;
            out.flush()
        };
        if save().is_err() {
            eprintln!("incomplete observation");
        }
    }
}

pub(crate) fn client() -> bool {
    log().client
}

pub(crate) fn record(kind: u8, id: u64, a: u32, b: u32) {
    let i = log().used.fetch_add(1, Relaxed);
    if let Some(row) = log().rows.get(i) {
        row[0].store(id, Relaxed);
        row[1].store(
            (u64::from(kind) << 56) | (u64::from(a) << 32) | u64::from(b),
            Relaxed,
        );
    }
}

pub(crate) fn invalid() {
    record(0, 0, 0, 0);
}

pub(crate) fn label(packet: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    h.write_u64(log().salt);
    h.write_usize(packet.len());
    h.write(&packet[packet.len().saturating_sub(16)..]);
    h.finish()
}

pub(crate) fn queued(data: &[u8], ordinal: usize) {
    let Some(first) = data.get(..4) else { return };
    let id = u32::from_be_bytes(first.try_into().unwrap());
    if id < 4000
        && data.len() == [4, 256, 1024, 1100][(id % 4) as usize]
        && data[4..].iter().all(|&b| b == 0xa8)
    {
        record(QUEUE, id.into(), ordinal as u32, 0);
    }
}

// Only server connections use a companion or a blocking submission.
// Read the client batch return on the same thread before any await.
pub(crate) fn submit(
    state: &quinn_udp::UdpSocketState,
    socket: quinn_udp::UdpSockRef<'_>,
    tx: &quinn_udp::Transmit<'_>,
) -> io::Result<()> {
    let result = state.try_send(socket, tx);
    if client() {
        let (count, n, interrupted) = state.take_batch_result();
        let segments = tx
            .contents
            .chunks(tx.segment_size.unwrap_or(tx.contents.len()));
        if count != segments.len() || count > 32 || result.is_ok() != (n >= 0) {
            invalid();
        }
        for (pos, packet) in segments.enumerate() {
            let info = (interrupted.min(255) << 16) | ((count as u32) << 8) | pos as u32;
            record(BATCH, label(packet), info, n as u32);
        }
    }
    result
}
