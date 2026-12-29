//! Per-process counters for the macOS transfer study.

use anyhow::{Context, Result};
use proc_pidinfo::{Pid, ProcTaskInfo};
use serde_json::Value;
use std::time::Instant;

fn task(pid: u32) -> Result<ProcTaskInfo> {
    proc_pidinfo::proc_pidinfo::<ProcTaskInfo>(Pid(pid))?.context("missing task CPU counters")
}

fn counters(info: ProcTaskInfo) -> Value {
    serde_json::json!({
        "user_ticks": info.pti_total_user,
        "system_ticks": info.pti_total_system,
        "context_switches": u32::try_from(info.pti_csw).ok(),
        "unix_calls": u32::try_from(info.pti_syscalls_unix).ok(),
        "mach_calls": u32::try_from(info.pti_syscalls_mach).ok(),
    })
}

/// Supply the live client, server and driver in that order. The two times
/// bracket all three sequential reads in whole microseconds from `origin`.
/// The caller must use the same origin and processes across each interval.
///
/// Task CPU times are cumulative Mach ticks. Divide their differences by
/// the machine's `hw.tbfrequency` in ticks per second, obtained outside the
/// measurement. Task-wide call and switch counts are cumulative too. Treat
/// negative samples (null) or decreasing counts as unavailable for a delta.
/// Whole-host activity requires a separate observation.
pub(super) fn take(ids: [u32; 3], origin: Instant) -> Result<Value> {
    let before = Instant::now();
    let [client, server, driver] = ids.map(task);
    let after = Instant::now();

    let elapsed = |time: Instant| {
        time.checked_duration_since(origin)
            .map(|d| d.as_micros())
            .context("task observation precedes the study origin")
    };
    Ok(serde_json::json!({
        "before_us": elapsed(before)?,
        "after_us": elapsed(after)?,
        "client": counters(client?),
        "server": counters(server?),
        "driver": counters(driver?),
    }))
}
