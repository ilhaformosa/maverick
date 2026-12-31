#!/usr/bin/env bash
# Private, per-window equality labels are never exported. Only the synthetic
# test driver can select the measurement executable. No installed files change.
set +x
set -euo pipefail
umask 077
[[ $# == 1 && "${RUNNER_ENVIRONMENT:-}" == github-hosted &&
   "${MAVERICK_STAGE_INGRESS:-}" == true && "$(uname -sm)" == 'Darwin arm64' &&
   "$1" == "${RUNNER_TEMP:?}/ingress-check/driver" &&
   "${MAVERICK_BASELINE_CLI:-}" == "$RUNNER_TEMP/ingress-check/stable" &&
   -n "${MAVERICK_VALIDATION_DEADLINE:-}" && -z ${TOKIO_WORKER_THREADS+x} ]] || exit 1
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
budget=$(validation_seconds_left 570 30)
(( budget >= 240 )) || exit 124
python3 -IB - "$1" "$budget" 2>/dev/null <<'PY'
import collections
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import signal
import struct
import subprocess as sp
import sys
import tempfile
import time

driver = Path(sys.argv[1])
stock = driver.with_name("stable")
clock = time.monotonic
deadline = clock() + int(sys.argv[2])
source = Path("scripts/observations").resolve()
commit = "c2e790491326095d832918e614a60002ad542ca6"
stable_sha = "5ab4c5a518329bbbd078157d8a393a9691dd07b3439cce5b3f6a03b52c58bc8e"
udp_sha = "af66907df18639dcf4db56ca65490cabc4b27a97dbadd96f2926cca73298f016"
stage = "prepare"
status = 0
clean = True
completed = 0


def require(ok):
    if not ok:
        raise ValueError("incomplete observation")


def emit(tag, **fields):
    print(tag, json.dumps(fields, separators=(",", ":"), allow_nan=False), flush=True)


def digest(path):
    require(path.is_file() and not path.is_symlink())
    return hashlib.sha256(path.read_bytes()).hexdigest()


def expired(*_):
    raise TimeoutError()


def gone(group):
    try:
        os.killpg(group, 0)
    except ProcessLookupError:
        return True
    except PermissionError:
        return False
    return False


def run(args, env, seconds, out=None, cwd=None):
    global clean, status
    left = min(seconds, deadline - clock())
    if left <= 0:
        raise TimeoutError()
    child = sp.Popen(args, env=env, cwd=cwd, stdin=sp.DEVNULL,
                     stdout=out or sp.DEVNULL, stderr=sp.DEVNULL, start_new_session=True)
    clean = False
    try:
        status = child.wait(timeout=left)
        require(status == 0 and gone(child.pid))
    finally:
        if not gone(child.pid):
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        status = child.wait(timeout=4)
        end = clock() + 2
        while not gone(child.pid) and clock() < end:
            time.sleep(.05)
        clean = gone(child.pid)
        require(clean)


def isolated(path):
    return dict(PATH=os.environ["PATH"], HOME=str(path), TMPDIR=str(path), LC_ALL="C")


def inputs():
    require(driver.is_absolute() and not driver.parent.is_symlink() and
            os.access(driver, os.X_OK) and os.access(stock, os.X_OK) and digest(stock) == stable_sha)
    return [digest(p) for p in (driver, stock, source/"ingress.sh", source/"observer.diff",
                                source/"ingress.rs", source/"socket.diff")]


