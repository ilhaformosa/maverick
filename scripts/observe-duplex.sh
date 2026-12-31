#!/usr/bin/env bash
# Same-repository Mac experiment. The ordinary native checks have already run.
set -euo pipefail
umask 077
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 1 && "$1" == "${RUNNER_TEMP:?}/duplex-check" && -d "$1" && ! -L "$1" &&
   "${MAVERICK_STAGE_DUPLEX:-}" == true && "${RUNNER_ENVIRONMENT:-}" == github-hosted &&
   "${GITHUB_EVENT_NAME:-}" == pull_request && "${GITHUB_HEAD_REF:-}" == phase16/duplex && "$(uname -sm)" == 'Darwin arm64' &&
   -n "${MAVERICK_VALIDATION_DEADLINE:-}" && -z ${TOKIO_WORKER_THREADS+x} ]] || exit 1
for file in driver current proposed SHA256SUMS revision; do
  [[ -f "$1/$file" && ! -L "$1/$file" ]] || exit 1
done
[[ "$(cat "$1/revision")" == "${MAVERICK_EXPECTED_REVISION:?}" ]] || exit 1
budget=$(validation_seconds_left 720 60)
(( budget >= 240 )) || exit 124
python3 -IB - "$1" "$budget" <<'PY'
import base64
import contextlib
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
    "proposed": "2d8b42caccee42df9d0fa6e3347fec5c84869fb5177b1ce34e510037eed20232",
}
cases = ["fair-forward", "fair-scheduled"]


def cell(probe="single", width=32, route="h3", shape="duplex", udp=False,
         detail=True, pair="current"):
    return probe, width, route, shape, udp, detail, pair


plan = {
    "basic": cell(width=16, detail=False),
    "observed": cell(width=16),
    "combined": cell(width=16, route="auto", udp=True),
    "upload": cell(shape="up"),
    "split": cell("split"),
    "held": cell("held"),
    "first32": cell("first32"),
    "first64": cell("first64"),
    "half": cell("half"),
    "fixed": cell("fixed"),
    "next-fixed": cell("fixed", pair="proposed"),
    "automatic": cell(route="auto"),
    "datagrams": cell(udp=True),
    "joint": cell("joint", route="auto", udp=True),
    "next-joint": cell("joint", route="auto", udp=True, pair="proposed"),
}


def require(ok):
    if not ok:
        raise ValueError("inconsistent duplex evidence")


def pins():
    value = {k: hashlib.sha256((root / k).read_bytes()).hexdigest()
             for k in ("driver", "current", "proposed")}
    require((root / "SHA256SUMS").read_text() == "".join(f"{v}  {k}\n" for k, v in value.items()))
    require(len(set(value.values())) == 3 and all(value[k] == v for k, v in expected.items()))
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


# Both counters can be absent. Preserve omissions as unknown. In
# particular a first positive value deserves attention, not a zero delta.
def parse_memory(data):
    groups = [[int(k), int(n), int(total)] for n, total, k in
              re.findall(r"^(\d+)/(\d+) mbuf (\d+)KB clusters in use\s*$", data, re.M)]
    if (not groups or len({k for k, _, _ in groups}) != len(groups) or
            not all(0 <= n <= t for _, n, t in groups) or
            not re.search(r"^\d+/\d+ mbufs in use:", data, re.M) or
            not re.search(r"^\d+ KB allocated to network ", data, re.M)):
        return None
    fields = {"clusters": groups}
    for name in ("denied", "delayed"):
        key = " for memory " + name
        lines = [s for s in data.splitlines() if key in s]
        value = re.fullmatch(r"(\d+) requests?" + key, lines[0].strip()) if len(lines) == 1 else None
        if lines and not value:
            return None
        fields[name] = int(value[1]) if value else None
    return fields


def memory(batch, order, point, previous):
    mark = clock()
    try:
        seen = subprocess.run(["/usr/sbin/netstat", "-m"], check=True, timeout=.5,
                              stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                              env={"LC_ALL": "C"}, text=True)
        value = parse_memory(seen.stdout)
        if value is not None:
            udp = subprocess.run(["/usr/sbin/netstat", "-s", "-p", "udp"], check=True, timeout=.5,
                                 stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                 env={"LC_ALL": "C"}, text=True)
            full = re.findall(r"^\s*(\d+) dropped due to full socket buffers?\s*$", udp.stdout, re.M)
            value["full"] = int(full[0]) if len(full) == 1 else None
    except (OSError, UnicodeError, subprocess.SubprocessError):
        value = None
    emit("memory", batch=batch, order=order, point=point, sample=value,
         elapsed_us=round((clock() - mark) * 1e6))
    # Aggregate pressure is a safety stop, not attribution to the CLI.
    if value is None or any(total and 100*n >= 95*total for _, n, total in value["clusters"]):
        raise ValueError("network memory unavailable or under pressure")
    if previous is not None:
        for name in ("denied", "delayed"):
            if value[name] != previous[name]:
                raise ValueError("network memory counter changed")
        if (previous["full"] is not None and
                (value["full"] is None or value["full"] < previous["full"])):
            raise ValueError("UDP counter reset or unavailable")
    return value


