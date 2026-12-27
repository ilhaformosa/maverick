#!/usr/bin/env bash
# Run from the repository root with the already built native H3 test driver.
# Both the driver and the temporary observer use only synthetic loopback traffic.
set +x
set -euo pipefail
umask 077
export LC_ALL=C
exec 3>&1 >/dev/null 2>&1

commit=64a1f5b51a0acbf2308069c209b0857559842fbc
stock_sha=c17ad1c745093720bd9b98fe0a0073f5b94fbe1bba873d28cbab263e733eeb81
udp_sha=af66907df18639dcf4db56ca65490cabc4b27a97dbadd96f2926cca73298f016
stage=1
completed=0
work=
finish() {
  local status=$?
  trap - EXIT
  trap '' HUP TERM INT
  if [[ -n "$work" ]]; then
    rm -rf "$work" || status=1
    (( $(date +%s) < handoff )) || status=124
  fi
  if (( status != 0 )); then
    printf 'ingress_incomplete {"stage":%d,"windows":%d,"exit":%d}\n' \
      "$stage" "$completed" "$status" >&3
  else
    printf 'ingress_complete {"windows":%d}\n' "$completed" >&3
  fi
  exit "$status"
}
trap finish EXIT
trap 'exit 130' HUP TERM INT

[[ $# == 1 && "$1" == /* && -f "$1" && -x "$1" && "$(uname -sm)" == "Darwin arm64" ]] || exit 1
driver=$1
stock=${MAVERICK_BASELINE_CLI:-}
reserve=${MAVERICK_INTERVAL_RESERVE:-}
[[ "$stock" == /* && -f "$stock" && -x "$stock" && -z "${TOKIO_WORKER_THREADS+x}" ]] || exit 1
[[ "${RUNNER_TEMP:-}" == /* && -d "$RUNNER_TEMP" && -w "$RUNNER_TEMP" ]] || exit 1
[[ "$reserve" =~ ^(0|[1-9][0-9]{0,3})$ && -n "${MAVERICK_VALIDATION_DEADLINE:-}" ]] || exit 1
# Keep the caller's remaining tasks separate from the cleanup allowance.
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
start=$(date +%s)
available=$(validation_seconds_left 570 "$((reserve + 30))")
handoff=$((MAVERICK_VALIDATION_DEADLINE - reserve))
stop=$((start + available))
until_stage=$stop
(( available >= 240 )) || exit 124

here=$(cd "$(dirname "$0")" && pwd -P)
temp=$(cd "$RUNNER_TEMP" && pwd -P)
work=$(mktemp -d "$temp/ingress.XXXXXXXX")
home=${CARGO_HOME:-$HOME/.cargo}
perl_bin=$(command -v perl)
cargo_bin=$(command -v cargo)

# Bound the process group, including compilers or fixture children.
bounded() {
  local seconds=$1 left
  shift
  left=$((until_stage - $(date +%s)))
  (( left > 0 )) || return 124
  if (( left < seconds )); then seconds=$left; fi
  # shellcheck disable=SC2016
  "$perl_bin" -MPOSIX -e '
    my $limit = shift;
    my $pid = fork();
    exit 127 unless defined $pid;
    if (!$pid) {
      defined(POSIX::setsid()) or exit 127;
      exec { $ARGV[0] } @ARGV;
      exit 127;
    }
    $SIG{INT} = $SIG{HUP} = $SIG{TERM} = $SIG{ALRM} = sub {
      kill("TERM", -$pid) || kill("TERM", $pid);
      select undef, undef, undef, 0.3;
      kill("KILL", -$pid);
      waitpid($pid, 0);
      exit 124;
    };
    alarm $limit;
    waitpid($pid, 0);
    my $status = $?;
    alarm 0;
    kill("KILL", -$pid) if $status;
    exit(($status & 127) ? 128 + ($status & 127) : $status >> 8);
  ' "$seconds" "$@" 3>&-
}

digest() { shasum -a 256 <"$1" | awk '{print $1}'; }
inputs() {
  shasum -a 256 "$driver" "$stock" "$here"/{ingress.sh,observer.diff,socket.diff,ingress.rs} \
    "$cargo_bin" "$(command -v rustc)" "$perl_bin" "$(command -v jq)" "$(command -v patch)" \
    | awk '{print $1}'
}
[[ "$(digest "$stock")" == "$stock_sha" ]] || exit 1
identities=$(inputs)
bounded 10 env -i PATH="$PATH" HOME="$work" TMPDIR="$work" \
  "$driver" --list --ignored >"$work/tests"
grep -Fxq 'bulk::ingress_window: test' "$work/tests"
grep -Fxq 'bulk::decode_ingress: test' "$work/tests"

stage=2
src="$work/source"
udp="$work/quinn-udp-0.5.16"
mkdir "$src"
GIT_NO_LAZY_FETCH=1 bounded 20 git archive --format=tar "${commit}^{tree}" |
  tar -xf - -C "$src"
lock=$(digest "$src/Cargo.lock")
grep -Fxq "checksum = \"$udp_sha\"" "$src/Cargo.lock"
archive=
for file in "$home"/registry/cache/*/quinn-udp-0.5.16.crate; do
  if [[ -f "$file" && "$(digest "$file")" == "$udp_sha" ]]; then
    archive=$file
    break
  fi
done
[[ -n "$archive" ]] || exit 1
tar -xzf "$archive" -C "$work"
(cd "$udp" && patch -s -f -F 0 -p1 <"$here/socket.diff")
(cd "$src" && patch -s -f -F 0 -p1 <"$here/observer.diff")
cp "$here/ingress.rs" "$src/crates/maverick-quiche/src/ingress.rs"

stage=3
# Leave at least three seconds per window for traffic, recovery and readout.
until_stage=$((stop - 32 * 3))
# The path override preserves the lock. Require the compiled local crate.
config=$(jq -nr --arg dir "$udp" '"paths=" + ([$dir] | tojson)')
build_env=(env -i PATH="$PATH" HOME="$HOME" TMPDIR="$work" LC_ALL=C CARGO_HOME="$home"
  RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" RUSTUP_AUTO_INSTALL=0
  CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 CARGO_TARGET_DIR="$work/build")
if [[ -n "${CARGO_BUILD_JOBS:-}" ]]; then build_env+=(CARGO_BUILD_JOBS="$CARGO_BUILD_JOBS"); fi
if [[ -n "${RUSTUP_TOOLCHAIN:-}" ]]; then build_env+=(RUSTUP_TOOLCHAIN="$RUSTUP_TOOLCHAIN"); fi
(
  cd "$src"
  bounded 360 "${build_env[@]}" "$cargo_bin" --config "$config" build --release --offline --locked \
    -p maverick-cli --bin maverick --no-default-features --features experimental-h3 --message-format=json
) >"$work/build.log"
observer="$work/build/release/maverick"
[[ -x "$observer" && "$(digest "$src/Cargo.lock")" == "$lock" ]] || exit 1
jq -es --arg udp "$udp/Cargo.toml" --arg cli "$observer" '
  [.[] | select(.reason == "compiler-artifact")] as $built |
  ([$built[] | select(.target.name == "quinn_udp" and .manifest_path == $udp and
      (.features | index("fast-apple-datapath") != null))] | length) == 1 and
  [$built[] | select(.target.name == "maverick" and .target.kind == ["bin"] and
      (.features | index("experimental-h3") != null)) | .executable] == [$cli]
' "$work/build.log"
observer_sha=$(digest "$observer")
[[ "$observer_sha" != "$stock_sha" && "$(inputs)" == "$identities" ]] || exit 1

# Rebuild the public row from approved numbers only. The boundary index
# follows the order below. Input 1 is primary, 2 companion and 0 unknown.
publish() {
  jq -cenR --argjson position "$position" --argjson run "$repeat" --argjson auto "$auto" \
    --argjson stagger "$stagger" --argjson observed "$observed" '
    def num:
      if type == "number" and floor == . and . >= -1 and . <= 4294967295
      then . else error("invalid count") end;
    def code($names): . as $v | ($names | index($v)) // error("unknown stage");
    def counters($names):
      . as $source | reduce $names[] as $key ({};
        if $source | has($key) then .[$key] = ($source[$key] | num) else . end);
    ["before_quic_queue","before_socket_read","before_take","before_route",
      "route_slots","route_bytes","route_closed","before_quic","no_datagram_advance","after_quic"] as $path |
    [inputs | select(startswith("ingress ")) | ltrimstr("ingress ") | fromjson] |
    select(length == 1) | .[0] |
    select(.recovery == 4 and (.clients | length) == 4) |
    {position:$position, run:$run, auto:$auto, stagger:$stagger, observed:$observed,
      local:(.local|num), queued:(.queued|num), submitted:(.submitted|num), received:(.received|num),
      to_target:(.to_target|num), from_target:(.from_target|num), server_sent:(.server_sent|num),
      client_received:(.client_received|num), client_replies:(.client_replies|num),
      local_delivered:(.local_delivered|num), short_p95_us:(.short_p95_us|num),
      short_p99_us:(.short_p99_us|num), short_over_100ms:(.short_over_100ms|num),
      late:(.late|num), short:(.short|num), recovery:4, kbps:(.kbps|num), drops:(.drops|num),
      clients:[.clients[] | {at_target:(.at_target|num), replies:(.replies|num),
        first_due_us:(.first_due_us|num), first_sent_us:(.first_sent_us|num),
        up:(.up|num), down:(.down|num), kbps:(.kbps|num), queue_full:(.queue_full|num),
        quic_loss:(.quic_loss|num), first_missing:[.first_missing[]|num]}]} +
    (if $observed == 0 then {} else
      {client_sends:(.client_sends|counters(["batches","interrupts","requested","returned","errors",
                                            "partial","single","single_full"])),
       first_ten:(.first_ten|counters(["full","partial_batch","not_full","unread","primary",
                                       "companion","at_quic","max_other_input_ahead","before_quic_queue"])),
       startup:[.startup[]|map(num)], gaps:(.gaps|counters($path)),
       examples:[.examples[] | {client:(.client|num), number:(.number|num), boundary:(.boundary|code($path)),
         input:(.input|code([null,"primary","companion"])), send:(.send|code([null,"full","partial_batch","not_full"])),
         members:((.members // -1)|num), other_input_ahead:((.other_input_ahead // -1)|num),
         packet_advance:((.packet_advance // -1)|num), result:((.result // -1)|num),
         datagrams:((.datagrams // -1)|num),
         attempts:[.attempts[]? | [ (.[0]|code(["bytes","batch"])), (.[1]|num), (.[2]|num), (.[3]|num) ]]}]}
     end)
  ' "$window/decode.log"
}

measure() {
  stage=4
  # Do not start more windows if even the transfer and recovery time is gone.
  (( stop - $(date +%s) >= (32 - completed) * 3 )) || exit 124
  window=$(mktemp -d "$work/window.XXXXXXXX")
  local -a fixture=(env -i PATH="$PATH" HOME="$window" TMPDIR="$window" LC_ALL=C
    MAVERICK_INGRESS_ROUTE="$route" MAVERICK_INGRESS_STAGGER="$stagger" MAVERICK_OBSERVED="$observed")
  # Generate a fresh equality salt only inside the isolated fixture.
  # shellcheck disable=SC2016
  bounded 32 "${fixture[@]}" MAVERICK_CANDIDATE_CLI="$cli" /bin/bash -c '
    set -euo pipefail
    if [[ "$MAVERICK_OBSERVED" == 1 ]]; then
      salt=$(od -An -N8 -tu8 /dev/urandom | tr -d "[:space:]")
      [[ "$salt" =~ ^[0-9]+$ ]] || exit 1
      export MAVERICK_INGRESS_DIR="$TMPDIR" MAVERICK_INGRESS_SALT="$salt"
    fi
    exec "$1" --exact bulk::ingress_window --ignored --nocapture --test-threads=1
  ' ingress "$driver" >"$window/window.log"
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$window/window.log"
  jq -enR --arg route "$route" --argjson stagger "$stagger" '
    [inputs | capture("native_window (?<row>[{].*[}])$").row | fromjson] |
    length == 1 and .[0].requested == $route and .[0].workload.stagger == ($stagger == 1)
  ' "$window/window.log"

  stage=5
  bounded 20 "${fixture[@]}" MAVERICK_INGRESS_INPUT="$window" "$driver" \
    --exact bulk::decode_ingress --ignored --nocapture --test-threads=1 >"$window/decode.log"
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$window/decode.log"
  local row
  row=$(publish)
  rm -rf "$window"
  (( $(date +%s) < until_stage )) || exit 124
  completed=$((completed + 1))
  printf 'ingress %s\n' "$row" >&3
}

# Each executable gets both case orders. Run each case twice together.
for position in 1 2 3 4; do
  case "$position" in
    1|4) observed=0; cli=$stock ;;
    2|3) observed=1; cli=$observer ;;
  esac
  cases=(0 1 2 3)
  if (( position % 2 == 0 )); then cases=(3 2 1 0); fi
  until_stage=$(( $(date +%s) + 90 ))
  if (( until_stage > stop )); then until_stage=$stop; fi
  for mode in "${cases[@]}"; do
    auto=$((mode / 2))
    stagger=$((mode % 2))
    route=h3
    if (( auto )); then route=auto; fi
    for repeat in 1 2; do measure; done
  done
  stage=6
  [[ "$(digest "$observer")" == "$observer_sha" && "$(inputs)" == "$identities" ]] || exit 1
done
(( completed == 32 && $(date +%s) < stop )) || exit 124
