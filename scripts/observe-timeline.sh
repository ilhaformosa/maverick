#!/usr/bin/env bash
# One Mac, after the required installation, recovery and rollback exercises.
set -euo pipefail
umask 077
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 1 && "$1" == "${RUNNER_TEMP:?}/joint-timeline" && -d "$1" && ! -L "$1" &&
   "${MAVERICK_STAGE_TIMELINE:-}" == true && -n "${MAVERICK_VALIDATION_DEADLINE:-}" &&
   -z ${TOKIO_WORKER_THREADS+x} && -z ${MAVERICK_EARLY_MODE+x} &&
   -z ${MAVERICK_EARLY_CAPTURE+x} && "$(uname -sm)" == 'Darwin arm64' ]] || exit 1
for file in driver candidate stable SHA256SUMS revision; do
  [[ -f "$1/$file" && ! -L "$1/$file" ]] || exit 1
done
[[ "$(cat "$1/revision")" == "${MAVERICK_EXPECTED_REVISION:?}" ]] || exit 1
budget=$(validation_seconds_left 720 60)
(( budget >= 610 )) || exit 124
python3 -IB - "$1" "$budget" <<'PY'
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import tempfile
import time
import zlib

root = Path(sys.argv[1])
start = time.monotonic()
stop = start + int(sys.argv[2])
stable = "5ab4c5a518329bbbd078157d8a393a9691dd07b3439cce5b3f6a03b52c58bc8e"
names = ("driver", "stable", "candidate")
cases = ("fair-forward", "fair-scheduled")
# Width, route, receive sockets, datagram pressure, bulk admission under load.
groups = [
    (16, "auto", "one", "udp", 0),
    (16, "h3", "one", "udp", 0),
    (16, "auto", "many", "udp", 0),
    (16, "auto", "one", "tcp", 0),
    (16, "auto", "one", "udp", 1),
    (32, "auto", "one", "udp", 0),
    (32, "h3", "one", "udp", 0),
]


def require(condition):
    if not condition:
        raise ValueError("invalid timeline record")


def programs():
    hashes = {n: hashlib.sha256((root / n).read_bytes()).hexdigest() for n in names}
    expected = "".join(f"{hashes[n]}  {n}\n" for n in names)
    require((root / "SHA256SUMS").read_text() == expected)
    require(hashes["stable"] == stable and len(set(hashes.values())) == len(names))
    return hashes


def emit(kind, **fields):
    print("timeline_" + kind, json.dumps(fields, separators=(",", ":"), allow_nan=False), flush=True)


def expired(*_):
    raise TimeoutError()


def gone(pid):
    try:
        os.killpg(pid, 0)
    except ProcessLookupError:
        return True
    except PermissionError:
        # Darwin can still see a group with only an unreaped child.
        return False
    return False


