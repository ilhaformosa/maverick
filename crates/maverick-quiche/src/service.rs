//! Numeric observations for the private loopback fixture. Keep the path
//! passive: asking quiche for stream capacity can consume a peer stop event.
//! Use the outcomes of existing writes and connection counters instead.
use super::*;
use std::io::Write;
use std::time::Instant;

pub(super) fn enabled() -> bool {
    h3_channel::count_service()
}

pub(super) fn priority_pass(
    streams: &mut [crate::stream::Request],
    cursor: usize,
    skipped: usize,
    shared: bool,
) {
    let count = streams.len();
    for rank in 0..count {
        streams[(cursor + rank) % count].observe_priority(shared, rank < skipped);
    }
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
// 96..143: three 16-cell source groups (ready, pending, unknown). Each has
// frames, payload bytes, counts of 65000, 536, 65536, small counts and net
// bytes (payload threshold, then wire threshold), 65000+536 pairs, aligned
// pairs, aligned starts and ends, aligned starts of 65000, large followed by
// small, and small ending on a boundary. Alignment uses 64 KiB payload blocks.
// 144..152: 65000 followed by 536, indexed by previous group * 3 + current.
// 153..159: first payload and group, headers for small payloads and small
// wire frames, 65000 followed by 65536, last payload and group.
// 160..167: frames with a first partial, completed, completed after a zero
// before resuming, all subsequent zeros, further partials, initial remainder
// and original payload sums, completed frames outside the two examples.
// 168..191: four milestones from the first partial. Per milestone: count,
// ns, sibling bytes, ACK delta, with sibling bytes, unchanged ACK count.
// 192..263: completed frames by initial wire remainder (16 KiB steps up to
// 48 KiB) then next-visit ACK delta (zero, below 64 KiB, or at least 64 KiB).
// Per cell: count, sum of remainders, ns to retry, ns to resume,
// sibling bytes and ACK delta to resume. 264..319: two examples below.
// 320..323: successful extra UDP turns while this request was present,
// those using the normal cursor, times that cursor passed this request,
// and passes over an observed waiting frame later taken as TCP data.
// 324..331 and 332..339: observed frames without / with such a pass.
// Per group: taken, ns from first eligible queue observation to take,
// sibling body bytes during that wait, waits with sibling bytes, first
// positive writes, ns from take to first positive, completed frames,
// ns from first positive to completion. These use event clocks and overlap
// the visit-based columns. A frame taken between visits can go unobserved.
// 340..423: first TCP data frame, then later reads ready or pending on
// their first poll (28 cells each). Direct source reads only. All new
// durations use event clocks in ns, independent of visit-based intervals.
// 0..5 frames, payload, pending, read ns and max, read return to send.
// 6..9 successful send returns Q, send ns and max, Q after receipt.
// 10..11 paired receive edges B/A and total time inside those calls.
// 12..14 QBA count, lower bound to receipt and max. 15..17 same with
// previous frame completion also required and excluded from the interval.
// 18..20 sends with Q and previous B, overlap with the previous frame
// still in the sole slot (lower bound), positive such overlaps.
// 21..24 first positive F with BA, total lower and upper bounds from
// receipt to F, largest lower bound. 25..27 completed, F to end and max.
const SOURCE: usize = 340;
const SOURCE_FIELDS: usize = 28;
const WIDTH: usize = SOURCE + 3 * SOURCE_FIELDS;
const EXAMPLE: usize = 264;
const FIELDS: usize = 28;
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

// One record per original frame, even across several partial writes.
// 0..5 payload offset, payload size, initial wire remainder, source group,
// start ns, prior attempts in that pass. 6..11 later sibling bytes in
// that pass, subsequent zeros and partials, initial ACK and submitted
// counters, prior attempts in the retry pass. 12..23 are (ns, sibling
// bytes, ACK delta) at next visit, retry, positive write and completion.
// 24..27 prior attempts in the positive and final passes, held visits
// before retry and total attempts in the starting pass.
struct FirstPartial {
    row: [u64; FIELDS],
    reached: usize,
    zero_before_progress: bool,
}

impl FirstPartial {
    fn observe(
        &mut self,
        d: &mut [u64; WIDTH],
        turn: &Turn,
        write: Option<usize>,
        remaining: u64,
        held: bool,
    ) {
        let row = &mut self.row;
        let stage = match write {
            None => {
                row[26] += u64::from(held && self.reached < 2);
                1
            }
            Some(0) => {
                row[7] += 1;
                d[163] += 1;
                self.zero_before_progress |= self.reached < 3;
                2
            }
            Some(_) if remaining != 0 => {
                row[8] += 1;
                d[164] += 1;
                3
            }
            Some(_) => 4,
        };
        if stage <= self.reached {
            return;
        }
        let ns = d[12] - row[4];
        // Both submitted readings include this stream's current write.
        // Exclude every byte it accepted after the first partial, including
        // intermediate positive writes on the way to frame completion.
        let others = turn.submitted - row[10] - (row[2] - remaining);
        let feedback = turn.acked.saturating_sub(row[9]);
        for i in self.reached..stage {
            let k = 168 + 6 * i;
            d[k] += 1;
            d[k + 1] += ns;
            d[k + 2] += others;
            d[k + 3] += feedback;
            d[k + 4] += u64::from(others > 0);
            d[k + 5] += u64::from(turn.acked == row[9]);
            let pos = 12 + 3 * i;
            row[pos..pos + 3].copy_from_slice(&[ns, others, feedback]);
            // Only a visit can happen without a body call.
            if i != 0 {
                let rank = [11, 24, 25][i - 1];
                row[rank] = (turn.attempts - 1) as u64;
            }
        }
        self.reached = stage;
        if stage != 4 {
            return;
        }
        d[161] += 1;
        d[162] += u64::from(self.zero_before_progress);
        let size = (row[2] / 16384).min(3) as usize;
        let ack = match row[14] {
            0 => 0,
            1..=65535 => 1,
            _ => 2,
        };
        let k = 192 + 6 * (3 * size + ack);
        d[k] += 1;
        d[k + 1] += row[2];
        d[k + 2] += row[15];
        d[k + 3] += row[18];
        d[k + 4] += row[19];
        d[k + 5] += row[20];
        // Retain the longest waits to first positive progress. Earlier
        // completions win ties, including sub-clock-resolution intervals.
        let second = EXAMPLE + FIELDS;
        if d[EXAMPLE + 1] == 0 || row[18] > d[EXAMPLE + 18] {
            d.copy_within(EXAMPLE..second, second);
            d[EXAMPLE..second].copy_from_slice(row);
        } else if d[second + 1] == 0 || row[18] > d[second + 18] {
            d[second..second + FIELDS].copy_from_slice(row);
        }
        d[167] = d[161].saturating_sub(2);
    }
}

struct WaitingFrame {
    seen: Instant,
    submitted: u64,
    others: u64,
    passes: u64,
}

struct TakenFrame {
    group: usize,
    since: Instant,
    positive: bool,
}

// Delay reading Q until the next frame (including FIN) or teardown. The
// producer can resume after the consumer. Keep only one ticket per stream.
struct MeasuredFrame {
    base: usize,
    timing: Arc<h3_channel::SourceTiming>,
    events: SourceEvents,
}

#[derive(Default)]
struct SourceEvents {
    receipt: [u64; 2],
    previous: [u64; 2],
    first: u64,
    complete: u64,
}

impl SourceEvents {
    fn wrote(&mut self, sent: usize, len: usize) {
        if sent == 0 || (self.first != 0 && sent != len) {
            return;
        }
        let now = h3_channel::source_ns();
        if self.first == 0 {
            self.first = now;
        }
        if sent == len {
            self.complete = now;
        }
    }

    fn record(&self, d: &mut [u64], stamps: [u64; 4]) {
        let [requested, ready, sending, q] = stamps;
        let [b, a] = self.receipt;
        let [previous_b, previous_done] = self.previous;
        let lower = |end: u64, start: u64| end.saturating_sub(start).saturating_sub(1);
        d[3] += ready - requested;
        d[4] = d[4].max(ready - requested);
        d[5] += sending - ready;
        if q != 0 {
            d[6] += 1;
            d[7] += q - sending;
            d[8] = d[8].max(q - sending);
            d[9] += u64::from(a != 0 && q > a);
            if previous_b != 0 {
                // The same producer starts its next read after sending
                // the previous frame. This is overlap, not a wakeup cost.
                let overlap = lower(q.min(previous_b), sending);
                d[18] += 1;
                d[19] += overlap;
                d[20] += u64::from(overlap != 0);
            }
        }
        if b != 0 && a != 0 {
            d[10] += 1;
            d[11] += a - b;
            // A successful try_recv can begin before the frame exists.
            // Seeing a nonempty queue never substitutes for a send return.
            if q != 0 {
                let wait = lower(b, q);
                d[12] += 1;
                d[13] += wait;
                d[14] = d[14].max(wait);
                if previous_done != 0 {
                    let free = lower(b, q.max(previous_done));
                    d[15] += 1;
                    d[16] += free;
                    d[17] = d[17].max(free);
                }
            }
            if self.first != 0 {
                let since = lower(self.first, a);
                d[21] += 1;
                d[22] += since;
                d[23] += self.first - b + 1;
                d[24] = d[24].max(since);
            }
        }
        if self.complete != 0 {
            let tail = self.complete - self.first;
            d[25] += 1;
            d[26] += tail;
            d[27] = d[27].max(tail);
        }
    }
}

pub(super) struct Summary {
    data: [u64; WIDTH],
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
    first_partial: Option<FirstPartial>,
    after: u64,
    own: u64,
    witness: usize,
    sibling: bool,
    later: bool,
    waiting: Option<WaitingFrame>,
    taken: Option<TakenFrame>,
    receipt: [u64; 2],
    measured: Option<MeasuredFrame>,
}

impl Summary {
    pub fn start(id: u64, server: bool) -> Option<Box<Self>> {
        enabled().then(|| Box::new(Self::new(id, server)))
    }

    fn new(id: u64, server: bool) -> Self {
        let mut data = [0; WIDTH];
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
            first_partial: None,
            after: 0,
            own: 0,
            witness: 48,
            sibling: false,
            later: false,
            waiting: None,
            taken: None,
            receipt: [0; 2],
            measured: None,
        }
    }

    pub fn took(&mut self, before: u64) {
        self.receipt = [before, h3_channel::source_ns()];
    }

    fn finish_source(&mut self) -> [u64; 2] {
        let Some(frame) = self.measured.take() else {
            return [0; 2];
        };
        let d = &mut self.data[frame.base..frame.base + SOURCE_FIELDS];
        frame.events.record(d, frame.timing.stamps());
        [frame.events.receipt[0], frame.events.complete]
    }

    pub fn track_source(
        &mut self,
        timing: Option<Arc<h3_channel::SourceTiming>>,
        pending: Option<bool>,
    ) {
        let previous = self.finish_source();
        let receipt = std::mem::take(&mut self.receipt);
        let (Some(timing), Some(pending)) = (timing, pending) else {
            return;
        };
        let group = if self.data[4] == 0 {
            0
        } else {
            1 + usize::from(pending)
        };
        let base = SOURCE + SOURCE_FIELDS * group;
        self.data[base] += 1;
        self.data[base + 1] += self.payload as u64;
        self.data[base + 2] += u64::from(pending);
        self.measured = Some(MeasuredFrame {
            base,
            timing,
            events: SourceEvents {
                receipt,
                previous,
                ..SourceEvents::default()
            },
        });
    }

    // Called once before preparing new TCP data. The previous frame must
    // have drained before another can occupy the wire slot, so data[2]
    // gives the payload offset independent of header length or retries.
    pub fn source(&mut self, size: usize, pending: Option<bool>) {
        let group = match pending {
            Some(false) => 0,
            Some(true) => 1,
            None => 2,
        };
        let d = &mut self.data;
        let k = 96 + 16 * group;
        let previous = d[158];
        let start = d[2];
        let length = size as u64;
        let aligned = start.is_multiple_of(65536);
        let ends = (start + length).is_multiple_of(65536);
        d[k] += 1;
        d[k + 1] += length;
        d[k + 2] += u64::from(size == 65000);
        d[k + 3] += u64::from(size == 536);
        d[k + 4] += u64::from(size == 65536);
        if size < driver::BulkBurst::LARGE {
            d[k + 5] += 1;
            d[k + 6] += length;
            d[k + 14] += u64::from(previous >= driver::BulkBurst::LARGE as u64);
            d[k + 15] += u64::from(ends);
            d[155] += FRAME_HEADER_LEN as u64;
            if size + FRAME_HEADER_LEN < driver::BulkBurst::LARGE {
                d[k + 7] += 1;
                d[k + 8] += length;
                d[156] += FRAME_HEADER_LEN as u64;
            }
        }
        if previous == 65000 && size == 536 {
            d[k + 9] += 1;
            // An exact 64 KiB pair ends aligned only if it began aligned.
            d[k + 10] += u64::from(ends);
            let pair = 144 + 3 * d[159] as usize + group;
            d[pair] += 1;
        }
        d[k + 11] += u64::from(aligned);
        d[k + 12] += u64::from(ends);
        d[k + 13] += u64::from(aligned && size == 65000);
        if d[4] == 0 {
            d[153] = length;
            d[154] = group as u64;
        }
        d[157] += u64::from(previous == 65000 && size == 65536);
        d[158] = length;
        d[159] = group as u64;
    }

    // This driver is the only consumer. A queued head remains the same
    // until prepare, even if several UDP turns pass it before a normal poll.
    pub fn queued(&mut self, turn: &mut Turn, ready: bool) {
        if ready && self.waiting.is_none() {
            self.waiting = Some(WaitingFrame {
                seen: Instant::now(),
                submitted: turn.submitted,
                others: 0,
                passes: 0,
            });
        }
        turn.inspect |= self.waiting.is_some();
    }

    pub fn priority(&mut self, shared: bool, crossed: bool, free: bool) {
        self.data[320] += 1;
        self.data[321] += u64::from(shared);
        if shared && crossed {
            self.data[322] += 1;
            if let Some(q) = self.waiting.as_mut().filter(|_| free) {
                q.passes += 1;
            }
        }
    }

    pub fn prepare(&mut self, wire: &[u8]) {
        let waiting = self.waiting.take();
        if wire[0] == maverick_core::FrameType::TcpData as u8 {
            self.payload = wire.len() - FRAME_HEADER_LEN;
            self.remainder = wire.len();
            if let Some(q) = waiting {
                let now = Instant::now();
                let k = if q.passes == 0 { 324 } else { 332 };
                self.data[323] += q.passes;
                self.data[k] += 1;
                self.data[k + 1] += (now - q.seen).as_nanos() as u64;
                self.data[k + 2] += q.others;
                self.data[k + 3] += u64::from(q.others != 0);
                self.taken = Some(TakenFrame {
                    group: k,
                    since: now,
                    positive: false,
                });
            }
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
        if let (Some(frame), Outcome::Accepted(n)) = (&mut self.measured, outcome) {
            frame.events.wrote(n, len);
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
        if let Some(frame) = &mut self.taken {
            let k = frame.group;
            if !frame.positive || sent == len {
                let now = Instant::now();
                if !frame.positive {
                    d[k + 4] += 1;
                    d[k + 5] += (now - frame.since).as_nanos() as u64;
                    frame.since = now;
                    frame.positive = true;
                }
                if sent == len {
                    d[k + 6] += 1;
                    d[k + 7] += (now - frame.since).as_nanos() as u64;
                    self.taken = None;
                }
            }
        }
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
        if let Some(frame) = &mut self.first_partial {
            frame.observe(&mut self.data, turn, write, self.remainder as u64, held);
            if self.remainder == 0 {
                self.first_partial = None;
            }
        } else if self.own != 0 && self.payload != 0 {
            let d = &mut self.data;
            d[160] += 1;
            d[165] += self.remainder as u64;
            d[166] += self.payload as u64;
            let mut row = [0; FIELDS];
            row[0] = d[2];
            row[1] = self.payload as u64;
            row[2] = self.remainder as u64;
            row[3] = d[159];
            row[4] = d[12];
            row[5] = (turn.attempts - 1) as u64;
            row[9] = turn.acked;
            row[10] = turn.submitted;
            self.first_partial = Some(FirstPartial {
                row,
                reached: 0,
                zero_before_progress: false,
            });
        }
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
        // Normal polling follows the complete pass. No body on this request
        // can be submitted between observing its free slot and taking it.
        if let Some(q) = &mut self.waiting {
            q.others = turn.submitted - q.submitted;
        }
        if self.last != Some(turn.at) {
            return;
        }
        let later = turn.submitted - self.after;
        if let Some(frame) = self.first_partial.as_mut().filter(|f| f.reached == 0) {
            frame.row[6] = later;
            frame.row[27] = turn.attempts as u64;
        }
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
        // Include every request, even associations without TCP payload.
        // The reader matches both endpoints by HTTP/3 stream ID.
        if enabled() {
            self.finish_source();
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

    fn prepare(s: &mut Summary, size: usize, pending: Option<bool>) {
        let mut wire = vec![0; FRAME_HEADER_LEN + size];
        wire[0] = maverick_core::FrameType::TcpData as u8;
        s.source(size, pending);
        s.prepare(&wire);
    }

    #[test]
    fn source_intervals_distinguish_the_channel_from_previous_body_progress() {
        let events = SourceEvents {
            receipt: [86, 91],
            previous: [42, 65],
            first: 131,
            complete: 137,
        };
        let mut d = [0; SOURCE_FIELDS];
        events.record(&mut d, [6, 16, 26, 50]);
        assert_eq!(&d[3..12], &[10, 10, 10, 1, 24, 24, 0, 1, 5]);
        // The previous frame held the channel until at least 42. It had
        // fully left the wire slot by the next successful receive at 86.
        assert_eq!(&d[12..21], &[1, 35, 35, 1, 20, 20, 1, 15, 1]);
        assert_eq!(&d[21..], &[1, 39, 46, 39, 1, 6, 6]);
    }

    #[test]
    fn early_receive_calls_and_missing_or_late_returns_do_not_create_wait() {
        let events = SourceEvents {
            receipt: [8, 20],
            first: 22,
            complete: 22,
            ..SourceEvents::default()
        };
        let mut d = [0; SOURCE_FIELDS];
        events.record(&mut d, [10, 12, 13, 40]);
        assert_eq!(&d[6..15], &[1, 27, 27, 1, 1, 12, 1, 0, 0]);
        assert_eq!(&d[15..21], &[0; 6]);
        assert_eq!(&d[21..], &[1, 1, 15, 1, 1, 0, 0]);
        events.record(&mut d, [10, 12, 13, 0]);
        assert_eq!(&d[6..15], &[1, 27, 27, 1, 2, 24, 1, 0, 0]);
        let mut missing = [0; SOURCE_FIELDS];
        SourceEvents::default().record(&mut missing, [10, 12, 13, 20]);
        assert_eq!(missing[6], 1);
        assert_eq!(&missing[10..], &[0; 18]);
    }

    #[test]
    fn source_progress_uses_the_first_positive_even_after_zeroes_and_partials() {
        let mut events = SourceEvents::default();
        events.wrote(0, 100);
        assert_eq!(events.first, 0);
        events.wrote(30, 100);
        let first = events.first;
        assert_ne!(first, 0);
        events.wrote(0, 70);
        events.wrote(50, 70);
        assert_eq!((events.first, events.complete), (first, 0));
        events.wrote(20, 20);
        assert_eq!(events.first, first);
        assert!(events.complete >= first);
    }

    #[tokio::test]
    async fn receiving_an_unmarked_frame_only_updates_the_original_columns() -> Result<()> {
        let (app, transport) = h3_channel::channel();
        let mut request = crate::stream::Request::new(4, transport, false);
        request.service = Some(Box::new(Summary::new(4, false)));
        let data = Frame::new(
            maverick_core::FrameType::TcpData,
            0,
            7,
            Bytes::from_static(b"data"),
        );
        app.send(data, false, 1024).await?;
        let action = std::future::poll_fn(|cx| request.poll_app(cx, false, false)).await;
        let [before, after] = request.service.as_ref().unwrap().receipt;
        assert!(before > 0 && after >= before);
        request.action(action, false, 1024)?;
        let s = request.service.as_ref().unwrap();
        assert_eq!(&s.data[128..130], &[1, 4]);
        assert_eq!(s.receipt, [0; 2]);
        assert!(s.data[SOURCE..].iter().all(|&x| x == 0));
        Ok(())
    }

    #[test]
    fn backlog_counts_the_actual_arc_and_only_confirmed_tcp_heads() {
        let mut requests = Vec::new();
        let mut t = turn(Instant::now(), 100);
        for id in [0, 4, 8, 12] {
            let (_app, channel) = h3_channel::channel();
            let mut request = crate::stream::Request::new(id, channel, false);
            request.headers = true;
            let mut summary = Summary::new(id, true);
            summary.queued(&mut t, id != 0);
            request.service = Some(Box::new(summary));
            requests.push(request);
        }
        // From 12, pass 12 and 0, stopping at 4. A separate cursor never
        // moves the next application poll, even along the same arc.
        priority_pass(&mut requests, 3, 2, true);
        priority_pass(&mut requests, 3, 2, false);
        priority_pass(&mut requests, 3, 2, true);
        for (i, request) in requests.iter_mut().enumerate() {
            let s = request.service.as_mut().unwrap();
            assert_eq!(
                &s.data[320..323],
                &[3, 2, if i == 0 || i == 3 { 2 } else { 0 }]
            );
            if i == 3 {
                s.prepare(&[maverick_core::FrameType::TcpFin as u8]);
            } else {
                prepare(s, 100, None);
            }
            assert_eq!(s.data[323], 0);
            assert_eq!(s.data[324], u64::from(i == 1 || i == 2));
            assert_eq!(s.data[332], 0);
        }
    }

    #[test]
    fn repeated_passes_share_one_wait_and_a_partial_is_not_completion() {
        let mut s = Summary::new(4, true);
        let mut t = turn(Instant::now(), 80);
        s.queued(&mut t, true);
        t.submitted += 20;
        s.finish(&t);
        s.priority(true, true, true);
        s.priority(true, true, false);
        s.queued(&mut t, true);
        t.submitted += 30;
        s.finish(&t);
        s.priority(true, true, true);
        prepare(&mut s, 100, None);
        assert_eq!(&s.data[320..324], &[3, 3, 3, 2]);
        assert_eq!(s.data[332], 1);
        assert_eq!(&s.data[334..336], &[50, 1]);
        let len = 100 + FRAME_HEADER_LEN;
        s.wrote(Outcome::Done, len, false);
        assert_eq!(s.data[336], 0);
        s.wrote(Outcome::Accepted(25), len, false);
        assert_eq!((s.data[336], s.data[338]), (1, 0));
        s.wrote(Outcome::Accepted(len - 25), len - 25, false);
        assert_eq!((s.data[336], s.data[338]), (1, 1));
        s.queued(&mut t, true);
        s.finish(&t);
        prepare(&mut s, 100, None);
        s.wrote(Outcome::Accepted(len), len, false);
        assert_eq!((s.data[324], s.data[328], s.data[330]), (1, 1, 1));
        assert_eq!((s.data[326], s.data[327], s.data[331]), (0, 0, 0));
    }

    #[test]
    fn original_frames_use_payload_alignment_and_separate_wire_thresholds() {
        let mut s = Summary::new(4, false);
        for (size, pending) in [
            (65000, Some(false)),
            (536, Some(true)),
            (65536, None),
            (65000, Some(true)),
            (65536, Some(false)),
            (16380, Some(false)),
            (65000, Some(false)),
            (536, None),
        ] {
            prepare(&mut s, size, pending);
            let len = size + FRAME_HEADER_LEN;
            let mut t = turn(Instant::now(), s.data[32]);
            s.wrote(Outcome::Accepted(len), len, false);
            s.visit(&mut t, false, false, [false; 3]);
        }
        assert_eq!(&s.data[96..105], &[4, 211916, 2, 0, 1, 1, 16380, 0, 0]);
        assert_eq!(
            &s.data[112..128],
            &[2, 65536, 1, 1, 0, 1, 536, 1, 536, 1, 1, 1, 1, 1, 1, 1]
        );
        assert_eq!(&s.data[137..139], &[1, 0]);
        assert_eq!(&s.data[144..153], &[0, 1, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&s.data[153..160], &[65000, 0, 42, 28, 1, 536, 2]);
        assert_eq!(s.data[2], s.data[97] + s.data[113] + s.data[129]);
    }

    #[test]
    fn first_partial_excludes_own_progress_and_does_not_restart_on_zero() {
        let mut s = Summary::new(4, true);
        prepare(&mut s, 65536, Some(true));
        let at = Instant::now();
        let mut t = turn(at, 0);
        t.attempts = 2;
        s.wrote(Outcome::Accepted(32782), 65550, false);
        s.visit(&mut t, false, false, [false; 3]);
        t.submitted += 123;
        t.attempts += 1;
        s.finish(&t);
        let mut submitted = t.submitted;
        for (us, extra, feedback, prior, write) in [
            (10, 0, 65535, 0, None),
            (20, 200, 65536, 5, Some(Outcome::Done)),
            (30, 0, 65536, 0, Some(Outcome::Blocked)),
            (40, 300, 65700, 1, Some(Outcome::Accepted(16768))),
            (50, 400, 66000, 0, Some(Outcome::Accepted(0))),
            (60, 500, 67000, 3, Some(Outcome::Accepted(16000))),
        ] {
            let mut t = turn(at + Duration::from_micros(us), submitted + extra);
            t.acked += feedback;
            t.attempts = prior;
            if let Some(outcome) = write {
                s.wrote(outcome, s.remainder, false);
            }
            s.visit(&mut t, write.is_none(), false, [false; 3]);
            s.finish(&t);
            submitted = t.submitted;
        }
        assert_eq!(s.data[7], 2);
        assert_eq!(s.data[68], 2);
        assert_eq!(&s.data[160..168], &[1, 1, 1, 3, 1, 32768, 65536, 0]);
        assert_eq!(&s.data[180..186], &[1, 40000, 623, 65700, 1, 0]);
        assert_eq!(&s.data[234..240], &[1, 32768, 20000, 40000, 623, 65700]);
        assert_eq!(
            &s.data[264..292],
            &[
                0, 65536, 32768, 1, 0, 2, 123, 3, 1, 3, 32782, 5, 10000, 123, 65535, 20000, 323,
                65536, 40000, 623, 65700, 60000, 1523, 67000, 1, 3, 1, 4,
            ]
        );
    }

    #[test]
    fn partial_examples_rank_completed_frames_and_keep_unfinished_counts() {
        let mut s = Summary::new(8, false);
        let mut at = Instant::now();
        let mut submitted = 0;
        for delay in [Some(2), Some(0), Some(5), Some(4), None] {
            prepare(&mut s, 65000, None);
            let mut t = turn(at, submitted);
            s.wrote(Outcome::Accepted(64478), 65014, false);
            s.visit(&mut t, false, false, [false; 3]);
            s.finish(&t);
            let Some(us) = delay else { break };
            at += Duration::from_micros(us);
            let mut t = turn(at, t.submitted);
            s.wrote(Outcome::Accepted(536), 536, false);
            s.visit(&mut t, false, false, [false; 3]);
            submitted = t.submitted;
        }
        assert_eq!(&s.data[128..132], &[5, 325000, 5, 0]);
        assert_eq!(&s.data[160..162], &[5, 4]);
        assert_eq!(s.data[167], 2);
        assert_eq!(&s.data[192..198], &[4, 2144, 11000, 11000, 0, 0]);
        assert_eq!((s.data[264], s.data[282]), (130000, 5000));
        assert_eq!((s.data[292], s.data[310]), (195000, 4000));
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
