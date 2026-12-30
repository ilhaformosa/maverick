#!/usr/bin/env bash
# Compare account delivery and peer latency on one native job, after the install checks.
set -euo pipefail
umask 077
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 1 && "$1" == "${RUNNER_TEMP:?}/account-service" && -d "$1" && ! -L "$1" &&
   "${MAVERICK_STAGE_ACCOUNTS:-}" == true && -n "${MAVERICK_VALIDATION_DEADLINE:-}" &&
   -z ${TOKIO_WORKER_THREADS+x} &&
   -z ${MAVERICK_WAIT_STUDY+x} && -z ${MAVERICK_ACCOUNT_STUDY+x} && "$(uname -sm)" == "Linux x86_64" ]] || exit 1
for file in driver stable candidate SHA256SUMS revision; do
  [[ -f "$1/$file" && ! -L "$1/$file" ]] || exit 1
done
[[ "$(cat "$1/revision")" == "${MAVERICK_EXPECTED_REVISION:?}" ]] || exit 1
budget=$(validation_seconds_left 840 60)
(( budget >= 700 )) || exit 124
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
stable = "33add6f1f4a3ecc2f151f6fa51b6390a5aadb22eaf409a60ab0772a724ae8c0c"
names = ("driver", "stable", "candidate")


def emit(label, **data):
    print("account_" + label, json.dumps(data, separators=(",", ":"), allow_nan=False), flush=True)


def require(condition):
    if not condition:
        raise ValueError("invalid account observation")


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


def collect(child, pins):
    phase = "begin"
    index = 0
    passed = False
    allowed = {"control", "trial", "mixed", "shared", "fast", "up", "down",
               "duplex", "h3", "linux", pins["stable"], pins["candidate"]}
    for line in child.stdout:
        if b"test result: ok. 1 passed; 0 failed;" in line:
            passed = True
        hit = re.search(rb"\baccounts_(begin|window|aborted|complete) (.*)$", line)
        if not hit:
            continue
        kind, body = hit[1].decode(), hit[2]
        require(0 < len(body) < 8 * 1024 * 1024)
        # Exclude raw logs, addresses, paths, payloads and unfamiliar string values.
        require(not re.search(rb'[^a-zA-Z0-9_,.:{}\[\]" +\-]', body))
        for token, colon in re.findall(rb'"([^"]*)"\s*(:?)', body):
            require(re.fullmatch(rb'[A-Za-z0-9_]{1,80}', token) if colon else token.decode() in allowed)
        row = json.loads(body)
        if kind == "aborted":
            require(set(row) == {"index", "stage"} and row["index"] == index and
                    type(row["stage"]) is int and 0 <= row["stage"] <= 4)
            emit(kind, **row)
            raise ValueError("account window aborted")
        require(kind == phase)
        if kind == "begin":
            require(row["stable"] == stable and row["candidate"] == pins["candidate"] and
                    row["mode"] == "linux" and row["workers"] == 4 and row["windows"] == 192)
            emit(kind, **row)
            phase = "window"
        elif kind == "complete":
            require(row == {"windows": 192})
            emit(kind, **row)
            phase = "done"
        else:
            require(row["index"] == index and row["group"] == index // 4 and
                    len(row["load"]) == len(row["reports"]["clients"]) == 4)
            require(row["mode"] in ("control", "trial") and row["slot"] == index % 4)
            require(type(row["helper_seen"]) is int and row["helper_seen"] in (0, 1))
            if row["mode"] == "control" or row["shape"] == "up":
                require(row["helper_seen"] == 0)
            require(type(row["probe"]) is bool and len(row["probes"]) == (4 if row["probe"] else 0))
            require(all(p["id"] == i and len(p["rows"]) == 16 and
                        all(len(v) == 9 for v in p["rows"]) for i, p in enumerate(row["probes"])))
            require(len(row["recovery"]) == 4 and all(len(r) == 2 for r in row["recovery"]))
            packed = base64.b64encode(zlib.compress(body, 1)).decode()
            emit("window", index=index, size=len(body), encoded=len(packed),
                 digest=hashlib.sha256(body).hexdigest())
            for k in range(0, len(packed), 10000):
                emit("part", index=index, offset=k, value=packed[k:k+10000])
            index += 1
            if index == 192:
                phase = "complete"
    require(phase == "done" and passed)


def run(pins):
    with tempfile.TemporaryDirectory(dir=root) as scratch:
        env = dict(PATH=os.environ["PATH"], HOME=scratch, TMPDIR=scratch, LC_ALL="C",
                   MAVERICK_BASELINE_CLI=str(root / "stable"), MAVERICK_CANDIDATE_CLI=str(root / "candidate"),
                   MAVERICK_ACCOUNT_STUDY="linux")
        child = subprocess.Popen([root / "driver", "--exact", "accounts::account_delivery",
                                  "--ignored", "--nocapture", "--test-threads=1"],
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, env=env, start_new_session=True)
        try:
            signal.setitimer(signal.ITIMER_REAL, max(.1, stop - time.monotonic() - 12))
            collect(child, pins)
            require(child.wait() == 0)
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
            emit("reaped", status=child.returncode, clean=clean)
        require(clean)


signal.signal(signal.SIGALRM, expired)
signal.signal(signal.SIGTERM, expired)
signal.signal(signal.SIGINT, expired)
code = 1
try:
    pins = programs()
    emit("programs", **pins)
    run(pins)
    require(programs() == pins)
    code = 0 if time.monotonic() < stop else 124
except TimeoutError:
    code = 124
except Exception as exc:
    emit("rejected", reason=type(exc).__name__)
finally:
    emit("finish", exit=code, seconds=round(time.monotonic() - start, 3))
sys.exit(code)
PY
