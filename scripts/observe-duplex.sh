#!/usr/bin/env bash
# Same-repository Mac experiment. The ordinary native checks have already run.
set -euo pipefail
umask 077
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 1 && "$1" == "${RUNNER_TEMP:?}/duplex-check" && -d "$1" && ! -L "$1" &&
   "${MAVERICK_STAGE_DUPLEX:-}" == true && "$(uname -sm)" == 'Darwin arm64' &&
   -n "${MAVERICK_VALIDATION_DEADLINE:-}" && -z ${TOKIO_WORKER_THREADS+x} ]] || exit 1
for file in driver optimized previous current SHA256SUMS revision; do
  [[ -f "$1/$file" && ! -L "$1/$file" ]] || exit 1
done
[[ "$(cat "$1/revision")" == "${MAVERICK_EXPECTED_REVISION:?}" ]] || exit 1
budget=$(validation_seconds_left 720 60)
(( budget >= 240 )) || exit 124
python3 -IB - "$1" "$budget" <<'PY'
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import select
import signal
import subprocess
import sys
import tempfile
import time
import zlib

root = Path(sys.argv[1])
clock = time.monotonic
started = clock()
limit = started + int(sys.argv[2])
expected = {
    "current": "5ab4c5a518329bbbd078157d8a393a9691dd07b3439cce5b3f6a03b52c58bc8e",
    "previous": "05e7f4f02db1ab1f98515b2218cf630cba46bdc068aec39d0b8ae81a932c498a",
}
cases = ["fair-forward", "fair-scheduled"]
# Probe, streams, route, shape, numbered UDP, measurement driver, shipped pair.
def cell(probe="single", width=32, route="h3", shape="duplex", udp=False,
         driver="driver", pair="current"):
    return probe, width, route, shape, udp, driver, pair


plan = {
    "joint": cell("joint", route="auto", udp=True),
    "fixed": cell("fixed"),
    "01": cell(width=16),
    "02": cell(shape="up"),
    "03": cell("split"),
    "04": cell(),
    "05": cell("half"),
    "06": cell(udp=True),
    "07": cell(route="auto"),
    "08": cell(route="auto", udp=True),
    "09": cell(width=16, route="auto", udp=True),
    "10": cell(driver="optimized"),
    "11": cell(route="auto", udp=True, driver="optimized"),
    "12": cell(pair="previous"),
    "13": cell(route="auto", udp=True, pair="previous"),
}


def require(ok):
    if not ok:
        raise ValueError("inconsistent duplex evidence")


def pins():
    value = {k: hashlib.sha256((root / k).read_bytes()).hexdigest()
             for k in ("driver", "optimized", "current", "previous")}
    require((root / "SHA256SUMS").read_text() == "".join(f"{v}  {k}\n" for k, v in value.items()))
    require(len(set(value.values())) == 4 and all(value[k] == v for k, v in expected.items()))
    return value


def emit(event, **fields):
    print("duplex_" + event, json.dumps(dict(at=round(clock() - started, 6), **fields),
                                         separators=(",", ":"), allow_nan=False), flush=True)


def gone(group):
    try:
        os.killpg(group, 0)
    except ProcessLookupError:
        return True
    except PermissionError:
        return False
    return False


def member(pid, group):
    if not pid:
        return False
    try:
        return os.getpgid(pid) == group
    except ProcessLookupError:
        return False


def numeric(x):
    if isinstance(x, list):
        return all(numeric(v) for v in x)
    if isinstance(x, dict):
        return all(re.fullmatch("[a-z_0-9]{1,80}", k) and numeric(v) for k, v in x.items())
    return x is None or type(x) in (int, bool)


