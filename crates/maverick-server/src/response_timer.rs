//! A supplemental notification for an already reserved response deadline.
//! The worker has no account, limiter, transport, or application data.
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::OnceLock;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant as Monotonic};
use tokio::runtime::{Handle, RuntimeFlavor};
use tokio::sync::oneshot;
use tokio::time::{sleep_until, Instant};

// At most eight in the inbox, eight scheduled, and one in transfer.
const LIMIT: usize = 8;
const NAME: &str = "mv-wait-probe";

#[derive(Debug)]
struct Alarm {
    at: Monotonic,
    signal: oneshot::Sender<()>,
}

type Worker = (SyncSender<Alarm>, JoinHandle<()>);

#[derive(Debug, Default)]
pub(crate) struct ResponseTimer {
    // A failed start disables the helper for this service's lifetime.
    worker: OnceLock<Option<Worker>>,
}

impl ResponseTimer {
    pub(crate) async fn wait(&self, at: Instant) {
        let remaining = at.saturating_duration_since(Instant::now());
        let signal = if can_notify(remaining) {
            self.schedule(at.into_std())
        } else {
            None
        };
        wait_until(at, signal).await;
    }

    fn schedule(&self, at: Monotonic) -> Option<oneshot::Receiver<()>> {
        let (sender, _) = self.worker.get_or_init(start).as_ref()?;
        offer(sender, at)
    }
}

fn can_notify(remaining: Duration) -> bool {
    !remaining.is_zero()
        && remaining < Duration::from_millis(1)
        && Handle::try_current().is_ok_and(|h| h.runtime_flavor() == RuntimeFlavor::MultiThread)
}

impl Drop for ResponseTimer {
    fn drop(&mut self) {
        if let Some((sender, worker)) = self.worker.take().flatten() {
            // Disconnect wakes both the idle and the timed receive.
            drop(sender);
            let _ = worker.join();
        }
    }
}

async fn wait_until(at: Instant, signal: Option<oneshot::Receiver<()>>) {
    let original = sleep_until(at);
    tokio::pin!(original);
    if let Some(signal) = signal {
        tokio::select! {
            biased;
            _ = &mut original => return,
            result = signal => {
                if result.is_ok() && Instant::now() >= at {
                    return;
                }
            }
        }
    }
    // Missing, dropped and early notifications use the same absolute timer.
    original.await;
}

fn start() -> Option<Worker> {
    let (sender, inbox) = mpsc::sync_channel(LIMIT);
    let worker = thread::Builder::new()
        .name(NAME.into())
        .spawn(move || run(inbox))
        .ok()?;
    Some((sender, worker))
}

fn offer(sender: &SyncSender<Alarm>, at: Monotonic) -> Option<oneshot::Receiver<()>> {
    let (signal, receiver) = oneshot::channel();
    sender.try_send(Alarm { at, signal }).ok()?;
    Some(receiver)
}

fn insert(pending: &mut Vec<Alarm>, alarm: Alarm) {
    if alarm.signal.is_closed() {
        return;
    }
    if pending.len() == LIMIT {
        pending.retain(|a| !a.signal.is_closed());
        if pending.len() == LIMIT {
            return;
        }
    }
    // Pop the earliest first. New equal deadlines go before older entries.
    let index = pending.partition_point(|a| a.at > alarm.at);
    pending.insert(index, alarm);
}