def snapshot_wait(batch, order, pid, group, role):
    # Only after the transfer has stopped making progress. Use the two
    # registered child processes, without elevation or raw stack output.
    if not member(pid, group):
        return
    mark = clock()
    counts = None
    try:
        output = subprocess.run(["/usr/bin/sample", str(pid), "1", "50", "-file", "/dev/stdout"],
                                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                stderr=subprocess.DEVNULL, timeout=2.5, check=True).stdout
        if member(pid, group) and b"Call graph:" in output:
            graph = output.split(b"Call graph:", 1)[1].split(b"Total number in stack", 1)[0]
            counts = [len(re.findall(rb"\b" + name + rb"\b", graph))
                      for name in (b"sendmsg_x", b"sendmsg", b"sendto", b"recvmsg_x",
                                   b"kevent", b"kevent64", b"poll", b"__psynch_cvwait")]
    except (OSError, subprocess.SubprocessError):
        pass
    emit("sample", batch=batch, order=order, role=role, hits=counts,
         elapsed_us=round((clock() - mark) * 1e6))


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
        require(all(flow[k] == (32768 if probe == "half" else 65536)
                    for k in ("app_send_buffer_bytes", "target_send_buffer_bytes")))
        if probe in ("split", "held", "first32"):
            require((flow["up"] > 0) == (flow["id"] < 16) and
                    (flow["down"] > 0) == (flow["id"] >= 16))
        else:
            require(flow["up"] > 0 and (flow["down"] > 0) == (shape == "duplex"))
        if probe in ("held", "first32", "first64"):
            require(len(flow["shutdown_us"]) == 2 and min(flow["shutdown_us"]) >= 1400000)
        if probe == "first32":
            require(flow["up"] + flow["down"] == 131072)
        if probe == "first64":
            require(flow["up"] == flow["down"] == 65536)
    if udp:
        counts = s["delivery"]["counts"]
        require(len(s["samples"]) == 16 and
                all(counts[k] == 16000 for k in ("sent", "at_target", "target_sent", "at_app")))
    return s["tcp_in_window"], s["comparable"], sum(f["up"] + f["down"] for f in b["streams"])


def lines(child, until, expired=None):
    # No blocking readline. A child can exit mid-line or stop flushing entirely.
    buf = b""
    while True:
        left = until() - clock()
        if left <= 0:
            if expired is None:
                return
            expired()
            continue
        if not select.select([child.stdout], [], [], min(left, .1))[0]:
            if child.poll() is not None:
                raise ChildProcessError()
            continue
        block = os.read(child.stdout.fileno(), 65536)
        if not block:
            if buf:
                raise EOFError()
            return
        buf += block
        require(len(buf) <= 2 * 1024 * 1024)
        while b"\n" in buf:
            line, buf = buf.split(b"\n", 1)
            yield line


@contextlib.contextmanager
def scratch(batch):
    temp = tempfile.TemporaryDirectory(dir=root)
    try:
        yield temp.name
    finally:
        try:
            temp.cleanup()
        finally:
            removed = not os.path.lexists(temp.name)
            emit("scratch", batch=batch, removed=removed)
            require(removed)


