#!/usr/bin/env bash
# Compare admission timing with the same checked program in both positions.
set -euo pipefail
umask 077
start=$SECONDS
limit=500
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 2 && -x "$1" && -x "$2" && $1 == /* && $2 == /* && $(uname -s) == Darwin ]] || exit 1
[[ -z ${TOKIO_WORKER_THREADS+x} && -z ${MAVERICK_EARLY_CAPTURE+x} &&
   -z ${MAVERICK_EARLY_MODE+x} && ${MAVERICK_VALIDATION_DEADLINE:-} =~ ^[1-9][0-9]{0,9}$ ]] || exit 1
driver="$1"
cli="$2"
hash() { shasum -a 256 <"$1" | awk '{print $1}'; }
driver_sha=$(hash "$driver")
cli_sha=$(hash "$cli")

# Streams, concurrent traffic, route, pool size, first arrival in ms,
# and whether to open the bulk streams inside the fixed load interval.
matrix=(
  '16 udp h3 1 150 0' '32 udp h3 1 150 0'
  '16 tcp h3 1 150 0' '32 tcp h3 1 150 0'
  '16 udp h3 1 150 1' '32 udp h3 1 150 1'
  '32 udp h3 1 0 0'   '32 udp h3 1 300 0'
  '32 udp h3 2 150 0' '16 udp h3 2 150 0'
  '32 udp auto 1 150 0' '32 udp h3 1 0 1'
)
cases=fair-forward,fair-scheduled
count=8
positions=(0 1)
modes=(off off)
if [[ ${MAVERICK_EARLY_SMOKE:-} == 1 ]]; then
  positions=(0 5 8 10)
  modes=(off forward reverse forward)
  count=4
else
  [[ -z ${MAVERICK_EARLY_SMOKE+x} && ${MAVERICK_STAGE_EARLY:-} == true &&
     ${GITHUB_EVENT_NAME:-} == pull_request && ${GITHUB_HEAD_REF:-} == phase13/early-response &&
     ${GITHUB_REPOSITORY:-} == ilhaformosa/maverick && ${GITHUB_BASE_REF:-} == main ]] || exit 1
  # The driver already reverses the case and submission order in each run.
  # Reverse the matrix and the observed side, but keep the driver's input
  # order fixed so every case has both observation states in every slot.
  for pass in 0 1; do
    for ((k=0; k<${#matrix[@]}; k++)); do
      i=$k
      if (( pass )); then i=$(( ${#matrix[@]} - k - 1 )); fi
      positions+=("$i")
      if (( (i + pass) % 2 )); then modes+=(reverse); else modes+=(forward); fi
    done
  done
fi
remaining_ms=$(( ${#positions[@]} * count * 1400 ))
report=$(mktemp "${RUNNER_TEMP:?}/early.XXXXXXXX")
finish() {
  local result=$? elapsed
  trap - EXIT
  if ! rm -f "$report" && (( result == 0 )); then result=1; fi
  if (( result == 0 )) && ! validation_seconds_left 1 90 >/dev/null; then result=124; fi
  elapsed=$((SECONDS - start))
  if (( result == 0 && elapsed >= limit )); then result=124; fi
  printf 'early_finish {"exit":%d,"seconds":%d}\n' "$result" "$elapsed"
  exit "$result"
}
trap finish EXIT
printf 'early_programs {"driver":"%s","cli":"%s"}\n' "$driver_sha" "$cli_sha"
for index in "${!positions[@]}"; do
  i=${positions[index]}
  mode=${modes[index]}
  read -r size mix route pool delay cold <<<"${matrix[i]}"
  if (( count == 4 )); then
    if (( index % 2 )); then cases=fair-scheduled; else cases=fair-forward; fi
  fi
  # The driver limits this study to 36 s per invocation, including recovery.
  budget=$(validation_seconds_left "$((limit - SECONDS + start))" 90)
  (( budget >= (remaining_ms + 999) / 1000 + 36 )) || exit 124
  printf 'early_position {"index":%d,"case_id":%d,"mode":"%s","size":%d,"mix":"%s","route":"%s","pool":%d,"delay":%d,"cold":%d}\n' \
    "$index" "$i" "$mode" "$size" "$mix" "$route" "$pool" "$delay" "$cold"
  result=0
  MAVERICK_BASELINE_CLI="$cli" MAVERICK_CANDIDATE_CLI="$cli" MAVERICK_STARTUP_PAIR=same \
    MAVERICK_STARTUP_CASES="$cases" MAVERICK_STARTUP_BLOCKS=1 MAVERICK_FAIRNESS="$size:1400:duplex:$mix" \
    MAVERICK_EARLY_MODE="$mode" MAVERICK_EARLY_POOL="$pool" MAVERICK_EARLY_DELAY="$delay" \
    MAVERICK_EARLY_COLD="$cold" MAVERICK_EARLY_ROUTE="$route" \
    "$driver" --exact bulk::startup_controls --ignored --nocapture --test-threads=1 \
    >"$report" 2>&1 || result=$?
  # Only complete, structured observations leave the temporary fixture.
  # Bound each line independently of the number of frame and clock samples.
  filtered=0
  jq -Rrn --argjson n "$count" --arg cli "$cli_sha" --arg mode "$mode" \
    --arg route "$route" --arg cases "$cases" --argjson pool "$pool" --argjson delay "$delay" \
    --argjson cold "$cold" --argjson size "$size" --arg mix "$mix" '
    def require($ok): if $ok then . else error("invalid observation") end;
    def safe:
      type == "object" and
      all(.. | (strings, (objects | keys_unsorted[])); test("^[A-Za-z0-9_,-]*$"));
    [inputs | capture("startup_(?<event>begin|before|window|after|complete|failure|failure_end|aborted) (?<value>\\{.*\\})$")
            | .value |= fromjson] as $data |
    ($data[0].value) as $begin | ($data[-1].value) as $end |
    ($data | map(select(.event == "window") | .value)) as $wins |
    ($cases | split(",")) as $names |
    [range(2) as $pass | range($names|length) as $i |
     (if $pass == 0 then $i else ($names|length) - 1 - $i end) as $k |
     range(2) as $j | [$names[$k],2*$pass+$j,(($k+$pass+$j)%2 == 1)]] as $plan |
    $data | require(all(.[]; .value | safe)) |
    require(map(.event) == (["begin"] + [range(0;$n;2) | ("before","window","window","after")] + ["complete"])) |
    require($begin | .comparison == "same" and .baseline == $cli and .candidate == $cli and
      .blocks == 1 and .cases == $cases and .windows == $n and .study_mode == $mode and
      .study_route == $route and .study_pool == $pool and .study_delay_ms == $delay and
      .study_cold == ($cold == 1) and .study_early == false) |
    require(($wins | map(.order)) == [range($n)] and ($wins | map([.case,.slot,.candidate])) == $plan) |
    require(all($wins[];
      (if $mode == "off" then false elif $mode == "forward" then .candidate else (.candidate|not) end) as $on |
      .block == 0 and (.sample |
        .route == $route and .study_observed == $on and .study_pool == $pool and .pool.connections_created == $pool and
        .study_delay_ms == $delay and .study_cold == ($cold == 1) and (.comparable|type=="boolean") and
        .bulk.load_us == 1400000 and .bulk.udp_pressure == ($mix == "udp") and
        (.bulk.streams | length == $size and all(.[]; .up > 0 and .down > 0 and (.open_us | length == 2))) and
        .short.completed == 32 and .short.failed == 0 and (.short.study | length == 32) and
        all((.study_rows.client,.study_rows.server); type == "array" and ((length>0)==$on))))) |
    require($end.windows == $n and $end.comparable == ([$wins[]|select(.sample.comparable)]|length)) |
    tojson as $value | ($value|length) as $len |
    range(0;$len;12000) as $start |
    "early_part " + ({offset:$start,length:$len,text:$value[$start:$start+12000]} | tojson)
  ' "$report" 2>/dev/null || filtered=$?
  if (( result != 0 || filtered != 0 )); then
    # The raw report may include local diagnostics. Identify completed and
    # interrupted windows without exporting the surrounding console text.
    jq -Rrn --argjson code "$result" --argjson filter "$filtered" '
      [inputs | capture("startup_(?<state>window|aborted|failure|failure_end) (?<data>\\{.*\\})$")
              | (.data | fromjson? | .order) as $i
              | select(($i|type) == "number" and $i>=0 and $i<8 and $i==($i|floor))
              | {state,order:$i}] |
      "early_incomplete " + ({exit:$code,filter:$filter,events:.}|tojson)
    ' "$report" 2>/dev/null || echo "Could not read window status" >&2
    if (( result != 0 )); then exit "$result"; fi
    exit 1
  fi
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$report"
  remaining_ms=$((remaining_ms - count * 1400))
done
[[ $(hash "$cli") == "$cli_sha" && $(hash "$driver") == "$driver_sha" ]] || exit 1
