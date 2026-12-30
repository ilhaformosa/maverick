//! Opt-in research totals local to one driver. Only the counts leave the task.
use super::Action;
use std::io::Write;
use std::thread::ThreadId;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Branch {
    Ready,
    App,
    Receive,
    Priority,
    Offer,
    Protocol,
    Resume,
    Stop,
}

#[derive(Default)]
pub(super) struct Trace(Option<Box<Counts>>);

impl Trace {
    pub(super) fn from_env(server: bool) -> Self {
        Self(
            (std::env::var("MAVERICK_COUNT_TURNS").as_deref() == Ok("1"))
                .then(|| Box::new(Counts::new(server))),
        )
    }

    #[inline]
    pub(super) fn observe(&mut self, record: impl FnOnce(&mut Counts)) {
        if let Some(counts) = self.0.as_deref_mut() {
            record(counts);
        }
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        if let Some(counts) = &self.0 {
            let _ = writeln!(std::io::stdout().lock(), "turn_totals {:?}", counts.row);
        }
    }
}

// Cache the thread handle's ID, never a task, socket, or stream identifier.
fn worker() -> ThreadId {
    thread_local! { static ID: ThreadId = std::thread::current().id(); }
    ID.with(|id| *id)
}

#[derive(Default)]
struct Flush {
    limited: bool,
    moved: bool,
    progress: bool,
    wrote: bool,
}

pub(super) struct Counts {
    row: [u64; 64],
    entry: Option<ThreadId>,
    last: Option<ThreadId>,
    flush: Flush,
    branch: Option<Branch>,
    gap_moved: bool,
    pair: bool,
    body_start: u64,
}

impl Counts {
    fn new(server: bool) -> Self {
        let mut row = [0; 64];
        row[0] = u64::from(server);
        Self {
            row,
            entry: None,
            last: None,
            flush: Flush::default(),
            branch: None,
            gap_moved: false,
            pair: false,
            body_start: 0,
        }
    }

    fn moved(&mut self, now: ThreadId) -> bool {
        self.last.replace(now).is_some_and(|id| id != now)
    }

    pub(super) fn enter(&mut self, multi: bool, socket: bool, backlogged: bool) {
        let now = worker();
        self.row[1] += 1;
        self.row[2] += u64::from(self.entry.replace(now).is_some_and(|id| id != now));
        self.row[3] += u64::from(multi);
        self.row[4] += u64::from(socket);
        self.row[5] += u64::from(multi || socket);
        self.row[6] += u64::from(backlogged);
        self.gap_moved = self.moved(now);
        if let Some(branch) = self.branch {
            self.row[42 + (branch as usize).min(4)] += u64::from(self.gap_moved);
        }
        self.pair = false;
        self.body_start = self.row[54];
    }

    pub(super) fn shared_resume(&mut self) {
        let moved = self.moved(worker());
        self.row[7] += 1;
        self.row[8] += u64::from(moved);
        // Only the immediately preceding turn can qualify. A backlog turn
        // can preserve the scheduler's parity but cannot extend this pair.
        if let Some(branch) = self
            .branch
            .filter(|b| self.flush.limited && *b != Branch::Stop)
        {
            self.row[35 + branch as usize] += 1;
            self.pair = branch == Branch::Ready;
            if self.pair {
                self.row[47] += u64::from(moved);
                self.row[48] += u64::from(self.flush.moved);
                self.row[49] += u64::from(!self.flush.progress);
                self.row[50] += u64::from(self.flush.wrote);
                self.row[62] += u64::from(self.gap_moved);
            }
        }
    }

    pub(super) fn datagram_resume(&mut self) {
        let moved = self.moved(worker());
        self.row[9] += 1;
        self.row[10] += u64::from(moved);
    }

    // The driver brackets the entire call, including any lock and socket
    // waits. Only a successful Linux single batch exposes its yield flag.
    pub(super) fn flushed(&mut self, drained: Option<bool>, progress: bool) {
        let moved = self.moved(worker());
        if let Some(done) = drained {
            self.row[11] += 1;
            self.row[12] += u64::from(!done);
            self.row[13 + usize::from(done)] += u64::from(moved);
            self.row[18] += u64::from(!done && !progress);
        } else {
            self.row[15] += 1;
            self.row[16] += u64::from(moved);
        }
        self.row[17] += u64::from(progress);
        self.row[52] += u64::from(self.pair && progress);
        self.flush = Flush {
            limited: drained == Some(false),
            moved,
            progress,
            wrote: self.row[54] != self.body_start,
        };
        self.branch = None;
    }

