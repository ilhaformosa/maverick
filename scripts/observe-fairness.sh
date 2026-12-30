#!/usr/bin/env bash
# Manual comparison of two reviewed server programs on the native Linux jobs.
set -euo pipefail
umask 077
exec 2>/dev/null
started=$(date +%s)
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 2 && "$1" == "${RUNNER_TEMP:?}/fair-progress" && -d "$1" && ! -L "$1" &&
   ( "$2" == fixed || "$2" == matching ) && $(uname -sm) == "Linux x86_64" &&
   "${GITHUB_HEAD_REF:-}" == phase15/mixed-turns && "${MAVERICK_STAGE_FAIR:-}" == true &&
   "${MAVERICK_EXPECTED_REVISION:-}" =~ ^[0-9a-f]{40}$ &&
   -n "${MAVERICK_VALIDATION_DEADLINE:-}" && -z ${TOKIO_WORKER_THREADS+x} &&
   -z ${MAVERICK_FAIR_CLIENT+x} && -z ${MAVERICK_FAIR_SHORT+x} &&
   -z ${MAVERICK_STUDY_TURN+x} && -z ${MAVERICK_RETAIN_PARTIAL+x} ]] || exit 1
budget=$(validation_seconds_left 990 60)
(( budget >= 950 )) || exit 124
exec python3 -IB - "$1" "$2" "$started" "$budget" <<'PY'
import base64
import hashlib
import json
import math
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
mode = sys.argv[2]
start = time.monotonic() - max(0, time.time() - int(sys.argv[3]))
stop = start + int(sys.argv[4])
baseline = "b03955708d609cea0e9dcbc72170fdc4fd167a7f4c6ded022822e040de7a6832"
names = ("driver", "baseline", "candidate")
orders = ("fair-forward", "fair-open", "fair-spawn", "fair-both")
ends = ("fair-forward", "fair-both")
shuffle = ("fair-shuffle-open", "fair-shuffle-spawn")
groups = (
    ("duplex", "udp", "serial", 1400),
    ("down", "tcp", "serial", 4200),
    ("down", "tcp", "none", 1400),
    ("up", "tcp", "none", 1400),
    ("duplex", "tcp", "none", 1400),
    ("duplex", "udp", "none", 1400),
    ("duplex", "tcp", "serial", 1400),
    ("duplex", "udp", "serial", 1400),
)
servers = {
    "forward": ("baseline", "candidate"), "reverse": ("candidate", "baseline"),
    "original": ("baseline", "baseline"), "both": ("candidate", "candidate"),
}


def plan():
    # Each block already reverses both positions for every individual case.
    # Mirror the primary workloads around the four separate traffic controls.
    first = (
        (0, "original", ends),
        (1, "forward", orders),
        (6, "reverse", orders),
        (0, "forward", orders),
        (1, "both", ends[::-1]),
        (6, "original", ends),
        (0, "reverse", orders[::-1]),
        (6, "forward", orders[::-1]),
    )
    controls = (
        (7, "reverse", shuffle),
        (2, "forward", orders),
        (3, "reverse", orders),
        (1, "reverse", orders[::-1]),
        (2, "reverse", (orders[0], shuffle[1])),
        (4, "forward", orders[::-1]),
        (5, "reverse", orders[::-1]),
        (7, "forward", shuffle[::-1]),
    )
    opposite = {"forward": "reverse", "reverse": "forward", "original": "both", "both": "original"}
    last = tuple((g, opposite[a], o) for g, a, o in reversed(first))
    for group, arm, order in first + controls + last:
        yield group, arm if mode == "fixed" else opposite[arm], order


def emit(label, **data):
    print("frame_" + label, json.dumps(data, separators=(",", ":"), allow_nan=False), flush=True)


def require(condition):
    if not condition:
        raise ValueError("invalid fairness evidence")


def programs():
    require(root.is_absolute() and root.resolve() == root)
    files = {*names, "SHA256SUMS", "revision"}
    require({entry.name for entry in root.iterdir()} == files)
    require(all((root/n).is_file() and not (root/n).is_symlink() for n in files))
    require(all(os.access(root/n, os.X_OK) for n in names))
    require((root/"revision").read_bytes() == (os.environ["MAVERICK_EXPECTED_REVISION"] + "\n").encode())
    hashes = {n: hashlib.sha256((root/n).read_bytes()).hexdigest() for n in names}
    manifest = "".join(f"{hashes[n]}  {n}\n" for n in names)
    require((root/"SHA256SUMS").read_bytes() == manifest.encode())
    require(hashes["baseline"] == baseline and len(set(hashes.values())) == len(names))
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


