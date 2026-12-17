//! Both halves of a TCP relay are polled by one task. A progress mark
//! belongs to that poll and never needs to wake the task that just set it.
use std::future::{poll_fn, Future};
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;
use tokio::time::{sleep, Duration, Instant};

#[derive(Default)]
pub struct RelayActivity(AtomicBool);

impl RelayActivity {
    /// Only call inside the relay future passed to `run`.
    pub fn mark(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Preserve the relay's own result (including a write stall) when its
    /// deadline coincides with the idle deadline. None means idle timeout.
    pub async fn run<F: Future>(&self, idle: Duration, relay: F) -> Option<F::Output> {
        let timer = sleep(idle);
        tokio::pin!(timer, relay);
        poll_fn(|cx| {
            if let Poll::Ready(done) = relay.as_mut().poll(cx) {
                return Poll::Ready(Some(done));
            }
            if self.0.swap(false, Ordering::Relaxed) {
                if let Some(deadline) = Instant::now().checked_add(idle) {
                    timer.as_mut().reset(deadline);
                }
            }
            timer.as_mut().poll(cx).map(|_| None)
        })
        .await
    }
}
