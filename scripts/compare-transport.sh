#!/usr/bin/env bash
# Manual, one route at a time. Measure each binary twice per block.
# Both CLIs must already have been verified. Use identical paths for A/A.
set -euo pipefail
set -C # Trial records are write-once, even after an interrupted command.
SECONDS=0
umask 077
export LC_ALL=C
if [[ $# -ne 5 ]]; then
  echo "usage: $0 baseline candidate h2|h2-rustls|h3|auto bulk|single|file|short|h3-size|overlap|paced|requests blocks" >&2
  exit 2
fi
absolute() { (cd "$(dirname "$1")" && printf '%s/%s\n' "$PWD" "$(basename "$1")"); }
a=$(absolute "$1")
b=$(absolute "$2")
route=$3 workload=$4 blocks=$5
cd "$(dirname "$0")/.."
[[ -x "$a" && -x "$b" && -f "$a" && -f "$b" ]] || { echo "Missing executable" >&2; exit 2; }
case "$route" in h2|h2-rustls|h3|auto) ;; *) exit 2 ;; esac
case "$workload" in
  bulk) test_name=bulk::transfer_matrix ;;
  single) test_name=bulk::efficiency::single_streams ;;
  file) test_name=bulk::efficiency::file_transfer ;;
  short) test_name=bulk::efficiency::short::short_transfers ;;
  h3-size)
    [[ -z ${TOKIO_WORKER_THREADS+x} ]] || { echo "Use default runtime workers" >&2; exit 2; }
    [[ "$route" == h3 && "$blocks" =~ ^(4|8|12)$ ]] || { echo "Use h3 and 4, 8 or 12 blocks" >&2; exit 2; }
    test_name=bulk::efficiency::short::h3_sizes
    ;;
  overlap) test_name=bulk::efficiency::short::overlapping_files ;;
  requests) test_name=bulk::efficiency::scheduled_requests ;;
  paced)
    [[ "$route" == h2 || "$route" == h3 ]] || exit 2
    test_name="soak::paced_${route}_reference"
    ;;
  *) exit 2 ;;
esac
# Subtract any time spent preparing this comparison outside the script.
budget=${MAVERICK_COMPARE_SECONDS:-3300}
[[ "$budget" =~ ^[1-9][0-9]{0,3}$ && "$budget" -le 3300 ]] || exit 2
source scripts/validation-budget.sh
budget=$(validation_seconds_left "$budget" 300)
[[ "$blocks" =~ ^([1-9]|1[0-2])$ ]] || exit 2
if [[ "$workload" == short ]]; then
  idle=${MAVERICK_SHORT_IDLE_MS:-500}
  [[ "$idle" =~ ^(0|[1-9][0-9]{0,3})$ && "$idle" -le 8000 ]] || exit 2
  if [[ "$route" == h3 || "$route" == auto ]]; then
    (( idle <= 500 || idle >= 2500 )) || { echo "Choose H3 reuse (0-500 ms) or reconnection (2500-8000 ms)" >&2; exit 2; }
  fi
  (( 4 * blocks * (2 * idle + 1000) < budget * 1000 )) || { echo "Short transfer plan exceeds budget" >&2; exit 2; }
fi
if [[ "$workload" == requests ]]; then
  # Each invocation contains three five-second pressure windows.
  (( 4 * blocks * 18 < budget )) || { echo "Request plan exceeds budget" >&2; exit 2; }
fi
if [[ "$workload" == paced ]]; then
  duration=${MAVERICK_SOAK_SECONDS:-30}
  [[ "$duration" =~ ^[1-9][0-9]{1,2}$ && "$duration" -ge 30 ]] || exit 2
  (( 4 * blocks * (duration + 15) < budget )) || { echo "Paced plan exceeds budget" >&2; exit 2; }
