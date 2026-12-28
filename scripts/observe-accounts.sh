#!/usr/bin/env bash
# Run all loopback account comparisons with one verified candidate.
set -euo pipefail
umask 077
start=$SECONDS
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 2 && -x "$1" && -x "$2" && $1 == /* && $2 == /* && -z ${TOKIO_WORKER_THREADS+x} ]] || exit 1
[[ ${MAVERICK_VALIDATION_DEADLINE:-} =~ ^[1-9][0-9]{0,9}$ ]] || exit 1
if [[ $(uname -s) == Darwin ]]; then
  [[ ${MAVERICK_ACCOUNT_SMOKE:-} == 1 ]] || exit 1
  mode=smoke
  expected=6
else
  [[ $(uname -s) == Linux && -z ${MAVERICK_ACCOUNT_SMOKE+x} ]] || exit 1
  mode=linux
  expected=48
fi
driver="$1"
cli="$2"
hash() { shasum -a 256 <"$1" | awk '{print $1}'; }
driver_sha=$(hash "$driver")
cli_sha=$(hash "$cli")
report=$(mktemp "${RUNNER_TEMP:?}/accounts.XXXXXXXX")
finish() {
  local result=$? elapsed
  trap - EXIT
  if ! rm -f "$report" && (( result == 0 )); then result=1; fi
  if (( result == 0 )) && ! validation_seconds_left 1 90 >/dev/null; then result=124; fi
  elapsed=$((SECONDS - start))
  if (( result == 0 && elapsed >= 520 )); then result=124; fi
  printf 'accounts_finish {"exit":%d,"seconds":%d}\n' "$result" "$elapsed"
  exit "$result"
}
trap finish EXIT
printf 'accounts_programs {"driver":"%s","cli":"%s"}\n' "$driver_sha" "$cli_sha"
# Allow time for forced termination, report filtering and cleanup.
budget=$(validation_seconds_left "$((520 - SECONDS + start))" 90)
(( budget > 30 )) || exit 124
if [[ "$mode" == linux ]] && (( budget < 340 )); then exit 124; fi
driver_budget=$((budget - 30))
if (( driver_budget > 480 )); then driver_budget=480; fi
result=0
MAVERICK_CANDIDATE_CLI="$cli" MAVERICK_ACCOUNT_STUDY="$mode" \
  timeout -k 5 "$driver_budget" "$driver" --exact accounts::account_isolation \
    --ignored --nocapture --test-threads=1 >"$report" 2>&1 || result=$?

# Emit complete structured records even on failure. Keep raw process output,
# paths and unexpected text out of the log. Libtest can prefix the first line.
filtered=0
jq -nRr --arg cli "$cli_sha" --arg mode "$mode" --argjson expected "$expected" '
  def kinds: ["equal","full","independent","shared","stop","unequal"];
  def safe:
    type == "object" and
    all(.. | objects | keys_unsorted[]; test("^[a-zA-Z0-9_,-]+$")) and
    all(.. | strings; . as $s |
      (kinds + [$cli,$mode,"macos","linux","h3","native","h3_native","remote_capacity",
                "eof","reset","aborted","1.15.0"])
      | index($s) != null);
  [inputs
    | capture("^(?:test accounts::account_isolation [.]{3} )?accounts_(?<event>begin|window|aborted|complete) (?<row>.*)$")
    | .row |= ((try fromjson catch null) | if safe then . else null end)] as $records
  | ($records[] | select(.row | type == "object") | "accounts_" + .event + " " + (.row | tojson)),
    ($records[0].row as $begin | $records[-1].row as $end
     | [$records[] | select(.event == "window") | .row] as $windows
     | if ($windows | length) == $expected and
          ($records | map(.event)) == (["begin"] + [range($expected) | "window"] + ["complete"]) and
          $begin.executable == $cli and $begin.mode == $mode and
          $begin.windows == $expected and $end.windows == $expected and
          ($windows | map(.index)) == [range($expected)] and
          ($windows | group_by(.kind) | map([.[0].kind,length])) == (kinds | map([.,$expected/6])) and
          all($windows[]; (.owner | type == "number" and floor == . and . >= 0 and . < 4) and
              (.reverse | type == "boolean") and (.sample | type == "object"))
       then empty else error("incomplete account evidence") end)
' "$report" 2>/dev/null || filtered=$?
# Preserve the original failure while checking both files after the run.
final_driver=$(hash "$driver" 2>/dev/null) || final_driver=
final_cli=$(hash "$cli" 2>/dev/null) || final_cli=
if [[ "$final_driver" != "$driver_sha" || "$final_cli" != "$cli_sha" ]]; then
  echo "Account study program changed" >&2
  if (( result == 0 )); then result=1; fi
fi
if (( result != 0 )); then exit "$result"; fi
(( filtered == 0 )) || exit 1
grep -Fq 'test result: ok. 1 passed; 0 failed;' "$report"
