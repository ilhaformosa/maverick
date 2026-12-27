#!/usr/bin/env bash
# Disposable PR-only measurement with the exact installed candidate.
set -euo pipefail
umask 077
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 2 && -x "$1" && -x "$2" && $1 == /* && $2 == /* && -z ${TOKIO_WORKER_THREADS+x} ]]
[[ ${MAVERICK_VALIDATION_DEADLINE:-} =~ ^[1-9][0-9]{0,9}$ ]]
slots=10
if [[ $(uname -s) == Darwin ]];then
  [[ ${MAVERICK_WORKER_SMOKE:-} == 1 ]]
  slots=2
else
  [[ $(uname -s) == Linux && -z ${MAVERICK_WORKER_SMOKE+x} ]]
fi
budget=$(validation_seconds_left 210 120)
(( budget == 210 ))
driver=$1
cli=$2
hash() { shasum -a 256 <"$1" | awk '{print $1}'; }
driver_sha=$(hash "$driver")
cli_sha=$(hash "$cli")
work=$(mktemp -d "${RUNNER_TEMP:?}/two-workers.XXXXXXXX")
start=$(date +%s)
finish() {
  local result=$?
  trap - EXIT
  rm -f "$work/report"
  rmdir "$work"
  printf 'workers_finish {"exit":%d,"seconds":%s}\n' "$result" "$(($(date +%s) - start))"
  exit "$result"
}
trap finish EXIT
printf 'workers_programs {"driver":"%s","cli":"%s"}\n' "$driver_sha" "$cli_sha"
result=0
MAVERICK_CANDIDATE_CLI="$cli" timeout -k 5 "$budget" "$driver" --exact bulk::automatic_workers --ignored --nocapture --test-threads=1 >"$work/report" 2>&1 || result=$?
# Report only controlled, structured fixture observations. Never dump
# unfiltered process errors or the temporary home.
jq -Rr '
  capture("workers_(?<type>begin|start|four|profile|scheduled|fallback|end|complete) (?<record>\\{.*\\})$")
  | (.record | fromjson) as $r
  | if ($r | type) != "object" then error("invalid observation")
    else "workers_" + .type + " " + ($r|tojson) end
' "$work/report"
if (( result != 0 )); then
  # The stage name is a constant from the observation fixture.
  grep -Eo 'automatic H2 control (failed|exceeded 20 seconds) during (setup|initial probe and cold echo|idle duplex probes|busy duplex and numbered UDP|live sockets and fresh recovery|drain and shutdown|transport and delivery evidence)$' "$work/report" || true
  exit "$result"
fi
grep -Fq 'test result: ok. 1 passed; 0 failed;' "$work/report"
[[ $(hash "$driver") == "$driver_sha" && $(hash "$cli") == "$cli_sha" ]]
for step in start four profile scheduled fallback end; do
  [[ $(grep -c "workers_$step {" "$work/report") == "$slots" ]]
done
grep -Fq "workers_complete {" "$work/report"