def window(row, mode, order):
    probe, width, route, shape, udp, _, _ = plan[mode]
    turn, position = divmod(order, 4)
    index = position // 2 if not turn else 1 - position // 2
    require(row["case"] == cases[index] and row["order"] == order and row["block"] == 0 and
            row["slot"] == turn * 2 + position % 2 and
            row["candidate"] is bool((index + turn + position) % 2))
    s = row["sample"]
    require(s["route"] == route and s["listener"] == ("dual" if route == "auto" else "h3") and
            s["pool"]["connections_created"] == 1 and s["short"]["failed"] == 0 and
            s["short"]["completed"] == len(s["short"]["events_us"]) == 32 and
            s["associations"] == int(udp) and s["duplex_probe"]["bytes_each_way"] == 4194304)
    b = s["bulk"]
    require(b["load_us"] == 1400000 and b["udp_pressure"] is udp and
            sorted(v["id"] for v in b["streams"]) == list(range(width)))
    for flow in b["streams"]:
        require(all(flow[k] > 0 for k in ("app_send_buffer_bytes", "target_send_buffer_bytes")))
        if probe == "split":
            require((flow["up"] > 0) != (flow["down"] > 0))
        else:
            require(flow["up"] > 0 and (flow["down"] > 0) == (shape == "duplex"))
    if probe == "split":
        require(sum(v["up"] > 0 for v in b["streams"]) == 16)
    if udp:
        require(len(s["samples"]) == 16 and s["delivery"]["counts"]["sent"] == 16000)
    return (s["tcp_in_window"], s["comparable"])


def lines(child, until, expired):
    # No blocking readline. A child can exit mid-line or stop flushing entirely.
    buf = b""
    while True:
        left = until() - clock()
        if left <= 0 or not select.select([child.stdout], [], [], left)[0]:
            expired()
            continue
        block = os.read(child.stdout.fileno(), 65536)
        if not block:
            require(not buf)
            return
        buf += block
        require(len(buf) <= 2 * 1024 * 1024)
        while b"\n" in buf:
            line, buf = buf.split(b"\n", 1)
            yield line