fi
mkdir -p runtime-evidence
out=$(mktemp -d runtime-evidence/transport.XXXXXXXX)
echo "Private evidence in $out"
bounded() {
  local remaining=$((budget - SECONDS))
  (( remaining > 0 )) || { echo "Comparison budget exhausted" >&2; return 1; }
  timeout -s KILL "$remaining" "$@"
}
# Only aggregate numbers. Do not capture process arguments, paths or host names.
context() {
  if [[ "$OSTYPE" == darwin* ]]; then
    local heat
    heat=$(osascript -l JavaScript -e 'ObjC.import("Foundation"); $.NSProcessInfo.processInfo.thermalState' 2>/dev/null || echo unknown)
    echo "thermal $heat"
    echo "pressure $(sysctl -n kern.memorystatus_vm_pressure_level)"
    vm_stat | awk '/^Swap(ins|outs):/{print $1,$2+0}'
    # A busy network buffer pool need not cause swapping.
    { netstat -m 2>/dev/null || true; } |
      awk '/^[0-9]+ requests? for memory denied/ {n=$1}
           END {print "network_denied", length(n) ? n : "unknown"}'
    iostat -Id | awk 'END{for(i=3;i<=NF;i+=3)mb+=$i;printf "disk_mb %.2f\n",mb}'
  else
    bash ./scripts/linux-transport-context.sh
  fi
}
observe() {
  # Distinguish the traffic generator from both CLI processes without
  # identifying any other program. Handles short-lived children between reads.
  # ps CPU percentages are approximate and have different averaging windows by OS.
  local next_context=$((SECONDS + 15))
  while kill -0 "$1" 2>/dev/null; do
    ps -A -o pid=,ppid=,state=,pcpu= | awk -v root="$1" -v t="$SECONDS" '
      {parent[$1]=$2; busy[$1]=$3 ~ /^R/; cost[$1]=$4}
      END{
        for (p in cost)
          if (parent[p]==root) generator+=cost[p]
          else if (parent[parent[p]]==root) cli+=cost[p]
          else {cpu+=cost[p]; running+=busy[p]}
        printf "t=%d harness_cpu=%.1f cli_cpu=%.1f other_cpu=%.1f other_running=%d\n",t,generator,cli,cpu,running
      }'
    if (( SECONDS >= next_context )); then
      context
      next_context=$((SECONDS + 15))
    fi
    sleep 1
  done
}
# cargo test also builds the CLI. Detect an input overwritten in the build
# directory before spending a whole comparison measuring the wrong version.
digests() {
  for exe in "$a" "$b"; do shasum -a 256 <"$exe" | awk '{print $1}'; done
}
digests >"$out/executables.sha256"
harness=$(bounded cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product --no-run --message-format=json-render-diagnostics |
  jq -er 'select(.target.name=="h3_product" and .executable!=null) | .executable')
digests | cmp -s "$out/executables.sha256" - || { echo "CLI changed during build" >&2; exit 1; }
export MAVERICK_BULK_ROUTES="$route" MAVERICK_BULK_UNCAPPED_ONLY=1 MAVERICK_SINGLE_ROUTES="$route"
same=false
if [[ "$(sort -u "$out/executables.sha256" | wc -l)" -eq 1 ]]; then same=true; fi
shasum -a 256 <"$harness" | awk '{print $1}' >"$out/driver.sha256"
if [[ "$workload" == file || "$workload" == overlap || ( "$workload" == short && "${MAVERICK_SHORT_KIND:-}" == file-* ) ]]; then
  export MAVERICK_REFERENCE_FILE=1
else
  unset MAVERICK_REFERENCE_FILE
fi
# Keep controls outside the measured intervals and include their elapsed
# time in the same budget. Retain all samples, including slow controls.
reference() {
  local log="$out/control-$1.txt"
  bounded "$harness" --ignored --exact bulk::efficiency::host_reference \
    --test-threads=1 --nocapture >"$log" 2>&1
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$log"
  jq -Rcr 'capture("reference (?<data>[{].*[}])$").data | fromjson' "$log" >>"$out/controls.jsonl"
}
# Give both repetitions of each executable distinct opaque aliases.
# Retain the key privately even if an invocation fails. Display only the
# alias during measurement. Each alias visits each position in four blocks.
unset MAVERICK_H3_SIZE_BLOCK
size_key=
if [[ "$workload" == h3-size ]]; then
  export MAVERICK_H3_SIZE_BLOCK=0
  labels=(0 1 2 3)
  for i in 3 2 1; do
    j=$((RANDOM % (i+1)))
    tmp=${labels[i]}
    labels[i]=${labels[j]}
    labels[j]=$tmp
  done
  printf -v size_key '%s' "${labels[@]}"
  echo "$size_key" >"$out/size-key"
