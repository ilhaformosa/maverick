//! One bounded observation for one successful local read in the H2 study.
//! No clock, callback, or recording is installed on the ordinary path.
use super::StudyClock;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use tokio::io::{AsyncRead, ReadBuf};

// Each actual poll gets a distinct registration. A late notification from
// an older registration must still reach the task, never the newer sample.
struct Signal {
    clock: StudyClock,
    task: Waker,
    first: AtomicU64,
}

impl Signal {
    fn note(&self) {
        let _ = self.first.compare_exchange(
            u64::MAX,
            self.clock.now(),
            Ordering::Release,
            Ordering::Relaxed,
        );
    }
}

impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        // The probe can still hold this registration after a consuming
        // wake. Forward both forms through its borrowed task handle.
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.note();
        self.task.wake_by_ref();
    }
}

struct Pending {
    begin: u64,
    end: u64,
    signal: Arc<Signal>,
}

/// Observe one call that may return Pending several times. The clock and
/// row use the same relative nanoseconds as the surrounding transfer.
pub struct ReadProbe {
    clock: StudyClock,
    pending: Option<Pending>,
    completed: Option<bool>,
    row: [u64; 16],
}

impl ReadProbe {
    pub fn new(clock: StudyClock) -> Self {
        Self {
            clock,
            pending: None,
            completed: None,
            row: [0; 16],
        }
    }

    pub fn reader<'a, R: AsyncRead + Unpin + ?Sized>(
        &'a mut self,
        reader: &'a mut R,
    ) -> impl AsyncRead + Unpin + 'a {
        Observed {
            reader,
            probe: self,
        }
    }

    pub fn poll_read<R: AsyncRead + ?Sized>(
        &mut self,
        reader: Pin<&mut R>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.completed.is_some() {
            // One sample cannot describe two reads. Still forward the call.
            self.completed = Some(false);
            return reader.poll_read(cx, buf);
        }
        let signal = Arc::new(Signal {
            clock: self.clock,
            task: cx.waker().clone(),
            first: AtomicU64::new(u64::MAX),
        });
        let waker = Waker::from(Arc::clone(&signal));
        let mut child = Context::from_waker(&waker);
        let filled = buf.filled().len();
        // Snapshot the previous registration before entering the reader
        // again. Other select branches can cause a poll without this wake.
        let previous = self.pending.take().map(|p| {
            let wake = p.signal.first.load(Ordering::Acquire);
            (p.begin, p.end, wake)
        });
        let begin = self.clock.now();
        let result = reader.poll_read(&mut child, buf);
        let end = self.clock.now();
        if let Some((start, returned, wake)) = previous {
            self.wait(start, returned, wake, begin);
        }
        if self.row[0] == 0 {
            self.row[4] = begin;
            self.row[5] = end;
        }
        self.row[0] += 1;
        match &result {
            Poll::Pending => {
                self.row[1] += 1;
                self.pending = Some(Pending { begin, end, signal });
            }
            Poll::Ready(status) => {
                self.completed = Some(status.is_ok() && buf.filled().len() > filled);
                self.row[8] = begin;
                self.row[9] = end;
            }
        }
        result
    }

    fn wait(&mut self, begin: u64, end: u64, wake: u64, next: u64) {
        let d = &mut self.row;
        let wake = if wake >= begin && wake <= next {
            wake
        } else {
            0
        };
        d[2] += u64::from(wake != 0);
        d[3] += u64::from(wake != 0 && wake <= end);
        if d[1] == 1 {
            d[6] = wake;
            d[7] = next;
        }
        let gap = next - end;
        d[10] += gap;
        if d[15] == 0 || gap > d[14] - d[12] {
            let ordinal = d[1];
            d[11..].copy_from_slice(&[begin, end, wake, next, ordinal]);
        }
    }

    /// Polls, Pending results, observed first wakes, wakes by return,
    /// first poll begin/end/wake/next begin, positive poll begin/end,
    /// sum of Pending return to next begin, longest such interval's poll
    /// begin/end/wake/next begin and one-based ordinal. Ties keep the first.
    /// Zero wake means unobserved. No row for EOF, errors or cancellation.
    pub fn finish(self) -> Option<[u64; 16]> {
        (self.completed == Some(true)).then_some(self.row)
    }
}

struct Observed<'a, R: ?Sized> {
    reader: &'a mut R,
    probe: &'a mut ReadProbe,
}