def collect(child, batch, exe, mode, group):
    width, route, layout, mix, cold = groups[group]
    # Recognize only the fixed event family. No raw process output is exported.
    tick = 0
    windows = 0
    passed = False
    comparable = 0
    before = after = 0
    begin = end = failed = False
    for line in child.stdout:
        if b"test result: ok. 1 passed; 0 failed;" in line:
            passed = True
        event = re.search(rb"\b(joint_stage|joint_snapshot|startup_(?:begin|before|window|after|complete|failure|failure_end|aborted)) (.+)$", line)
        if not event:
            continue
        tag, body = event.groups()
        name = tag.decode("ascii").removeprefix("startup_")
        require(len(body) < 8 * 1024 * 1024)
        if name == "joint_stage":
            order, step = json.loads(body)
            require(begin and not end and order == windows and step == tick and tick < 6)
            emit("stage", batch=batch, order=order, step=step)
            tick += 1
            continue
        if name == "joint_snapshot":
            # These are raw, unadjusted counters. Control packets might
            # be included. Never export the report or diagnostic text.
            data = json.loads(body)
            stage = data["stage"]
            require(begin and not end and data["order"] == windows)
            require(stage in ("live", "joined", "client", "server"))
            values = data["values"]
            require(type(values) is dict and len(values) <= 128)
            require(all(re.fullmatch("[a-z0-9_]{1,80}", k) and
                        (v is None or type(v) is bool or (type(v) is int and 0 <= v < 2**64))
                        for k, v in values.items()))
            emit("snapshot", batch=batch, order=windows, stage=stage, values=values)
            failed = True
            continue
        if name in ("failure", "failure_end", "aborted"):
            # Preserve the first failed marker and individual outcomes without
            # copying a partially formed sample or any process diagnostics.
            fail = json.loads(body)
            require(begin and not end and fail["order"] == windows)
            sample = fail.get("sample") or {}
            complete = sample.get("complete", {})
            outcomes = {k: complete[k] for k in ("markers", "bulk", "short", "transfer",
                        "retained_tcp", "fresh", "pauses", "admission")
                        if type(complete.get(k)) is bool}
            fields = ("target", "sent_in_window", "at_target", "target_sent",
                      "in_load", "in_tail", "expired_target", "expired_echo", "expired_reply")
            counts = [{k: v[k] for k in fields if type(v.get(k)) is int}
                      for v in sample.get("targets", [])[:16] if v.get("valid") is False]
            emit("error", batch=batch, phase=name, order=windows, stage=tick,
                 failed_targets=counts, outcomes=outcomes)
            # Latch this failure. Only the same window may produce more
            # status. Do not interrupt the independent receiver or turn
            # the failure into a pass if the child subsequently exits zero.
            failed = True
            continue
        require(not failed)
        # Only typed, numeric traces and known diagnostic identifiers. Never
        # copy arbitrary CLI messages, paths, socket addresses or payloads.
        require(not re.search(rb'[^a-zA-Z0-9_,.:{}\[\]" +\-]', body))
        require(all(re.fullmatch(rb"[A-Za-z0-9_,-]{0,128}", token)
                    for token in re.findall(rb'"([^"]*)"', body)))
        row = json.loads(body)
        require(not end)
        if name == "begin":
            require(not begin and row["baseline"] == row["candidate"] == exe and
                    row["comparison"] == "same" and row["cases"] == ",".join(cases) and
                    row["windows"] == 8 and row["blocks"] == row["study_pool"] == 1 and
                    row["study_mode"] == mode and row["study_delay_ms"] == 150 and
                    row["study_many"] == (layout == "many") and
                    row["study_route"] == route and row["study_cold"] == bool(cold))
            begin = True
        elif name == "before":
            require(begin and windows == before * 2 and before == after)
            before += 1
        elif name == "after":
            require(begin and windows == before * 2 and before == after + 1)
            after += 1
        elif name == "window":
            require(begin and tick == 6 and before == after + 1 and windows == row["order"])
            tick = 0
            turn, pos = divmod(windows, 4)
            index = pos // 2 if not turn else 1 - pos // 2
            candidate = bool((index + turn + pos) % 2)
            observed = mode == ("forward" if candidate else "reverse")
            sample = row["sample"]
            require(row["case"] == cases[index] and row["candidate"] == candidate and
                    row["block"] == 0 and row["slot"] == 2 * turn + pos % 2)
            require(sample["study_observed"] == observed and sample["route"] == route and
                    sample["pool"]["connections_created"] == 1 and sample["short"]["failed"] == 0 and
                    sample["short"]["completed"] == len(sample["short"]["study"]) == 32 and
                    all(bool(sample["study_rows"][x]) == observed for x in ("client", "server")))
            bulk = sample["bulk"]
            require(bulk["load_us"] == 1400000 and len(bulk["streams"]) == width and
                    bulk["udp_pressure"] == (mix == "udp") and
                    all(x["up"] > 0 and x["down"] > 0 and x["up_blocks_us"] and x["down_blocks_us"]
                        for x in bulk["streams"]))
            if mix == "udp":
                rows = sample["study_udp"]["rows"]
                require(len(rows) == 16 and all(len(r) == 1000 for r in rows))
                require(sample["associations"] == (1 if layout == "one" else 16))
            else:
                require("study_udp" not in sample and sample["associations"] == 0)
            # One independently decodable record per finished window. Bound
            # log lines and label the original byte count and checksum.
            packed = base64.b64encode(zlib.compress(body, 1)).decode("ascii")
            emit("window", batch=batch, order=windows, size=len(body), encoded=len(packed),
                 digest=hashlib.sha256(body).hexdigest(), observed=observed)
            for offset in range(0, len(packed), 12000):
                emit("part", batch=batch, order=windows, offset=offset, value=packed[offset:offset + 12000])
            comparable += int(sample["comparable"])
            windows += 1
            continue
        elif name == "complete":
            require(begin and windows == 8 and before == after == 4 and tick == 0 and
                    row == {"windows": 8, "comparable": comparable})
            end = True
        emit(name, batch=batch, data=row)
    return passed and end and not failed


