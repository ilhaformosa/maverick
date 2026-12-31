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

pub(crate) const QUEUE: u8 = 1;
pub(crate) const EMIT: u8 = 2;
pub(crate) const SINGLE: u8 = 3;
pub(crate) const BATCH: u8 = 4;
pub(crate) const COMPANION: u8 = 11;
pub(crate) const BACKGROUND: u8 = 12;
pub(crate) const BYTES: u8 = 13;
pub(crate) const READ: u8 = 5;
pub(crate) const TAKE: u8 = 6;
pub(crate) const ROUTE: u8 = 7;
pub(crate) const QUIC: u8 = 8;

struct Events {
    sender: bool,
    reverse: bool,
    fixed: bool,
    start: std::time::Instant,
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
    let mode = std::env::var("MAVERICK_INGRESS_CASE").map_err(|_| bad())?;
    let reverse = mode == "return";
    if !matches!(mode.as_str(), "return" | "timed" | "fixed")
        || !matches!(role, "server" | "c0" | "c1" | "c2" | "c3")
        || (reverse && !matches!(role, "server" | "c0"))
        || !dir.is_absolute()
        || Some(dir.as_os_str()) != std::env::var_os("TMPDIR").as_deref()
    {
        return Err(bad());
    }
    let sender = (role == "server") == reverse;
    let capacity = if !sender || reverse { 2_000_000 } else { 600_000 };
    let file = std::fs::File::create_new(dir.join(format!("{role}.bin")))?;
    let rows = (0..capacity)
        .map(|_| std::array::from_fn(|_| AtomicU64::new(0)))
        .collect();
    EVENTS
        .set(Events {
            sender,
            reverse,
            fixed: mode == "fixed",
            start: std::time::Instant::now(),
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

pub(crate) fn sender() -> bool {
    log().sender
}

pub(crate) fn record(kind: u8, id: u64, a: u32, b: u32) {
    let kind = if a > 0xff_ffff { 0 } else { kind };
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

// The synthetic target number and payload length must agree. Keep probes
// in the FIFO, even though they are not part of the numbered workload.
fn number(data: &[u8]) -> Option<u64> {
    if data == b"after-pressure" {
        return Some(u64::from(u32::MAX));
    }
    let id = u32::from_be_bytes(data.get(..4)?.try_into().ok()?);
    let offset = if log().reverse { id % 1002 } else { id % 1000 };
    let length = if log().reverse && id < 16 * 1002 && offset == 1001 {
        4
    } else if log().fixed && id < 1000 {
        4
    } else if !log().fixed && offset < 1000 && id < if log().reverse { 16 * 1002 } else { 4000 } {
        [4, 256, 1024, 1100][(offset % 4) as usize]
    } else {
        return None;
    };
    (length == data.len() && data[4..].iter().all(|&b| b == 0xa8)).then_some(u64::from(id))
}

pub(crate) fn message(kind: u8, data: &[u8], ordinal: usize, bytes: usize) {
    if let Some(id) = number(data) {
        record(kind, id, ordinal as u32, bytes as u32);
    } else {
        invalid();
    }
}

pub fn local(encoded: &[u8], sent: usize) {
    if log().reverse {
        if sent == encoded.len() && sent >= 14 {
            message(10, &encoded[10..], 0, log().start.elapsed().as_micros() as usize);
        } else {
            invalid();
        }
    }
}

// Observe the original return before any await, including on the native
// background sender. A partial count does not identify completed members.
pub(crate) fn submit(
    state: &quinn_udp::UdpSocketState,
    socket: quinn_udp::UdpSockRef<'_>,
    tx: &quinn_udp::Transmit<'_>,
    kind: u8,
) -> io::Result<()> {
    let result = state.try_send(socket, tx);
    if sender() {
        let (count, n, interrupted) = state.take_batch_result();
        let segments = tx.contents.chunks(tx.segment_size.unwrap_or(tx.contents.len()));
        if count != segments.len() || count > 32 || n > count as isize || result.is_ok() != (n >= 0) {
            invalid();
        }
        for (pos, packet) in segments.enumerate() {
            let info = (interrupted.min(255) << 16) | ((count as u32) << 8) | pos as u32;
            record(kind, label(packet), info, n as u32);
        }
    }
    result
}
