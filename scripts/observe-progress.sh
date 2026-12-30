#!/usr/bin/env bash
# Isolated loopback processes on the native Mac job, after the normal drills.
set -euo pipefail
umask 077
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 1 && "$1" == "${RUNNER_TEMP:?}/frame-progress" && -d "$1" && ! -L "$1" &&
   "${MAVERICK_STAGE_SERVICE:-}" == true && -n "${MAVERICK_VALIDATION_DEADLINE:-}" &&
   -z ${TOKIO_WORKER_THREADS+x} && -z ${MAVERICK_STUDY_TURN+x} &&
   -z ${MAVERICK_COUNT_SERVICE+x} && -z ${MAVERICK_STUDY_ROUTE+x} &&
   -z ${MAVERICK_STUDY_SHORT+x} ]] || exit 1
for file in driver stable observed interim current SHA256SUMS revision; do
  [[ -f "$1/$file" && ! -L "$1/$file" ]] || exit 1
done
[[ "$(cat "$1/revision")" == "${MAVERICK_EXPECTED_REVISION:?}" ]] || exit 1
case "$(uname -sm)" in
  "Darwin arm64") platform=mac ;;
  *) exit 1 ;;
esac
budget=$(validation_seconds_left 1050 60)
(( budget >= 810 )) || exit 124
python3 -IB - "$1" "$platform" "$budget" <<'PY'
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
platform = sys.argv[2]
start = time.monotonic()
stop = start + int(sys.argv[3])
names = ("driver", "stable", "observed", "interim", "current")
verified = {
    "stable": "5ab4c5a518329bbbd078157d8a393a9691dd07b3439cce5b3f6a03b52c58bc8e",
    "interim": "731f04eca83c93454d573036afc382ce4f233e9365c6908818328cb82b8d1206",
    "current": "2d8b42caccee42df9d0fa6e3347fec5c84869fb5177b1ce34e510037eed20232",
}
# Reuse the normal Mac workload as a separate control. Unlike the six
# groups with timing probes, its automatic case has 16 UDP associations.
groups = (
    ("duplex", "udp", "auto"),
    ("duplex", "udp", "h3"),
    ("up", "tcp", "h3"),
    ("up", "tcp", "auto"),
    ("duplex", "tcp", "h3"),
    ("duplex", "tcp", "auto"),
    ("duplex", "udp", "ordinary"),
)


def plan():
    turns = ("stable", "forward", "current", "reverse", "since")
    ordinary = ("since", "stable", "current", "interim", "released")
    for part in range(5):
        for group in (reversed(range(7)) if part % 2 else range(7)):
            if group == 6:
                yield group, ordinary[part], ("one", "auto", "auto-one")
            else:
                order = ("fair-forward", "fair-both")
                yield group, turns[(part + group) % 5], order


def roles(arm):
    if arm == "since":
        return "interim", "current"
    if arm == "released":
        return "stable", "current"
    name = "observed" if arm in ("forward", "reverse") else arm
    return name, name


def emit(label, **data):
    print("frame_" + label, json.dumps(data, separators=(",", ":"), allow_nan=False), flush=True)


def require(condition):
    if not condition:
        raise ValueError("invalid service observation")


def programs():
    hashes = {n: hashlib.sha256((root / n).read_bytes()).hexdigest() for n in names}
    require((root / "SHA256SUMS").read_text() == "".join(f"{hashes[n]}  {n}\n" for n in names))
    require(all(hashes[n] == h for n, h in verified.items()))
    require(len(set(hashes.values())) == len(names))
    return hashes


def expired(*_):
    raise TimeoutError()


def gone(pid):
    try:
        os.killpg(pid, 0)
    except ProcessLookupError:
        return True
    except PermissionError:
        return False
    return False


def validate(s, case, group, arm, candidate):
    shape, mix, route = groups[group]
    ordinary = route == "ordinary"
    if ordinary:
        route = "h3" if case == "one" else "auto"
    require(s["route"] == route and s["listener"] == ("dual" if route == "auto" else "h3"))
    require(type(s["comparable"]) is bool)
    require(s["short"]["completed"] == 32 and not s["short"]["failed"])
    require(s["associations"] == (16 if case == "auto" else int(mix == "udp")))
    bulk = s["bulk"]
    require(bulk["load_us"] == 1_400_000 and len(bulk["streams"]) == 16)
    for stream in bulk["streams"]:
        for direction in ("up", "down"):
            require((stream[direction] > 0) == (shape in (direction, "duplex")))
            if stream[direction] > 0:
                received = stream[direction + "_verified_in_load"]
                require(0 <= received <= stream[direction])
                if not ordinary:
                    cuts = stream[direction + "_verified_cutoffs"]
                    require(len(cuts) == 3 and cuts == sorted(cuts) and cuts[-1] == received)
    if ordinary:
        require("service" not in s and len(s["coverage"]) == 16)
        require(s["retained_progress"]["recovery_after_load"] is True)
        require(s["duplex_probe"]["bytes_each_way"] == 4194304)
        return False
    require(bulk["udp_pressure"] == (mix == "udp"))
    require(s["tcp"]["h3_admitted"] == 100 and not s["tcp"]["open_failures"])
    require(s["tcp"]["relay_ends"]["graceful"] == 100)
    require(s["ended"]["tcp_flows"] == 100 and not any(
        s["ended"][key] for key in ("active_flows", "active_connections", "active_pre_auth")))
    on = arm in ("forward", "reverse") and (candidate == (arm == "forward"))
    data = s["service"]
    require(data["observed"] is on)
    require(data["total_rows"] == (101 + 16 * (mix == "udp") if on else 0))
    require(data["prefix_rows"] == (50 if on else 0))
    for side in ("client", "server"):
        require(len(data[side]) == (16 if on else 0))
        require(all(len(v) == 424 and all(type(x) is int and 0 <= x < 2**64 for x in v)
                    for v in data[side]))
    return on


