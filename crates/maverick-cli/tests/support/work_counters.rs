//! Two endpoint snapshots of one test process. Task identities stay in memory.
//! The driver's own counters include the work of taking samples.
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};

type Count = Option<u64>;
type Tasks = BTreeMap<u32, Task>;

#[derive(Default)]
struct Task {
    run_ns: Count,
    queue_wait_ns: Count,
    dispatches: Count,
    voluntary: Count,
    involuntary: Count,
    migrations: Count,
    wakeups: Count,
}

// Kernel scheduler fields can be qualified, e.g. se.statistics.nr_wakeups.
// Match the full final component, never a subset such as nr_wakeups_local.
fn counter(text: &str, key: &str) -> Count {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim().rsplit('.').next()? == key {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}

impl Task {
    fn parse(schedstat: &str, status: &str, sched: &str) -> Self {
        let mut fields = schedstat.split_ascii_whitespace();
        let mut next = || fields.next()?.parse().ok();
        Self {
            run_ns: next(),
            queue_wait_ns: next(),
            dispatches: next(),
            voluntary: counter(status, "voluntary_ctxt_switches"),
            involuntary: counter(status, "nonvoluntary_ctxt_switches"),
            migrations: counter(sched, "nr_migrations"),
            wakeups: counter(sched, "nr_wakeups"),
        }
    }
}

fn tasks(root: &Path) -> Option<Tasks> {
    let mut map = Tasks::new();
    for entry in fs::read_dir(root.join("task")).ok()? {
        let dir = entry.ok()?.path();
        let id = dir.file_name()?.to_str()?.parse().ok()?;
        // An unreadable file supplies no fields. Keep the other sources.
        let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap_or_default();
        map.insert(
            id,
            Task::parse(&read("schedstat"), &read("status"), &read("sched")),
        );
    }
    (!map.is_empty()).then_some(map)
}

#[derive(Default)]
pub(super) struct Sample {
    pid: Option<u32>,
    tasks: Option<Tasks>,
    syscr: Count,
    syscw: Count,
}

impl Sample {
    pub(super) fn take(pid: u32) -> Self {
        if !cfg!(target_os = "linux") {
            return Self::default();
        }
        let root = Path::new("/proc").join(pid.to_string());
        let io = fs::read_to_string(root.join("io")).unwrap_or_default();
        Self {
            pid: Some(pid),
            tasks: tasks(&root),
            syscr: counter(&io, "syscr"),
            syscw: counter(&io, "syscw"),
        }
    }

    pub(super) fn since(&self, before: &Self) -> Value {
        if self.pid.is_none() || self.pid != before.pid {
            return Value::Null;
        }
        let pair = before.tasks.as_ref().zip(self.tasks.as_ref());
        let same = pair.map(|(a, b)| a.keys().eq(b.keys()));
        // Equal counts alone cannot establish the same task set. Subtract
        // before summing so another task cannot hide a reversed counter.
        let total = |field: fn(&Task) -> Count| -> Count {
            let (a, b) = pair.filter(|_| same == Some(true))?;
            a.values()
                .zip(b.values())
                .try_fold(0u64, |sum, (old, new)| {
                    sum.checked_add(field(new)?.checked_sub(field(old)?)?)
                })
        };
        // Process-wide read/write call counts are independent of the task
        // snapshots. They do not count all system calls or bytes transferred.
        let delta = |end: Count, start: Count| end?.checked_sub(start?);
        json!({
            "tasks_before": before.tasks.as_ref().map(Tasks::len),
            "tasks_after": self.tasks.as_ref().map(Tasks::len),
            "same_tasks": same,
            "run_ns": total(|t| t.run_ns),
            "queue_wait_ns": total(|t| t.queue_wait_ns),
            "dispatches": total(|t| t.dispatches),
            "voluntary_switches": total(|t| t.voluntary),
            "involuntary_switches": total(|t| t.involuntary),
            "migrations": total(|t| t.migrations),
            "wakeups": total(|t| t.wakeups),
            "syscr": delta(self.syscr, before.syscr),
            "syscw": delta(self.syscw, before.syscw),
        })
    }
}

#[test]
fn parses_dispatches_separately_from_optional_wakeups() {
    let task = Task::parse(
        "123 45 6\n",
        "nonvoluntary_ctxt_switches:\t7\nvoluntary_ctxt_switches:\t8\n",
        "se.nr_migrations : 9\nse.statistics.nr_wakeups_local : 10\n",
    );
    assert_eq!((task.run_ns, task.queue_wait_ns), (Some(123), Some(45)));
    assert_eq!((task.dispatches, task.wakeups), (Some(6), None));
    assert_eq!((task.voluntary, task.involuntary), (Some(8), Some(7)));
    assert_eq!(task.migrations, Some(9));
    assert_eq!(
        counter("se.statistics.nr_wakeups : 0", "nr_wakeups"),
        Some(0)
    );
    assert_eq!(counter("syscr: 7\nsyscw: -1", "syscw"), None);
}

#[test]
fn rejects_reversed_counts_and_replaced_tasks() {
    let task = |n| Task {
        run_ns: Some(n),
        dispatches: Some(3),
        ..Task::default()
    };
    let sample = |id, first, second, reads| Sample {
        pid: Some(1),
        tasks: Some(Tasks::from([(1, task(first)), (id, task(second))])),
        syscr: Some(reads),
        syscw: None,
    };
    let before = sample(2, 10, 20, 5);
    let reversed = sample(2, 9, 25, 4).since(&before);
    assert_eq!(reversed["same_tasks"], true);
    assert!(reversed["run_ns"].is_null() && reversed["syscr"].is_null());
    assert_eq!(reversed["dispatches"], 0);
    let replaced = sample(3, 11, 22, 8).since(&before);
    assert_eq!(replaced["same_tasks"], false);
    assert!(replaced["run_ns"].is_null() && replaced["dispatches"].is_null());
    assert_eq!(replaced["syscr"], 3);
    assert_eq!(sample(2, 11, 22, 8).since(&before)["run_ns"], 3);
}
