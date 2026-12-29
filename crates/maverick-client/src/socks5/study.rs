//! Socket-local observations for the numbered startup UDP workload.
use super::UdpRoute;
use maverick_core::h3_channel::{sample_us, study_enabled, study_udp};
use std::net::{Ipv4Addr, SocketAddr};

const STRIDE: usize = 1_002;
const READS: usize = 16 * STRIDE;
const SIZES: usize = 1 + 64;

// Match startup_udp::packets_for, including its two four-byte control
// messages per target. A read here precedes peer admission and queueing.
fn synthetic_id(wire: &[u8]) -> Option<u64> {
    let target = wire.strip_prefix(&[0, 0, 0, 1, 127, 0, 0, 1])?;
    let [hi, lo, a, b, c, d, fill @ ..] = target else {
        return None;
    };
    let id = u32::from_be_bytes([*a, *b, *c, *d]) as usize;
    if (*hi == 0 && *lo == 0) || id >= READS {
        return None;
    }
    let n = id % STRIDE;
    let len = if n < 1_000 {
        [4, 256, 1024, 1100][n % 4]
    } else {
        4
    };
    const FILL: [u8; 1096] = [0xa8; 1096];
    (fill == &FILL[..len - 4]).then_some(id as u64)
}

pub(super) struct Capture {
    reads: Vec<[u64; 2]>,
    sizes: Vec<[u64; 4]>,
    requested: usize,
    skipped: u64,
}

impl Capture {
    pub(super) fn open(route: UdpRoute) -> Option<Self> {
        (study_enabled() && matches!(route, UdpRoute::H3Native | UdpRoute::PreferNative)).then(
            || Self {
                reads: Vec::with_capacity(READS),
                sizes: Vec::with_capacity(SIZES),
                requested: 0,
                skipped: 0,
            },
        )
    }

    pub(super) fn read(&mut self, peer: SocketAddr, wire: &[u8]) {
        let at = sample_us();
        if self.reads.len() < READS && peer.ip() == Ipv4Addr::LOCALHOST {
            if let Some(id) = synthetic_id(wire) {
                self.reads.push([id, at]);
                return;
            }
        }
        self.skipped += 1;
    }

    // Keep the largest attempt even if a smaller fallback succeeded.
    pub(super) fn request(&mut self, bytes: usize) {
        self.requested = self.requested.max(bytes);
    }

    pub(super) fn capacity(&mut self, targets: usize, socket: &socket2::SockRef<'_>) {
        if self.sizes.len() == SIZES {
            self.skipped += 1;
            return;
        }
        self.sizes.push([
            targets as u64,
            self.requested as u64,
            socket.recv_buffer_size().unwrap_or(0) as u64,
            sample_us(),
        ]);
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        study_udp(
            std::mem::take(&mut self.reads),
            std::mem::take(&mut self.sizes),
            self.skipped,
        );
    }
}

#[test]
fn only_accept_numbered_startup_datagrams() {
    let packet = |id: u32, size: usize| {
        let mut wire = vec![0, 0, 0, 1, 127, 0, 0, 1, 1, 0];
        wire.extend_from_slice(&id.to_be_bytes());
        wire.resize(10 + size, 0xa8);
        wire
    };
    for (id, size) in [
        (0, 4),
        (1, 256),
        (2, 1024),
        (999, 1100),
        (1000, 4),
        (1001, 4),
        (1002, 4),
        (1003, 256),
        (16031, 4),
    ] {
        assert_eq!(synthetic_id(&packet(id, size)), Some(id as u64));
    }
    for (id, size) in [(0, 3), (1, 4), (2, 1025), (1001, 256), (16032, 4)] {
        assert_eq!(synthetic_id(&packet(id, size)), None);
    }
    for i in [0, 2, 3, 7, 8, 265] {
        let mut wire = packet(1, 256);
        wire[i] ^= 1;
        assert_eq!(synthetic_id(&wire), None);
    }
}