def prepare(work):
    global stage
    env = isolated(work)
    env["GIT_NO_LAZY_FETCH"] = "1"
    env["GIT_OPTIONAL_LOCKS"] = "0"
    with (work/"tests").open("xb") as out:
        run([driver, "--list", "--ignored"], env, 10, out)
    require("bulk::ingress_window: test" in (work/"tests").read_text().splitlines())
    src = work/"src"
    src.mkdir()
    with (work/"repo.tar").open("xb") as out:
        run(["git", "archive", "--format=tar", commit+"^{tree}"], env, 20, out)
    run(["tar", "-xf", work/"repo.tar", "-C", src], env, 15)
    lock = digest(src/"Cargo.lock")
    require(lock == "afc3c24d812dd6d50b2a41761616a144eb5c86504ca907fe87f7f0804af5f407")
    stage = "copy"
    # Copy just the registry entries needed by this lock. Cargo writes only
    # its private offline index, source cache and target directory.
    home = Path(os.environ.get("CARGO_HOME", Path.home()/".cargo"))
    cache = work/"cargo"
    archive, = [p for p in (home/"registry/cache").glob("*/quinn-udp-0.5.16.crate")
                if digest(p) == udp_sha]
    index = home/"registry/index"/archive.parent.name
    for part in (src/"Cargo.lock").read_text().split("[[package]]")[1:]:
        pkg = dict(re.findall(r'^(name|version|checksum) = "(.+)"$', part, re.M))
        if "checksum" not in pkg:
            continue
        name = pkg["name"].lower()
        prefix = str(len(name)) if len(name) < 3 else (
            "3/"+name[0] if len(name) == 3 else name[:2]+"/"+name[2:4])
        blob = archive.parent/(pkg["name"]+"-"+pkg["version"]+".crate")
        for f in (index/".cache"/prefix/name, blob):
            if f.is_file():
                dest = cache/f.relative_to(home)
                dest.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
                if not dest.exists():
                    shutil.copyfile(f, dest)
    dest = cache/index.relative_to(home)
    shutil.copyfile(index/"config.json", dest/"config.json")
    udp = work/"quinn-udp-0.5.16"
    run(["tar", "-xzf", archive, "-C", work], env, 10)
    for path, patch in ((udp, "socket.diff"), (src, "observer.diff")):
        run(["patch", "-s", "-f", "-F", "0", "-p1", "-i", source/patch], env, 10, cwd=path)
    shutil.copyfile(source/"ingress.rs", src/"crates/maverick-quiche/src/ingress.rs")
    stage = "build"
    env.update(CARGO_HOME=str(cache), CARGO_TARGET_DIR=str(work/"build"), CARGO_INCREMENTAL="0",
               CARGO_NET_OFFLINE="true", RUSTUP_AUTO_INSTALL="0",
               RUSTUP_HOME=os.environ.get("RUSTUP_HOME", str(Path.home()/".rustup")))
    for key in ("RUSTUP_TOOLCHAIN", "CARGO_BUILD_JOBS"):
        if key in os.environ:
            env[key] = os.environ[key]
    config = "paths="+json.dumps([str(udp)])
    with (work/"build.log").open("xb") as out:
        run(["cargo", "--config", config, "build", "--release", "--offline", "--locked",
             "-p", "maverick-cli", "--bin", "maverick", "--no-default-features",
             "--features", "experimental-h3", "--message-format=json"],
            env, min(360, deadline-clock()-36), out, src)
    observer = work/"build/release/maverick"
    built = []
    for line in (work/"build.log").read_bytes().splitlines():
        item = json.loads(line)
        if item["reason"] != "compiler-artifact":
            continue
        if item["target"]["name"] == "quinn_udp":
            require(Path(item["manifest_path"]) == udp/"Cargo.toml" and
                    "fast-apple-datapath" in item["features"])
            built.append("udp")
        if item.get("executable") == str(observer):
            require("experimental-h3" in item["features"])
            built.append("cli")
    require(sorted(built) == ["cli", "udp"] and digest(src/"Cargo.lock") == lock and
            digest(observer) != stable_sha and digest(archive) == udp_sha)
    return observer


def gaps(seq):
    result = []
    for n in sorted(seq):
        if result and result[-1][1] == n - 1 and n % 1000:
            result[-1][1] = n
        else:
            result.append([n, n])
    return result


def numbers(runs):
    if runs is None:
        return set()
    rows = runs["ranges"]
    require(runs["count"] == len(rows) and all(0 <= a <= b < 1000 for a, b in rows))
    values = {n for a, b in rows for n in range(a, b+1)}
    require(gaps(values) == rows)
    return values


