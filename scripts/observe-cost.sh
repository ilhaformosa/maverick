#!/usr/bin/env bash
# Alternate the released executable and both modes of the study binary.
set -euo pipefail
umask 077
start=$SECONDS
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 3 && -x "$1" && -x "$2" && -x "$3" && $1 == /* && $2 == /* && $3 == /* &&
   -z ${TOKIO_WORKER_THREADS+x} && -z ${MAVERICK_COUNT_TURNS+x} ]] || exit 1
[[ -z ${MAVERICK_ROLE_COMPARISON+x} ]] || exit 1
[[ ${MAVERICK_VALIDATION_DEADLINE:-} =~ ^[1-9][0-9]{0,9}$ ]] || exit 1
if [[ $(uname -s) == Darwin ]]; then
  [[ ${MAVERICK_COST_SMOKE:-} == 1 ]] || exit 1
  mode=smoke
  expected=12
else
  [[ $(uname -s) == Linux && -z ${MAVERICK_COST_SMOKE+x} ]] || exit 1
  mode=linux
  expected=312
fi
driver="$1"
baseline="$2"
cli="$3"
hash() { shasum -a 256 <"$1" | awk '{print $1}'; }
driver_sha=$(hash "$driver")
baseline_sha=$(hash "$baseline")
cli_sha=$(hash "$cli")
[[ "$cli_sha" != "$baseline_sha" && "$driver_sha" != "$cli_sha" && "$driver_sha" != "$baseline_sha" ]] || exit 1
if [[ "$mode" == linux ]]; then
  [[ "$baseline_sha" == 33add6f1f4a3ecc2f151f6fa51b6390a5aadb22eaf409a60ab0772a724ae8c0c ]] || exit 1
fi
report=$(mktemp "${RUNNER_TEMP:?}/cost.XXXXXXXX")
finish() {
  local result=$? elapsed
  trap - EXIT
  if ! rm -f "$report" && (( result == 0 )); then result=1; fi
  if (( result == 0 )) && ! validation_seconds_left 1 90 >/dev/null; then result=124; fi
  elapsed=$((SECONDS - start))
  if (( result == 0 && elapsed >= 620 )); then result=124; fi
  printf 'cost_finish {"exit":%d,"seconds":%d}\n' "$result" "$elapsed"
  exit "$result"
}
trap finish EXIT
printf 'cost_programs {"driver":"%s","baseline":"%s","cli":"%s"}\n' "$driver_sha" "$baseline_sha" "$cli_sha"
# Leave room inside the observation for forced termination and record filtering.
budget=$(validation_seconds_left "$((620 - SECONDS + start))" 90)
(( budget > 30 )) || exit 124
if [[ "$mode" == linux ]] && (( budget < 450 )); then exit 124; fi
driver_budget=$((budget - 30))
if (( driver_budget > 580 )); then driver_budget=580; fi
result=0
MAVERICK_BASELINE_CLI="$baseline" MAVERICK_CANDIDATE_CLI="$cli" MAVERICK_WORK_COST="$mode" \
  timeout -k 5 "$driver_budget" "$driver" --exact bulk::role_comparison \
    --ignored --nocapture --test-threads=1 >"$report" 2>&1 || result=$?

# Retain complete objects from an interrupted run. Never copy the raw driver log.
# Single-threaded libtest can prefix the first line with the test name.
filtered=0
jq -nRr --arg cli "$cli_sha" --arg baseline "$baseline_sha" --arg mode "$mode" --argjson expected "$expected" '
  def safe:
    type == "object" and all(.. | (strings, (objects | keys_unsorted[]));
      . == "1.16.0" or test("^[a-zA-Z0-9_,-]+$"));
  [inputs
    | capture("^(?:test bulk::role_comparison [.]{3} )?cost_(?<event>begin|ready|window|aborted|complete) (?<row>.*)$")
    | .row |= ((try fromjson catch null) | if safe then . else null end)] as $records
  | ($records[] | select(.row | type == "object") | "cost_" + .event + " " + (.row | tojson)),
    ($records[0].row as $begin | $records[-1].row as $end
     | [$records[] | select(.event == "window") | .row] as $windows
     | [$records[] | select(.event == "ready") | .row] as $ready
    | ($windows | length) as $count
     | if $count == $expected and
          ($records | map(.event)) == (["begin"] + [range($count) | "ready","window"] + ["complete"]) and
          $begin.executable == $cli and $begin.baseline == $baseline and $begin.mode == $mode and
          $begin.windows == $count and $end.windows == $count and
          ($windows | map(.index)) == [range($count)] and
          $ready == ($windows | map({index,source_index,arm,kind,role,round})) and
          ($windows | group_by(.source_index) | all(.[];
              (map(.arm) | sort) == ["off","on","stable"] and
              (map([.kind,.role,.round]) | unique | length) == 1)) and
          ($windows | group_by(.kind) | map([.[0].kind,length])) ==
            (if $mode == "linux" then
               [["auto-four",48],["auto-mixed",48],["auto-packed",48],["dual",24],
                ["four",48],["mixed",48],["packed",48]]
             else [["auto-packed",3],["dual",6],["packed",3]] end) and
          all($windows[];
              .turns.enabled == (.arm == "on") and
              (.turns.clients | type == "array") and (.turns.server | type == "array") and
              (. as $entry | (if .arm == "on" then 1 else 0 end) as $n |
                (.turns.clients | map(length)) ==
                  (if $entry.kind == "dual" then [0,$n]
                   elif ($entry.kind | endswith("four")) then [$n,$n,$n,$n] else [$n] end) and
                (.turns.server | length) == ($n * (if ($entry.kind | endswith("four")) then 4 else 1 end))) and
              all(.turns.server[]; .[0] == 1) and all(.turns.clients[][]; .[0] == 0) and
              ([.turns.server[], .turns.clients[][]] | all(.[];
                  length == 64 and all(.[]; type == "number" and . >= 0 and . < 9007199254740992 and . == floor))) and
              (.sample | type == "object") and .role >= 0 and .role < 4 and
              .workers == (if .role % 2 == 0 then 2 else 4 end) and
              .listener == (if .role < 2 then "h3" else "dual" end) and
              .client == (if .kind == "dual" then "h2-h3"
                          elif (.kind | startswith("auto-")) then "auto" else "h3" end))
       then empty else error("incomplete cost evidence") end)
' "$report" 2>/dev/null || filtered=$?
# Check all inputs even if the driver failed. Preserve the original exit status.
final_driver=$(hash "$driver" 2>/dev/null) || final_driver=
final_baseline=$(hash "$baseline" 2>/dev/null) || final_baseline=
final_cli=$(hash "$cli" 2>/dev/null) || final_cli=
if [[ "$final_driver" != "$driver_sha" || "$final_baseline" != "$baseline_sha" || "$final_cli" != "$cli_sha" ]]; then
  echo "Cost measurement program changed" >&2
  if (( result == 0 )); then result=1; fi
fi
if (( result != 0 )); then exit "$result"; fi
(( filtered == 0 )) || exit 1
grep -Fq 'test result: ok. 1 passed; 0 failed;' "$report"