    pub(super) fn select(&mut self, branch: Branch) {
        self.row[19 + branch as usize] += 1;
        self.row[27 + branch as usize] += u64::from(self.flush.limited);
        self.branch = Some(branch);
    }

    pub(super) fn accepted(&mut self, written: usize) {
        if written != 0 {
            if self.body_start == self.row[54] {
                self.row[55] += 1;
                self.row[51] += u64::from(self.pair);
            }
            self.row[53] += 1;
            self.row[54] += written as u64;
        }
    }

    pub(super) fn polled(&mut self, visited: usize) {
        self.row[56] += 1;
        self.row[57] += visited as u64;
    }

    pub(super) fn app(&mut self, action: &Action) {
        self.select(Branch::App);
        match action {
            Action::Frame(Some(_)) => self.row[58] += 1,
            Action::Delivered => self.row[59] += 1,
            Action::Datagram(Some(_)) => self.row[60] += 1,
            _ => {}
        }
    }

    pub(super) fn queued_datagram(&mut self) {
        self.row[61] += 1;
    }

    pub(super) fn finished(&mut self) {
        self.row[63] = 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_next_shared_yield_can_match_a_limited_ready_turn() {
        let mut c = Counts::new(true);
        c.enter(true, false, false);
        c.accepted(32);
        c.flushed(Some(false), false);
        c.select(Branch::Ready);
        c.enter(true, false, false);
        c.shared_resume();
        c.accepted(0);
        c.accepted(1);
        c.accepted(2);
        c.flushed(Some(false), true);
        c.select(Branch::Ready);
        c.enter(true, true, true);
        c.flushed(Some(true), true);
        c.select(Branch::Ready);
        c.enter(true, true, false);
        c.shared_resume();
        c.accepted(4);
        c.flushed(None, false);
        c.select(Branch::Stop);
        c.finished();
        assert_eq!(&c.row[..9], &[1, 4, 0, 4, 2, 4, 1, 2, 0]);
        assert_eq!(&c.row[11..20], &[3, 2, 0, 0, 1, 0, 2, 1, 3]);
        assert_eq!((c.row[26], c.row[27], c.row[35]), (1, 2, 1));
        assert_eq!(&c.row[47..56], &[0, 0, 1, 1, 1, 1, 4, 39, 3]);
        assert_eq!(c.row[63], 1);
    }

    #[test]
    fn app_and_receive_turns_are_separate_from_ready_pairs() {
        let mut c = Counts::new(false);
        c.enter(true, false, false);
        c.flushed(Some(false), false);
        c.polled(4);
        c.polled(1);
        c.app(&Action::Delivered);
        for branch in [Branch::Priority, Branch::Receive] {
            c.enter(true, false, false);
            c.shared_resume();
            c.flushed(Some(true), false);
            c.select(Branch::Offer);
            c.enter(true, false, false);
            c.flushed(Some(false), false);
            c.select(branch);
        }
        c.enter(true, false, false);
        c.shared_resume();
        c.datagram_resume();
        assert_eq!(&c.row[7..11], &[3, 0, 1, 0]);
        for start in [19, 27, 35] {
            assert_eq!(&c.row[start..start + 4], &[0, 1, 1, 1]);
        }
        assert_eq!(&c.row[56..60], &[2, 5, 0, 1]);
        assert_eq!(c.row[63], 0);
    }

    #[test]
    fn a_return_to_the_entry_thread_can_hide_intermediate_changes() {
        let mut c = Counts::new(true);
        c.enter(true, false, false);
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    c.flushed(Some(false), false);
                    c.select(Branch::Ready);
                })
                .join()
                .unwrap();
        });
        c.enter(true, false, false);
        std::thread::scope(|scope| {
            scope.spawn(|| c.shared_resume()).join().unwrap();
        });
        assert_eq!(c.row[2], 0);
        for index in [8, 13, 35, 42, 47, 48, 62] {
            assert_eq!(c.row[index], 1);
        }
    }
}
