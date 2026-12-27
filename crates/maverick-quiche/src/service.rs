//! Numeric observations for the private loopback fixture. Keep the path
//! passive: asking quiche for stream capacity can consume a peer stop event.
//! Use the outcomes of existing writes and connection counters instead.
use super::*;
use std::io::Write;
use std::time::Instant;

pub(super) fn enabled() -> bool {
    std::env::var("MAVERICK_COUNT_SERVICE").is_ok_and(|s| s == "1")
}

// One reference per driver pass. Intervals are attributed to the state at
// the previous visit. The application and kernel may run between visits.
pub(super) struct Turn {
    at: Instant,
    acked: u64,
    blocked: [u64; 2],
    pub paused: bool,
    pub retry: bool,
}

impl Turn {
    pub fn begin(conn: &Transport, paused: bool) -> Self {
        let stats = conn.stats();
        Self {
            at: Instant::now(),
            acked: stats.acked_bytes,
            blocked: [
                stats.data_blocked_sent_count,
                stats.stream_data_blocked_sent_count,
            ],
            paused,
            retry: false,
        }
    }
}

// The output row contains only the stream number, side and numeric totals.
// 0..=5 id, server, payload bytes sent/received, frames sent/received.
// 6..=11 body calls, partial, blocked, held at pass start, held later, visits.
// 12 elapsed ns. The mutually exclusive states 13..=19 partition it.
// 20 full inbound events. 21..=24 ns pending delivery, occupied channel,
// readable, and held without new acknowledged bytes. These can overlap.
// 25 full 64 KiB frames, 26 successful body calls, 27 stalls with a later
// sibling write in that pass. 28 and 29 are connection-wide snapshots of
// DATA_BLOCKED and STREAM_DATA_BLOCKED frames, never sum over streams.
// 30 max time between completed sends in ns. 31 sum of send frame lengths
// squared to distinguish frame size distributions at equal byte counts.
const EMPTY: usize = 13;
const QUEUED: usize = 14;
const HELD: usize = 15;
const LATER: usize = 16;
const BLOCKED: usize = 17;
const PARTIAL: usize = 18;
const OTHER: usize = 19;

pub(super) struct Summary {
    data: [u64; 32],
    payload: usize,
    last: Option<Instant>,
    last_sent: Option<Instant>,
    acked: u64,
    state: usize,
    receiver: [bool; 3],
    write: Option<usize>,
    sent: bool,
}

impl Summary {
    pub fn start(id: u64, server: bool) -> Option<Box<Self>> {
        enabled().then(|| {
            let mut data = [0; 32];
            data[0] = id;
            data[1] = u64::from(server);
            Box::new(Self {
                data,
                payload: 0,
                last: None,
                last_sent: None,
                acked: 0,
                state: EMPTY,
                receiver: [false; 3],
                write: None,
                sent: false,
            })
        })
    }

    pub fn prepare(&mut self, wire: &[u8]) {
        if wire[0] == maverick_core::FrameType::TcpData as u8 {
            self.payload = wire.len() - FRAME_HEADER_LEN;
        }
    }

    pub fn received(&mut self, frame: &Frame) {
        if frame.frame_type == maverick_core::FrameType::TcpData {
            self.data[3] += frame.payload.len() as u64;
            self.data[5] += 1;
        }
    }

    pub fn full(&mut self) {
        self.data[20] += 1;
    }

    pub fn wrote(&mut self, sent: usize, len: usize) {
        if self.payload == 0 {
            return;
        }
        self.data[6] += 1;
        self.write = Some(sent);
        if sent == 0 {
            self.data[8] += 1;
            return;
        }
        self.data[26] += 1;
        if sent != len {
            self.data[7] += 1;
            return;
        }
        let bytes = std::mem::take(&mut self.payload) as u64;
        self.data[2] += bytes;
        self.data[4] += 1;
        self.data[25] += u64::from(bytes == 65536);
        self.data[31] += bytes * bytes;
    }

    pub fn visit(&mut self, turn: &mut Turn, held: bool, queued: bool, receiver: [bool; 3]) {
        if self.data[2] + self.data[3] == 0 && self.payload == 0 {
            return;
        }
        let d = &mut self.data;
        if let Some(last) = self.last {
            let dt = (turn.at - last).as_nanos() as u64;
            d[12] += dt;
            d[self.state] += dt;
            for (i, active) in self.receiver.iter().enumerate() {
                if *active {
                    d[21 + i] += dt;
                }
            }
            if matches!(self.state, HELD | LATER) && turn.acked == self.acked {
                d[24] += dt;
            }
        }
        d[11] += 1;
        self.last = Some(turn.at);
        self.acked = turn.acked;
        self.receiver = receiver;
        d[28..30].copy_from_slice(&turn.blocked);
        let write = self.write.take();
        self.sent = write.is_some_and(|n| n > 0);
        if self.sent && self.payload == 0 {
            if let Some(previous) = self.last_sent.replace(turn.at) {
                d[30] = d[30].max((turn.at - previous).as_nanos() as u64);
            }
        }
        self.state = if self.payload == 0 {
            if queued {
                QUEUED
            } else {
                EMPTY
            }
        } else if write == Some(0) {
            turn.retry = true;
            BLOCKED
        } else if self.sent {
            PARTIAL
        } else if held {
            if turn.paused {
                d[9] += 1;
                HELD
            } else {
                d[10] += 1;
                LATER
            }
        } else {
            OTHER
        };
    }

    pub fn follow(&mut self, later: &mut bool) {
        if self.state == BLOCKED && *later {
            self.data[27] += 1;
        }
        *later |= self.sent;
    }
}

impl Drop for Summary {
    fn drop(&mut self) {
        // The reader requires both endpoints and recomputes the byte totals.
        if self.data[2].max(self.data[3]) > 1024 * 1024 && self.data[2].min(self.data[3]) == 0 {
            let _ = writeln!(std::io::stdout().lock(), "service_counters {:?}", self.data);
        }
    }
}

#[test]
fn partial_submission_and_later_service_are_distinct() {
    let mut m = Summary {
        data: [0; 32],
        payload: 65536,
        last: None,
        last_sent: None,
        acked: 0,
        state: EMPTY,
        receiver: [false; 3],
        write: None,
        sent: false,
    };
    let mut p = Turn {
        at: Instant::now(),
        acked: 3,
        blocked: [1, 2],
        paused: false,
        retry: false,
    };
    m.visit(&mut p, true, true, [false; 3]);
    p.at += Duration::from_micros(100);
    m.wrote(0, 65550);
    m.visit(&mut p, false, true, [false; 3]);
    assert!(p.retry);
    let mut other = true;
    m.follow(&mut other);
    p.at += Duration::from_micros(20);
    m.wrote(100, 65550);
    m.visit(&mut p, false, false, [true; 3]);
    assert_eq!(m.data[2], 0);
    p.at += Duration::from_micros(5);
    m.wrote(65450, 65450);
    m.visit(&mut p, false, true, [false; 3]);
    assert_eq!(&m.data[2..12], &[65536, 0, 1, 0, 3, 1, 1, 0, 1, 4]);
    assert_eq!(m.data[12], 125000);
    assert_eq!(m.data[12], m.data[13..20].iter().sum::<u64>());
    assert_eq!(m.data[LATER], 100000);
    assert_eq!(m.data[24], 100000);
    assert_eq!(m.data[27], 1);
    assert_eq!(&m.data[21..24], &[5000; 3]);
}