def run(batch, mode, programs):
    probe, width, route, shape, udp, driver, pair = plan[mode]
    count = 8 if mode in ("fixed", "joint") else 1
    names = ",".join(cases if count == 8 else cases[:1])
    cap = {"joint": 44, "fixed": 48}.get(mode, 28)
    require(pins() == programs and limit - clock() > cap + 12)
    emit("batch", batch=batch, mode=mode, width=width, route=route, shape=shape, udp=udp,
         driver=driver, pair=pair, count=count, cap=cap)
    first = None
    fatal = False
    outer = clock() + cap
    active = None
    pids = []
    timed_out = False
    opened = returned = closed = samples = 0
    final = None
    total = comparable = before = after = 0
    begun = complete = passed = False
    result = []

    def fail(reason):
        nonlocal first
        if first is None:
            first = reason
            emit("first", batch=batch, order=total, reason=reason)

    def until():
        return min(outer, active + 20) if active is not None and not timed_out else outer

    def expired():
        nonlocal timed_out
        if clock() >= outer or active is None or timed_out:
            raise TimeoutError()
        # Never admit a late window. Leave the remainder of the original
        # batch deadline for the internal timer and teardown observations.
        timed_out = True
        fail("window-timeout")
        emit("window_timeout", batch=batch, order=total,
             live=[member(pid, child.pid) for pid in pids], driver=child.poll() is None)

    with tempfile.TemporaryDirectory(dir=root) as temp:
        exe = str(root / pair)
        env = dict(PATH=os.environ["PATH"], HOME=temp, TMPDIR=temp, LC_ALL="C",
                   MAVERICK_BASELINE_CLI=exe, MAVERICK_CANDIDATE_CLI=exe,
                   MAVERICK_STARTUP_CASES=names, MAVERICK_STARTUP_BLOCKS="1",
                   MAVERICK_STARTUP_PAIR="same", MAVERICK_PRESSURE_PROBE=probe,
                   MAVERICK_PRESSURE_ROUTE=route,
                   MAVERICK_FAIRNESS=f"{width}:1400:{shape}:" + ("udp" if udp else "tcp"))
        child = subprocess.Popen([root / driver, "--exact", "bulk::startup_controls",
                                  "--ignored", "--nocapture", "--test-threads=1"],
                                 env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, start_new_session=True)
        try:
            for line in lines(child, until, expired):
                if clock() >= until():
                    expired()
                if b"test result: ok. 1 passed; 0 failed;" in line:
                    passed = True
                match = re.search(rb"\b(pressure_event|short_failure|startup_(?:begin|before|after|window|failure|failure_end|aborted|complete)) (.+)$", line)
                if not match:
                    continue
                tag, body = match.groups()
                label = tag.decode("ascii").removeprefix("startup_")
                row = json.loads(body)
                require(not complete)
                if label == "begin":
                    require(not begun and row["baseline"] == row["candidate"] == programs[pair] and
                            row["comparison"] == "same" and row["workers"] == 4 and
                            row["cases"] == names and row["blocks"] == 1 and row["windows"] == count)
                    begun = True
                    emit("begin", batch=batch, debug=row["debug_assertions"])
                    continue
                require(begun)
                if label == "short_failure":
                    require(row.pop("kind") == "echo" and numeric(row) and
                            set(row) == {"id", "failed", "completed", "unobserved"} and
                            all(type(v) is int and 0 <= v <= 32 for v in row.values()) and
                            row["id"] > 0 and row["failed"] == 1 and
                            row["completed"] + 1 + row["unobserved"] == 32)
                    fail("short")
                    emit("short", batch=batch, order=total, data=row)
                    continue
                if label == "pressure_event":
                    require(numeric(row) and row["order"] == total and total < count)
                    kind = row["kind"]
                    if kind == 0:
                        require(active is None and first is None)
                        require(row.pop("driver") == child.pid and row["auto"] is (route == "auto") and
                                row["joint"] is (probe == "joint") and row["split"] is (probe == "split") and
                                row["half"] is (probe == "half") and opened == closed == total)
                        opened += 1
                        samples = 0
                        final = None
                        pids = []
                        active = clock()
                    elif kind == 1:
                        samples += 1
                        final = row
                        ids = row.pop("ids")
                        require(len(ids) == 3 and ids[0] == child.pid)
                        row["alive"] = [member(pid, child.pid) if pid else None for pid in ids]
                        if row["phase"] and not pids:
                            require(row["phase"] == 1 and len(set(ids)) == 3 and all(row["alive"]))
                            pids = ids[1:]
                            emit("owned", batch=batch, order=total)
                        if pids:
                            require(ids[1:] == pids)
                    elif kind in (2, 3):
                        if kind == 2:
                            require(returned == closed == total)
                            returned += 1
                        else:
                            require(returned == total + 1 or row["outcome"] == 4)
                            closed += 1
                        if row["us"] >= 20_000_000:
                            fail("window-timeout")
                        if row["outcome"] != 1:
                            fail("internal-" + str(row["outcome"]))
                    else:
                        require(kind == 4)
                    require(active is not None)
                    emit("progress", batch=batch, data=row)
                    if kind == 3:
                        active = None
                    continue
                if label in ("failure", "failure_end", "aborted"):
                    require(row["order"] == total)
                    fail(label)
                    sample = row.get("sample") or {}
                    flags = sample.get("complete", {})
                    fields = ("target", "sent_in_window", "at_target", "target_sent",
                              "in_load", "in_tail", "expired_target", "expired_echo", "expired_reply",
                              "before_retained", "retained_sent_us", "expired_target_us",
                              "expired_echo_us", "expired_reply_us")
                    matrix = []
                    for item in sample.get("targets", [])[:16]:
                        target = {k: item[k] for k in fields if type(item.get(k)) is int}
                        verdict = item.get("retained")
                        if verdict in ("expired", "missing_send", "missing_target",
                                       "missing_reply", "early", "verified"):
                            target["retained"] = verdict
                        matrix.append(target)
                    require(numeric(flags))
                    emit("error", batch=batch, order=total, stage=label, flags=flags, targets=matrix)
                    continue
                require(first is None)
                if label in ("before", "after"):
                    free = row["memory"]
                    require(row["os"] == "macos" and type(row["available_parallelism"]) is int and
                            type(row["load_average_1m"]) in (int, float) and numeric(free))
                    emit("host", batch=batch, phase=label, cores=row["available_parallelism"],
                         load=row["load_average_1m"], memory=free)
                if label == "before":
                    require(before == after and total == before * 2)
                    before += 1
                elif label == "after":
                    require(after + 1 == before and total == min(count, before * 2))
                    after += 1
                elif label == "window":
                    require(active is None and before == after + 1 and total < count and samples > 0 and
                            opened == returned == closed == total + 1)
                    require(final["phase"] == 12 and final["warm"] == 49 and final["opened"] == width and
                            final["ticks"] == 14 and final["marker"] == 6 and final["branches"] == [1] * 7 and
                            all(n[0] == 32 for n in final["short"]) and not final["deadline"])
                    require([v[0] for v in final["bulk"]] ==
                            [sum(f[k] for f in row["sample"]["bulk"]["streams"])
                             for k in ("up", "up", "down", "down")])
                    if udp:
                        counts = row["sample"]["delivery"]["counts"]
                        require([v[0] for v in final["udp"]] ==
                                [counts[k] for k in ("sent", "at_target", "target_sent", "at_app")])
                    # The startup test emits a fixed schema with synthetic numeric evidence.
                    require(not re.search(rb'[^a-zA-Z0-9_,.:{}\[\]" +\-]', body))
                    require(all(re.fullmatch(rb"[A-Za-z0-9_,-]{0,128}", token)
                                for token in re.findall(rb'"([^"]*)"', body)))
                    result.append(window(row, mode, total))
                    comparable += int(result[-1][1])
                    packed = base64.b64encode(zlib.compress(body, 1)).decode("ascii")
                    emit("window", batch=batch, order=total, digest=hashlib.sha256(body).hexdigest(),
                         size=len(body), encoded=len(packed))
                    for off in range(0, len(packed), 12000):
                        emit("part", batch=batch, order=total, offset=off, data=packed[off:off+12000])
                    total += 1
                else:
                    require(label == "complete" and total == count and before == after and
                            row == {"windows": count, "comparable": comparable})
                    complete = True
            status = child.wait(timeout=max(0, outer - clock()))
            if status != 0:
                fail("signal" if status < 0 else "exit")
            if not (passed and complete):
                fail("incomplete")
        except (TimeoutError, subprocess.TimeoutExpired):
            fail("deadline")
            emit("deadline", batch=batch, order=total, window=active is not None,
                 live=[member(pid, child.pid) for pid in pids], driver=child.poll() is None)
        except Exception as error:
            fatal = True
            fail(type(error).__name__)
            emit("invalid", batch=batch, order=total, cause=type(error).__name__)
        finally:
            # Preserve the original failure. Stop known children first so the
            # driver can reap them. Never signal an unowned PID or a shared group.
            terminated = 0
            forced = overdue = False
            if child.poll() is None:
                for pid in pids:
                    if member(pid, child.pid):
                        try:
                            os.kill(pid, signal.SIGTERM)
                            terminated += 1
                        except ProcessLookupError:
                            pass
                try:
                    child.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    overdue = True
                    fail("driver-running")
            if not gone(child.pid):
                fail("group-running")
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                    forced = True
                except ProcessLookupError:
                    pass
            child.wait(timeout=4)
            child.stdout.close()
            for _ in range(40):
                if gone(child.pid):
                    break
                time.sleep(.05)
            clean = gone(child.pid)
            emit("reaped", batch=batch, status=child.returncode, clean=clean,
                 windows=total, first=first, terminated=terminated, forced=forced, overdue=overdue)
            require(clean and not fatal and len(pids) == 2)
    require(pins() == programs)
    if first and first not in ("failure", "deadline", "window-timeout", "internal-3"):
        raise ValueError("stop on an unexpected failure")
    return first, result