def unique(items):
    value = dict(items)
    require(len(items) == len(value))
    return value


def host(row):
    require(set(row) == {"os", "memory", "available_parallelism", "load_average_1m",
                         "load_average_5m", "load_average_15m"} and row["os"] == "linux")
    memory = row["memory"]
    require(set(memory) == {"total_kib", "available_kib", "swap_used_kib"})
    require(all(type(x) is int and x >= 0 for x in (*memory.values(), row["available_parallelism"])))
    for m in (1, 5, 15):
        n = row[f"load_average_{m}m"]
        require(type(n) in (float, int) and math.isfinite(n) and n >= 0)


# Only the numeric counters and fixed labels of the synthetic workload can
# enter the compressed record. In particular, never forward client reports.
legs = ("sent local_received local_queued client_sent server_received server_to_target at_target "
        "target_sent server_from_target server_sent client_received client_replies local_delivered at_app").split()
keys = set("""
active_connections active_flows active_pre_auth active_relays after_load_us ambiguous_boundaries
ambiguous_echoes ambiguous_over_100ms ambiguous_plan_over_100ms app app_buffer_bytes app_buffers
app_driver app_send_buffer_bytes associations at_app at_target before_retained block bulk
bytes_each_way cancelled candidate case client client_datagrams client_loss client_queue_full
client_quic client_received client_replies client_sent client_socks clients_server_socket_drops
combined comparable completed completed_in_load completed_per_100ms connections_created count counts
coverage cpu_including_recovery_ms datagrams_evicted datagrams_lost datagrams_received datagrams_sent
datagrams_unread delivered_to_socket delivery differences down down_verified_cutoffs
down_verified_in_load download drain_us driver driver_debug_assertions duplex_probe echo
echo_as_socks_bytes echo_as_socks_bytes_1ms_10ms echoes echoes_without_read elapsed_us end_us ended
ended_us endpoint_socket_drops events_us excluded_udp_exchanges expired_echo expired_echo_us
expired_reply expired_reply_us expired_target expired_target_us failed failures_after_reply
finished_traffic finished_us first_250 first_read_us first_send_us first_start_lag_us first_us
flows_observed_idle_us flows_with_reply fraction_over_100ms fresh from_plan from_send from_start
graceful h2_admitted h2_legacy_admitted h2_reliable_admitted h3_admitted
h3_finished_datagrams_evicted h3_finished_datagrams_lost h3_finished_datagrams_received
h3_finished_datagrams_sent h3_finished_datagrams_unread h3_finished_lost_packets
h3_finished_received_packets h3_finished_sent_packets h3_finished_stream_retransmitted_bytes
h3_from_target h3_inbound_datagram_drops h3_native_admitted h3_outbound_datagram_drops
h3_outbound_datagram_waits h3_packet_queue_drops h3_packet_queue_peak h3_reply_wait_max_us
h3_reply_wait_us h3_to_target host_delta id idle_duplex_p95_ms idle_replacements idle_timeouts
in_load in_tail in_window inbound_datagram_drops ingress_bytes_full ingress_queue_full
ingress_slots_full initial_tcp_setup_ms interrupted interval_us intervals inversions inverted
inverted_rtt kind last_failure last_first_reply_ms last_read_us last_session_carrier last_us late
late_combined late_download late_echo late_upload layout listener live_sockets_by_role load_us
local_delivered local_errors local_queued local_received local_setup_us longest
longest_completion_gap_us longest_gap_interval_us longest_inter_read_gap longest_missing_run
max_gap_us max_inter_reply_us max_us mbps memory_denied midpoint missing missing_after_echo
missing_up missing_up_by_size open_failures opened opening order ordered outbound_datagram_drops
over_100ms oversize p50_us p95_us p99_us payload_columns payload_us peak_sends_10ms peak_sends_1ms
plan_only pool primer primer_us probe_start_us queue_full queued quic quiet_rtt_us ranges
receive_full received recovery_after_load recovery_replies relay_ends replies reply_oversize
reply_p95_us requested_workers_per_process requests reset result retained retained_progress
retained_sent_us retained_tcp retained_us route rtt rtt_samples rtt_uncertainty_ns sample samples
scheduled scheduled_over_100ms scheduled_p95_us seconds send_full send_late_p95_us sender_late
sender_over_100ms sends sent sent_in_window server server_from_target server_loss server_pauses
server_queue_full server_quic server_received server_sent server_target server_to_target
session_closed session_limit session_queue_full setup_ms short single_stream_peers sizes slot
socket_drops_by_role socks_read_bytes_1ms_10ms socks_send_bytes_1ms_10ms socks_sent_bytes spawned
spread start_us started_in_load started_in_window started_us streams streams_reused system
tail_after_load_us target target_buffer_bytes target_p95_us target_replies target_send_buffer_bytes
target_sent task_counts tcp tcp_flows tcp_in_window tcp_us timer_lag_us timing_samples total
transport udp udp_after_resume udp_invalid udp_pressure udp_receive_errors udp_replies
udp_send_errors udp_us unanswered unanswered_by_size unattributed_late up up_verified_cutoffs
up_verified_in_load upload upload_p95_us user valid websocket_admitted workers
""".split())
keys.update(f"{a}_to_{b}" for a, b in zip(legs, legs[1:]))
labels = set("""Cold Standard app_eof app_full app_write auto completed_late dual echo h3_native id
in_load started_late target_eof target_full target_write verified""".split()) | set(orders + shuffle)


