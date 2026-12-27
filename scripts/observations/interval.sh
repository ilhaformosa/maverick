#!/usr/bin/env bash
# Optional one-shot diagnostic after the regular Linux native checks.
# Supply the existing H3 driver via bash from the checked-out root, with the
# enclosing deadline (epoch seconds) and the reserve for remaining checks.
# No retries, package replacement, uploads, cache saves or performance gates.
set -euo pipefail
umask 077
start=$(date +%s)
root=$(pwd -P)
driver=$1
[[ "$driver" == /* && -x "$driver" ]]
patch=$(realpath "$(dirname "$0")/interval.patch")
[[ ${RUNNER_OS:-} == Linux && ${MAVERICK_PILOT_TARGET:-} == x86_64-unknown-linux-gnu ]]
[[ -z ${TOKIO_WORKER_THREADS+x} && -z ${MAVERICK_ROLE_COMPARISON+x} ]]
[[ -d "${RUNNER_TEMP:?}" && "$RUNNER_TEMP" == /* && -f "$patch" ]]
revision=$(git rev-parse HEAD)
[[ $revision == "${MAVERICK_EXPECTED_REVISION:?}" ]]
: "${MAVERICK_VALIDATION_DEADLINE:?}"
reserve=${MAVERICK_INTERVAL_RESERVE:?}
[[ $reserve =~ ^[1-9][0-9]{0,3}$ ]]
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
budget=$(validation_seconds_left 360 "$((reserve + 30))")
(( budget == 360 )) || { echo 'interval_unavailable insufficient_budget'; exit 124; }

work=$(mktemp -d "$RUNNER_TEMP/interval.XXXXXXXX")
finish() {
  local status=$?
  rm -rf -- "$work" || status=1
  printf 'interval_finish {"status":%s,"seconds":%s}\n' "$status" "$(($(date +%s)-start))"
  exit "$status"
}
trap finish EXIT
timeout --kill-after=5s "$budget" bash -euo pipefail -s -- "$root" "$work" "$patch" "$revision" "$((start+budget))" "$driver" <<'PROBE'
root=$1 work=$2 patch=$3 revision=$4 end=$5 driver=$6
exec 2>"$work/diagnostics"
hash() { sha256sum "$1" | cut -d ' ' -f 1; }
printf 'interval_prepare {"revision":"%s","patch":"%s"}\n' "$revision" "$(hash "$patch")"
echo 'interval_stage source'
mkdir "$work/source" "$work/cargo"
git archive "$revision^{tree}" | tar -x -C "$work/source"
cd "$work/source"
git apply --whitespace=error "$patch"
# Copy the warmed release and registry without hard links to either.
echo 'interval_stage dependencies'
cp -a --reflink=auto "${CARGO_HOME:-$HOME/.cargo}/registry" "$work/cargo/"
cp -a --reflink=auto "${MAVERICK_PILOT_BUILD_DIR:-$root/target/pilot-artifact}" "$work/pilot"
export CARGO_HOME="$work/cargo" CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 TMPDIR="$work"
opts=(--frozen -p maverick-cli --no-default-features --features experimental-h3 --message-format=json-render-diagnostics)
artifact() {
  jq -ers --arg name "$1" --arg kind "$2" '
    [.[] | select(.reason=="compiler-artifact" and .target.name==$name and
      .target.kind==[$kind] and .executable!=null and .fresh==false and
      (.profile.test==($kind=="test"))) | .executable] |
    if length==1 then .[0] else error("missing or ambiguous rebuilt executable") end'
}
echo "interval_stage build after ${SECONDS}s"
cli=$(
  # Match the native dependency flags. The new binary stays in this scratch tree.
  flags=${CARGO_ENCODED_RUSTFLAGS:-}
  maps=''
  while read -r src; do
    flags+="${flags:+$'\x1f'}--remap-path-prefix=$src=<workspace>"
    maps+="${maps:+ }-ffile-prefix-map=$src=maverick-src"
  done < <(printf '%s\n' "$root" "$RUNNER_TEMP/maverick-stable-rehearsal/source" | sort)
  export CARGO_ENCODED_RUSTFLAGS="$flags"$'\x1f'"--remap-path-prefix=$HOME=<home>"
  maps+=" -ffile-prefix-map=$HOME=build-home"
  export CFLAGS="${CFLAGS:+$CFLAGS }$maps" CXXFLAGS="${CXXFLAGS:+$CXXFLAGS }$maps"
  cargo build "${opts[@]}" --release --target "$MAVERICK_PILOT_TARGET" --target-dir "$work/pilot" \
    2>"$work/release-errors" | artifact maverick bin
)
[[ $cli == "$work/pilot/$MAVERICK_PILOT_TARGET/release/maverick" && -x $cli ]]
echo "interval_stage driver after ${SECONDS}s"
"$driver" --list --ignored >"$work/tests"
grep -Fxq "bulk::role_comparison: test" "$work/tests"
sha=$(hash "$cli")
driver_sha=$(hash "$driver")
# A A for repeatability. The final six independent process groups are
# held back for reversed-order review on the same host.
order=AACIAAICICAACI
printf 'interval_start {"cli":"%s","driver":"%s","order":"%s","holdout_from":9}\n' "$sha" "$driver_sha" "$order"
stop=$(($(date +%s)+150))
(( stop+8 < end )) || { echo 'interval_unavailable build_overrun'; exit 124; }
host=''
for ((i=0; i<${#order}; i++)); do
  mode=${order:i:1}
  slot=$((i+1))
  obs="$work/observations-$slot"
  mkdir "$obs"
  log="$work/log-$slot"
  printf 'interval_position {"slot":%s,"mode":"%s"}\n' "$slot" "$mode"
  left=$((stop-$(date +%s)-3))
  (( left > 0 )) || exit 124
  rc=0
  MAVERICK_CANDIDATE_CLI="$cli" MAVERICK_ROLE_COMPARISON="$mode" MAVERICK_INTERVAL_OBSERVATIONS="$obs" \
    timeout --kill-after=2s "$left" "$driver" --exact bulk::role_comparison --ignored --nocapture \
    --test-threads=1 >"$log" 2>&1 || rc=$?
  # Preserve every completed measurement, including adverse and partial runs.
  # Never copy raw child output or process identifiers to the public log.
  jq -Rr --argjson slot "$slot" --arg mode "$mode" '
    capture("role_(?<work>begin|four|profile|fixed|auto|complete) (?<data>[{].*[}])$") |
    "interval_sample " + ({$slot,$mode,work:.work,sample:(.data|fromjson)} | tojson)' "$log"
  (( rc == 0 )) || exit "$rc"
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$log"
  jq -eRn --arg mode roles --arg direction "$mode" --arg executable "$sha" \
    -f scripts/summarize-h3.jq "$log" >/dev/null
  n=$(jq -eRn '[inputs | capture("role_(?:begin|complete) (?<data>.*)$").data | fromjson] |
    select(length==2 and .[0].debug_assertions==true and all(.[]; .host.os=="linux")) |
    map(.host.available_parallelism) | unique | select(length==1 and .[0]>=2) | .[0]' "$log")
  [[ $n =~ ^[0-9]+$ && $n == "${host:-$n}" ]]
  host=$n
  fixed=1 auto=1 interval=default
  if [[ $mode == A ]]; then fixed=2 auto=$host; fi
  if [[ $mode == I ]]; then interval=31; fi
  observed=$(LC_ALL=C sort "$obs"/* | uniq -c | awk '{$1=$1; print}')
  [[ $observed == "$(printf '1 client auto %s %s\n6 client fixed %s %s\n1 server auto %s default\n3 server fixed 2 default' \
      "$auto" "$interval" "$fixed" "$interval" "$host")" ]]
  printf 'interval_checked {"slot":%s,"client_fixed":%s,"client_auto":%s,"client_interval":"%s","server_fixed":2,"server_auto":%s}\n' \
    "$slot" "$fixed" "$auto" "$interval" "$host"
done
[[ $(hash "$driver") == "$driver_sha" && $(hash "$cli") == "$sha" ]]
(( $(date +%s) <= stop )) || exit 124
PROBE
