#!/usr/bin/env bash
# Same-repository Linux study. Check the selected job and remaining time
# before starting the previously verified test driver.
set -euo pipefail
umask 077
[[ $# == 0 && "${MAVERICK_STAGE_RECEIVE:-}" == true &&
   "${RUNNER_ENVIRONMENT:-}" == github-hosted && "${GITHUB_EVENT_NAME:-}" == pull_request &&
   "${GITHUB_HEAD_REF:-}" == phase16/receive-mix && "${GITHUB_BASE_REF:-}" == main &&
   "${GITHUB_REPOSITORY:-}" == ilhaformosa/maverick && -n "${MAVERICK_VALIDATION_DEADLINE:-}" ]] || exit 1
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
budget=$(validation_seconds_left 330 40)
(( budget >= 210 )) || exit 124
python3 -IB - "$budget" <<'PY'
"""Run the extra Linux application controls after the ordinary native checks."""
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


STABLE = "33add6f1f4a3ecc2f151f6fa51b6390a5aadb22eaf409a60ab0772a724ae8c0c"
GROUPS = ("fixed-small", "forward-large", "reverse-small",
          "reverse-large", "forward-small", "fixed-large")
CASES = "buffer-one,buffer-many"


def require(ok):
    if not ok:
        raise ValueError("invalid receive comparison")


def emit(tag, **record):
    print("mix_" + tag, json.dumps(record, separators=(",", ":"), allow_nan=False), flush=True)


def programs(root):
    require(root.is_dir() and not root.is_symlink())
    for name in ("driver", "stable", "revision", "SHA256SUMS"):
        require((root / name).is_file() and not (root / name).is_symlink())
    require((root / "revision").read_text().strip() == os.environ["MAVERICK_EXPECTED_REVISION"])
    names = ("driver", "stable")
    hashes = {k: hashlib.sha256((root / k).read_bytes()).hexdigest() for k in names}
    require((root / "SHA256SUMS").read_text() == "".join(f"{hashes[k]}  {k}\n" for k in names))
    require(hashes["stable"] == STABLE and hashes["driver"] != STABLE)
    return hashes


def capture(lines, batch, setting):
    mix, outer = setting.split("-")
    count, passed, step = 0, False, "begin"
    for line in lines:
        if b"test result: ok. 1 passed; 0 failed;" in line:
            passed = True
        hit = re.search(rb"\b(startup_begin|startup_before|buffer_window|startup_after|"
                        rb"startup_complete|startup_failure|startup_failure_end|startup_aborted|receive_capacity) (.*)$", line)
        if not hit:
            continue
        tag, body = hit[1].decode().removeprefix("startup_"), hit[2]
        require(0 < len(body) < 2 * 1024 * 1024)
        row = json.loads(body)
        if tag == "receive_capacity":
            emit("capacity", batch=batch, order=count, actual=int(row["actual"]), requested=int(row["requested"]))
            step = "failed"
            continue
        if tag in ("failure", "failure_end", "aborted"):
            require(row["order"] == count)
            outcome = (row.get("sample") or {}).get("complete", {})
            checks = {k: outcome[k] for k in ("markers", "bulk", "short", "retained_tcp", "fresh",
                      "pauses", "admission", "transfer") if type(outcome.get(k)) is bool}
            emit("failure", batch=batch, order=count, kind=tag, checks=checks)
            step = "failed"
            continue
        require(tag == step)
        # The native summaries contain only aggregate host readings, identifiers
        # for the synthetic schedule and fixed counter names. Keep CLI output private.
        require(not re.search(rb'[^a-zA-Z0-9_,.:{}\[\]" +\-]', body))
        require(all(re.fullmatch(rb"[A-Za-z0-9_,-]{0,128}", token)
                    for token in re.findall(rb'"([^"]*)"', body)))
        if tag == "begin":
            require(row == dict(baseline=STABLE, candidate=STABLE, comparison="same",
                                debug_assertions=True, windows=8, blocks=1, cases=CASES, workers=4))
            step = "before"
        elif tag == "before":
            step = "buffer_window"
        elif tag == "buffer_window":
            require(count < 8 and row["order"] == count and row["block"] == 0)
            single = count in (0, 1, 6, 7)
            large = (count in (1, 2, 5, 6)) != (outer == "large")
            require(row["case"] == ("buffer-one" if single else "buffer-many"))
            require(row["slot"] == (0, 1, 0, 1, 2, 3, 2, 3)[count] and row["candidate"] is large)
            s = row["sample"]
            require(s["app_buffer_goal"] == (1048576 if large else 212992))
            require(s["associations"] == (1 if single else 16))
            require(s["app_buffers"] == [s["app_buffer_goal"]] * s["associations"])
            require(len(s["samples"]) == 16 and all(x["receive_mix"]["order"] == mix.title() for x in s["samples"]))
            # Save the final observation before applying comparison requirements.
            packed = base64.b64encode(zlib.compress(body, 1)).decode()
            emit("window", batch=batch, order=count, size=len(body), digest=hashlib.sha256(body).hexdigest(),
                 encoded=len(packed))
            for pos in range(0, len(packed), 10000):
                emit("part", batch=batch, order=count, offset=pos, value=packed[pos:pos+10000])
            require(s["route"] == "auto" and s["listener"] == "dual" and s["opening"] == "Cold")
            require(s["comparable"] is True and s["retained_progress"]["completed_in_load"] is True)
            require(s["short"]["in_window"] == s["short"]["completed"] == 32 and not s["short"]["failed"])
            require(s["bulk"]["load_us"] == 1400000 and len(s["bulk"]["streams"]) == 16)
            require(s["excluded_udp_exchanges"] == 17 and s["fresh"]["result"]["udp_replies"] == 1)
            counts = s["delivery"]["counts"]
            require(counts["sent"] == counts["local_delivered"] == 16000 and s["delivery"]["ordered"] is True)
            if counts["at_app"] < 16000:
                require(single and not large)
                drops = {x["udp"]["endpoint_socket_drops"]["app"] for x in s["samples"] if x["udp"]["unanswered"]}
                require(drops == {16000 - counts["at_app"]})
            count += 1
            step = "buffer_window" if count % 2 else "after"
            continue
        elif tag == "after":
            step = "complete" if count == 8 else "before"
        else:
            require(row == {"windows": 8, "comparable": 8})
            step = "done"
        emit(tag, batch=batch, data=row)
    require(step == "done" and passed)


