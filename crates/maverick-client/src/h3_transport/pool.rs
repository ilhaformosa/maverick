//! An H3 pool belongs to exactly one immutable ClientConfig. Its lifetime
//! never spans a profile change, another user, or another trust policy.
use crate::diagnostics::{AutomaticTcpPath, OpenFailure, TcpSetupTrace};
use crate::tunnel::ClientTunnel;
use crate::ClientTunnelPool;
use anyhow::{ensure, Context, Result};
use futures_util::future::select_all;
use maverick_core::{auth::TlsChannelBinding, h3_channel::FrameChannel};
use maverick_quiche::Requester;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::time::{timeout_at, Instant};

const DEFAULT_POOL_SIZE: u8 = 1;

pub(crate) struct Pool {
    pub(crate) counters: Arc<maverick_quiche::TransportCounters>,
    // Serialize creation and stream assignment, never per-stream authentication
    // or application data. The caller's absolute deadline includes waiting.
    gate: tokio::sync::Mutex<()>,
    entries: Mutex<Option<Vec<Requester>>>,
}

struct Checkout {
    channel: FrameChannel,
    binding: TlsChannelBinding,
    reused: Option<(Requester, usize)>,
}

impl Pool {
    pub(crate) fn new() -> Self {
        Self {
            counters: Arc::default(),
            gate: tokio::sync::Mutex::new(()),
            entries: Mutex::new(Some(Vec::new())),
        }
    }

    fn entries(&self) -> MutexGuard<'_, Option<Vec<Requester>>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn shutdown(&self) {
        // Dropping the last requester retires the driver after existing flows.
        self.entries().take();
    }

    pub(crate) async fn stop_listeners(&self) -> Result<()> {
        let drivers = self.entries().take().unwrap_or_default();
        tokio::time::timeout(Duration::from_secs(2), async {
            for driver in drivers {
                // A relay can finish after an early response FIN while its
                // upload is still queued. Retire busy drivers normally and
                // let the shared shutdown deadline cover their final ACKs.
                if driver.active() == 0 {
                    driver.stop().await;
                }
            }
        })
        .await
        .context("H3 driver shutdown timed out")?;
        Ok(())
    }

    async fn choose(&self, size: usize) -> Result<Option<Requester>> {
        loop {
            let full = {
                let mut state = self.entries();
                let entries = state.as_mut().context("H3 pool closed")?;
                entries.retain(|entry| !entry.is_closed());
                if size <= 1 || entries.len() < size {
                    return Ok(entries
                        .iter()
                        .find(|e| size == 1 || e.active() == 0)
                        .cloned());
                }
                let best = entries
                    .iter()
                    .filter(|e| e.has_capacity())
                    .min_by_key(|e| e.active());
                if best.is_some() {
                    return Ok(best.cloned());
                }
                entries.clone()
            };
            // All configured connections are full. Wait for any driver,
            // then recheck the pool before making just one stream offer.
            select_all(full.iter().map(|e| Box::pin(e.wait_for_capacity()))).await;
        }
    }

    async fn checkout(
        &self,
        owner: &ClientTunnelPool,
        automatic: bool,
        trace: &mut TcpSetupTrace,
    ) -> Result<Option<Checkout>> {
        let config = owner.config();
        let size = usize::from(config.advanced.h3_pool_size.unwrap_or(DEFAULT_POOL_SIZE));
        // A second checkout belongs to the same replacement attempt.
        if automatic {
            trace.path = Some(AutomaticTcpPath::H3Pool);
        }
        trace.stage("h3_pool");
        let _gate = if size > 0 {
            let guard = self.gate.lock().await;
            trace.study("h3_gate");
            Some(guard)
        } else {
            None
        };
        while let Some(entry) = self.choose(size).await? {
            if automatic {
                trace.path = Some(AutomaticTcpPath::H3Reuse);
            }
            trace.stage("h3_reuse");
            if let Some(open) = entry.open().await? {
                trace.study("h3_reused");
                owner.stats.counters().h3_streams_reused += 1;
                return Ok(Some(Checkout {
                    channel: open.channel,
                    binding: open.binding,
                    reused: Some((entry, open.received_at_open)),
                }));
            }
            // The driver retired before handing out a channel. No ClientHello
            // or target data has been sent by this attempt.
            self.retire(&entry);
        }

        let mut connection = if automatic {
            let Some(connection) = owner.connect_auto_h3(trace).await? else {
                return Ok(None);
            };
            connection
        } else {
            trace.stage("h3_connect");
            super::connect_with_budget(
                config,
                &config.server.address,
                Duration::from_millis(config.advanced.connect_timeout_ms),
                Some(&self.counters),
                Some(owner.lifetime()),
            )
            .await?
        };
        owner.stats.counters().h3_connections += 1;
        let mut state = self.entries();
        let entries = state.as_mut().context("H3 pool closed")?;
        if let Some(requester) = connection.requester.take() {
            if size > 0 {
                entries.push(requester);
            }
        } else {
            owner.stats.counters().h3_single_stream_peers += 1;
        }
        Ok(Some(Checkout {
            channel: connection.channel,
            binding: connection.binding,
            reused: None,
        }))
    }

    fn retire(&self, entry: &Requester) -> bool {
        let mut state = self.entries();
        let Some(entries) = state.as_mut() else {
            return false;
        };
        let before = entries.len();
        entries.retain(|other| !entry.same_connection(other));
        before != entries.len()
    }

    pub(crate) async fn open(
        &self,
        owner: &ClientTunnelPool,
        deadline: Instant,
        automatic: bool,
        trace: &mut TcpSetupTrace,
    ) -> Result<Option<ClientTunnel>> {
        let mut retry = false;
        loop {
            let checkout = timeout_at(deadline, self.checkout(owner, automatic && !retry, trace))
                .await
                .context(OpenFailure::ProxyTimeout)??;
            let Some(stream) = checkout else {
                ensure!(automatic && !retry, "unexpected H3 route");
                return Ok(None);
            };
            trace.stage("h3_authentication");
            let handshake = crate::h3::open(owner.config(), stream.channel, stream.binding);
            tokio::pin!(handshake);
            if let Some((entry, received)) = stream.reused.filter(|_| !retry) {
                // A silent server restart leaves no peer at this connection ID.
                // Reserve part of the same deadline for one new H3 handshake.
                // Never retry a response, authentication failure, or target open.
                let left = deadline.saturating_duration_since(Instant::now());
                let budget = (left / 2).min(Duration::from_secs(1));
                if let Ok(result) = tokio::time::timeout(budget, &mut handshake).await {
                    if result.is_ok() {
                        trace.study("h3_authenticated");
                    }
                    return result.map(Some);
                }
                // Concurrent opens can all land on the same expired ID.
                // Any inbound activity keeps the current connection. All
                // callers share a single retirement and the creation gate.
                if entry.received() == received {
                    if self.retire(&entry) {
                        owner.stats.counters().h3_idle_replacements += 1;
                    }
                    if automatic {
                        trace.path = Some(AutomaticTcpPath::H3Replacement);
                    }
                    trace.stage("h3_replacement");
                    retry = true;
                    continue;
                }
            }
            let result = timeout_at(deadline, handshake)
                .await
                .context(OpenFailure::HandshakeTimeout)?;
            if result.is_ok() {
                trace.study("h3_authenticated");
            }
            return result.map(Some);
        }
    }
}