def interrupted(*_):
    raise InterruptedError()


def main():
    signal.signal(signal.SIGTERM, interrupted)
    signal.signal(signal.SIGINT, interrupted)
    programs = pins()
    emit("programs", **programs)
    # Independent positions. A failed batch never resumes. Only contrast a
    # completed control with a stall after successful process group recovery.
    forward = ["01", "09", "02", "03", "fixed", "joint",
               "04", "05", "06", "07", "08", "10", "11", "12", "13"]
    evidence = {}
    rejected = 0
    for i, key in enumerate(forward):
        failure, _ = run(i, key, programs)
        rejected += int(failure is not None)
        if key in ("01", "09", "02", "03"):
            require(failure is None)
        evidence[key] = failure is None
    # A reversal is useful only for one-factor differences in completion.
    contrasts = [("04", v) for v in ("01", "02", "03", "05", "06", "07", "10", "12")]
    contrasts += [("08", v) for v in ("06", "07", "09", "11", "13")]
    reverse = {v for a, b in contrasts if evidence[a] != evidence[b] for v in (a, b)}
    ordered = [k for k in reversed(forward) if k in reverse]
    for index, key in enumerate(ordered, len(forward)):
        failure, _ = run(index, key, programs)
        rejected += int(failure is not None)
    require(pins() == programs and clock() < limit)
    emit("summary", forward=len(forward), reverse=len(ordered), rejected=rejected)
    return int(rejected != 0)


if __name__ == "__main__":
    try:
        code = main()
    except Exception as error:
        emit("stop", cause=type(error).__name__)
        code = 1
    emit("finish", code=code)
    sys.exit(code)
PY
