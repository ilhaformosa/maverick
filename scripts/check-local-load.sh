#!/usr/bin/env bash
# One manual loopback pass. Leave five minutes for cleanup and review.
set -euo pipefail
SECONDS=0
cd "$(dirname "${BASH_SOURCE[0]}")/.."
umask 077
source scripts/validation-budget.sh
budget=$(validation_seconds_left 3300 300)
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
  local limit="$1" remaining=$((budget - SECONDS))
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
# Compare the same load boundaries on every run. Keep host details and
# process samples in the private logs, out of the short review summary.
bounded 10 jq -Rn -f /dev/stdin "$out/load.log" "$out/mixed.log" <<'JQ' | tee "$out/summary.json"
  def cpu: .client.cpu_seconds + .server.cpu_seconds;
  def hundredths: . * 100 | round / 100;
  # Pair each in-load CPU sample with the pacing record just before it.
  # Omit setup, the first interval, drain and the unmatched final tick.
  def intervals($bytes):
    map(select(.phase=="load-0")) as $s |
    map(select(.writes!=null)) as $t |
    ($s|length) as $n |
    if $n < 5 or ($t|length) != $n+1 then error("incomplete in-load samples") else
      [range(4) | 1 + (. * ($n-2) / 3 | round)] as $at |
      [range(3) as $i |
        $at[$i] as $a | $at[$i+1] as $b |
        (($t[$b].writes-$t[$a].writes) * $bytes / 1048576) as $mib |
        {from_s: ($t[$a].seconds|hundredths), to_s: ($t[$b].seconds|hundredths),
         received_mib: (($t[$b].received_bytes-$t[$a].received_bytes)/1048576),
         generator_ms_per_started_mib: (($s[$b].generator_cpu_seconds-$s[$a].generator_cpu_seconds)*1000/$mib|hundredths),
         started_mib: $mib, groups: ($t[$b].groups-$t[$a].groups),
         cpu_ms_per_started_mib: ((($s[$b]|cpu)-($s[$a]|cpu))*1000/$mib|hundredths)}]
    end;
  [inputs | capture("(?:^| )(?:soak|pacing|mixed_load) (?<row>[{].*[}])$").row | fromjson]
  | group_by(.configured // .carrier)
  | map(
      (map(select(.phase == "baseline"))[0]) as $start
      | (map(select(.phase == "drained-0"))[0]) as $end
      | (map(select(.recovery == "passed"))[0]) as $load
      | (map(select(.writes != null))[-1]) as $ticks
      | (map(select(.configured != null))[0]) as $udp
      | {
          carrier: $load.carrier, seconds: $load.load_seconds, short_flows: $load.short_flows,
          cpu_ms_per_mib: ((($end|cpu) - ($start|cpu)) * 1000 / ($load.long_bytes / 1048576) | hundredths),
          client_cpu_s: ($end.client.cpu_seconds-$start.client.cpu_seconds|hundredths),
          server_cpu_s: ($end.server.cpu_seconds-$start.server.cpu_seconds|hundredths),
          generator_cpu_s: ($end.generator_cpu_seconds-$start.generator_cpu_seconds|hundredths),
          timing: $load.timing, intervals: intervals($load.block_bytes),
          peak_rss_mib: (map(select(.client != null) | .client.rss_kib + .server.rss_kib) | max / 1024 | hundredths),
          writes: $ticks.writes, groups: $ticks.groups, late_over_5ms: $ticks.over_5ms,
          load_queue_drops: $end.h3_packet_queue_drops,
          mixed_udp: ($udp | {carrier, sent, target_received, app_received, queue_full, h3_packet_queue_drops})
        })
JQ
echo "Local acceptance passed in ${SECONDS}s"