fi
reference 0
# Balance the two possible orders in pairs. Save each actual order.
flip=0
for ((block=0; block<blocks; block++)); do
  if (( block % 2 == 0 )); then flip=$((RANDOM % 2)); else flip=$((1-flip)); fi
  if [[ "$workload" == overlap ]]; then export MAVERICK_FILE_ROTATION=$((block % 7)); fi
  order=(A B B A)
  if (( flip )); then order=(B A A B); fi
  for pos in 0 1 2 3; do
    side=${order[pos]}
    code=$side
    if [[ "$workload" == h3-size ]]; then
      export MAVERICK_H3_SIZE_BLOCK=$block
      offset=0
      if [[ "$side" == B ]]; then offset=2; fi
      code=${labels[offset + (block/2 + pos/2) % 2]}
    fi
    prefix="$out/$block-$pos-$code"
    echo "${SECONDS}s $block $pos $code"
    context >"$prefix.host"
    if [[ "$side" == A ]]; then export MAVERICK_CANDIDATE_CLI="$a"; else export MAVERICK_CANDIDATE_CLI="$b"; fi
    remaining=$((budget-SECONDS))
    (( remaining > 0 )) || { echo "Comparison budget exhausted" >&2; exit 1; }
    timeout -s KILL "$remaining" "$harness" --exact "$test_name" --ignored \
      --test-threads=1 --nocapture >"$prefix.log" 2>&1 &
    pid=$!
    observe "$pid" >>"$prefix.host" &
    watcher=$!
    status=0
    wait "$pid" || status=$?
    wait "$watcher"
    context >>"$prefix.host"
    if (( status != 0 )) || ! grep -Fq 'test result: ok. 1 passed; 0 failed;' "$prefix.log"; then
      reason="test failed or missing completion record"
      if (( status == 124 || status == 137 )); then
        reason="timeout or killed process"
      elif grep -Eqi 'corrupt|payload mismatch|bad UDP|duplicate' "$prefix.log"; then
        reason="data integrity check"
      elif grep -Eqi 'timed out|deadline|incomplete pressure window' "$prefix.log"; then
        reason="time or send window check"
      fi
      echo "Incomplete trial ($reason, exit $status) in $prefix.log" >&2
      exit 1
    fi
  done
  reference "$((block+1))"
done
shasum -a 256 <"$harness" | awk '{print $1}' | cmp -s "$out/driver.sha256" - || { echo "Test driver changed" >&2; exit 1; }
digests | cmp -s "$out/executables.sha256" - || { echo "CLI changed during comparison" >&2; exit 1; }
if grep -Eh '^(thermal [^0]|pressure [^1])' "$out"/*.host >/dev/null; then
  echo "Elevated or unknown thermal state or memory pressure. Inspect the samples." >&2
fi
if [[ "$OSTYPE" == darwin* ]] && awk '
  $1 == "network_denied" && $2 ~ /^[0-9]+$/ {
    if (seen && $2 != first) changed = 1
    if (!seen++) first = $2
  }
  END {exit !changed}' "$out"/*.host; then
  echo "Network allocation denials changed. Inspect system pressure before comparing." >&2
fi
bounded jq -nR --arg route "$route" --arg workload "$workload" --argjson blocks "$blocks" \
  --argjson identical "$same" --arg size_key "$size_key" --slurpfile controls "$out/controls.jsonl" \
  -f scripts/compare-transport.jq "$out"/*.log | tee "$out/summary.json"
echo "Completed in ${SECONDS}s. Review host samples and correctness independently."
