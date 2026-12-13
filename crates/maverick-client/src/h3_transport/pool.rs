//! An H3 pool belongs to exactly one immutable ClientConfig. Its lifetime
//! never spans a profile change, another user, or another trust policy.
use crate::diagnostics::OpenFailure;
use crate::tunnel::ClientTunnel;
use crate::ClientTunnelPool;
use anyhow::{ensure, Context, Result};
use maverick_core::{auth::TlsChannelBinding, h3_channel::FrameChannel};
use maverick_quiche::Requester;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::time::{timeout_at, Instant};

const DEFAULT_POOL_SIZE: u8 = 1;

pub(crate) struct Pool {
    // Serialize creation and stream assignment, never per-stream authentication
    // or application data. The caller's absolute deadline includes waiting.
    gate: tokio::sync::Mutex<()>,
    entries: Mutex<Option<Vec<Requester>>>,
}

struct Checkout {
    channel: FrameChannel,
    binding: TlsChannelBinding,
    idle: Option<(Requester, Arc<AtomicBool>)>,
}

impl Pool {
    pub(crate) fn new() -> Self {
        Self {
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

    fn choose(&self, size: usize) -> Result<Option<Requester>> {
        let mut state = self.entries();
        let entries = state.as_mut().context("H3 pool closed")?;
        entries.retain(|entry| !entry.is_closed());
        let best = entries.iter().min_by_key(|e| e.active());
        Ok(best
            .filter(|e| e.active() == 0 || entries.len() >= size)
            .cloned())
    }

    async fn checkout(
        &self,
        owner: &ClientTunnelPool,
        automatic: bool,
    ) -> Result<Option<Checkout>> {
        let config = owner.config();
        let size = usize::from(config.advanced.h3_pool_size.unwrap_or(DEFAULT_POOL_SIZE));
        let _gate = if size > 0 {
            Some(self.gate.lock().await)
        } else {
            None
        };
        while let Some(entry) = self.choose(size)? {
            let idle = entry.active() == 0;
            if let Some(open) = entry.open().await? {
                owner.stats.counters().h3_streams_reused += 1;
                return Ok(Some(Checkout {
                    channel: open.channel,
                    binding: open.binding,
                    idle: idle.then_some((entry, open.response_seen)),
                }));
            }
            // The driver retired before handing out a channel. No ClientHello
            // or target data has been sent by this attempt.
            self.retire(&entry);
        }

        let mut connection = if automatic {
            let Some(connection) = owner.connect_auto_h3().await? else {
                return Ok(None);
            };
            connection
        } else {
            super::connect(config).await?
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
            idle: None,
        }))
    }

    fn retire(&self, entry: &Requester) {
        if let Some(entries) = self.entries().as_mut() {
            entries.retain(|other| !entry.same_connection(other));
        }
    }

    pub(crate) async fn open(
        &self,
        owner: &ClientTunnelPool,
        deadline: Instant,
        automatic: bool,
    ) -> Result<Option<ClientTunnel>> {
        let mut retry = false;
        loop {
            let checkout = timeout_at(deadline, self.checkout(owner, automatic && !retry))
                .await
                .context(OpenFailure::ProxyTimeout)??;
            let Some(stream) = checkout else {
                ensure!(automatic && !retry, "unexpected H3 route");
                return Ok(None);
            };
            let handshake = crate::h3::open(owner.config(), stream.channel, stream.binding);
            tokio::pin!(handshake);
            if let Some((entry, seen)) = stream.idle.filter(|_| !retry) {
                // A silent server restart leaves no peer at this connection ID.
                // Reserve part of the same deadline for one new H3 handshake.
                // Never retry a response, authentication failure, or target open.
                let left = deadline.saturating_duration_since(Instant::now());
                let budget = (left / 2).min(Duration::from_secs(1));
                if let Ok(result) = tokio::time::timeout(budget, &mut handshake).await {
                    return result.map(Some);
                }
                if !seen.load(Ordering::Acquire) {
                    self.retire(&entry);
                    owner.stats.counters().h3_idle_replacements += 1;
                    retry = true;
                    continue;
                }
            }
            return timeout_at(deadline, handshake)
                .await
                .context(OpenFailure::HandshakeTimeout)?
                .map(Some);
        }
    }
}