def workload(path, mode):
    lines = path.read_bytes().splitlines()
    require(any(b"test result: ok. 1 passed; 0 failed;" in v for v in lines))
    def one(tag):
        row, = [v.split(tag, 1)[1] for v in lines if tag in v]
        return row
    label = {"timed": b"native_window ", "fixed": b"native_pressure ", "return": b"startup_window "}[mode]
    sample = json.loads(one(label))
    up, missing, late = set(), set(), set()
    if mode == "return":
        require(sample["case"] == "auto" and sample["order"] == 0)
        sample = sample["sample"]
    q = sample["quic"]
    if mode == "fixed":
        found = re.fullmatch(rb"(\[[0-9, ]*\]) (\[[0-9, ]*\])", one(b"ingress_ids "))
        up, missing = (set(json.loads(v)) for v in found.groups())
        require(sample["clients"] == 4 and up <= missing <= set(range(1000)) and
                sample["sent_target_reply"] == [1000, 1000-len(up), 1000-len(missing)])
        client, wire = sample["primary_udp"], sample["primary_datagrams"]
        counts = [1000, client["received"], client["queued"], wire["datagrams_sent"],
                  q["h3_finished_datagrams_received"], q["h3_to_target"],
                  1000-len(up), 1000-len(up), q["h3_from_target"], q["h3_finished_datagrams_sent"],
                  wire["datagrams_received"], client["target_replies"], client["delivered_to_socket"],
                  1000-len(missing)]
        summary = dict(short=sample["short_in_window"], late=None, recovery=None,
                       client_loss=wire["datagrams_lost"])
    else:
        timed = mode == "timed"
        if timed:
            require(sample["clients"] == 4 and sample["workload"]["burst"] == 10 and
                    not sample["workload"]["stagger"] and sample["workload"]["direction"] == "duplex" and
                    not sample["server_pauses_us"])
        else:
            require(sample["route"] == "auto" and sample["listener"] == "dual" and
                    sample["associations"] == 16 and sample["pool"]["connections_created"] == 1 and
                    sample["excluded_udp_exchanges"] == 17 and sample["duplex_probe"]["bytes_each_way"] == 4194304)
        detail = sample["delivery"]
        counts = [detail["counts"][k] for k in (
            "sent local_received local_queued client_sent server_received server_to_target at_target "
            "target_sent server_from_target server_sent client_received client_replies local_delivered at_app").split()]
        require(detail["recovery_replies"] == (4 if timed else 1))
        flow = sample["short_progress" if timed else "short"]
        require(flow["completed"] == 32)
        summary = dict(short=sample["short_in_window"] if timed else flow["in_window"],
                       late=detail["late"]["from_send"], recovery=detail["recovery_replies"],
                       client_loss=detail["transport"]["client_loss"])
        width = 4 if timed else 16
        require(len(sample["samples"]) == width and counts[0] == width * 1000)
        for i, row in enumerate(sample["samples"]):
            if timed:
                require(row["client"]["index"] == i and row["pool"]["connections_created"] == 1 and
                        row["recovery"]["udp_replies"] == 1)
            else:
                require(row["target"] == row["app"] == i)
            u = row["udp"]
            runs = u["intervals"]
            a, b, c = (numbers(runs[k]) for k in ("missing_up", "unanswered", "late"))
            require(a <= b and not b & c and u["sent_in_window"] == 1000 and
                    len(a)+u["at_target"] == len(b)+u["replies"] == 1000 and len(c) == u["over_100ms"])
            for result, values in ((up, a), (missing, b), (late, c)):
                result.update(i*1000+n for n in values)
        require(len(late) == summary["late"])
    require(all(a >= b >= 0 for a, b in zip(counts, counts[1:])) and
            counts[0]-counts[6] == len(up) and counts[6] == counts[7] and
            counts[0]-counts[-1] == len(missing))
    summary.update(path=counts, loss=q["h3_finished_datagrams_lost"],
                   drops=q["h3_packet_queue_drops"], peak=q["h3_packet_queue_peak"])
    return summary, up, missing, late


def events(path):
    require(path.is_file() and not path.is_symlink() and 16 <= path.stat().st_size <= 32000016)
    raw = path.read_bytes()
    require(raw[-8:] == b"INGRESS1" and len(raw) == 16*(1+int.from_bytes(raw[:8], "little")))
    for key, word in struct.iter_unpack("<QQ", memoryview(raw)[8:-8]):
        yield word >> 56, key, (word >> 32) & 0xffffff, word & 0xffffffff