impl<R: AsyncRead + Unpin + ?Sized> AsyncRead for Observed<'_, R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        this.probe.poll_read(Pin::new(&mut *this.reader), cx, buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grpc::{read_tcp_block, H2_REQUEST_READ};
    use std::sync::atomic::AtomicUsize;

    fn probe() -> ReadProbe {
        ReadProbe::new(StudyClock::at(StudyClock::origin().unwrap() - 1_000_000).unwrap())
    }

    #[test]
    fn wait_intervals_keep_the_first_longest_and_missing_wakes() {
        let mut p = probe();
        p.row[1] = 1;
        p.wait(100, 106, 104, 109);
        p.row[1] = 2;
        p.wait(109, 114, 119, 129);
        p.row[1] = 3;
        p.wait(129, 133, u64::MAX, 148);
        assert_eq!(&p.row[2..4], &[2, 1]);
        assert_eq!(&p.row[6..8], &[104, 109]);
        assert_eq!(&p.row[10..], &[33, 109, 114, 119, 129, 2]);
        assert!(p.finish().is_none());
    }

    #[derive(Default)]
    struct Calls(AtomicUsize, AtomicUsize);

    impl Wake for Calls {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.1.fetch_add(1, Ordering::Relaxed);
        }
    }

    struct Park {
        early: bool,
        registration: Option<Waker>,
    }

    impl AsyncRead for Park {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            _: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            self.registration = Some(cx.waker().clone());
            if self.early {
                cx.waker().wake_by_ref();
            }
            Poll::Pending
        }
    }

    #[test]
    fn delayed_wakes_are_forwarded_but_never_reassigned_to_a_new_poll() {
        let mut p = probe();
        let task = Arc::new(Calls::default());
        let waker = Waker::from(Arc::clone(&task));
        let mut cx = Context::from_waker(&waker);
        let mut bytes = [0; 2];
        let mut buf = ReadBuf::new(&mut bytes);
        let mut r = Park {
            early: true,
            registration: None,
        };
        assert!(p
            .poll_read(Pin::new(&mut r), &mut cx, &mut buf)
            .is_pending());
        let old = r.registration.take().unwrap();
        r.early = false;
        assert!(p
            .poll_read(Pin::new(&mut r), &mut cx, &mut buf)
            .is_pending());
        old.wake();
        let mut data = &b"x"[..];
        assert!(matches!(
            p.poll_read(Pin::new(&mut data), &mut cx, &mut buf),
            Poll::Ready(Ok(()))
        ));
        let row = p.finish().unwrap();
        r.registration.take().unwrap().wake_by_ref();
        assert_eq!(task.0.load(Ordering::Relaxed), 0);
        assert_eq!(task.1.load(Ordering::Relaxed), 3);
        assert_eq!(&row[..4], &[3, 2, 1, 1]);
        assert!(row[4] <= row[6] && row[6] <= row[5] && row[5] <= row[7]);
        assert_eq!(row[13], if row[15] == 1 { row[6] } else { 0 });
        assert_eq!(buf.filled(), b"x");
    }

    #[test]
    fn cancelled_read_has_no_sample_and_still_forwards_a_late_wake() {
        let mut p = probe();
        let task = Arc::new(Calls::default());
        let waker = Waker::from(Arc::clone(&task));
        let mut cx = Context::from_waker(&waker);
        let mut bytes = [0; 1];
        let mut r = Park {
            early: false,
            registration: None,
        };
        assert!(p
            .poll_read(Pin::new(&mut r), &mut cx, &mut ReadBuf::new(&mut bytes))
            .is_pending());
        assert!(p.finish().is_none());
        r.registration.take().unwrap().wake();
        assert_eq!(task.0.load(Ordering::Relaxed), 0);
        assert_eq!(task.1.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn only_new_bytes_complete_a_sample() {
        let mut cx = Context::from_waker(Waker::noop());
        let mut bytes = [0; 2];
        let mut buf = ReadBuf::new(&mut bytes);
        let mut data = &b"x"[..];
        let mut p = probe();
        assert!(p
            .poll_read(Pin::new(&mut data), &mut cx, &mut buf)
            .is_ready());
        let row = p.finish().unwrap();
        assert_eq!(&row[..4], &[1, 0, 0, 0]);
        assert_eq!(&row[4..6], &row[8..10]);
        assert_eq!(&row[6..8], &[0; 2]);
        assert_eq!(&row[10..], &[0; 6]);
        let mut eof = probe();
        assert!(eof
            .poll_read(Pin::new(&mut data), &mut cx, &mut buf)
            .is_ready());
        assert!(eof.finish().is_none());
    }

    struct WaitOnce(usize);

    impl AsyncRead for WaitOnce {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            self.0 += 1;
            if self.0 == 1 {
                assert_eq!(buf.remaining(), H2_REQUEST_READ);
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
            assert_eq!(buf.remaining(), 65536);
            buf.initialize_unfilled().fill(5);
            buf.advance(65536);
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn observed_reader_preserves_the_original_caps_and_read_attempts() {
        let mut p = probe();
        let mut r = WaitOnce(0);
        let mut scratch = bytes::BytesMut::new();
        let (_, n) = read_tcp_block(
            &mut p.reader(&mut r),
            &mut scratch,
            1,
            H2_REQUEST_READ,
            65536,
        )
        .await
        .unwrap();
        let row = p.finish().unwrap();
        assert_eq!((n, r.0), (65536, 2));
        assert_eq!(&row[..4], &[2, 1, 1, 1]);
        assert_eq!(&row[4..8], &row[11..15]);
        assert_eq!(row[7], row[8]);
        assert_eq!(row[10], row[7] - row[5]);
        assert_eq!(row[15], 1);
    }
}