def screen(value):
    if isinstance(value, dict):
        require(value.keys() <= keys)
        for field in value.values():
            screen(field)
    elif isinstance(value, list):
        for item in value:
            screen(item)
    elif isinstance(value, str):
        require(value in labels)
    elif type(value) is int:
        require(-(2**63) <= value < 2**64)
    elif type(value) is float:
        require(math.isfinite(value))
    else:
        require(value is None or type(value) is bool)


def counts(row, fields, target):
    return all(type(row.get(k)) is int and row[k] == target for k in fields)


def identity(s, group):
    shape, mix, short, ms = groups[group]
    require(s["route"] == "auto" and s["listener"] == "dual" and s["requested_workers_per_process"] is None)
    require(type(s["comparable"]) is bool and type(s["tcp_in_window"]) is bool)
    if short == "serial":
        require(s["short"]["kind"] == "echo" and s["short"]["driver_debug_assertions"] is False)
        for key, width in (("events_us", 5), ("local_setup_us", 5), ("payload_us", 7)):
            rows = s["short"][key]
            require(len(rows) == 32 and all(len(r) == width for r in rows))
    else:
        require(s["short"] is None)
    bulk = s["bulk"]
    require(bulk["load_us"] == ms * 1000 and bulk["probe_start_us"] == (ms-1400) * 1000)
    require(bulk["udp_pressure"] is (mix == "udp") and s["associations"] == int(mix == "udp"))
    streams = bulk["streams"]
    require([r["id"] for r in streams] == list(range(16)))
    for key in ("opened", "spawned"):
        require(sorted(r[key] for r in streams) == list(range(16)))
    for r in streams:
        require(len(r["started_us"]) == len(r["finished_us"]) == 2)
        require(r["ended_us"] == max(r["finished_us"]))
        for d in ("up", "down"):
            cuts = r[d + "_verified_cutoffs"]
            require(len(cuts) == 3 and all(type(n) is int and n >= 0 for n in cuts))
            require(cuts == sorted(cuts) and cuts[-1] == r[d + "_verified_in_load"] <= r[d])
            require((shape in (d, "duplex")) == (r[d] > 0))
    if mix == "udp":
        require(s["opening"] == "Cold" and s["app_driver"]["layout"] == "Standard")
        for key in ("coverage", "samples"):
            require([(r["target"], r["app"]) for r in s[key]] == [(i, 0) for i in range(16)])
    else:
        require(s["coverage"] == [] and "samples" not in s and "delivery" not in s)