def gone(pid):
    try:
        os.killpg(pid, 0)
    except ProcessLookupError:
        return True
    return False


def expired(*_):
    raise TimeoutError


def run(root, deadline, batch, setting):
    budget = min(75, deadline - time.monotonic() - 10)
    if budget < 25:
        raise TimeoutError
    emit("batch", batch=batch, setting=setting)
    with tempfile.TemporaryDirectory(dir=root) as scratch:
        exe = str(root / "stable")
        env = dict(PATH=os.environ["PATH"], HOME=scratch, TMPDIR=scratch, LC_ALL="C",
                   MAVERICK_BASELINE_CLI=exe, MAVERICK_CANDIDATE_CLI=exe, MAVERICK_STARTUP_PAIR="same",
                   MAVERICK_STARTUP_CASES=CASES, MAVERICK_STARTUP_BLOCKS="1", MAVERICK_RECEIVE_MIX=setting)
        child = subprocess.Popen([root / "driver", "--exact", "bulk::startup_controls",
                                  "--ignored", "--nocapture", "--test-threads=1"],
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, env=env, start_new_session=True)
        try:
            signal.setitimer(signal.ITIMER_REAL, budget)
            capture(child.stdout, batch, setting)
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
            child.wait(timeout=4)
            for _ in range(40):
                if gone(child.pid):
                    break
                time.sleep(.05)
            clean = gone(child.pid)
            emit("reaped", batch=batch, clean=clean, status=child.returncode)
            require(clean)


def main():
    start = time.monotonic()
    done, code = 0, 1
    for signum in (signal.SIGALRM, signal.SIGTERM, signal.SIGINT):
        signal.signal(signum, expired)
    try:
        require(os.environ["MAVERICK_STAGE_RECEIVE"] == "true" and os.environ["GITHUB_JOB"] == "linux-gate")
        require(os.environ["GITHUB_HEAD_REF"] == "phase16/receive-mix" and sys.platform == "linux")
        budget = int(sys.argv[1])
        require(210 <= budget <= 330)
        root = Path(os.environ["RUNNER_TEMP"]) / "receive-mix"
        pins = programs(root)
        emit("programs", budget=budget, **pins)
        for batch, setting in enumerate(GROUPS):
            run(root, start + budget, batch, setting)
            require(programs(root) == pins)
            done += 1
        code = 0 if time.monotonic() < start + budget else 124
    except Exception as exc:
        code = 124 if isinstance(exc, TimeoutError) else 1
        emit("stopped", batch=done, reason=type(exc).__name__)
    emit("finish", completed=done, status=code, elapsed_ms=int((time.monotonic() - start) * 1000))
    return code


if __name__ == "__main__":
    raise SystemExit(main())
PY
