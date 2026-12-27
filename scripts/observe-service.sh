#!/usr/bin/env bash
# Compare service order in fresh loopback processes using one candidate in both positions.
set -euo pipefail
umask 077
start=$SECONDS
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 2 && -x "$1" && -x "$2" && $1 == /* && $2 == /* ]] || exit 1
[[ -z ${TOKIO_WORKER_THREADS+x} && -z ${MAVERICK_STUDY_TURN+x} ]] || exit 1
[[ ${MAVERICK_VALIDATION_DEADLINE:-} =~ ^[1-9][0-9]{0,9}$ ]] || exit 1
driver="$1"
cli="$2"
hash() { shasum -a 256 <"$1" | awk '{print $1}'; }
driver_sha=$(hash "$driver")
cli_sha=$(hash "$cli")
shape=16:4200:down:tcp
modes=(off forward reverse reverse forward)
if [[ $(uname -s) == Darwin ]]; then
  [[ ${MAVERICK_SERVICE_SMOKE:-} == 1 ]] || exit 1
  modes=(forward reverse)
else
  [[ $(uname -s) == Linux && -z ${MAVERICK_SERVICE_SMOKE+x} ]] || exit 1
fi
report=$(mktemp "${RUNNER_TEMP:?}/service.XXXXXXXX")
finish() {
  local result=$?
  trap - EXIT
  if ! rm -f "$report" && (( result == 0 )); then result=1; fi
  if (( result == 0 && SECONDS - start >= 420 )); then result=124; fi
  printf 'service_finish {"exit":%d,"seconds":%d}\n' "$result" "$((SECONDS-start))"
  exit "$result"
}
trap finish EXIT
printf 'service_programs {"driver":"%s","cli":"%s"}\n' "$driver_sha" "$cli_sha"
for index in "${!modes[@]}"; do
  mode=${modes[$index]}
  cases=fair-forward,fair-spawn,fair-shuffle-spawn
  count=12
  if [[ ${MAVERICK_SERVICE_SMOKE:-} == 1 ]]; then
    if [[ "$mode" == forward ]]; then cases=fair-forward; else cases=fair-spawn; fi
    count=4
  elif (( index >= 3 )); then
    cases=fair-shuffle-spawn,fair-spawn,fair-forward
  fi
  # Leave room for forced termination, record filtering and cleanup within the common cap.
  budget=$(validation_seconds_left "$((420 - SECONDS + start))" 90)
  (( budget >= (count * 4200 + 999) / 1000 + 20 )) || exit 124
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
    capture("startup_(?<type>begin|before|window|after|aborted|failure|failure_end|complete) (?<row>\\{.*\\})$")
    | (.row | fromjson) as $r
    | if ($r|type) != "object" then error("invalid record")
      else "service_" + .type + " " + ($r|tojson) end
  ' "$report" 2>/dev/null || filtered=$?
  if (( result != 0 )); then exit "$result"; fi
  if (( filtered != 0 )); then echo "Invalid service record" >&2; exit "$filtered"; fi
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$report"
  jq -eRn --argjson count "$count" --arg cli "$cli_sha" --arg cases "$cases" '
    [inputs | capture("startup_(?<event>begin|before|window|after|aborted|failure|failure_end|complete) (?<data>\\{.*\\})$")
      | .data |= fromjson]
    | .[0].data as $begin | .[-1].data as $end
    | [.[] | select(.event == "window") | .data] as $windows
    | map(.event) == (["begin"] + [range(0;$count;2) | ("before","window","window","after")] + ["complete"]) and
      ($begin | .comparison == "same" and .baseline == $cli and .candidate == $cli and
        .windows == $count and .cases == $cases and .blocks == 1) and
      ($windows | map(.order) == [range($count)]) and
      all($windows[]; .block == 0 and (.sample.comparable | type == "boolean") and
        (.sample.bulk | .load_us == 4200000 and .udp_pressure == false and (.streams | length) == 16)) and
      $end.windows == $count and $end.comparable == ([$windows[] | select(.sample.comparable)] | length)
  ' "$report" >/dev/null 2>&1 || { echo "Incomplete service evidence" >&2; exit 1; }
done
[[ $(hash "$cli") == "$cli_sha" && $(hash "$driver") == "$driver_sha" ]] || exit 1
