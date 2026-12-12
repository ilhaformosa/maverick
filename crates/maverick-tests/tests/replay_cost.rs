//! Cost of recording already authenticated opens in one shared replay shard.
//! Time is synthetic and bursts are back to back. No network or real secrets.
use anyhow::{ensure, Result};
use maverick_core::replay::ReplayCache;
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Instant};
use tokio::{sync::Mutex, task::JoinSet};

fn stats(mut ns: Vec<u64>) -> [u64; 3] {
    ns.sort_unstable();
    [
        ns.iter().sum::<u64>() / ns.len() as u64,
        ns[ns.len().div_ceil(2) - 1],
        ns[(ns.len() * 95).div_ceil(100) - 1],
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "release-mode replay cache cost, synthetic time"]
async fn replay_shard_cost() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "use --release");
    for (workers, per_second) in [(1, 1), (1, 16), (1, 64), (1, 128), (4, 128)] {
        let shared = Arc::new(Mutex::new(ReplayCache::new(120, 16_384, 1_024)));
        let mut wait = Vec::new();
        let mut held = Vec::new();
        let mut first = Vec::new();
        // Include seconds after the first 120 so expired records are removed.
        for second in 1..=150_i64 {
            let mut tasks = JoinSet::new();
            for worker in 0..workers {
                let shared = Arc::clone(&shared);
                tasks.spawn(async move {
                    let mut samples = Vec::with_capacity(per_second / workers);
                    for index in (worker..per_second).step_by(workers) {
                        // Derive a distinct synthetic key outside the timed region.
                        let nonce = Sha256::new()
                            .chain_update(second.to_le_bytes())
                            .chain_update((index as u64).to_le_bytes())
                            .finalize()
                            .into();
                        let before = Instant::now();
                        let mut guard = shared.lock().await;
                        let got = Instant::now();
                        guard.check_and_insert("synthetic", nonce, second, second)?;
                        let cost = got.elapsed();
                        drop(guard);
                        samples.push(((got - before).as_nanos() as u64, cost.as_nanos() as u64));
                    }
                    Ok::<_, anyhow::Error>(samples)
                });
            }
            while let Some(result) = tasks.join_next().await {
                let samples = result??;
                if second > 120 {
                    if workers == 1 {
                        first.push(samples[0].1);
                    }
                    for (waited, inserted) in samples {
                        wait.push(waited);
                        held.push(inserted);
                    }
                }
            }
            ensure!(shared.lock().await.len() == (second as usize).min(121) * per_second);
        }
        println!(
            "replay_cost {}",
            serde_json::json!({
                "workers":workers, "burst":per_second, "samples":held.len(),
                "wait_ns":stats(wait), "insert_ns":stats(held),
                "first_insert_ns":(!first.is_empty()).then(|| stats(first)),
            })
        );
    }
    Ok(())
}