def run(batch, group, choice, pins):
    width, route, layout, mix, cold = groups[group]
    mode = "off" if choice == "stable" else choice
    key = "stable" if choice == "stable" else "candidate"
    exe = str(root / key)
    require(programs() == pins)
    remaining = min(44, stop - time.monotonic() - 12)
    if remaining < 36:
        raise TimeoutError()
    emit("batch", batch=batch, group=group, arm=choice, shape=groups[group])
    with tempfile.TemporaryDirectory(dir=root) as scratch:
        env = dict(PATH=os.environ["PATH"], HOME=scratch, TMPDIR=scratch, LC_ALL="C",
                   MAVERICK_BASELINE_CLI=exe, MAVERICK_CANDIDATE_CLI=exe,
                   MAVERICK_STARTUP_PAIR="same", MAVERICK_STARTUP_CASES=",".join(cases),
                   MAVERICK_STARTUP_BLOCKS="1", MAVERICK_FAIRNESS=f"{width}:1400:duplex:{mix}",
                   MAVERICK_EARLY_POOL="1", MAVERICK_EARLY_DELAY="150",
                   MAVERICK_EARLY_MODE=mode, MAVERICK_EARLY_LAYOUT=layout,
                   MAVERICK_EARLY_COLD=str(cold), MAVERICK_EARLY_ROUTE=route)
        child = subprocess.Popen([root / "driver", "--exact", "bulk::startup_controls",
                                  "--ignored", "--nocapture", "--test-threads=1"],
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, env=env, start_new_session=True)
        try:
            signal.setitimer(signal.ITIMER_REAL, remaining)
            completed_window_set = collect(child, batch, pins[key], mode, group)
            result = child.wait()
            require(completed_window_set and result == 0)
        finally:
            signal.setitimer(signal.ITIMER_REAL, 0)
            child.stdout.close()
            # Reap an exited driver before testing the group. A driver
            # that failed between poll and kill can still be a zombie.
            child.poll()
            if not gone(child.pid):
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                except PermissionError:
                    if child.poll() is None:
                        raise
            child.wait(timeout=4)
            for _ in range(40):
                if gone(child.pid):
                    break
                time.sleep(.05)
            clean = gone(child.pid)
            emit("reaped", batch=batch, status=child.returncode, clean=clean)
            require(clean)


signal.signal(signal.SIGALRM, expired)
signal.signal(signal.SIGTERM, expired)
signal.signal(signal.SIGINT, expired)
code = 1
completed = 0
try:
    pins = programs()
    emit("programs", **pins)
    # Separate follow-up to the first failed 32-stream position. Start
    # and end with the exact shipped pair and keep 16-stream controls.
    # Never fill in or replace missing positions from the original run.
    plan = [(5, "stable"), (5, "forward"), (0, "stable"), (6, "stable"),
            (6, "reverse"), (0, "forward"), (5, "reverse"), (5, "stable")]
    for batch, (group, choice) in enumerate(plan):
        run(batch, group, choice, pins)
        completed += 1
    require(completed == len(plan) and programs() == pins)
    code = 0 if time.monotonic() < stop else 124
except TimeoutError:
    code = 124
except Exception as error:
    emit("rejected", cause=type(error).__name__, batch=completed)
finally:
    emit("finish", exit=code, batches=completed, seconds=round(time.monotonic() - start, 3))
sys.exit(code)
PY
