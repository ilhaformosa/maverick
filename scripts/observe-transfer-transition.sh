#!/usr/bin/env bash
# Compare verified releases and two specific, separately verified CI builds.
set -euo pipefail
umask 077
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 1 && "$1" == "${RUNNER_TEMP:?}/transfer-transition" && -d "$1" && ! -L "$1" &&
   "${MAVERICK_STAGE_TRANSITION:-}" == true && -n "${MAVERICK_VALIDATION_DEADLINE:-}" &&
   -z ${TOKIO_WORKER_THREADS+x} && "$(uname -sm)" == 'Darwin arm64' ]] || exit 1
for file in driver previous current candidate interim SHA256SUMS revision; do
  [[ -f "$1/$file" && ! -L "$1/$file" ]] || exit 1
done
[[ "$(cat "$1/revision")" == "${MAVERICK_EXPECTED_REVISION:?}" ]] || exit 1
budget=$(validation_seconds_left 1200 60)
(( budget >= 1060 )) || exit 124
python3 -IB - "$1" "$budget" <<'PY'
import base64
import ctypes as ct
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
import zlib

root = Path(sys.argv[1])
start = time.monotonic()
stop = start + int(sys.argv[2])
expected_hashes = {
    "previous": "05e7f4f02db1ab1f98515b2218cf630cba46bdc068aec39d0b8ae81a932c498a",
    "current": "5ab4c5a518329bbbd078157d8a393a9691dd07b3439cce5b3f6a03b52c58bc8e",
    "candidate": "2d8b42caccee42df9d0fa6e3347fec5c84869fb5177b1ce34e510037eed20232",
    "interim": "731f04eca83c93454d573036afc382ce4f233e9365c6908818328cb82b8d1206",
}
mac = ct.CDLL("/usr/lib/libSystem.B.dylib")
host = mac.mach_host_self()
cores = os.cpu_count()
hz = int(subprocess.check_output(["sysctl", "-n", "hw.tbfrequency"], timeout=4))


def require(test):
    if not test:
        raise ValueError("invalid transfer evidence")


def programs():
    names = ["driver", *expected_hashes]
    hashes = {n: hashlib.sha256((root / n).read_bytes()).hexdigest() for n in names}
    expected = "".join(f"{hashes[n]}  {n}\n" for n in names)
    require((root / "SHA256SUMS").read_text() == expected)
    require(all(hashes[n] == h for n, h in expected_hashes.items()))
    require(len(set(hashes.values())) == 5)
    return hashes


def emit(kind, **fields):
    print("transition_" + kind, json.dumps(fields, separators=(",", ":"), allow_nan=False), flush=True)


def micros():
    return time.monotonic_ns() // 1000


# Aggregate host ticks only. These counters have a different scale from
# the per-task Mach clocks. Keep both read bounds and raw cumulative values.
def ticks():
    count, values = ct.c_uint(4), (ct.c_uint32 * 4)()
    before = micros()
    status = mac.host_statistics(host, 3, values, ct.byref(count))
    after = micros()
    require(status == 0 and count.value == 4)
    return [before, after, *values]


def position(row, samples, epoch, span):
    for tick in samples:
        tick[0] -= epoch
        tick[1] -= epoch
    row["host"] = {"ticks": samples, "span_us": span, "cores": cores, "hz": hz}
    raw = json.dumps(row, separators=(",", ":"), allow_nan=False).encode()
    require(len(raw) <= 512 * 1024)
    data = base64.b64encode(zlib.compress(raw, 1)).decode()
    emit("sample", batch=row["batch"], slot=row["slot"], size=len(raw),
         digest=hashlib.sha256(raw).hexdigest(), encoded=len(data))
    for i in range(0, len(data), 8000):
        emit("part", offset=i, value=data[i:i + 8000])


