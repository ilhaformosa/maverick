#!/usr/bin/env bash
# One manual loopback pass. Leave five minutes for cleanup and review.
set -euo pipefail
SECONDS=0
cd "$(dirname "${BASH_SOURCE[0]}")/.."
umask 077
for tool in cargo jq timeout ps lsof curl python3; do
  command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
mkdir -p runtime-evidence
out="$(mktemp -d runtime-evidence/local-load.XXXXXXXX)"
echo "Private evidence in $out"
unset MAVERICK_CANDIDATE_CLI
export MAVERICK_MIXED_SECONDS=180

# One clock includes the build and every test process. Each Rust scenario
# has an inner deadline for orderly shutdown. The outer limit covers hangs,
# including stopped child processes in the timeout command's process group.
bounded() {
  local limit="$1" remaining=$((3300 - SECONDS))
  shift
  if (( remaining <= 0 )); then echo "Load budget exhausted" >&2; return 1; fi
  if (( remaining < limit )); then limit="$remaining"; fi
  timeout -s KILL "$limit" "$@"
}

binary="$(bounded 300 cargo test --locked --release -p maverick-cli \
  --features experimental-h3 --test h3_product --no-run --message-format=json-render-diagnostics |
  jq -er 'select(.target.name=="h3_product" and .executable!=null) | .executable')"
[[ -x "$binary" ]] || exit 1

check() {
  local label="$1" seconds="$2"
  shift 2
  echo "${SECONDS}s starting $label"
  bounded "$seconds" "$binary" --exact --include-ignored --test-threads=1 \
    --nocapture "$@" >"$out/$label.log"
  grep -Fq "test result: ok. $# passed; 0 failed;" "$out/$label.log" || {
    echo "Missing cases in $label" >&2
    return 1
  }
  echo "${SECONDS}s passed $label"
}

check load 1875 soak::priority_load
check mixed 610 mixed_load::concurrent_applications
for cycle in 1 2 3; do
  check "recovery-$cycle" 140 \
    delayed_path::congestion_and_recovery delayed_path::changing_path \
    resilience::configured_h3_client_recovers_after_server_restart \
    resilience::new_connections_after_client_suspension_and_remote_idle_expiry
done
check idle 190 mixed_load::idle_and_reconnect
echo "Local acceptance passed in ${SECONDS}s"
