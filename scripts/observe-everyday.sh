#!/usr/bin/env bash
# Measure synthetic application work using the verified native package from this run.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
[[ "$(uname -sm)" == "Darwin arm64" ]] || exit 1
head=$(git rev-parse HEAD)
[[ "$head" == "$MAVERICK_EXPECTED_REVISION" ]] || exit 1
source scripts/validation-budget.sh
epoch=$(git show -s --format=%ct "$head")
deadline=$(( $(date +%s) + 3180 ))
if (( epoch + 4650 < deadline )); then deadline=$((epoch + 4650)); fi
export MAVERICK_VALIDATION_DEADLINE=$deadline
validation_seconds_left 3180 900 >/dev/null
target=aarch64-apple-darwin
file=maverick-1.16.0-pilot-$target.tar.gz
current="$RUNNER_TEMP/application-candidate/$file"
out="$RUNNER_TEMP/application-measurements"
scratch=$(mktemp -d "$RUNNER_TEMP/application-work.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
mkdir "$out"
mkdir "$scratch/published"
stable="$scratch/published/$file"
base=https://github.com/ilhaformosa/maverick/releases/download/v1.16.0
for archive in "$file" "$file.sha256"; do
  curl -fsSL --proto '=https' --proto-redir '=https' --max-time 90 \
    -o "$scratch/published/$archive" "$base/$archive"
done
awk -v name="$file" '$2 == name || $2 == name ".sha256"' docs/releases/v1.16.0.manifest >"$scratch/published/checks"
[[ "$(wc -l <"$scratch/published/checks")" -eq 2 ]] || exit 1
(cd "$scratch/published" && shasum -a 256 -c checks)
for role in current stable; do
  revision=$head
  path=$current
  if [[ "$role" == stable ]]; then
    revision=c2e790491326095d832918e614a60002ad542ca6
    path=$stable
  fi
  ./scripts/verify-pilot-artifact.sh --archive "$path" --expected-version 1.16.0 \
    --expected-revision "$revision" --expected-target "$target" --verification-level native
  tar -xOzf "$path" maverick-pilot/maverick >"$scratch/$role"
  chmod 700 "$scratch/$role"
  shasum -a 256 "$path" | cut -d ' ' -f 1
done
validation_seconds_left 3180 900 >/dev/null
cargo test --locked --release -p maverick-cli --no-default-features --features experimental-h3 \
  --test h3_product --no-run --message-format=json-render-diagnostics >"$scratch/build.json"
driver=$(jq -ers '
  [.[] | select(.reason=="compiler-artifact" and .target.name=="h3_product"
    and .target.kind==["test"] and .profile.test and .executable!=null) | .executable]
  | if length==1 then .[0] else error("ambiguous driver") end' "$scratch/build.json")
install -m 700 "$driver" "$scratch/workload"
validation_seconds_left 3180 900 >/dev/null
python3 -IB - "$scratch" "$out" <<'PY'
"""Run one preordered series on an otherwise quiet Apple Silicon runner."""
import ctypes as ct
import hashlib
import json
import math
import os
from pathlib import Path
import re
import signal
import subprocess as sp
import sys
import tempfile
import time

# The fixture alone owns these programs and process groups. Publish only
# numeric observations and the fixed labels used by the application.
STABLE = "5ab4c5a518329bbbd078157d8a393a9691dd07b3439cce5b3f6a03b52c58bc8e"
CURRENT = "731f04eca83c93454d573036afc382ce4f233e9365c6908818328cb82b8d1206"
LABELS = set("""
    h2 h3 auto socks5 http_connect h2_reliable h3_native warm before single
    media mixed after idle resumed stop ready restarted refetch restop done
""".split())
ENV = dict(PATH=os.environ["PATH"], LC_ALL="C", LANG="C")
SYSTEM = ct.CDLL("/usr/lib/libSystem.B.dylib")
HOST = SYSTEM.mach_host_self()
COMPILERS = set("""
    rustc cargo clang clang++ cmake cc1 ld swift-build swift-frontend
    xcodebuild llbuild h3_product probe
""".split())


def check(condition):
    if not condition:
        raise ValueError("unverified observation")


def digest(path):
    check(path.is_file() and not path.is_symlink())
    return hashlib.sha256(path.read_bytes()).hexdigest()


def store(path, data):
    with path.open("x") as output:
        json.dump(data, output, sort_keys=True, allow_nan=False)


def cmd(*args):
    return sp.check_output(args, stdin=sp.DEVNULL, stderr=sp.DEVNULL, env=ENV,
                           text=True, errors="replace", timeout=4)


def ticks():
    count, data = ct.c_uint(4), (ct.c_uint32 * 4)()
    check(SYSTEM.host_statistics(HOST, 3, data, ct.byref(count)) == 0 and count.value == 4)
    return list(data)


def busy(a, b):
    diff = [(end - start) % 2**32 for start, end in zip(a, b)]
    if not sum(diff):
        return None
    return round(os.cpu_count() * (1 - diff[2] / sum(diff)), 3)


def names():
    return {Path(line.strip()).name for line in cmd("ps", "-Ac", "-o", "comm=").splitlines()}


def memory():
    return int(cmd("sysctl", "-n", "kern.memorystatus_vm_pressure_level"))


def pressure():
    vm = {k: int(v) for k, v in re.findall(r"^([^:]+):\s+(\d+)\.", cmd("vm_stat"), re.M)
          if k in ("Swapins", "Swapouts", "Pageouts")}
    check(len(vm) == 3)
    building = bool(names() & COMPILERS)
    peak = max(float(s) for s in cmd("ps", "-A", "-o", "%cpu=").split())
    heat = int(cmd("osascript", "-l", "JavaScript", "-e",
                   'ObjC.import("Foundation"); $.NSProcessInfo.processInfo.thermalState'))
    level = memory()
    disk = cmd("iostat", "-Id").splitlines()[-1].split()
    return dict(thermal=heat, pressure=level, pages=vm, building=building, peak=peak,
                disk_mb=round(sum(float(x) for x in disk[2::3]), 2), load1=round(os.getloadavg()[0], 2))


def nominal(state):
    return state["thermal"] == 0 and state["pressure"] == 1 and not state["building"]


def preflight():
    clock = time.monotonic()
    first = ticks()
    before = pressure()
    time.sleep(1.05)
    after = pressure()
    cores = busy(first, ticks())
    disk = (after["disk_mb"] - before["disk_mb"]) / (time.monotonic() - clock)
    ok = (nominal(before) and nominal(after) and before["pages"] == after["pages"]
          and max(before["peak"], after["peak"]) < 75 and cores is not None
          and cores < min(3.2, os.cpu_count() * .45) and 0 <= disk < 100)
    return dict(ok=ok, cores=cores, disk_mb_s=round(disk, 2), before=before, after=after)


def admitted(row):
    return row["ok"] and row["cores"] < 2.7 and max(row["before"]["peak"], row["after"]["peak"]) < 60


def monitor(pid):
    rows = cmd("ps", "-A", "-o", "pgid=,%cpu=").splitlines()
    others = [float(r[1]) for r in map(str.split, rows) if len(r) == 2 and int(r[0]) != pid]
    vm = memory()
    building = bool(names() & (COMPILERS | {"ninja"}))
    ok = max(others) < 75 and sum(others) < 320 and vm == 1 and not building
    return dict(peak=max(others), cores=round(sum(others) / 100, 3), pressure=vm,
                compiling=building, ok=ok)


def schedule():
    series = []
    # Keep the application order identical within each noise pair.
    modes = [("noise", ["h2", "h3", "auto"]), ("discovery", ["auto", "h3", "h2"]),
             ("confirmation", ["h2", "h3", "auto"]), ("replication", ["h3", "auto", "h2"])]
    for turn in [1, 0, 2, 3]:
        block, routes = modes[turn]
        for k, route in enumerate(routes):
            order = "BAAB" if (turn == 2) ^ (route == "h3") else "ABBA"
            if turn == 0:
                order = ["AABB", "BBAA", "AABB"][k]
            for slot, name in enumerate(order):
                reverse = ((slot >= 2) ^ (turn in (2, 3))) if turn else k == 1
                series.append(dict(label="e%02d" % len(series), turn=turn, block=block,
                                   slot=slot + 1, pair=len(series) // 2, route=route,
                                   role="stable" if name == "A" else "main", reverse=reverse))
    return series


def numeric_report(x):
    if isinstance(x, dict):
        return all(re.fullmatch("[a-z][a-z_0-9]*", k) and numeric_report(v) for k, v in x.items())
    if isinstance(x, list):
        return all(numeric_report(v) for v in x)
    if isinstance(x, str):
        return x in LABELS
    return x is None or (isinstance(x, (int, float)) and math.isfinite(x))


def export_events(private, path):
    banner = b"test everyday::usage ... "
    success = b"test result: ok. 1 passed; 0 failed;"
    raw = private.read_bytes()
    phases = []
    with path.open("xb") as dest:
        check(raw.count(banner) <= 1 and raw.count(success) <= 1)
        for line in raw.splitlines():
            if line.startswith(banner):
                dest.write(banner)
                line = line[len(banner):]
            if line.startswith(b"everyday {") and line.endswith(b"}"):
                row = json.loads(line[9:])
                check(set(row) == {"data", "phase", "route"} and numeric_report(row))
                dest.write(line + b"\n")
                phases.append(row["phase"])
            if line.startswith(success):
                dest.write(success + b"\n")
    return (len(phases) == len(set(phases)) == 14 and phases[-1] == "done"
            and raw.count(banner) == raw.count(success) == 1)


def members(pid):
    return pid in map(int, cmd("ps", "-A", "-o", "pgid=").split())


def reap(child, label):
    signalled = False

    def stop(sig):
        nonlocal signalled
        try:
            os.killpg(child.pid, sig)
            signalled = True
        except ProcessLookupError:
            pass

    if child.poll() is None:
        stop(signal.SIGTERM)
        try:
            child.wait(timeout=5)
        except sp.TimeoutExpired:
            if child.poll() is None:
                stop(signal.SIGKILL)
            child.wait(timeout=5)
    # Signalling descendants after the driver exited cannot explain its exit.
    signalled_driver = signalled
    remaining = members(child.pid)
    if remaining:
        stop(signal.SIGTERM)
        event("residual-after-driver", label=label, exit=child.returncode)
    for _ in range(40):
        if not members(child.pid):
            return remaining, signalled_driver
        time.sleep(.1)
    raise RuntimeError("incomplete process group teardown")


def event(key, **details):
    with (output / "series.log").open("a") as dest:
        print(json.dumps(dict(event=key, epoch=time.time(), **details), allow_nan=False), file=dest)


def until_ready(label):
    good = 0
    began = time.monotonic()
    while time.time() + 90 < stop and time.monotonic() - began < 140:
        test = preflight()
        event("preflight", label=label, **test)
        if admitted(test):
            good += 1
            if good == 3:
                return True
        else:
            good = 0
            time.sleep(4)
    return False


def identity():
    for k, sig in pins.items():
        path = home / k
        check(path.stat().st_mode & 0o077 == 0 and digest(path) == sig)


def perform(row, progress):
    identity()
    label = row["label"]
    role = "current" if row["role"] == "main" else "stable"
    if not until_ready(label):
        event("hold", label=label)
        return 75
    progress["step"] = "start"
    with tempfile.TemporaryDirectory(dir=home, prefix="fixture-") as td:
        opts = dict(ENV, HOME=td, CFFIXED_USER_HOME=td, TMPDIR=td, EVERYDAY_PAUSE_DIR=td,
                    MAVERICK_CANDIDATE_CLI=str(home / role), EVERYDAY_ROUTE=row["route"],
                    EVERYDAY_REVERSED=str(row["reverse"]).lower())
        identity()
        before = pressure()
        if not nominal(before) or before["peak"] >= 75:
            event("busy-at-start", label=label)
            return 75
        raw = Path(td) / "test-output"
        args = [str(home / "workload"), "everyday::usage", "--ignored", "--exact",
                "--nocapture", "--test-threads=1"]
        samples, idle_samples, gate = [], [], []
        idle_at = allowed = reason = None
        with raw.open("xb") as log:
            start = time.time()
            event("start", **row)
            child = sp.Popen(args, cwd=home, env=opts, stdin=sp.DEVNULL, stdout=log,
                             stderr=sp.STDOUT, start_new_session=True)
            try:
                progress["step"] = "monitor"
                while child.poll() is None:
                    if idle_at is None and (Path(td) / "no-traffic").exists():
                        idle_at = time.time()
                        event("paused", label=label)
                    if idle_at and not allowed and time.time() - idle_at >= 12:
                        if time.time() - start > 51 or time.time() > stop:
                            reason = "host-not-ready"
                            break
                        gate.append(preflight())
                        if len(gate) < 3 or not all(map(admitted, gate[-3:])):
                            continue
                        allowed = time.time()
                        (Path(td) / "resume-traffic").touch(exist_ok=False)
                        event("resuming", label=label, observed_wait=allowed - idle_at)
                    try:
                        child.wait(.65 if allowed else 1.15)
                    except sp.TimeoutExpired:
                        v = monitor(child.pid)
                        if idle_at and not allowed:
                            idle_samples.append(v)
                            continue
                        samples.append(v)
                        if not v["ok"]:
                            reason = "interference"
                            break
                        if time.time() - start > 65 or time.time() > stop:
                            reason = "time"
                            break
            finally:
                progress.update(step="reap", reason=reason)
                try:
                    remaining, signalled = reap(child, label)
                finally:
                    progress["driver_rc"] = child.returncode
                if remaining and reason is None:
                    reason = "residual-group"
                finish = time.time()
                progress.update(step="monitor", group_empty=True, reason=reason)
        progress["step"] = "export"
        invalid = False
        try:
            valid = export_events(raw, output / (label + ".log"))
            if child.returncode == 0 and not valid:
                invalid = True
                reason = reason or "export-invalid"
        except (ValueError, TypeError, OverflowError):
            valid = False
            invalid = True
            reason = reason or "export-invalid"
        progress["reason"] = reason
    progress.update(step="final-check", fixture_removed=not Path(td).exists())
    after = pressure()
    identity()
    quiet = not reason and nominal(after) and before["pages"] == after["pages"] and after["peak"] < 75
    check(not Path(td).exists())
    store(output / (label + ".json"),
          dict(row=row, driver=pins["workload"], cli=pins[role], start=start, end=finish,
               elapsed=finish - start, before=before, after=after, observations=samples,
               paused=idle_at, allowed=allowed, gate=gate, idle_samples=idle_samples,
               reason=reason, rc=child.returncode, quiet=quiet, group_empty=True, fixture_removed=True,
               signalled=signalled, export_invalid=invalid))
    event("finish", label=label, elapsed=finish - start, quiet=quiet, rc=child.returncode,
          reason=reason, peak=max([s["peak"] for s in samples] or [None]))
    if reason in ("time", "residual-group"):
        return 77
    # Interference can coincide with a failure. Only a signal sent by this
    # observer may explain a nonzero exit before continuing to another row.
    controlled = signalled and child.returncode in (-signal.SIGTERM, -signal.SIGKILL)
    if invalid or (child.returncode != 0 and not controlled):
        return 1
    if reason in ("interference", "host-not-ready") or (not quiet and not child.returncode):
        return 76
    return int(child.returncode != 0 or not valid)


def run():
    series = schedule()
    store(output / "equal-schedule.json", series)
    event("plan", positions=len(series), stop=stop, pins=list(pins.values()), deadline=deadline)
    interference = completed = 0
    for i, row in enumerate(series):
        if row["slot"] == 1 and stop - time.time() < 260:
            event("short-budget", next=i, remaining=deadline - time.time())
            return 78
        progress = dict(label=row["label"], step="preflight", driver_rc=None,
                        group_empty=None, reason=None, fixture_removed=None)
        try:
            result = perform(row, progress)
        except Exception:
            store(output / "failure.json", progress)
            print("Stopped at", progress["label"], progress["step"], flush=True)
            return 1
        print("Application window", row["label"], "result", result, flush=True)
        if result == 0:
            completed += 1
            interference = 0
        else:
            event("stopped-position", label=row["label"], code=result)
            if result != 76:
                return result
            interference += 1
            if interference >= 3:
                event("sustained-interference")
                return result
            time.sleep(5)
    event("series-complete", planned=len(series), valid=completed, excluded=len(series) - completed)
    return 0


def abort(*_):
    for sig in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
        signal.signal(sig, signal.SIG_IGN)
    raise InterruptedError()


if __name__ == "__main__":
    os.umask(0o077)
    deadline = int(os.environ["MAVERICK_VALIDATION_DEADLINE"])
    stop = deadline - 600
    check(0 < deadline - time.time() <= 3600)
    check("TOKIO_WORKER_THREADS" not in os.environ)
    home, output = [Path(p).resolve(strict=True) for p in sys.argv[1:]]
    check(not list(output.iterdir()) and home != output)
    pins = dict(workload=digest(home / "workload"), current=CURRENT, stable=STABLE)
    identity()
    store(output / "identity.json", dict(roles=pins, cpu_count=os.cpu_count(),
          revision=os.environ["MAVERICK_EXPECTED_REVISION"],
          published="c2e790491326095d832918e614a60002ad542ca6"))
    for sig in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
        signal.signal(sig, abort)
    store(output / "series.start", int(time.time()))
    code = 1
    try:
        code = run()
    finally:
        store(output / "series.end", int(time.time()))
        store(output / "series.rc", code)
    sys.exit(code)
PY