def plan(batch):
    require(0 <= batch < 50)
    if batch >= 48:
        other = "AB" if batch == 48 else "BA"
        order = ["AA", other, other, "AA", other, "AA", "AA", other]
        return "h3", "h3", "profile", order, ("previous", "current")
    cell, position = divmod(batch, 3)
    group = (position + cell) % 3
    roles = (("current", "candidate"), ("previous", "current"), ("interim", "candidate"))[group]
    routes = (("h3", "h3"), ("auto", "auto"), ("h3", "auto"), ("auto", "h3"))
    route, listener = routes[cell // 2 if cell < 8 else cell % 2]
    shape = ("history", "change")[cell % 2] if cell < 8 else (
        "series", "alone", "history", "change")[(cell - 8) // 2]
    if cell in (12, 13):
        pairs = "AA BA BB AB AB BB BA AA"
    elif (group if cell >= 14 else cell + group) % 2 == 0:
        pairs = "AA BB BB AA AA AA BB BB"
    else:
        pairs = "BB BB AA AA BB AA AA BB"
    return route, listener, shape, pairs.split(), roles


def collect(child, batch):
    slot = 0
    phase = "begin"
    passed = False
    route, listener, shape, pairs, roles = plan(batch)
    halt = threading.Event()
    errors = []
    sampler = None

    def capture():
        try:
            while not halt.wait(.04):
                samples.append(ticks())
        except Exception:
            errors.append(True)

    try:
        for line in child.stdout:
            if b"test result: ok. 1 passed; 0 failed;" in line:
                passed = True
            match = re.search(rb"\btransfer_([a-z]+) (\{.*\})\s*$", line)
            if not match:
                continue
            name, body = match.groups()
            failed = name == b"unfinished" and phase == "sample"
            require((failed or name.decode() == phase) and len(body) < 512 * 1024)
            # Only known markers with numeric fields and diagnostic labels.
            # No paths, addresses, payloads or arbitrary CLI diagnostics.
            require(not re.search(rb'[^a-zA-Z0-9_,.:{}\[\]" +\-]', body))
            require(all(re.fullmatch(rb"[A-Za-z0-9_,-]{0,128}", token)
                        for token in re.findall(rb'"([^"]*)"', body)))
            row = json.loads(body)
            require(row["batch"] == batch)
            if phase == "begin":
                require(row["programs"] == [expected_hashes[n] for n in roles] and row["pairs"] == pairs)
                require(row["route"] == route and row["listener"] == listener and row["shape"] == shape)
                emit("begin", **row)
                phase = "ready"
            elif phase == "complete":
                require(slot == row["positions"] == len(pairs))
                emit("complete", **row)
                phase = "done"
            else:
                require(slot < len(pairs) and row["slot"] == slot and row["pair"] == pairs[slot])
                if phase == "ready":
                    emit("ready", **row)
                    samples = [ticks()]
                    halt.clear()
                    sampler = threading.Thread(target=capture, daemon=True)
                    sampler.start()
                    epoch = micros()
                    child.stdin.write(b"start\n")
                    child.stdin.flush()
                    phase = "started"
                elif phase == "started":
                    span = micros() - epoch
                    phase = "sample"
                else:
                    require(phase == "sample" and row["shape"] == shape)
                    require(row["route"] == route and row["listener"] == listener)
                    halt.set()
                    sampler.join()
                    sampler = None
                    if failed:
                        require(row["reason"] in ("timeout", "io", "check"))
                        require(row["step"] in ("start", "warmup", "cold_upload", "warm_upload",
                                "third_upload", "timed_upload", "timed_duplex", "change",
                                "recovery", "close", "profile"))
                        require(len(row["completed"]) <= 5)
                        emit("unfinished", batch=batch, slot=slot, reason=row["reason"],
                             step=row["step"], count=len(row["completed"]))
                        for index, step in enumerate(row["completed"]):
                            require(len(json.dumps(step)) < 8000)
                            emit("prior", batch=batch, slot=slot, index=index, data=step)
                        phase = "failed"
                        continue
                    require(not errors and row["sample"]["carrier"] == route)
                    if shape != "profile":
                        require(row["sample"]["listener"] == listener and row["sample"]["shape"] == shape)
                    samples.append(ticks())
                    position(row, samples, epoch, span)
                    slot += 1
                    phase = "complete" if slot == len(pairs) else "ready"
    finally:
        halt.set()
        if sampler is not None:
            sampler.join(timeout=1)
    require(phase == "done" and passed)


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


def run(batch):
    left = min(60, stop - time.monotonic() - 12)
    if left < 40:
        raise TimeoutError()
    a, b = plan(batch)[4]
    with tempfile.TemporaryDirectory(dir=root) as scratch:
        env = dict(PATH=os.environ["PATH"], HOME=scratch, TMPDIR=scratch, LC_ALL="C",
                   MAVERICK_BASELINE_CLI=str(root / a),
                   MAVERICK_CANDIDATE_CLI=str(root / b), MAVERICK_TRANSITION_BATCH=str(batch))
        child = subprocess.Popen([root / "driver", "--exact", "bulk::transfer_transitions",
                                  "--ignored", "--nocapture", "--test-threads=1"],
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, env=env, start_new_session=True)
        try:
            signal.setitimer(signal.ITIMER_REAL, left)
            collect(child, batch)
            require(child.wait() == 0)
        except Exception as exc:
            emit("failure", batch=batch, reason=type(exc).__name__)
            raise
        finally:
            signal.setitimer(signal.ITIMER_REAL, 0)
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
            child.stdout.close()
            child.stdin.close()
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
    require(cores and hz > 0)
    emit("programs", **pins)
    for batch in range(50):
        run(batch)
        require(programs() == pins)
        completed += 1
    code = 0 if time.monotonic() < stop else 124
except TimeoutError:
    code = 124
except Exception as exc:
    emit("rejected", batch=completed, reason=type(exc).__name__)
finally:
    emit("finish", exit=code, batches=completed, seconds=round(time.monotonic() - start, 3))
sys.exit(code)
PY
