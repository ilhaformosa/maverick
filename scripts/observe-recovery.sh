#!/usr/bin/env bash
# Native, post-qualification observation with one process group per position.
set -euo pipefail
umask 077
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 1 && "$1" == "${RUNNER_TEMP:?}/recovery-check" && -d "$1" && ! -L "$1" &&
   "${MAVERICK_STAGE_RECOVERY:-}" == true && "${RUNNER_ENVIRONMENT:-}" == github-hosted &&
   "${MAVERICK_EXPECTED_REVISION:-}" =~ ^[0-9a-f]{40}$ &&
   -n "${MAVERICK_VALIDATION_DEADLINE:-}" && -z ${TOKIO_WORKER_THREADS+x} &&
   "$(uname -sm)" == "Darwin arm64" ]] || exit 1
budget=$(validation_seconds_left 540 60)
(( budget == 540 )) || exit 124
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

clock = time.monotonic
start = clock()
stop = start + int(sys.argv[2])
root = Path(sys.argv[1])
names = ("driver", "stable", "current")
modes = ("now-tu", "now-ut", "now-t", "now-u", "idle-tu", "idle-ut",
         "peer-cold-ut", "peer-warm-ut", "now-tu", "now-ut", "idle-tu", "idle-ut")
stable = "5ab4c5a518329bbbd078157d8a393a9691dd07b3439cce5b3f6a03b52c58bc8e"


def emit(tag, **data):
    print("recovery_" + tag, json.dumps(data, separators=(",", ":"), allow_nan=False), flush=True)


def require(ok):
    if not ok:
        raise ValueError("incomplete recovery observation")


def programs():
    require(root.is_absolute() and not root.is_symlink())
    for name in (*names, "revision", "SHA256SUMS"):
        path = root / name
        require(path.is_file() and not path.is_symlink())
    require((root / "revision").read_text().splitlines() == [os.environ["MAVERICK_EXPECTED_REVISION"]])
    pins = {n: hashlib.sha256((root / n).read_bytes()).hexdigest() for n in names}
    require(pins["stable"] == stable and len(set(pins.values())) == 3)
    require((root / "SHA256SUMS").read_text() == "".join(f"{pins[n]}  {n}\n" for n in names))
    return pins


def schedule():
    for block in range(2):
        cases = list(range(12))
        cases = cases[block:] + cases[:block]
        for half, visit in enumerate((cases, reversed(cases))):
            for k in visit:
                case = "auto-one" if k < 8 else "one"
                for j in range(2):
                    yield case, modes[k], block, 2 * half + j, bool((block + k + half + j) % 2)


def gone(group):
    try:
        os.killpg(group, 0)
    except ProcessLookupError:
        return True
    except PermissionError:
        return False
    return False


def parse_memory(text):
    groups = [[int(k), int(n), int(total)] for n, total, k in
              re.findall(r"^(\d+)/(\d+) mbuf (\d+)KB clusters in use\s*$", text, re.M)]
    if (not any(k == 16 and t for k, _, t in groups)
            or len({k for k, _, _ in groups}) != len(groups)
            or sum("KB clusters in use" in line for line in text.splitlines()) != len(groups)
            or not all(0 <= n <= t for _, n, t in groups)
            or not re.search(r"^\d+/\d+ mbufs in use:", text, re.M)
            or not re.search(r"^\d+ KB allocated to network ", text, re.M)):
        return None
    value = {"clusters": groups}
    for name in ("denied", "delayed"):
        suffix = " for memory " + name
        lines = [s for s in text.splitlines() if suffix in s]
        match = re.fullmatch(r"(\d+) requests?" + suffix, lines[0].strip()) if len(lines) == 1 else None
        if lines and not match:
            return None
        value[name] = int(match[1]) if match else None
    return value


def memory(order, point, previous):
    try:
        out = subprocess.run(["/usr/sbin/netstat", "-m"], timeout=1, check=True,
                             stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                             env={"LC_ALL": "C"}, text=True)
        value = parse_memory(out.stdout)
    except (OSError, UnicodeError, subprocess.SubprocessError):
        value = None
    emit("memory", order=order, point=point, sample=value)
    require(value is not None and all(not t or 100 * n < 95 * t for _, n, t in value["clusters"]))
    for k in ("denied", "delayed"):
        # Preserve omissions. Never use a previous omission to claim a zero delta.
        if previous is None or previous[k] is None:
            require(value[k] in (None, 0))
        else:
            require(value[k] == previous[k])
    return value


def safe(data):
    if isinstance(data, dict):
        return all(re.fullmatch(r"[a-zA-Z0-9_]{1,96}", key)
                   and key not in ("address", "path", "token", "pid", "secret", "payload")
                   and safe(value)
                   for key, value in data.items())
    if isinstance(data, list):
        return all(safe(value) for value in data)
    if isinstance(data, str):
        return data in modes or data in ("auto-one", "one", "verified", "Standard", "Cold",
            "in_load", "started_late", "completed_late", "echo", "id", "app_write",
            "target_full", "target_eof", "target_write", "app_full", "app_eof",
            "h3_native", "h3", "dual", "auto")
    return data is None or type(data) in (bool, int, float)