fn run(inbox: Receiver<Alarm>) {
    let mut pending: Vec<Alarm> = Vec::with_capacity(LIMIT);
    loop {
        let incoming = if let Some(next) = pending.last() {
            let remaining = next.at.saturating_duration_since(Monotonic::now());
            if remaining.is_zero() || next.signal.is_closed() {
                let alarm = pending.pop().expect("pending alarm");
                if remaining.is_zero() {
                    let _ = alarm.signal.send(());
                }
                continue;
            }
            match inbox.recv_timeout(remaining) {
                Ok(alarm) => alarm,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            let Ok(alarm) = inbox.recv() else { return };
            alarm
        };
        insert(&mut pending, incoming);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::poll;
    use std::sync::Arc;
    use tokio::sync::oneshot::error::TryRecvError;
    use tokio::time::{advance, timeout};

    #[tokio::test(start_paused = true)]
    async fn missing_closed_early_and_late_signals_keep_the_original_deadline() {
        let (early, arrived) = oneshot::channel();
        early.send(()).unwrap();
        let (closed, lost) = oneshot::channel();
        drop(closed);
        let (late, never) = oneshot::channel();
        for signal in [None, Some(lost), Some(arrived), Some(never)] {
            let at = Instant::now() + Duration::from_millis(20);
            let mut waiting = Box::pin(wait_until(at, signal));
            assert!(poll!(waiting.as_mut()).is_pending());
            advance(Duration::from_millis(19)).await;
            assert!(poll!(waiting.as_mut()).is_pending());
            advance(Duration::from_millis(2)).await;
            waiting.await;
            assert!(Instant::now() >= at);
        }
        assert!(late.send(()).is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn an_early_notification_does_not_restart_the_wait() {
        let (sender, signal) = oneshot::channel();
        let at = Instant::now() + Duration::from_millis(20);
        let mut waiting = Box::pin(wait_until(at, Some(signal)));
        assert!(poll!(waiting.as_mut()).is_pending());
        advance(Duration::from_millis(12)).await;
        sender.send(()).unwrap();
        assert!(poll!(waiting.as_mut()).is_pending());
        waiting.await;
        assert!(Instant::now() >= at);
        assert!(Instant::now() <= at + Duration::from_millis(2));
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_a_wait_drops_only_its_notification() {
        let (sender, signal) = oneshot::channel();
        let at = Instant::now() + Duration::from_micros(500);
        let mut waiting = Box::pin(wait_until(at, Some(signal)));
        assert!(poll!(waiting.as_mut()).is_pending());
        drop(waiting);
        assert!(sender.send(()).is_err());
        assert!(Instant::now() < at);
        wait_until(at, None).await;
        assert!(Instant::now() >= at);
    }

    #[tokio::test(start_paused = true)]
    async fn a_virtual_clock_never_starts_the_real_worker() {
        let timer = ResponseTimer::default();
        assert!(!can_notify(Duration::from_micros(500)));
        let at = Instant::now() + Duration::from_micros(500);
        timer.wait(at).await;
        assert!(Instant::now() >= at);
        assert!(timer.worker.get().is_none());
    }

    #[test]
    fn full_queues_fall_back_and_cancelled_slots_are_reusable() {
        let (tx, rx) = mpsc::sync_channel(LIMIT);
        let at = Monotonic::now();
        let mut slots: Vec<_> = (0..LIMIT).map(|_| offer(&tx, at).unwrap()).collect();
        assert!(offer(&tx, at).is_none());
        let mut pending = Vec::new();
        for _ in 0..LIMIT {
            insert(&mut pending, rx.try_recv().unwrap());
        }
        let mut excess = offer(&tx, at).unwrap();
        insert(&mut pending, rx.try_recv().unwrap());
        assert_eq!(excess.try_recv(), Err(TryRecvError::Closed));
        drop(slots.pop());
        let mut next = offer(&tx, at).unwrap();
        insert(&mut pending, rx.try_recv().unwrap());
        assert_eq!(pending.len(), LIMIT);
        assert_eq!(next.try_recv(), Err(TryRecvError::Empty));
        drop(rx);
        assert!(offer(&tx, at).is_none());
        let failed = ResponseTimer {
            worker: OnceLock::from(None),
        };
        assert!(failed.schedule(at).is_none());
    }

    #[test]
    fn dropping_an_idle_timer_joins_its_worker() {
        let (sender, inbox) = mpsc::sync_channel(LIMIT);
        let (done, ended) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name(NAME.into())
            .spawn(move || {
                run(inbox);
                done.send(()).unwrap();
            })
            .unwrap();
        let timer = ResponseTimer {
            worker: OnceLock::from(Some((sender, thread))),
        };
        drop(timer);
        assert_eq!(ended.try_recv(), Ok(()));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn one_worker_reorders_deadlines_and_exits_with_its_last_owner() {
        let owner = Arc::new(ResponseTimer::default());
        let other = Arc::clone(&owner);
        assert!(!can_notify(Duration::ZERO));
        assert!(!can_notify(Duration::from_millis(1)));
        assert!(can_notify(Duration::from_micros(999)));
        owner.wait(Instant::now()).await;
        assert!(owner.worker.get().is_none());
        // Inject one distant deadline directly so a broken shutdown or
        // failure to reorder cannot pass just because both timers expired.
        let mut distant = owner
            .schedule(Monotonic::now() + Duration::from_secs(30))
            .unwrap();
        let due = Monotonic::now() + Duration::from_millis(2);
        let a = owner.schedule(due).unwrap();
        let b = other.schedule(due).unwrap();
        drop(owner);
        timeout(Duration::from_secs(3), async {
            a.await.unwrap();
            assert!(Monotonic::now() >= due);
            b.await.unwrap();
        })
        .await
        .unwrap();
        assert_eq!(distant.try_recv(), Err(TryRecvError::Empty));
        let (_, worker) = other.worker.get().unwrap().as_ref().unwrap();
        assert_eq!(worker.thread().name(), Some("mv-wait-probe"));
        assert!(!worker.is_finished());
        let at = Instant::now() + Duration::from_micros(500);
        tokio::join!(other.wait(at), other.wait(at));
        assert!(Instant::now() >= at);
        drop(other);
        assert_eq!(distant.try_recv(), Err(TryRecvError::Closed));
    }
}