def collect(child, batch, pins, spec):
    group, arm, order = spec
    a, b = roles(arm)
    windows = 0
    passed = False
    comparable = 0
    phase = "begin"
    slots = [(order[i], 2 * p + j, (i + p + j) % 2 == 1)
             for p in range(2)
             for i in (range(len(order)) if p == 0 else reversed(range(len(order))))
             for j in range(2)]
    for line in child.stdout:
        if b"test result: ok. 1 passed; 0 failed;" in line:
            passed = True
        hit = re.search(rb"\bstartup_(begin|before|window|after|complete|failure|failure_end|aborted) (.*)$", line)
        if not hit:
            continue
        kind, body = hit[1].decode(), hit[2]
        require(0 < len(body) < 2 * 1024 * 1024)
        if kind in ("aborted", "failure", "failure_end"):
            fail = json.loads(body)
            require(fail["order"] == windows)
            outcome = (fail.get("sample") or {}).get("complete", {})
            keep = {k: outcome[k] for k in ("markers", "bulk", "short", "retained_tcp", "fresh",
                    "pauses", "admission", "transfer") if type(outcome.get(k)) is bool}
            emit("failure", batch=batch, order=windows, kind=kind, checks=keep)
            phase = "failed"
            continue
        require(phase == kind)
        # Do not publish raw CLI diagnostics, addresses, paths or payloads.
        require(not re.search(rb'[^a-zA-Z0-9_,.:{}\[\]" +\-]', body))
        require(all(re.fullmatch(rb"[A-Za-z0-9_,-]{0,128}", token)
                    for token in re.findall(rb'"([^"]*)"', body)))
        row = json.loads(body)
        if kind == "begin":
            require(row["baseline"] == pins[a] and row["candidate"] == pins[b])
            require(row["comparison"] == ("same" if a == b else "different"))
            require(row["cases"] == ",".join(order) and row["blocks"] == 1 and row["windows"] == len(slots))
            require(row.get("study_short") == (None if group == 6 else "serial"))
            phase = "before"
        elif kind == "before":
            phase = "window"
        elif kind == "window":
            require(windows < len(slots) and row["order"] == windows and row["block"] == 0)
            require((row["case"], row["slot"], row["candidate"]) == slots[windows])
            s = row["sample"]
            on = validate(s, row["case"], group, arm, row["candidate"])
            # Preserve the exact bytes. Integer counters never pass through
            # a floating point JSON converter. Split below the host log limit.
            packed = base64.b64encode(zlib.compress(body, 1)).decode()
            emit("window", batch=batch, order=windows, observed=on, size=len(body),
                 digest=hashlib.sha256(body).hexdigest(), encoded=len(packed))
            for i in range(0, len(packed), 10000):
                emit("part", offset=i, batch=batch, order=windows, value=packed[i:i+10000])
            comparable += int(s["comparable"])
            windows += 1
            phase = "window" if windows % 2 else "after"
            continue
        elif kind == "after":
            phase = "complete" if windows == len(slots) else "before"
        else:
            require(row == {"windows": len(slots), "comparable": comparable})
            phase = "done"
        emit(kind, batch=batch, data=row)
    require(phase == "done" and passed)


def run(batch, spec, pins):
    group, arm, order = spec
    shape, mix, route = groups[group]
    width, short, ms = 16, "serial", 1400
    mode = arm if arm in ("forward", "reverse") else "off"
    a, b = roles(arm)
    require(programs() == pins)
    budget = min(125, stop - time.monotonic() - 12)
    if budget < 4 * len(order) * ms / 1000 + 12:
        raise TimeoutError()
    emit("batch", batch=batch, group=group, width=width, route=route, shape=shape, mix=mix,
         short=short, ms=ms, arm=arm, order=order)
    with tempfile.TemporaryDirectory(dir=root) as scratch:
        env = dict(PATH=os.environ["PATH"], HOME=scratch, TMPDIR=scratch, LC_ALL="C",
                   MAVERICK_BASELINE_CLI=str(root / a), MAVERICK_CANDIDATE_CLI=str(root / b),
                   MAVERICK_STARTUP_PAIR="same" if a == b else "different",
                   MAVERICK_STARTUP_CASES=",".join(order), MAVERICK_STARTUP_BLOCKS="1")
        if route != "ordinary":
            env.update(MAVERICK_FAIRNESS=f"{width}:{ms}:{shape}:{mix}", MAVERICK_STUDY_TURN=mode,
                       MAVERICK_STUDY_ROUTE=route, MAVERICK_STUDY_SHORT=short)
        child = subprocess.Popen([root / "driver", "--exact", "bulk::startup_controls",
                                  "--ignored", "--nocapture", "--test-threads=1"],
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, env=env, start_new_session=True)
        try:
            signal.setitimer(signal.ITIMER_REAL, budget)
            collect(child, batch, pins, spec)
            require(child.wait() == 0)
        except Exception as exc:
            emit("stopped", batch=batch, reason=type(exc).__name__)
            raise
        finally:
            signal.setitimer(signal.ITIMER_REAL, 0)
            child.stdout.close()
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
    emit("programs", platform=platform, **pins)
    for batch, spec in enumerate(plan()):
        run(batch, spec, pins)
        completed += 1
    require(completed == 35 and programs() == pins)
    code = 0 if time.monotonic() < stop else 124
except TimeoutError:
    code = 124
except Exception as exc:
    emit("rejected", batch=completed, reason=type(exc).__name__)
finally:
    emit("finish", exit=code, batches=completed, seconds=round(time.monotonic() - start, 3))
sys.exit(code)
PY