def preserve(order, body):
    packed = base64.b64encode(zlib.compress(body, 1)).decode()
    emit("window", order=order, size=len(body), digest=hashlib.sha256(body).hexdigest(), encoded=len(packed))
    for i in range(0, len(packed), 10000):
        emit("part", order=order, offset=i, value=packed[i:i+10000])


def validate(s, case, mode):
    require(s["route"] == ("h3" if case == "one" else "auto"))
    require(s["listener"] == ("h3" if case == "one" else "dual"))
    require(s["study"]["mode"] == mode and s["comparable"] is True)
    require(s["opening"] == "Cold" and s["associations"] == 1)
    require(s["bulk"]["load_us"] == 1400000 and len(s["bulk"]["streams"]) == 16)
    require(len(s["samples"]) == len(s["coverage"]) == 16)
    require(all(t["valid"] is True and t["at_target"] > 0 and t["in_load"] > 0
                and t["retained"] == "verified" for t in s["coverage"]))
    require(s["short"]["completed"] == 32 and s["short"]["failed"] == 0)
    require(s["delivery"]["ordered"] is True and s["delivery"]["counts"]["sent"] == 16000)
    require(s["host_delta"]["memory_denied"] in (None, 0))
    require(all(v == 0 for v in s["local_errors"].values()))
    require(s["duplex_probe"]["bytes_each_way"] == 4194304)
    f = s["fresh"]
    require(f["start_ns"] >= 1400000000 and f["end_ns"] >= f["start_ns"])
    require(len(f["udp_ns"] or []) == (0 if mode == "now-t" else 7))
    require(len(f["tcp_ns"] or []) == (0 if mode == "now-u" else 2))
    if mode.startswith("idle"):
        require(s["study"]["idle_us"] <= f["start_us"] and s["study"]["overlap"]["start"] == [0, 0])
    require(("peer" in s["study"]) == mode.startswith("peer"))
    study = s["study"]
    require(study["server_active"] == [0, 0, 0])
    require(("held_tcp" in study) == (mode == "peer-warm-ut"))
    if mode == "peer-warm-ut":
        held = study["held_tcp"]
        require(held["markers"] == [[4, 251], [5, 250]] and held["bytes_each_way_per_marker"] == 2048
                and held["active_before"] == [2, 1] and held["eof_bytes"] == [0, 0])
        lead, after = held["lead_ns"], held["after_ns"]
        require(len(lead) == 2 and lead[0] >= lead[1] > 0 and len(after) == 6 and after == sorted(after))
        require(all(type(t) is int and t >= 0 for t in lead + after))
        require(after[0] >= max(f["end_ns"], (1400000 + s["duplex_probe"]["after_load_us"]) * 1000)
                and after[-1] // 1000 <= s["flows_observed_idle_us"])
        require(study["server_tcp"] == 101)
        for name, tcp, udp in (("primary", 99, 16), ("peer", 2, 1)):
            report = study[name]
            require(report["tcp"]["h3_admitted"] == report["tcp"]["relay_ends"]["graceful"] == tcp
                    and report["udp"]["h3_native_admitted"] == udp
                    and report["pool"]["connections_created"] == 1
                    and report["pool"]["idle_replacements"] == 0
                    and report["pool"]["streams_reused"] == tcp + udp - 1)


def admission_snapshot(sample):
    # No log text, current failure reason, process details or arbitrary fields.
    # An absent measurement must remain distinguishable from a zero counter.
    def number(n):
        return n if type(n) is int and 0 <= n < 2**64 else None

    def fields(data, names):
        return {k: number(data.get(k)) for k in names.split()}

    study = sample.get("study", {})
    active = study.get("server_active", [])
    snapshot = {"server_tcp": number(study.get("server_tcp")),
                "server_active": [number(n) for n in active] if len(active) == 3 else None,
                "server": fields(sample.get("quic", {}), "h3_finished_datagrams_received "
                          "h3_to_target h3_from_target h3_finished_datagrams_sent h3_packet_queue_drops")}
    for role in ("primary", "peer"):
        if role not in study:
            continue
        report = study[role]
        tcp = report.get("tcp", {})
        datagrams = report.get("datagrams", {})
        finished = datagrams.get("finished_traffic")
        snapshot[role] = dict(
            tcp=fields(tcp, "requests active_relays h3_admitted h2_admitted flows_with_reply "
                           "open_failures idle_timeouts"),
            ends=fields(tcp.get("relay_ends", {}), "graceful interrupted reset cancelled "
                        "idle_timeouts failures_after_reply"),
            udp=fields(report.get("udp", {}), "h3_native_admitted h2_reliable_admitted open_failures "
                       "received queued target_replies delivered_to_socket"),
            pool=fields(report.get("pool", {}), "connections_created streams_reused "
                        "idle_replacements single_stream_peers"),
            datagrams=fields(datagrams, "datagrams_sent datagrams_received datagrams_lost"),
            finished=finished if type(finished) is bool else None)
    return snapshot


def collect(raw, order, spec, digest):
    case, mode, block, slot, candidate = spec
    state = "begin"
    for line in raw.splitlines():
        match = re.search(rb"\b(recovery_begin|recovery_window|startup_[a-z_]+|short_failure) (.*)$", line)
        if not match:
            continue
        tag, body = match[1].decode(), match[2]
        require(0 < len(body) < 2 * 1024 * 1024)
        row = json.loads(body)
        if tag == "short_failure" or tag.startswith("startup_"):
            require(tag in ("short_failure", "startup_failure", "startup_failure_end",
                            "startup_peer_state", "startup_aborted"))
            sample = row.get("sample") or {}
            checks = sample.get("complete", {})
            keep = {k: checks[k] for k in ("markers", "bulk", "short", "retained_tcp", "held_tcp",
                "fresh", "pauses", "admission", "transfer") if type(checks.get(k)) is bool}
            coverage = sample.get("targets", sample.get("coverage", []))
            counts = [[x.get(k) for k in ("target", "sent_in_window", "at_target", "target_sent",
                       "in_load", "in_tail")] for x in coverage]
            require(all(type(n) is int for nums in counts for n in nums))
            require(len(counts) <= 16)
            snapshot = admission_snapshot(sample) if tag in ("startup_failure_end", "startup_peer_state") else None
            emit("failure", order=order, kind=tag, checks=keep, coverage=counts, admissions=snapshot)
            state = "failed"
            continue
        require(row["order"] == order and row["block"] == block and row["case"] == case
                and row["slot"] == slot and row["candidate"] is candidate)
        s = row["sample"]
        if tag == "recovery_begin":
            require(state == "begin" and s["mode"] == mode and s["cli"] == digest
                    and s["workers"] == 4 and type(s["debug_assertions"]) is bool)
            emit("begin", order=order, case=case, mode=mode, block=block, slot=slot,
                 candidate=candidate, cli=digest, debug_assertions=s["debug_assertions"])
            state = "window"
        else:
            require(state == "window" and safe(row))
            preserve(order, body)
            validate(s, case, mode)
            state = "done"
    require(state == "done" and raw.count(b"test result: ok. 1 passed; 0 failed;") == 1)


def run(order, spec, pins, previous):
    require(programs() == pins)
    limit = min(stop - 15, clock() + 20)
    if limit - clock() < 19:
        raise TimeoutError()
    previous = memory(order, "before", previous)
    role = "current" if spec[-1] else "stable"
    with tempfile.TemporaryDirectory(dir=root) as scratch:
        env = dict(PATH=os.environ["PATH"], HOME=scratch, TMPDIR=scratch, LC_ALL="C",
                   RUNNER_ENVIRONMENT="github-hosted", MAVERICK_STAGE_RECOVERY="true",
                   MAVERICK_RECOVERY_POSITION=str(order), MAVERICK_RECOVERY_CLI=str(root / role),
                   MAVERICK_RECOVERY_HASH=pins[role])
        child = subprocess.Popen([root / "driver", "--exact", "bulk::recovery_controls",
                                  "--ignored", "--nocapture", "--test-threads=1"],
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, env=env, start_new_session=True)
        try:
            while True:
                left = limit - clock()
                if left <= 0:
                    raise TimeoutError()
                try:
                    raw, _ = child.communicate(timeout=min(4, left))
                    break
                except subprocess.TimeoutExpired:
                    previous = memory(order, "pending", previous)
            collect(raw, order, spec, pins[role])
            require(child.returncode == 0)
        finally:
            child.stdout.close()
            child.poll()
            forced = not gone(child.pid)
            if forced:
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
            emit("reaped", order=order, status=child.returncode, clean=clean, forced=forced)
            require(clean and not forced)
    return memory(order, "after", previous)


def expired(*_):
    raise TimeoutError()


signal.signal(signal.SIGTERM, expired)
signal.signal(signal.SIGINT, expired)
code = 1
completed = 0
try:
    pins = programs()
    emit("programs", platform="mac", revision=os.environ["MAVERICK_EXPECTED_REVISION"], **pins)
    previous = None
    for order, spec in enumerate(schedule()):
        previous = run(order, spec, pins, previous)
        completed += 1
    require(completed == 96 and programs() == pins)
    code = 0 if clock() < stop else 124
except TimeoutError:
    code = 124
except Exception as exc:
    emit("rejected", order=completed, reason=type(exc).__name__)
finally:
    emit("finish", exit=code, windows=completed, seconds=round(clock() - start, 3))
sys.exit(code)
PY
