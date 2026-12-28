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
    pub inspect: bool,
    pub submitted: u64,
    before: u64,
    attempts: usize,
}

impl Turn {
    pub fn begin(conn: &Transport, paused: bool, submitted: u64) -> Self {
        let stats = conn.stats();
        Self {
            at: Instant::now(),
            acked: stats.acked_bytes,
            blocked: [
                stats.data_blocked_sent_count,
                stats.stream_data_blocked_sent_count,
            ],
            paused,
            inspect: false,
            submitted,
            before: submitted,
            attempts: 0,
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
// Extra fields are observations, not a congestion or flow-control verdict.
// 32 accepted body bytes (including the Maverick header). 33..35 accepted
// on partial writes, sum of the remainders, count leaving less than LARGE.
// 36..38 zero, partial and total attempts that began below LARGE. 39..41
// calls, accepted bytes and zero attempts while a small input bypassed a hold.
// 42..44 zero results by cause: Done, StreamBlocked or Ok(0).
// 45..48 partition BLOCKED ns: at least six bytes submitted on OTHER
// streams later in the same pass; other sibling progress; at least eight
// attempts and none succeeded; fewer attempts and none succeeded.
// 49..51 counts of the first three cases. 52..53 PARTIAL ns and count
// with a later sibling write. 54 PARTIAL ns leaving a small remainder.
// 55 HELD or LATER ns with progress elsewhere in the pass.
// 56..60 zero-to-next-positive intervals: count, ns, count with the same
// connection ACK counter, count with intervening sibling progress, and
// intervening body bytes. 61..67 longest interval ns, start/end offsets
// from this stream's first observed visit, sibling bytes, ACK delta, number
// of zero attempts, and bytes pending at its start. 68..72 partial-to-next
// intervals: count, sum ns, max ns, intervening bytes, same ACK count.
// 73 QUEUED ns with sibling progress. 74 sum of input lengths at zero
// writes. 75..77 BLOCKED ns with any later write in this pass, another
// write before the next visit, and no observed ACK change, respectively.
// 78..79 of the bypass calls in 39..40, calls and accepted bytes on
// remainders of partially submitted frames (exclude new small frames).
// 80..86 and 88..94 repeat 13..19 for the first two 1.4 s intervals on
// THIS stream's clock (not the application's cutoffs). 87 and 95 repeat 45.
const EMPTY: usize = 13;
const QUEUED: usize = 14;
const HELD: usize = 15;
const LATER: usize = 16;
const BLOCKED: usize = 17;
const PARTIAL: usize = 18;
const OTHER: usize = 19;
const PERIOD_NS: u64 = 1_400_000_000;

#[derive(Clone, Copy)]
pub(super) enum Outcome {
    Done,
    Blocked,
    Accepted(usize),
}

struct Wait {
    since: u64,
    submitted: u64,
    acked: u64,
    attempts: u64,
    length: u64,
}

impl Wait {
    fn new(turn: &Turn, since: u64, length: u64) -> Self {
        Self {
            since,
            submitted: turn.submitted,
            acked: turn.acked,
            attempts: 1,
            length,
        }
    }
}

pub(super) struct Summary {
    data: [u64; 96],
    payload: usize,
    last: Option<Instant>,
    last_sent: Option<Instant>,
    acked: u64,
    state: usize,
    receiver: [bool; 3],
    write: Option<usize>,
    remainder: usize,
    zero: Option<Wait>,
    partial: Option<Wait>,
    after: u64,
    own: u64,
    witness: usize,
    sibling: bool,
    later: bool,
}

impl Summary {
    pub fn start(id: u64, server: bool) -> Option<Box<Self>> {
        enabled().then(|| Box::new(Self::new(id, server)))
    }

    fn new(id: u64, server: bool) -> Self {
        let mut data = [0; 96];
        data[0] = id;
        data[1] = u64::from(server);
        Self {
            data,
            payload: 0,
            last: None,
            last_sent: None,
            acked: 0,
            state: EMPTY,
            receiver: [false; 3],
            write: None,
            remainder: 0,
            zero: None,
            partial: None,
            after: 0,
            own: 0,
            witness: 48,
            sibling: false,
            later: false,
        }
    }

    pub fn prepare(&mut self, wire: &[u8]) {
        if wire[0] == maverick_core::FrameType::TcpData as u8 {
            self.payload = wire.len() - FRAME_HEADER_LEN;
            self.remainder = wire.len();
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

    pub fn wrote(&mut self, outcome: Outcome, len: usize, paused: bool) {
        if self.payload == 0 {
            return;
        }
        let sent = match outcome {
            Outcome::Done => {
                self.data[42] += 1;
                0
            }
            Outcome::Blocked => {
                self.data[43] += 1;
                0
            }
            Outcome::Accepted(n) => {
                self.data[44] += u64::from(n == 0);
                n
            }
        };
        self.remainder = len - sent;
        let d = &mut self.data;
        d[6] += 1;
        d[32] += sent as u64;
        self.write = Some(sent);
        if len < driver::BulkBurst::LARGE {
            d[36] += u64::from(sent == 0);
            d[37] += u64::from(sent > 0 && sent < len);
            d[38] += 1;
            if paused {
                d[39] += 1;
                d[40] += sent as u64;
                d[41] += u64::from(sent == 0);
                if len < self.payload + FRAME_HEADER_LEN {
                    d[78] += 1;
                    d[79] += sent as u64;
                }
            }
        }
        if sent == 0 {
            d[8] += 1;
            d[74] += len as u64;
            return;
        }
        d[26] += 1;
        if sent != len {
            d[7] += 1;
            d[33] += sent as u64;
            d[34] += self.remainder as u64;
            d[35] += u64::from(self.remainder < driver::BulkBurst::LARGE);
            return;
        }
        let bytes = std::mem::take(&mut self.payload) as u64;
        d[2] += bytes;
        d[4] += 1;
        d[25] += u64::from(bytes == 65536);
        d[31] += bytes * bytes;
    }

    // Measure between visits. Do not charge time since the last successful
    // write to an empty queue or to a failed attempt that happened later.
    fn elapsed(&mut self, turn: &Turn) {
        let Some(last) = self.last else { return };
        let dt = (turn.at - last).as_nanos() as u64;
        let d = &mut self.data;
        let before = d[12];
        d[12] += dt;
        d[self.state] += dt;
        if before < 2 * PERIOD_NS {
            for (offset, origin) in [(80, 0), (88, PERIOD_NS)] {
                let slice = d[12]
                    .min(origin + PERIOD_NS)
                    .saturating_sub(before.max(origin));
                d[offset + self.state - EMPTY] += slice;
                if self.state == BLOCKED && self.witness == 45 {
                    d[offset + 7] += slice;
                }
            }
        }
        for (i, active) in self.receiver.iter().enumerate() {
            if *active {
                d[21 + i] += dt;
            }
        }
        let same_ack = turn.acked == self.acked;
        match self.state {
            HELD | LATER => {
                if same_ack {
                    d[24] += dt;
                }
                if self.sibling {
                    d[55] += dt;
                }
            }
            BLOCKED => {
                d[self.witness] += dt;
                if self.later {
                    d[75] += dt;
                }
                if turn.submitted > self.after {
                    d[76] += dt;
                }
                if same_ack {
                    d[77] += dt;
                }
            }
            PARTIAL => {
                if self.later {
                    d[52] += dt;
                }
                if self
                    .partial
                    .as_ref()
                    .is_some_and(|p| p.length < driver::BulkBurst::LARGE as u64)
                {
                    d[54] += dt;
                }
            }
            QUEUED if self.sibling => d[73] += dt,
            _ => {}
        }
    }

    fn resumed(&mut self, turn: &Turn) {
        let d = &mut self.data;
        if let Some(z) = self.zero.take() {
            let span = d[12] - z.since;
            let others = turn.submitted - z.submitted;
            d[56] += 1;
            d[57] += span;
            d[58] += u64::from(turn.acked == z.acked);
            d[59] += u64::from(others != 0);
            d[60] += others;
            if span > d[61] {
                d[61] = span;
                d[62] = z.since;
                d[63] = d[12];
                d[64] = others;
                d[65] = turn.acked.saturating_sub(z.acked);
                d[66] = z.attempts;
                d[67] = z.length;
            }
        }
        if let Some(a) = self.partial.take() {
            let span = d[12] - a.since;
            d[68] += 1;
            d[69] += span;
            d[70] = d[70].max(span);
            d[71] += turn.submitted - a.submitted;
            d[72] += u64::from(turn.acked == a.acked);
        }
    }

    pub fn visit(&mut self, turn: &mut Turn, held: bool, queued: bool, receiver: [bool; 3]) {
        if self.data[2] + self.data[3] == 0 && self.payload == 0 {
            return;
        }
        self.elapsed(turn);
        self.data[11] += 1;
        self.last = Some(turn.at);
        self.acked = turn.acked;
        self.receiver = receiver;
        self.data[28..30].copy_from_slice(&turn.blocked);
        let write = self.write.take();
        self.own = write.unwrap_or(0) as u64;
        turn.attempts += usize::from(write.is_some());
        if self.own != 0 {
            self.resumed(turn);
            turn.submitted += self.own;
            if self.payload == 0 {
                if let Some(previous) = self.last_sent.replace(turn.at) {
                    self.data[30] = self.data[30].max((turn.at - previous).as_nanos() as u64);
                }
            }
        }
        self.after = turn.submitted;
        self.state = if self.payload == 0 {
            if queued {
                QUEUED
            } else {
                EMPTY
            }
        } else if write == Some(0) {
            if let Some(z) = self.zero.as_mut() {
                z.attempts += 1
            } else {
                self.zero = Some(Wait::new(turn, self.data[12], self.remainder as u64));
            }
            BLOCKED
        } else if self.own != 0 {
            self.partial = Some(Wait::new(turn, self.data[12], self.remainder as u64));
            PARTIAL
        } else if held {
            if turn.paused {
                self.data[9] += 1;
                HELD
            } else {
                self.data[10] += 1;
                LATER
            }
        } else {
            OTHER
        };
        turn.inspect |= matches!(self.state, HELD | LATER | PARTIAL | BLOCKED | QUEUED);
    }

    pub fn finish(&mut self, turn: &Turn) {
        if self.last != Some(turn.at) {
            return;
        }
        let later = turn.submitted - self.after;
        self.later = later != 0;
        self.sibling = turn.submitted - turn.before > self.own;
        if self.state == PARTIAL && self.later {
            self.data[53] += 1;
        }
        if self.state != BLOCKED {
            return;
        }
        self.data[27] += u64::from(self.later);
        // No packet is read between these writes. Six later body bytes
        // exceed the maximum DATA header for the fixture's 64 KiB frames.
        // This is a witness of other progress, not a per-stream ACK trace.
        self.witness = if later >= 6 {
            45
        } else if self.sibling {
            46
        } else if turn.attempts >= 8 {
            47
        } else {
            48
        };
        if self.witness < 48 {
            self.data[self.witness + 4] += 1;
        }
    }
}
impl Drop for Summary {
    fn drop(&mut self) {
        // The reader requires both endpoints and recomputes the byte totals.
        if self.data[2].max(self.data[3]) > 0 && self.data[2].min(self.data[3]) == 0 {
            let _ = writeln!(std::io::stdout().lock(), "service_counters {:?}", self.data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(at: Instant, submitted: u64) -> Turn {
        Turn {
            at,
            acked: 3,
            blocked: [1, 2],
            paused: false,
            inspect: false,
            submitted,
            before: submitted,
            attempts: 0,
        }
    }
    fn stream() -> Summary {
        let mut s = Summary::new(4, true);
        s.payload = 65536;
        s.remainder = 65536 + FRAME_HEADER_LEN;
        s
    }

    #[test]
    fn distinguish_a_later_writer_from_a_pass_without_progress() {
        let at = Instant::now();
        let mut a = stream();
        let mut b = stream();
        let mut t = turn(at, 0);
        a.wrote(Outcome::Done, 65550, false);
        a.visit(&mut t, false, true, [false; 3]);
        b.wrote(Outcome::Accepted(55000), 65550, false);
        b.visit(&mut t, false, false, [false; 3]);
        a.finish(&t);
        b.finish(&t);
        assert_eq!(a.data[49], 1);
        assert_eq!(b.data[35], 1);
        let mut p = turn(at + Duration::from_micros(10), t.submitted);
        p.paused = true;
        a.visit(&mut p, true, false, [false; 3]);
        b.wrote(Outcome::Accepted(10550), 10550, true);
        b.visit(&mut p, false, false, [false; 3]);
        a.finish(&p);
        b.finish(&p);
        assert_eq!(a.data[45], 10000);
        assert_eq!(b.data[54], 10000);
        assert_eq!(&b.data[38..42], &[1, 1, 10550, 0]);
        assert_eq!(&b.data[78..80], &[1, 10550]);
        assert_eq!(b.data[68], 1);
        assert_eq!(b.data[32], b.data[2] + FRAME_HEADER_LEN as u64);
        let mut p = turn(at + Duration::from_micros(30), p.submitted);
        p.acked = 4;
        a.wrote(Outcome::Accepted(65550), 65550, false);
        a.visit(&mut p, false, false, [false; 3]);
        assert_eq!(a.data[55], 20000);
        assert_eq!(
            &a.data[56..68],
            &[1, 30000, 0, 1, 65550, 30000, 0, 30000, 65550, 1, 1, 65550]
        );
        assert_eq!(a.data[12], a.data[13..20].iter().sum::<u64>());
        assert_eq!(a.data[17], a.data[45..49].iter().sum::<u64>());
        assert_eq!(a.data[87], 10000);
    }

    #[test]
    fn a_small_frame_is_not_a_partial_tail() {
        let mut fresh = Summary::new(8, true);
        fresh.payload = 1024;
        fresh.wrote(Outcome::Accepted(1038), 1038, true);
        assert_eq!(&fresh.data[39..42], &[1, 1038, 0]);
        assert_eq!(&fresh.data[78..80], &[0, 0]);
    }

    #[test]
    fn repeated_zeroes_use_one_wait_and_split_at_both_boundaries() {
        let mut m = stream();
        let at = Instant::now();
        let mut t = turn(at, 0);
        t.attempts = 7;
        m.wrote(Outcome::Blocked, 65550, false);
        m.visit(&mut t, false, false, [false; 3]);
        m.finish(&t);
        let mut t = turn(at + Duration::from_millis(1500), 0);
        m.wrote(Outcome::Accepted(0), 65550, false);
        m.visit(&mut t, false, false, [false; 3]);
        m.finish(&t);
        let mut t = turn(at + Duration::from_millis(3000), 0);
        m.wrote(Outcome::Accepted(65550), 65550, false);
        m.visit(&mut t, false, false, [false; 3]);
        assert_eq!(&m.data[42..45], &[0, 1, 1]);
        assert_eq!(&m.data[45..49], &[0, 0, 1500000000, 1500000000]);
        assert_eq!(m.data[56], 1);
        assert_eq!(m.data[58], 1);
        assert_eq!(m.data[66], 2);
        assert_eq!(m.data[84], PERIOD_NS);
        assert_eq!(m.data[92], PERIOD_NS);
        assert_eq!(m.data[77], 3_000_000_000);
    }

    #[test]
    fn partial_and_queue_do_not_claim_a_later_write_on_the_same_stream() {
        let at = Instant::now();
        let mut m = stream();
        let mut t = turn(at, 0);
        m.wrote(Outcome::Accepted(100), 65550, false);
        m.visit(&mut t, false, true, [false; 3]);
        t.submitted += 1024;
        m.finish(&t);
        let mut t = turn(at + Duration::from_millis(1), t.submitted);
        m.wrote(Outcome::Accepted(65450), 65450, false);
        m.visit(&mut t, false, true, [true; 3]);
        m.finish(&t);
        let mut t = turn(at + Duration::from_millis(2), t.submitted);
        m.visit(&mut t, false, false, [false; 3]);
        assert_eq!(&m.data[52..55], &[1000000, 1, 0]);
        assert_eq!(m.data[71], 1024);
        assert_eq!(m.data[73], 0);
        assert_eq!(m.data[14], 1000000);
        assert_eq!(&m.data[21..24], &[1000000; 3]);
    }
}