def trace(root, mode, counts, up, missing):
    # Each sender has one outer connection. Never infer the successful members
    # of a partially accepted batch from the returned count alone.
    reverse = mode == "return"
    probes = {"timed": 4, "fixed": 0, "return": 17}[mode]
    expected_probes = collections.Counter([0xffffffff] * (1 if reverse else probes))
    if reverse:
        expected_probes.update(i*1002+1001 for i in range(16))
    probe_events = {k: collections.Counter() for k in (1, 9, 10)}
    def numbered(value):
        if value == 0xffffffff:
            return None
        owner, seq = divmod(value, 1002 if reverse else 1000)
        if reverse and seq == 1001:
            return None
        require(seq < 1000 and owner*1000+seq < counts[0])
        return owner*1000+seq
    ranks, packets, labels = {}, {}, {}
    calls = collections.Counter()
    emitted = 0
    for owner in range(1 if reverse else 4):
        queue = []
        sent = rank = left = 0
        for kind, tag, a, b in events(root/("server.bin" if reverse else f"c{owner}.bin")):
            if kind == 1:
                n = numbered(tag)
                if n is None:
                    probe_events[kind][tag] += 1
                require(a == len(queue)+1 and (reverse or n is None or n//1000 == owner))
                queue.append((n, b))
            elif kind == 2:
                require(sent == a <= b <= len(queue))
                rank += 1
                if tag in ranks:
                    require(a == b and tag not in packets)
                    ranks[tag] = None
                else:
                    ranks[tag] = [owner, rank, -1]
                if b > a:
                    chunk = queue[a:b]
                    packets[tag] = dict(size=sum(v for _, v in chunk), members=b-a, attempts=[], steps=[])
                    for n, _ in chunk:
                        if n is not None:
                            require(n not in labels)
                            labels[n] = tag
                sent = b
            elif kind == 13:
                require(a == 0 and packets[tag].pop("size") == b)
            else:
                require(kind in (3, 4, 11, 12))
                if kind == 3:
                    require(left == 0 and a > 0)
                    size, pos = a, 0
                    calls["single"] += 1
                    calls["single_full"] += int(a == b)
                else:
                    size, pos = a >> 8 & 255, a & 255
                    require(0 < size <= 32 and pos < size)
                    if pos == 0:
                        require(left == 0)
                        left, result, backend = size, b, kind
                        calls[{4: "primary", 11: "companion", 12: "background"}[kind]] += 1
                        calls["requested"] += size
                        calls["interrupted"] += a >> 16
                        if b == 0xffffffff:
                            calls["errors"] += 1
                        else:
                            calls["returned"] += b
                            calls["partial"] += int(0 < b < size)
                            calls["zero"] += int(b == 0)
                    require((size-pos, b, kind) == (left, result, backend))
                    left -= 1
                require(b == 0xffffffff or b <= size)
                if tag in packets:
                    require(ranks[tag][0] == owner)
                    packets[tag]["attempts"].append([kind, size, pos, -1 if b == 0xffffffff else b])
        require(left == 0 and sent == len(queue))
        emitted += sent
    expected, accepted = counts[9:11] if reverse else counts[3:5]
    require(emitted == expected+probes and len(labels) == expected and
            all("size" not in p and p["attempts"] for p in packets.values()))
    ahead = [[0, 0, 0] for _ in range(4)]
    received = 0
    extracted, local = set(), {}
    for kind, tag, a, b in events(root/("c0.bin" if reverse else "server.bin")):
        if kind in (9, 10):
            n = numbered(tag)
            if n is None:
                probe_events[kind][tag] += 1
            else:
                if kind == 9:
                    require(n not in extracted)
                    extracted.add(n)
                else:
                    require(reverse and n in extracted and n not in local)
                    local[n] = b
            continue
        require(kind in (5, 6, 7, 8))
        if kind == 8:
            received += b
        info = ranks.get(tag)
        if not info:
            continue
        owner, rank, origin = info
        if kind == 5:
            require(a in ((0,) if reverse else (1, 2)))
            info[2] = origin = a
        if tag in packets:
            p = packets[tag]
            sequence = (5, 6, 8) if reverse else (5, 6, 7, 8)
            require(sequence[len(p["steps"])] == kind)
            if kind == 6:
                require(a == origin)
            if kind == 8:
                p["ahead"] = max(0, ahead[owner][3-origin]-rank) if not reverse else 0
                require(b == 0 or (b == p["members"] and a >> 8 == 0 and a & 255))
            p["steps"].append((kind, a, b))
        if kind == 8 and origin >= 0:
            ahead[owner][origin] = max(ahead[owner][origin], rank)
    require(probe_events[1] == probe_events[9] == expected_probes and
            probe_events[10] == (expected_probes if reverse else {}))
    require(received == accepted+probes and len(extracted) <= accepted and extracted <= labels.keys())
    if reverse:
        require(len(local) == counts[12])
    stages = collections.Counter()
    examples = []
    for n in range(counts[0]):
        if reverse and n in up:
            continue
        lost = n in (missing if reverse else up)
        tag = labels.get(n)
        if tag is None:
            require(lost)
            stages["not_emitted"] += 1
            examples.append([n, 0, -1, 0, 0, 0, [], -1, -1, -1])
            continue
        p = packets[tag]
        attempts, steps = p["attempts"], p["steps"]
        full = sum(size == ret for _, size, _, ret in attempts)
        partial = any(kind != 3 and 0 < ret < size for kind, size, _, ret in attempts)
        require(full <= 1 and (lost or full or partial))
        state = 2 if partial else int(bool(full))
        origin = ranks[tag][2]
        ahead_by = p.get("ahead", 0)
        if not steps:
            boundary = 1
        else:
            last, result, increment = steps[-1]
            if last == 5:
                boundary = 2
            elif last == 6:
                boundary = 3
            elif last == 7:
                boundary = 4+result
            elif not increment:
                boundary = 8
            elif n not in extracted:
                boundary = 9
            elif reverse and n not in local:
                boundary = 10
            else:
                boundary = 11
        if origin in (1, 2):
            socket = "primary" if origin == 1 else "companion"
            stages[socket] += 1
            stages[socket+"_ahead"] += int(ahead_by > 0)
            stages[socket+"_max"] = max(stages[socket+"_max"], ahead_by)
        stages["full"] += int(state == 1)
        stages["partial"] += int(state == 2)
        if lost:
            stages["missing"] += 1
            quic = [result >> 8, result & 255, increment] if steps and last == 8 else [-1, -1, -1]
            examples.append([n, boundary, origin, state, p["members"], ahead_by, attempts, *quic])
        else:
            require(boundary == 11)
    return dict(calls=dict(calls), stages=dict(stages), extracted=len(extracted),
                local=len(local) if reverse else None), examples


def numeric(value):
    if isinstance(value, dict):
        return all(re.fullmatch("[a-z_]+", k) and numeric(v) for k, v in value.items())
    if isinstance(value, list):
        return all(numeric(v) for v in value)
    return value is None or type(value) is int and -1 <= value <= 0xffffffff


def measure(work, exe, mode, observed):
    global stage
    with tempfile.TemporaryDirectory(dir=work) as name:
        root = Path(name)
        env = isolated(root)
        env.update(MAVERICK_CANDIDATE_CLI=str(exe), MAVERICK_INGRESS_CASE=mode)
        if observed:
            env.update(MAVERICK_INGRESS_DIR=name, MAVERICK_INGRESS_SALT=str(secrets.randbits(64)))
        stage = "run"
        log = root/"window.log"
        with log.open("xb") as out:
            run([driver, "--exact", "bulk::ingress_window", "--ignored", "--nocapture",
                 "--test-threads=1"], env, 32, out)
        stage = "delivery"
        left = min(20, deadline-clock())
        if left <= 0:
            raise TimeoutError()
        signal.setitimer(signal.ITIMER_REAL, left)
        try:
            data, up, missing, late = workload(log, mode)
            detail = []
            if observed:
                stage = "decode"
                observation, detail = trace(root, mode, data["path"], up, missing)
                data.update(observation)
            groups = dict(up=gaps(up), missing=gaps(missing), late=gaps(late), evidence=detail)
            require(numeric(data) and numeric(groups))
        finally:
            signal.setitimer(signal.ITIMER_REAL, 0)
        stage = "remove"
    require(not root.exists())
    return data, groups


for sig in (signal.SIGHUP, signal.SIGTERM, signal.SIGINT, signal.SIGALRM):
    signal.signal(sig, expired)
work = None
try:
    pins = inputs()
    with tempfile.TemporaryDirectory(prefix="ingress-", dir=driver.parent.parent) as folder:
        work = Path(folder).resolve()
        observer = prepare(work)
        sha = digest(observer)
        emit("ingress_begin", stable=stable_sha, observer=sha, driver=pins[0], source=commit,
             script=pins[2:], windows=12)
        cases = ("timed", "fixed", "return")
        for position in (1, 2, 3, 4):
            observed = position in (2, 3)
            for mode in (cases if position % 2 else reversed(cases)):
                stage = "identity"
                if clock()+3*(12-completed) >= deadline:
                    raise TimeoutError()
                require(inputs() == pins and digest(observer) == sha)
                data, groups = measure(work, observer if observed else stock, mode, observed)
                stage = "export"
                for kind, rows in groups.items():
                    for i in range(0, len(rows), 32):
                        block = rows[i:i+32]
                        require(len(json.dumps(block)) < 9000)
                        emit("ingress_detail", index=completed, kind=kind, offset=i, rows=block)
                emit("ingress", index=completed, position=position, mode=mode,
                     observed=int(observed), clean=clean, parts={k: len(v) for k, v in groups.items()},
                     **data)
                completed += 1
        stage = "cleanup"
        require(inputs() == pins and digest(observer) == sha)
    require(not work.exists() and clean and completed == 12)
    emit("ingress_complete", windows=completed, clean=True, removed=True)
except BaseException as exc:
    timed_out = isinstance(exc, (TimeoutError, sp.TimeoutExpired))
    emit("ingress_incomplete", stage=stage, windows=completed, status=status, clean=clean,
         timeout=timed_out, removed=work is None or not work.exists())
    sys.exit(124 if timed_out else 1)
PY
