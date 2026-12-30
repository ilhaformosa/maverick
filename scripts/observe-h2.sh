#!/usr/bin/env bash
# Additional serial work after the normal package checks on each native runner.
set -euo pipefail
umask 077
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 1 && "$1" == "${RUNNER_TEMP:?}/h2-service" && -d "$1" && ! -L "$1" &&
   "${MAVERICK_STAGE_H2:-}" == true && -n "${MAVERICK_VALIDATION_DEADLINE:-}" &&
   -z ${MAVERICK_H2_SMOKE+x} && -z ${MAVERICK_H2_PACED_STUDY+x} &&
   -z ${MAVERICK_H2_CLOCK_NS+x} && -z ${TOKIO_WORKER_THREADS+x} ]] || exit 1
for file in driver stable observed SHA256SUMS revision; do
  [[ -f "$1/$file" && ! -L "$1/$file" ]] || exit 1
done
[[ "$(cat "$1/revision")" == "${MAVERICK_EXPECTED_REVISION:?}" ]] || exit 1
case "$(uname -sm)/${MAVERICK_PILOT_TARGET:?}" in
  "Darwin arm64/aarch64-apple-darwin") platform=mac ;;
  "Linux x86_64/x86_64-unknown-linux-gnu") platform=linux ;;
  *) exit 1 ;;
esac
budget=$(validation_seconds_left 1140 55)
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
mac = sys.argv[2] == "mac"
start = time.monotonic()
stop = start + int(sys.argv[3])
stable = ("5ab4c5a518329bbbd078157d8a393a9691dd07b3439cce5b3f6a03b52c58bc8e" if mac else
          "33add6f1f4a3ecc2f151f6fa51b6390a5aadb22eaf409a60ab0772a724ae8c0c")
names = ("driver", "stable", "observed")


def emit(label, **data):
    print("h2bench_" + label, json.dumps(data, separators=(",", ":"), allow_nan=False), flush=True)


def require(condition):
    if not condition:
        raise ValueError("inconsistent H2 evidence")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def programs():
    hashes = {n: digest(root / n) for n in names}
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
    return False


def execute(stage, args, seconds, env=None, parse=None):
    if seconds < 1:
        raise TimeoutError()
    out = subprocess.PIPE if parse else subprocess.DEVNULL
    child = subprocess.Popen(args, env=env, stdin=subprocess.DEVNULL, stdout=out,
                             stderr=subprocess.DEVNULL, start_new_session=True)
    try:
        signal.setitimer(signal.ITIMER_REAL, seconds)
        if parse:
            parse(child.stdout)
        require(child.wait() == 0)
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        if child.stdout:
            child.stdout.close()
        child.poll()
        if not gone(child.pid):
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        child.wait(timeout=4)
        for _ in range(40):
            if gone(child.pid):
                break
            time.sleep(.05)
        clean = gone(child.pid)
        emit("reaped", stage=stage, status=child.returncode, clean=clean)
    require(clean)


def uploads(lines):
    allowed = {"macos", "on", "off", "detail", "plain", "bridge", "reference", stable, pins["observed"]}
    phase = "begin"
    index = 0
    passed = False
    for line in lines:
        if b"test result: ok. 1 passed; 0 failed;" in line:
            passed = True
        hit = re.search(rb"\bh2idle_(begin|window|aborted|complete) (\{.*\})\s*$", line)
        if not hit:
            continue
        label, body = hit[1].decode(), hit[2]
        require(0 < len(body) < 12 * 1024 * 1024)
        require(not re.search(rb'[^a-zA-Z0-9_,.:{}\[\]" +\-]', body))
        for key, colon in re.findall(rb'"([^"]*)"\s*(:?)', body):
            require(re.fullmatch(rb'[A-Za-z0-9_]{1,80}', key) if colon else key.decode() in allowed)
        row = json.loads(body)
        if label == "aborted":
            require(row["index"] == index and type(row["stage"]) is int and 0 <= row["stage"] <= 6)
            emit(label, index=index, stage=row["stage"])
            raise ValueError("upload window aborted")
        require(label == phase)
        if label == "begin":
            require(row == dict(programs=[stable, pins["observed"]], windows=204, smoke=False, repeats=16))
            emit(label, **row)
            phase = "window"
        elif label == "window":
            sample = row["sample"]
            require(row["index"] == index and sample["flows"] == 20 and
                    [len(p["samples"]) for p in sample["phases"]] == [1, 1, 16, 1])
            require(len(sample["server"]) == (20 if row["mode"] == "on" else 0))
            require(len(sample["client"]) == (20 if row["mode"] in ("on", "bridge") else 0))
            require(all(len(block) == 24 for record in sample["client"] for block in record[4]))
            # Keep exact integer clocks and a digest per completed position.
            data = base64.b64encode(zlib.compress(body, 1)).decode()
            emit("window", index=index, encoded=len(data), size=len(body), digest=hashlib.sha256(body).hexdigest())
            for k in range(0, len(data), 10000):
                emit("part", index=index, offset=k, value=data[k:k+10000])
            index += 1
            if index == 204:
                phase = "complete"
        else:
            require(row == {"windows": 204})
            emit(label, **row)
            phase = "done"
    require(phase == "done" and passed)


def pacing(lines):
    # The inner shell retains only checked numeric data and known labels.
    complete = False
    for line in lines:
        if re.fullmatch(rb"h2slow_(?:begin|window|detail|end|aborted) \{[^\r\n]+\}\s*", line):
            require(len(line) < 11000)
            print(line.decode().strip(), flush=True)
            if line.startswith(b"h2slow_end "):
                complete = json.loads(line.split(b" ", 1)[1]) == {"windows": 16}
    require(complete)


signal.signal(signal.SIGALRM, expired)
signal.signal(signal.SIGTERM, expired)
signal.signal(signal.SIGINT, expired)
code = 1
stage = "pin"
try:
    pins = programs()
    emit("programs", **pins)
    with tempfile.TemporaryDirectory(dir=root) as temp:
        driver = Path(temp) / "release-driver"
        reserve = 400 if mac else 780
        stage = "build"
        if stop - time.monotonic() < reserve + 95:
            raise TimeoutError()
        execute(stage, ["bash", "scripts/h2-study-driver.sh", driver], stop - time.monotonic() - reserve)
        release = digest(driver)
        require(release not in pins.values() and programs() == pins)
        emit("ready", release=release, build_seconds=round(time.monotonic() - start, 3))
        env = dict(PATH=os.environ["PATH"], LC_ALL="C", HOME=temp, TMPDIR=temp)
        stage = "uploads" if mac else "pacing"
        seconds = stop - time.monotonic() - 15
        if seconds < reserve - 20:
            raise TimeoutError()
        if mac:
            env.update(MAVERICK_BASELINE_CLI=str(root / "stable"), MAVERICK_CANDIDATE_CLI=str(root / "observed"))
            execute(stage, [driver, "--ignored", "--exact", "bulk::efficiency::h2_idle::ordered_h2_idle",
                            "--test-threads=1", "--nocapture"], min(seconds, 560), env, uploads)
        else:
            execute(stage, ["bash", "scripts/observe-h2-paced.sh", driver, root / "stable"], seconds, env, pacing)
        require(digest(driver) == release and programs() == pins)
    code = 0 if time.monotonic() < stop else 124
except TimeoutError:
    code = 124
except Exception as exc:
    emit("rejected", stage=stage, reason=type(exc).__name__)
finally:
    emit("finish", exit=code, stage=stage, seconds=round(time.monotonic() - start, 3))
sys.exit(code)
PY
