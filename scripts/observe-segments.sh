#!/usr/bin/env bash
# On the Linux research PR, use the same published CLI in both positions.
# Keep the single-interval control on both sides of the longer trials.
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
durations=(1400 4200 4200 1400)
if [[ $(uname -s) == Darwin ]]; then
  [[ ${MAVERICK_SEGMENTS_SMOKE:-} == 1 ]] || exit 1
  durations=("${durations[@]:0:2}")
else
  [[ $(uname -s) == Linux && -z ${MAVERICK_SEGMENTS_SMOKE+x} ]] || exit 1
fi
report=$(mktemp "${RUNNER_TEMP:?}/segments.XXXXXXXX")
start=$SECONDS
finish() {
  local result=$?
  trap - EXIT
  rm -f "$report"
  printf 'segments_finish {"exit":%d,"seconds":%d}\n' "$result" "$((SECONDS-start))"
  exit "$result"
}
trap finish EXIT
printf 'segments_programs {"driver":"%s","cli":"%s"}\n' "$driver_sha" "$cli_sha"
for index in "${!durations[@]}"; do
  # Open in order. Vary only submission order, with a new permutation in
  # the second block. Reverse the case list for the return pass.
  cases=fair-forward,fair-spawn,fair-shuffle-spawn
  blocks=2
  count=24
  if [[ ${MAVERICK_SEGMENTS_SMOKE:-} == 1 ]]; then
    cases=fair-shuffle-spawn
    blocks=1
    count=4
  elif (( index >= 2 )); then
    cases=fair-shuffle-spawn,fair-spawn,fair-forward
  fi
  shape="16:${durations[$index]}:down:tcp"
  budget=$(validation_seconds_left "$((480 - SECONDS + start))" 90)
  (( budget >= count * durations[index] / 1000 + 20 )) || exit 124
  printf 'segments_position {"index":%d,"shape":"%s"}\n' "$index" "$shape"
  result=0
  MAVERICK_BASELINE_CLI="$cli" MAVERICK_CANDIDATE_CLI="$cli" MAVERICK_STARTUP_PAIR=same \
    MAVERICK_STARTUP_CASES="$cases" MAVERICK_STARTUP_BLOCKS="$blocks" MAVERICK_FAIRNESS="$shape" \
    timeout -k 5 "$budget" "$driver" --exact bulk::startup_controls --ignored --nocapture \
      --test-threads=1 >"$report" 2>&1 || result=$?
  # Keep fixture data separate from the release windows. No raw process logs.
  jq -Rr '
    capture("startup_(?<type>begin|before|window|after|aborted|failure|failure_end|complete) (?<row>\\{.*\\})$")
    | (.row | fromjson) as $r
    | if ($r|type) != "object" then error("invalid record")
      else "segments_" + .type + " " + ($r|tojson) end
  ' "$report"
  if (( result != 0 )); then exit "$result"; fi
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$report"
  [[ $(grep -c 'startup_window {' "$report") == "$count" ]] || exit 1
  jq -eRn --argjson count "$count" '
    [inputs | capture("startup_complete (?<row>\\{.*\\})$").row | fromjson]
    | length == 1 and .[0].windows == $count
      and (.[0].comparable | type == "number" and . >= 0 and . <= $count)
  ' "$report" >/dev/null
done
[[ $(hash "$cli") == "$cli_sha" && $(hash "$driver") == "$driver_sha" ]] || exit 1