def run(batch, mode, programs):
    probe, width, route, shape, udp, detail, pair = plan[mode]
    count = 8 if probe in ("fixed", "joint") else 1
    names = ",".join(cases if count == 8 else cases[:1])
    cap = {"joint": 44, "fixed": 48}.get(probe, 28)
    require(pins() == programs and limit - clock() > cap + 12)
    emit("batch", batch=batch, mode=mode, width=width, route=route, shape=shape, udp=udp,
         detail=detail, pair=pair, count=count, cap=cap)
    first = None
    fatal = False
    prior = memory(batch, 0, "before", None)
    outer = clock() + cap
    active = None
    pids = [0, 0]
    steps = [-1, -1]
    ages = [0, 0]
    waited = [False, False]
    readers = [False, False]
    owned = False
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

    def lifecycle(row):
        # 1 server, 2 client. The raw PID never leaves this supervisor.
        require(active is not None and isinstance(row, list) and len(row) == 5 and
                all(type(v) is int for v in row))
        role, pid, step, status, us = row
        require(role in (1, 2) and pid > 1 and pid != child.pid and 0 <= step <= 10)
        i = role - 1
        require(us >= ages[i] and (status == 0 or (status == 1 and step in (2, 4, 6, 8, 10)) or
                                   (status == 2 and step == 8)))
        # Cancellation may drop the CLI before its graceful stop completes.
        if step == 5 and 0 <= steps[i] < 4:
            fail("child-cancel")
        else:
            require(step == steps[i] + 1)
        if step == 0:
            require(pid not in pids and member(pid, child.pid))
            pids[i] = pid
        require(pid == pids[i])
        steps[i], ages[i] = step, us
        if step == 8:
            waited[i] = status != 1
        if step == 10:
            readers[i] = status == 0
        emit("child", batch=batch, order=total, role=role, step=step, status=status, us=us)
        if status:
            fail("child-step-" + str(step))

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

    with scratch(batch) as temp:
        exe = str(root / pair)
        env = dict(PATH=os.environ["PATH"], HOME=temp, TMPDIR=temp, LC_ALL="C",
                   MAVERICK_BASELINE_CLI=exe, MAVERICK_CANDIDATE_CLI=exe,
                   MAVERICK_STARTUP_CASES=names, MAVERICK_STARTUP_BLOCKS="1",
                   MAVERICK_STARTUP_PAIR="same", MAVERICK_PRESSURE_PROBE=probe,
                   MAVERICK_PRESSURE_ROUTE=route, MAVERICK_PRESSURE_DETAIL=str(int(detail)),
                   MAVERICK_FAIRNESS=f"{width}:1400:{shape}:" + ("udp" if udp else "tcp"))
        child = subprocess.Popen([root / "driver", "--exact", "bulk::startup_controls",
                                  "--ignored", "--nocapture", "--test-threads=1"],
                                 env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, start_new_session=True)
        try:
            for line in lines(child, until, expired):
                if clock() >= until():
                    expired()
                if b"test result: ok. 1 passed; 0 failed;" in line:
                    passed = True
                match = re.search(rb"\b(pressure_child|pressure_event|short_failure|startup_(?:begin|before|after|window|failure|failure_end|aborted|complete)) (.+)$", line)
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
                if label == "pressure_child":
                    lifecycle(row)
                    continue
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
                                row["joint"] is (probe == "joint") and
                                row["split"] is (probe in ("split", "held", "first32")) and
                                row["held"] is (probe in ("held", "first32", "first64")) and
                                row["blocks"] == {"first32": 2, "first64": 1}.get(probe, 0) and
                                row["detail"] is detail and
                                row["half"] is (probe == "half") and opened == closed == total)
                        opened += 1
                        samples = 0
                        final = None
                        pids = [0, 0]
                        steps = [-1, -1]
                        ages = [0, 0]
                        waited = [False, False]
                        readers = [False, False]
                        owned = False
                        active = clock()
                        sampled = measured = tasks = False
                    elif kind == 1:
                        samples += 1
                        final = row
                        ids = row.pop("ids")
                        require(len(ids) == 3 and ids[0] == child.pid and
                                (ids[1:] == pids or (row["phase"] == 0 and ids[1:] == [0, 0])))
                        row["alive"] = [member(pid, child.pid) if pid else None for pid in ids]
                        if row["phase"] and not owned:
                            require(row["phase"] == 1 and len(set(ids)) == 3 and all(row["alive"]))
                            owned = True
                            emit("owned", batch=batch, order=total)
                        if row["phase"] == 5 and detail:
                            task = row["task_us"]
                            require(len(task) == 3 and all(len(v) == 8 for v in task))
                            tasks |= all(min(v[:4]) >= 0 and v[7] >= v[6] > 0 for v in task)
                            if not measured:
                                prior = memory(batch, total, "during", prior)
                                measured = True
                            last = max(row["start_us"], row["bulk"][1][3], row["bulk"][3][3],
                                       row["partial"][0][3], row["partial"][1][3])
                            if (not sampled and probe not in ("first32", "first64") and
                                    row["us"] - last >= 2000000 and row["us"] < 9000000 and
                                    any(x[0] for x in row["write"])):
                                sampled = True
                                emit("stalled", batch=batch, order=total, data=row)
                                prior = memory(batch, total, "stalled", prior)
                                for role, pid in enumerate(pids, 1):
                                    snapshot_wait(batch, total, pid, child.pid, role)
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
                if label == "window" and returned > closed:
                    fail("observer-unconfirmed")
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
                    require(owned and steps == [10, 10] and all(waited) and all(readers) and
                            not any(member(pid, child.pid) for pid in pids))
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
                    packed = base64.b64encode(zlib.compress(body, 1)).decode("ascii")
                    emit("window", batch=batch, order=total, digest=hashlib.sha256(body).hexdigest(),
                         size=len(body), encoded=len(packed))
                    for off in range(0, len(packed), 12000):
                        emit("part", batch=batch, order=total, offset=off, data=packed[off:off+12000])
                    require(not detail or (measured and tasks))
                    result.append(window(row, mode, total))
                    comparable += int(result[-1][1])
                    if sampled:
                        fail("stalled")
                    total += 1
                else:
                    require(label == "complete" and total == count and before == after and
                            row == {"windows": count, "comparable": comparable})
                    complete = True
            if returned > closed:
                fail("observer-unconfirmed")
            try:
                status = child.wait(timeout=max(0, min(outer - clock(), cap if complete else 1)))
            except subprocess.TimeoutExpired:
                if not complete:
                    fail("output-ended")
                raise
            if status != 0:
                fail("signal" if status < 0 else "exit")
            if not (passed and complete):
                fail("incomplete")
        except EOFError:
            fail("output-fragment")
        except ChildProcessError:
            fail("driver-exit")
        except (TimeoutError, subprocess.TimeoutExpired):
            fail("deadline")
            emit("deadline", batch=batch, order=total, window=active is not None,
                 live=[member(pid, child.pid) for pid in pids], driver=child.poll() is None)
        except Exception as error:
            fatal = True
            fail(type(error).__name__)
            emit("invalid", batch=batch, order=total, cause=type(error).__name__)
        finally:
            # Keep the driver available to wait for its own children. Bound the
            # two signal stages independently, even when output stops mid-line.
            def signal_roles(sig):
                count = 0
                for role, pid in enumerate(pids, 1):
                    if not member(pid, child.pid):
                        continue
                    sent = False
                    try:
                        os.kill(pid, sig)
                        sent = True
                        count += 1
                    except ProcessLookupError:
                        pass
                    except PermissionError:
                        fail("signal-denied")
                    emit("signal", batch=batch, role=role, signal=int(sig), sent=sent)
                return count

            def settle(seconds):
                end = clock() + seconds
                try:
                    for line in lines(child, lambda: end):
                        if clock() >= end:
                            break
                        match = re.search(rb"\bpressure_child (.+)$", line)
                        if match:
                            lifecycle(json.loads(match[1]))
                except ChildProcessError:
                    pass
                except (ValueError, EOFError):
                    fail("cleanup-output")
                while clock() < end and (child.poll() is None or not gone(child.pid)):
                    time.sleep(.025)

            terminated = killed = 0
            forced = overdue = False
            if child.poll() is None or not gone(child.pid):
                fail("driver-running" if child.returncode is None else "group-running")
                terminated = signal_roles(signal.SIGTERM)
                settle(2)
                overdue = child.poll() is None
                if not gone(child.pid):
                    killed = signal_roles(signal.SIGKILL)
                    if killed:
                        settle(1)
            if not gone(child.pid):
                fail("group-running")
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                    forced = True
                except ProcessLookupError:
                    pass
                except PermissionError:
                    fail("group-denied")
            try:
                child.wait(timeout=4)
            except subprocess.TimeoutExpired:
                fail("driver-unreaped")
            child.stdout.close()
            end = clock() + 2
            while clock() < end and not gone(child.pid):
                child.poll()
                time.sleep(.05)
            driver_done = child.poll() is not None
            departed = [not member(pid, child.pid) if pid else None for pid in pids]
            clean = driver_done and gone(child.pid) and False not in departed
            emit("reaped", batch=batch, status=child.returncode, clean=clean,
                 windows=total, first=first, terminated=terminated, killed=killed,
                 forced=forced, overdue=overdue, registered=list(map(bool, pids)),
                 departed=departed, waited=waited, readers=readers,
                 observer=opened > 0 and opened == returned == closed)
            memory(batch, total, "after", prior)
            require(clean and not fatal and first is None and owned and all(departed))
    require(pins() == programs)
    return result


def interrupted(*_):
    raise InterruptedError()


def main():
    signal.signal(signal.SIGTERM, interrupted)
    signal.signal(signal.SIGINT, interrupted)
    programs = pins()
    emit("programs", **programs)
    # Admit higher load only after complete low-load receipts, verified
    # recovery and comparable work with and without detailed observations.
    sizes = []
    for i, key in enumerate(["basic", "observed", "observed", "basic"]):
        (in_load, comparable, size), = run(i, key, programs)
        require(in_load and comparable)
        sizes.append(size)
    plain, observed = sizes[0] + sizes[3], sizes[1] + sizes[2]
    emit("calibration", plain=plain, observed=observed)
    require(4 * plain <= 5 * observed and 4 * observed <= 5 * plain)
    for i, key in enumerate(list(plan)[2:], len(sizes)):
        result = run(i, key, programs)
        require(all(comparable for _, comparable, _ in result))
    require(pins() == programs and clock() < limit)
    emit("summary", batches=i+1)
    return 0


if __name__ == "__main__":
    try:
        code = main()
    except Exception as error:
        emit("stop", cause=type(error).__name__)
        code = 1
    emit("finish", code=code)
    sys.exit(code)
PY
