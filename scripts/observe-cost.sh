#!/usr/bin/env bash
# Use one driver invocation and one verified CLI for all loopback windows.
set -euo pipefail
umask 077
start=$SECONDS
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 2 && -x "$1" && -x "$2" && $1 == /* && $2 == /* && -z ${TOKIO_WORKER_THREADS+x} ]] || exit 1
[[ ${MAVERICK_VALIDATION_DEADLINE:-} =~ ^[1-9][0-9]{0,9}$ ]] || exit 1
if [[ $(uname -s) == Darwin ]]; then
  [[ ${MAVERICK_COST_SMOKE:-} == 1 ]] || exit 1
  mode=smoke
else
  [[ $(uname -s) == Linux && -z ${MAVERICK_COST_SMOKE+x} ]] || exit 1
  mode=linux
fi
driver="$1"
cli="$2"
hash() { shasum -a 256 <"$1" | awk '{print $1}'; }
driver_sha=$(hash "$driver")
cli_sha=$(hash "$cli")
report=$(mktemp "${RUNNER_TEMP:?}/cost.XXXXXXXX")
finish() {
  local result=$?
  trap - EXIT
  if ! rm -f "$report" && (( result == 0 )); then result=1; fi
  if (( result == 0 && SECONDS - start >= 520 )); then result=124; fi
  printf 'cost_finish {"exit":%d,"seconds":%d}\n' "$result" "$((SECONDS-start))"
  exit "$result"
}
trap finish EXIT
printf 'cost_programs {"driver":"%s","cli":"%s"}\n' "$driver_sha" "$cli_sha"
# Leave room inside the observation for forced termination and record filtering.
budget=$(validation_seconds_left "$((520 - SECONDS + start))" 90)
(( budget > 10 )) || exit 124
if [[ "$mode" == linux ]] && (( budget < 340 )); then exit 124; fi
result=0
MAVERICK_CANDIDATE_CLI="$cli" MAVERICK_WORK_COST="$mode" \
  timeout -k 5 "$((budget - 10))" "$driver" --exact bulk::role_comparison \
    --ignored --nocapture --test-threads=1 >"$report" 2>&1 || result=$?

# Retain complete objects from an interrupted run. Never copy the raw driver log.
# Single-threaded libtest can prefix the first line with the test name.
filtered=0
jq -nRr --arg cli "$cli_sha" --arg mode "$mode" '
  [inputs
    | capture("^(?:test bulk::role_comparison [.]{3} )?cost_(?<event>begin|window|aborted|complete) (?<row>.*)$")
    | .row |= (try fromjson catch null)] as $records
  | ($records[] | select(.row | type == "object") | "cost_" + .event + " " + (.row | tojson)),
    ($records[0].row as $begin | $records[-1].row as $end
     | [$records[] | select(.event == "window") | .row] as $windows
     | ($windows | length) as $count
     | if $count > 0 and
          ($records | map(.event)) == (["begin"] + [range($count) | "window"] + ["complete"]) and
          $begin.executable == $cli and $begin.mode == $mode and
          $begin.windows == $count and $end.windows == $count and
          ($windows | map(.index)) == [range($count)] and
          all($windows[]; (.kind | type == "string" and length > 0) and (.sample | type == "object"))
       then empty else error("incomplete cost evidence") end)
' "$report" 2>/dev/null || filtered=$?
if (( result != 0 )); then exit "$result"; fi
(( filtered == 0 )) || exit 1
grep -Fq 'test result: ok. 1 passed; 0 failed;' "$report"
[[ $(hash "$cli") == "$cli_sha" && $(hash "$driver") == "$driver_sha" ]] || exit 1
