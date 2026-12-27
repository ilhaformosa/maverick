#!/usr/bin/env bash
# Use the same published CLI for every receive-capacity comparison.
# Only the test application's loopback sockets request a different size.
set -euo pipefail
umask 077
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 2 && -x "$1" && -x "$2" && $1 == /* && $2 == /* && -z ${TOKIO_WORKER_THREADS+x} ]] || exit 1
[[ ${MAVERICK_VALIDATION_DEADLINE:-} =~ ^[1-9][0-9]{0,9}$ ]] || exit 1
driver="$1"
cli="$2"
hash() { shasum -a 256 <"$1" | awk '{print $1}'; }
driver_sha=$(hash "$driver")
cli_sha=$(hash "$cli")
groups=(
  'buffer-split'
  'buffer-one,buffer-one-spread,buffer-reader,buffer-reader-spread,buffer-split,buffer-split-spread,buffer-many,buffer-many-spread'
  'buffer-many-spread,buffer-many,buffer-split-spread,buffer-split,buffer-reader-spread,buffer-reader,buffer-one-spread,buffer-one'
  'buffer-split,buffer-many,buffer-one,buffer-reader,buffer-many-spread,buffer-split-spread,buffer-reader-spread,buffer-one-spread'
)
if [[ $(uname -s) == Darwin ]]; then
  [[ ${MAVERICK_RECEIVE_SMOKE:-} == 1 ]] || exit 1
  groups=('buffer-split,buffer-many-spread,buffer-reader-spread,buffer-one')
else
  [[ $(uname -s) == Linux && -z ${MAVERICK_RECEIVE_SMOKE+x} ]] || exit 1
fi
report=$(mktemp "${RUNNER_TEMP:?}/receive.XXXXXXXX")
start=$SECONDS
finish() {
  local result=$?
  trap - EXIT
  rm -f "$report"
  printf 'receive_finish {"exit":%d,"seconds":%d}\n' "$result" "$((SECONDS-start))"
  exit "$result"
}
trap finish EXIT
printf 'receive_programs {"driver":"%s","cli":"%s"}\n' "$driver_sha" "$cli_sha"
for index in "${!groups[@]}"; do
  # Start with the independent sender and reader alone. The later passes
  # reverse and rotate the cases, including the staggered send controls.
  cases=${groups[$index]}
  blocks=1
  count=32
  if [[ ${MAVERICK_RECEIVE_SMOKE:-} == 1 ]]; then
    count=16
  elif (( index == 0 )); then
    blocks=2
    count=8
  fi
  budget=$(validation_seconds_left "$((420 - SECONDS + start))" 90)
  (( budget >= count * 14 / 10 + 20 )) || exit 124
  printf 'receive_position {"index":%d,"cases":"%s"}\n' "$index" "$cases"
  result=0
  MAVERICK_BASELINE_CLI="$cli" MAVERICK_CANDIDATE_CLI="$cli" MAVERICK_STARTUP_PAIR=same \
    MAVERICK_STARTUP_CASES="$cases" MAVERICK_STARTUP_BLOCKS="$blocks" \
    timeout -k 5 "$budget" "$driver" --exact bulk::startup_controls --ignored --nocapture \
      --test-threads=1 >"$report" 2>&1 || result=$?
  # Keep fixture data separate from the release windows. No raw process logs.
  jq -Rr '
    capture("(?:startup_(?<stage>begin|before|after|aborted|failure|failure_end|complete)|buffer_(?<record>window)) (?<row>\\{.*\\})$")
    | (.row | fromjson) as $r
    | if ($r|type) != "object" then error("invalid record")
      else "receive_" + (.stage // .record) + " " + ($r|tojson) end
  ' "$report"
  if (( result != 0 )); then exit "$result"; fi
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$report"
  [[ $(grep -c 'buffer_window {' "$report") == "$count" ]] || exit 1
  jq -eRn --argjson count "$count" '
    [inputs | capture("startup_complete (?<row>\\{.*\\})$").row | fromjson]
    | length == 1 and .[0].windows == $count
      and (.[0].comparable | type == "number" and . >= 0 and . <= $count)
  ' "$report" >/dev/null
done
[[ $(hash "$cli") == "$cli_sha" && $(hash "$driver") == "$driver_sha" ]] || exit 1
