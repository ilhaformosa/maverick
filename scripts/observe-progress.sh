#!/usr/bin/env bash
# Private loopback processes on the two native jobs, after the normal drills.
set -euo pipefail
umask 077
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 1 && "$1" == "${RUNNER_TEMP:?}/frame-progress" && -d "$1" && ! -L "$1" &&
   "${MAVERICK_STAGE_SERVICE:-}" == true && -n "${MAVERICK_VALIDATION_DEADLINE:-}" &&
   -z ${TOKIO_WORKER_THREADS+x} && -z ${MAVERICK_STUDY_TURN+x} &&
   -z ${MAVERICK_COUNT_SERVICE+x} && -z ${MAVERICK_STUDY_ROUTE+x} ]] || exit 1
for file in driver stable observed SHA256SUMS revision; do
  [[ -f "$1/$file" && ! -L "$1/$file" ]] || exit 1
done
[[ "$(cat "$1/revision")" == "${MAVERICK_EXPECTED_REVISION:?}" ]] || exit 1
case "$(uname -sm)" in
  "Darwin arm64") platform=mac ;;
  "Linux x86_64") platform=linux ;;
  *) exit 1 ;;
esac
budget=$(validation_seconds_left 720 60)
(( budget >= 560 )) || exit 124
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
stable = {"mac": "5ab4c5a518329bbbd078157d8a393a9691dd07b3439cce5b3f6a03b52c58bc8e",
          "linux": "33add6f1f4a3ecc2f151f6fa51b6390a5aadb22eaf409a60ab0772a724ae8c0c"}[platform]
names = ("driver", "stable", "observed")
cases = (["fair-forward", "fair-scheduled"] if platform == "mac"
         else ["fair-forward", "fair-spawn", "fair-shuffle-spawn"])


def plan():
    # Each arm gets a fresh process pair for every position. Never use
    # a warm-up or recovery probe as one of the sustained transfers.
    if platform == "linux":
        long = ["stable", "forward", "reverse"]
        for index, arm in enumerate(long + ["forward", "stable", "reverse"] + long[::-1]):
            yield 16, "auto", "down", 1400 if 3 <= index < 6 else 4200, arm
    else:
        groups = [(16, "auto", "up"), (16, "h3", "up"),
                  (32, "h3", "up"), (32, "auto", "up"),
                  (16, "auto", "duplex"), (16, "h3", "duplex"),
                  (32, "h3", "duplex"), (32, "auto", "duplex")]
        for i, (width, route, shape) in enumerate(groups):
            order = ["stable", "forward", "reverse"]
            if i % 2:
                order.reverse()
            for j in range(3):
                yield width, route, shape, 1400, order[(i // 2 + j) % 3]


def emit(label, **data):
    print("frame_" + label, json.dumps(data, separators=(",", ":"), allow_nan=False), flush=True)


def require(condition):
    if not condition:
        raise ValueError("invalid service observation")


def programs():
    hashes = {n: hashlib.sha256((root / n).read_bytes()).hexdigest() for n in names}
    require((root / "SHA256SUMS").read_text() == "".join(f"{hashes[n]}  {n}\n" for n in names))
    require(hashes["stable"] == stable and len(set(hashes.values())) == len(names))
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


def collect(child, batch, digest, spec, order):
    width, route, shape, ms, arm = spec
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
            require(row["baseline"] == row["candidate"] == digest and row["comparison"] == "same")
            require(row["cases"] == ",".join(order) and row["blocks"] == 1 and row["windows"] == len(slots))
            phase = "before"
        elif kind == "before":
            phase = "window"
        elif kind == "window":
            require(windows < len(slots) and row["order"] == windows and row["block"] == 0)
            require((row["case"], row["slot"], row["candidate"]) == slots[windows])
            s = row["sample"]
            require(s["route"] == route and s["listener"] == ("dual" if route == "auto" else "h3"))
            require(type(s["comparable"]) is bool and s["short"]["completed"] == 32 and not s["short"]["failed"])
            bulk = s["bulk"]
            require(bulk["load_us"] == ms * 1000 and bulk["udp_pressure"] is False and len(bulk["streams"]) == width)
            for stream in bulk["streams"]:
                for direction in ("up", "down"):
                    require((stream[direction] > 0) == (shape in (direction, "duplex")))
                    if stream[direction] > 0:
                        cuts = stream[direction + "_verified_cutoffs"]
                        require(len(cuts) == ms // 1400 and cuts == sorted(cuts))
                        require(0 <= cuts[-1] == stream[direction + "_verified_in_load"] <= stream[direction])
            on = arm != "stable" and (row["candidate"] == (arm == "forward"))
            data = s["service"]
            require(data["observed"] is on)
            for side in ("client", "server"):
                require(len(data[side]) == (width if on else 0))
                require(all(len(v) == 320 and all(type(x) is int and 0 <= x < 2**64 for x in v)
                            for v in data[side]))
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
    width, route, shape, ms, arm = spec
    mode = "off" if arm == "stable" else arm
    key = "stable" if arm == "stable" else "observed"
    # Reversing two case names also flips candidate slots. Keep all
    # three builds in a Mac cell in the same order, reversing between
    # cells. Reversing the three Linux cases preserves index parity.
    sequence = batch // 3 if platform == "mac" else batch
    order = cases if sequence % 2 == 0 else cases[::-1]
    require(programs() == pins)
    budget = min(48 if platform == "mac" else 95, stop - time.monotonic() - 12)
    if budget < 4 * len(order) * ms / 1000 + 12:
        raise TimeoutError()
    emit("batch", batch=batch, width=width, route=route, shape=shape, ms=ms, arm=arm)
    with tempfile.TemporaryDirectory(dir=root) as scratch:
        exe = str(root / key)
        env = dict(PATH=os.environ["PATH"], HOME=scratch, TMPDIR=scratch, LC_ALL="C",
                   MAVERICK_BASELINE_CLI=exe, MAVERICK_CANDIDATE_CLI=exe, MAVERICK_STARTUP_PAIR="same",
                   MAVERICK_STARTUP_CASES=",".join(order), MAVERICK_STARTUP_BLOCKS="1",
                   MAVERICK_FAIRNESS=f"{width}:{ms}:{shape}:tcp", MAVERICK_STUDY_TURN=mode,
                   MAVERICK_STUDY_ROUTE=route)
        child = subprocess.Popen([root / "driver", "--exact", "bulk::startup_controls",
                                  "--ignored", "--nocapture", "--test-threads=1"],
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, env=env, start_new_session=True)
        try:
            signal.setitimer(signal.ITIMER_REAL, budget)
            collect(child, batch, pins[key], spec, order)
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
    require(completed == (24 if platform == "mac" else 9) and programs() == pins)
    code = 0 if time.monotonic() < stop else 124
except TimeoutError:
    code = 124
except Exception as exc:
    emit("rejected", batch=completed, reason=type(exc).__name__)
finally:
    emit("finish", exit=code, batches=completed, seconds=round(time.monotonic() - start, 3))
sys.exit(code)
PY
