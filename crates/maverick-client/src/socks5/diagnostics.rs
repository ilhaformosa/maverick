use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::transport::UdpRoute;
use maverick_core::ClientConfig;

const TARGET: &str = "maverick::socks_udp";

/// One observation per open attempt. Dropping the owner also covers SOCKS
/// control closure and cancellation while opening or waiting for a reply.
pub(super) struct UdpObservation {
    session: u64,
    allowed: &'static str,
    carrier: &'static str,
    saw_reply: bool,
    delivered: bool,
    started: Instant,
    end_stage: &'static str,
}

impl UdpObservation {
    pub(super) fn opening(config: &ClientConfig) -> Self {
        static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);
        let (session, allowed) = if tracing::enabled!(target: TARGET, tracing::Level::DEBUG) {
            let allowed = UdpRoute::configured(config).allowed();
            (NEXT_SESSION.fetch_add(1, Ordering::Relaxed), allowed)
        } else {
            (0, "")
        };
        let observation = Self {
            session,
            allowed,
            carrier: "unknown",
            saw_reply: false,
            delivered: false,
            started: Instant::now(),
            end_stage: "ended",
        };
        observation.report("opening");
        observation
    }

    pub(super) fn admitted(&mut self, carrier: &'static str) {
        self.carrier = carrier;
        self.report("admitted");
    }

    pub(super) fn open_failed(&mut self) {
        self.end_stage = "open_failed";
    }

    pub(super) fn received_reply(&mut self, observations: &crate::diagnostics::Observations) {
        {
            let mut stats = observations.counters();
            stats.socks_udp.target_replies += 1;
            if !self.saw_reply {
                stats.socks_udp.last_first_reply = Some(self.started.elapsed());
                stats.activity.udp_first_reply = Some(stats.activity.stamp());
            }
        }
        if !self.saw_reply {
            self.saw_reply = true;
            self.report("first_reply");
        }
    }

    // Use the existing delivery counter lock. A rejected first reply must
    // not suppress a subsequent first successful send on this association.
    pub(super) fn delivered(&mut self, observations: &crate::diagnostics::Observations) {
        let mut stats = observations.counters();
        stats.socks_udp.delivered_to_socket += 1;
        if !self.delivered {
            self.delivered = true;
            stats.activity.udp_first_delivery = Some(stats.activity.stamp());
        }
    }

    fn report(&self, stage: &'static str) {
        if self.session != 0 {
            tracing::debug!(target: TARGET, "SOCKS UDP session={} stage={} allowed={} carrier={} target_reply={}",
                self.session, stage, self.allowed, self.carrier,
                if self.saw_reply { "observed" } else { "not_observed" });
        }
    }
}

impl Drop for UdpObservation {
    fn drop(&mut self) {
        self.report(self.end_stage);
    }
}