def outcome(s, group):
    shape, mix, short, _ = groups[group]
    pressure = mix == "udp"
    total, probes = (100 if short == "serial" else 68), (17 if pressure else 1)
    tcp, udp = s["tcp"], s["udp"]
    ends = tcp["relay_ends"]
    if not (counts(s["ended"], ["tcp_flows"], total)
            and counts(s["ended"], ["active_flows", "active_connections", "active_pre_auth"], 0)
            and counts(tcp, ["h3_admitted", "requests"], total)
            and counts(tcp, ["active_relays", "open_failures", "idle_timeouts", "h2_admitted",
                             "websocket_admitted"], 0)
            and counts(ends, ["graceful"], total) and counts(ends, ["reset", "cancelled", "idle_timeouts",
                    "interrupted", "failures_after_reply"], 0)
            and s["client_datagrams"]["finished_traffic"] is True):
        return "ShutdownIncomplete"
    fresh, probe = s["fresh"]["result"], s["duplex_probe"]
    retained = s["retained_progress"]
    if not (fresh["udp_replies"] == 1 and fresh["tcp_us"] > 0 and fresh["udp_us"] > 0
            and probe["bytes_each_way"] == 4194304 and len(probe["seconds"]) == 2
            and retained["recovery_after_load"] is True and s["flows_observed_idle_us"] >= 1400000
            and s["excluded_udp_exchanges"] == probes and udp["h3_native_admitted"] == probes
            and (not pressure or s["delivery"]["recovery_replies"] == 1)
            and s["pool"] == dict(connections_created=1, idle_replacements=0,
                                  single_stream_peers=0, streams_reused=total+probes-1)):
        return "RecoveryIncomplete"
    messages = 16000 * int(pressure) + probes
    if not (tcp["flows_with_reply"] == total - (16 if shape == "up" else 0)
            and counts(s["local_errors"], ["udp_invalid", "udp_receive_errors", "udp_send_errors"], 0)
            and counts(udp, ["received", "queued", "target_replies", "delivered_to_socket"], messages)
            and counts(udp, ["open_failures", "h2_legacy_admitted", "h2_reliable_admitted"], 0)
            and counts(s["client_datagrams"], ["datagrams_sent", "datagrams_received"], messages)
            and counts(s["quic"], ["h3_finished_datagrams_received", "h3_to_target", "h3_from_target",
                                   "h3_finished_datagrams_sent"], messages)
            and (short == "none" or (s["short"]["completed"] == 32 and s["short"]["failed"] == 0))):
        return "DeliveryIncomplete"
    if pressure and not (counts(s["delivery"]["counts"], legs, 16000)
            and all(counts(r["udp"], ["sent_in_window", "at_target", "target_sent", "replies"], 1000)
                    for r in s["samples"])
            and all(r["valid"] is True and r["retained"] == "verified" and
                    counts(r, ["sent_in_window", "at_target", "target_sent"], 1000) and
                    r["in_load"] + r["in_tail"] == 1000 for r in s["coverage"])):
        return "DeliveryIncomplete"
    if any(r[d] and not r[d + "_verified_in_load"] for r in s["bulk"]["streams"] for d in ("up", "down")):
        return "NoProgress"
    if not (s["tcp_in_window"] and retained["completed_in_load"] is True
            and (short == "none" or s["short"]["in_window"] == 32)):
        return "OutsideWindow"
    if not (s["comparable"] and retained["started_in_load"] is True
            and (not pressure or s["delivery"]["ordered"] is True)):
        return "Incomparable"


