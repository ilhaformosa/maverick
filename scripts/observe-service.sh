#!/usr/bin/env bash
# Compare service order in fresh loopback processes using one candidate in both positions.
set -euo pipefail
umask 077
start=$SECONDS
limit=500
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 2 && -x "$1" && -x "$2" && $1 == /* && $2 == /* ]] || exit 1
[[ -z ${TOKIO_WORKER_THREADS+x} && -z ${MAVERICK_STUDY_TURN+x} && -z ${MAVERICK_COUNT_SERVICE+x} ]] || exit 1
[[ ${MAVERICK_VALIDATION_DEADLINE:-} =~ ^[1-9][0-9]{0,9}$ ]] || exit 1
driver="$1"
cli="$2"
hash() { shasum -a 256 <"$1" | awk '{print $1}'; }
driver_sha=$(hash "$driver")
cli_sha=$(hash "$cli")
# Preserve the five long batches in order. The short control uses both
# observation orders, and each invocation reverses its own case list.
durations=(4200 4200 4200 4200 4200 1400 1400 1400)
modes=(off forward reverse reverse forward off forward reverse)
count=12
if [[ $(uname -s) == Darwin ]]; then
  [[ ${MAVERICK_SERVICE_SMOKE:-} == 1 ]] || exit 1
  durations=(1400 4200)
  modes=(forward reverse)
  count=4
else
  [[ $(uname -s) == Linux && -z ${MAVERICK_SERVICE_SMOKE+x} ]] || exit 1
fi
(( ${#durations[@]} == ${#modes[@]} )) || exit 1
remaining_ms=0
for duration in "${durations[@]}"; do
  remaining_ms=$((remaining_ms + count * duration))
done
report=$(mktemp "${RUNNER_TEMP:?}/service.XXXXXXXX")
finish() {
  local result=$? elapsed
  trap - EXIT
  if ! rm -f "$report" && (( result == 0 )); then result=1; fi
  if (( result == 0 )) && ! validation_seconds_left 1 90 >/dev/null; then result=124; fi
  elapsed=$((SECONDS - start))
  if (( result == 0 && elapsed >= limit )); then result=124; fi
  printf 'service_finish {"exit":%d,"seconds":%d}\n' "$result" "$elapsed"
  exit "$result"
}
trap finish EXIT
printf 'service_programs {"driver":"%s","cli":"%s"}\n' "$driver_sha" "$cli_sha"
for index in "${!modes[@]}"; do
  mode=${modes[$index]}
  duration=${durations[$index]}
  shape="16:$duration:down:tcp"
  cases=fair-forward,fair-spawn,fair-shuffle-spawn
  if [[ ${MAVERICK_SERVICE_SMOKE:-} == 1 ]]; then
    if [[ "$mode" == forward ]]; then cases=fair-forward; else cases=fair-spawn; fi
  elif (( index == 3 || index == 4 || index == 7 )); then
    cases=fair-shuffle-spawn,fair-spawn,fair-forward
  fi
  # Require time for every remaining load plus filtering and cleanup.
  budget=$(validation_seconds_left "$((limit - SECONDS + start))" 90)
  (( budget >= (remaining_ms + 999) / 1000 + 20 )) || exit 124
  printf 'service_position {"index":%d,"shape":"%s","mode":"%s"}\n' "$index" "$shape" "$mode"
  result=0
  MAVERICK_BASELINE_CLI="$cli" MAVERICK_CANDIDATE_CLI="$cli" MAVERICK_STARTUP_PAIR=same \
    MAVERICK_STARTUP_CASES="$cases" MAVERICK_STARTUP_BLOCKS=1 MAVERICK_FAIRNESS="$shape" \
    timeout -k 5 "$((budget - 10))" env MAVERICK_STUDY_TURN="$mode" \
    "$driver" --exact bulk::startup_controls --ignored --nocapture --test-threads=1 \
    >"$report" 2>&1 || result=$?
  # Retain complete structural records even when the driver stopped mid-window.
  # A truncated JSON line or an absent summary must not hide a timeout.
  filtered=0
  jq -Rr '
    capture("startup_(?<type>begin|before|window|after|aborted|failure|failure_end|complete) (?<row>.*)$")
    | (.row | fromjson) as $r
    | if ($r|type) != "object" or any($r | .. | (strings, (objects | keys_unsorted[])); test("[^a-zA-Z0-9_,-]"))
      then error("invalid record")
      else "service_" + .type + " " + ($r|tojson) end
  ' "$report" 2>/dev/null || filtered=$?
  if (( result != 0 )); then exit "$result"; fi
  if (( filtered != 0 )); then echo "Invalid service record" >&2; exit "$filtered"; fi
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$report"
  jq -eRn --argjson count "$count" --arg cli "$cli_sha" --arg cases "$cases" \
    --arg mode "$mode" --argjson duration "$duration" '
    def rows($n):
      type == "array" and length == $n and
      all(.[]; type == "array" and length == 96 and all(.[]; type == "number" and . >= 0 and floor == .));
    [inputs | capture("startup_(?<event>begin|before|window|after|aborted|failure|failure_end|complete) (?<data>\\{.*\\})$")
      | .data |= fromjson]
    | .[0].data as $begin | .[-1].data as $end
    | [.[] | select(.event == "window") | .data] as $windows
    | ($cases | split(",")) as $names
    | [range(2) as $pass | range($names | length) as $i |
       (if $pass == 0 then $i else ($names | length) - 1 - $i end) as $k |
       range(2) as $j | [$names[$k], 2*$pass+$j, (($k+$pass+$j)%2 == 1)]] as $plan
    | map(.event) == (["begin"] + [range(0;$count;2) | ("before","window","window","after")] + ["complete"]) and
      ($begin | .comparison == "same" and .baseline == $cli and .candidate == $cli and
        .windows == $count and .cases == $cases and .blocks == 1) and
      ($windows | map(.order) == [range($count)]) and
      ($windows | map([.case,.slot,.candidate]) == $plan) and
      all($windows[];
        (if $mode == "off" then false elif $mode == "forward" then .candidate else (.candidate | not) end) as $on |
        .block == 0 and (.sample.comparable | type == "boolean") and
        (.sample.bulk | .load_us == $duration * 1000 and .udp_pressure == false and
          (.streams | length == 16 and all(.[]; .up == 0 and .down > 0 and
            (.down_verified_cutoffs | length == $duration / 1400) and
            .down_verified_cutoffs[-1] == .down_verified_in_load))) and
        (.sample.short | .completed == 32 and .failed == 0) and
        (.sample.service | .observed == $on and
          all((.server, .client); rows(if $on then 16 else 0 end)))) and
      $end.windows == $count and $end.comparable == ([$windows[] | select(.sample.comparable)] | length)
  ' "$report" >/dev/null 2>&1 || { echo "Incomplete service evidence" >&2; exit 1; }
  remaining_ms=$((remaining_ms - count * duration))
done
[[ $(hash "$cli") == "$cli_sha" && $(hash "$driver") == "$driver_sha" ]] || exit 1