def collect(child, batch, spec, begin, workload):
    group, _, order = spec
    slots = [(order[i], 2*p+j, (i+p+j) % 2 == 1)
             for p in range(2)
             for i in (range(len(order)) if p == 0 else reversed(range(len(order))))
             for j in range(2)]
    windows = comparable = 0
    phase = "fairness"
    failures = ("failure", "failure_end", "aborted")
    last = -1
    limit = 2 * 1024 * 1024
    while line := child.stdout.readline(limit):
        require(len(line) < limit and line.endswith(b"\n"))
        if line.startswith(b"test result:"):
            require(phase == "test" and line.startswith(b"test result: ok. 1 passed; 0 failed; 0 ignored;"))
            phase = "done"
            continue
        hit = re.search(rb"\b(fairness_begin|startup_(?:begin|before|window|after|complete|failure|failure_end|aborted)) (.*)$", line)
        if not hit:
            continue
        kind = "fairness" if hit[1] == b"fairness_begin" else hit[1][8:].decode()
        body = hit[2]
        row = json.loads(body, object_pairs_hook=unique)
        if kind in failures:
            require(phase in ("window", "failed") and failures.index(kind) > last and row["order"] == windows)
            last = failures.index(kind)
            outcome_flags = (row.get("sample") or {}).get("complete", {})
            keep = {k: outcome_flags[k] for k in ("markers", "bulk", "short", "retained_tcp",
                    "fresh", "pauses", "admission", "transfer") if type(outcome_flags.get(k)) is bool}
            emit("failure", batch=batch, order=windows, kind=kind, checks=keep)
            phase = "failed"
            continue
        require(phase == kind)
        if kind == "fairness":
            require(row == {"shape": workload, "probe_window_ms": 1400})
            phase = "begin"
            continue
        if kind == "begin":
            require(row == begin and row["debug_assertions"] is False)
            phase = "before"
        elif kind == "before":
            host(row)
            phase = "window"
        elif kind == "window":
            require(not re.search(rb'[^a-zA-Z0-9_,.:{}\[\]" +\-]', body))
            screen(row)
            require(set(row) == {"case", "slot", "block", "candidate", "order", "sample"})
            require(type(row["candidate"]) is bool and row["order"] == windows and row["block"] == 0)
            require(windows < len(slots) and (row["case"], row["slot"], row["candidate"]) == slots[windows])
            s = row["sample"]
            identity(s, group)
            # Keep the first complete, screened record even if its delivery
            # counters require a stop. Do not round integers via a JSON rewrite.
            packed = base64.b64encode(zlib.compress(body, 1)).decode()
            emit("window", batch=batch, order=windows, size=len(body),
                 digest=hashlib.sha256(body).hexdigest(), encoded=len(packed))
            for i in range(0, len(packed), 10000):
                emit("part", offset=i, batch=batch, order=windows, value=packed[i:i+10000])
            reason = outcome(s, group)
            if reason:
                return reason
            comparable += int(s["comparable"])
            windows += 1
            phase = "window" if windows % 2 else "after"
            continue
        elif kind == "after":
            host(row)
            phase = "complete" if windows == len(slots) else "before"
        else:
            require(row == {"windows": len(slots), "comparable": comparable})
            phase = "test"
        emit(kind, batch=batch, data=row)
    require(phase == "done")


def run(batch, spec, pins):
    group, arm, order = spec
    shape, mix, short, ms = groups[group]
    left, right = servers[arm]
    count = 4 * len(order)
    workload = f"16:{ms}:{shape}:{mix}"
    begin = dict(baseline=pins[left], candidate=pins[right], client=pins["baseline"] if mode == "fixed" else mode,
                 comparison="same" if left == right else "different", cases=",".join(order), blocks=1,
                 windows=count, workers=4, debug_assertions=False, fair_short=short)
    now = time.monotonic()
    deadline = min(now + 125, stop - 12)
    if deadline - now < count * ms / 1000 + 12:
        raise TimeoutError()
    emit("batch", batch=batch, group=group, width=16, route="auto", shape=shape, mix=mix,
         short=short, ms=ms, arm=arm, order=order, count=count)
    with tempfile.TemporaryDirectory(dir=root) as scratch:
        env = dict(PATH=os.environ["PATH"], HOME=scratch, TMPDIR=scratch, LC_ALL="C",
                   MAVERICK_BASELINE_CLI=str(root/left), MAVERICK_CANDIDATE_CLI=str(root/right),
                   MAVERICK_STARTUP_PAIR=begin["comparison"], MAVERICK_STARTUP_CASES=begin["cases"],
                   MAVERICK_STARTUP_BLOCKS="1", MAVERICK_FAIRNESS=workload, MAVERICK_FAIR_SHORT=short,
                   MAVERICK_FAIR_CLIENT=str(root/"baseline") if mode == "fixed" else mode)
        # The driver bounds each position separately at 20 seconds.
        child = subprocess.Popen([root/"driver", "--exact", "bulk::startup_controls",
                                  "--ignored", "--nocapture", "--test-threads=1"],
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, env=env, start_new_session=True)
        reason = None
        try:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError()
            signal.setitimer(signal.ITIMER_REAL, remaining)
            reason = collect(child, batch, spec, begin, workload)
            require(reason is None and child.wait() == 0 and gone(child.pid))
        except Exception as exc:
            emit("stopped", batch=batch, reason=reason or type(exc).__name__)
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
    emit("programs", platform="linux", mode=mode, **pins)
    for batch, spec in enumerate(plan()):
        run(batch, spec, pins)
        completed += 1
        require(programs() == pins)
    require(completed == 24)
    code = 0 if time.monotonic() < stop else 124
except TimeoutError:
    code = 124
except Exception as exc:
    emit("rejected", batch=completed, reason=type(exc).__name__)
finally:
    emit("finish", exit=code, batches=completed, seconds=round(time.monotonic() - start, 3))
sys.exit(code)
PY
