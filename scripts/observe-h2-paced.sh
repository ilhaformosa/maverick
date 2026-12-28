#!/usr/bin/env bash
# The caller verifies the binaries and bounds the entire process group.
# Keep only complete passing windows. Do not replay a failed position.
set -euo pipefail
umask 077
exec 2>/dev/null

index=0
on_exit() {
  local rc=$?
  if ((rc != 0)); then
    printf 'h2slow_aborted {"index":%d,"exit":%d}\n' "$index" "$rc"
  fi
}
trap on_exit EXIT

[[ $OSTYPE == linux* && $# == 2 ]] || exit 2
driver=$1
candidate=$2
for program in "$driver" "$candidate"; do
  [[ $program == /* && -f $program && -x $program ]] || exit 2
done
for tool in jq getconf ps lsof; do
  command -v "$tool" >/dev/null || exit 127
done

# The test prints a small, bounded series. Select named numeric fields, never
# raw test output, diagnostic strings, paths or the host configuration.
window() {
  jq -nRer --argjson index "$1" --arg shape "$2" '
    def check($ok): if $ok then . else error("invalid paced evidence") end;
    def numeric: type == "number" and isfinite and . >= 0;
    def counters: check(all(.[]; numeric));
    def usage: {cpu_seconds, rss_kib, descriptors} | counters;
    def snapshot:
      check(.host.os == "linux" and has("client") and
            ((.client == null) == (.phase == "client-stopped")))
      | ({elapsed_seconds, generator_cpu_seconds, active_connections, active_flows,
          active_pre_auth, tcp_flows, h3_packet_queue_drops} | counters)
        + {carrier, phase, server: (.server | usage),
           client: (if .client == null then null else .client | usage end),
           host: (.host | {load_average_1m, load_average_5m, load_average_15m} | counters)};
    def cpu:
      check(has("task_counts") and .task_counts == null)
      | ({total, user, system} | counters) + {task_counts:null};
    def percentiles:
      check(type == "array" and length == 3 and all(.[]; numeric and floor == .));
    def transfer:
      check(.cycle == 0 and .load_seconds == 30 and .concurrency == 16 and
            .block_bytes == 65536 and .transfer_seconds >= 30 and .recovery == "passed")
      | ({cycle, load_seconds, setup_seconds, transfer_seconds, concurrency,
          block_bytes, long_bytes, short_flows} | counters)
        + {carrier, recovery,
           transfer_cpu_ms: (.transfer_cpu_ms | check(type == "array" and length == 3) | map(cpu)),
           timing: (.timing | ({active_ms, peak_writes_per_ms, reads} | counters)
                    + {lateness_us_lower: (.lateness_us_lower | percentiles),
                       write_us_lower: (.write_us_lower | percentiles)})};
    def pace:
      check(.cycle == 0)
      | ({cycle, seconds, writes, groups, over_5ms, short_flows, received_bytes} | counters)
        + {carrier};

    [inputs]
    | check([.[] | select(startswith("test soak::paced_h2_reference ... "))] | length == 1)
    | check([.[] | select(startswith("test result: ok. 1 passed; 0 failed; 0 ignored;"))] | length == 1)
    | [.[] | capture("(?:^| )(?<tag>paced_reference|soak|pacing) (?<data>[{].*[}])$") | .data |= fromjson]
    | check(map(.tag) == ["paced_reference","soak","pacing","soak","pacing",
                          "soak","soak","soak","soak","soak","soak"])
    | check(.[0].data == {shape:$shape, kib:64, planned_mib:600} and all(.[1:][]; .data.carrier == "h2"))
    | {index:$index, shape:$shape, reference:.[0].data,
       soak:[.[] | select(.tag == "soak") | .data | if has("phase") then snapshot else transfer end],
       pacing:[.[] | select(.tag == "pacing") | .data | pace]}
    | .soak as $s | $s[3] as $load | .pacing[-1] as $final
    | check(($s | map(.phase)) == ["baseline","load-0","drained-0",null,"idle-0",
                                   "before-client-stop","client-stopped","restarted"])
    | check($final.received_bytes == $load.long_bytes and $load.long_bytes == $final.writes * 65536
            and $load.long_bytes > 0 and $final.short_flows == $load.short_flows and $final.seconds >= 30)
    | check(all($s[0,2,4,6,7]; .active_flows == 0) and
            $s[6].active_connections == 0 and $s[6].active_pre_auth == 0)
    # 16 long streams, a local cancellation, four interrupted targets, eight
    # recovery flows, one client exit and eight more after restart.
    | (16 + $load.short_flows + 5 + 8) as $drained
    | check([$s[0,2,4,5,6,7].tcp_flows] == [0,$drained,$drained,$drained+1,$drained+1,$drained+9])
    | "h2slow_window \(tojson)"
  '
}

for shape in fixed staggered staggered fixed staggered fixed fixed staggered; do
  raw=$(env -i PATH="$PATH" LC_ALL=C TMPDIR="${TMPDIR:-/tmp}" HOME="${TMPDIR:-/tmp}" \
    MAVERICK_CANDIDATE_CLI="$candidate" MAVERICK_SINGLE_ROUTES=h2 \
    MAVERICK_SOAK_SECONDS=30 MAVERICK_PACED_KIB=64 MAVERICK_PACED_SHAPE="$shape" \
    "$driver" --ignored --exact soak::paced_h2_reference --test-threads=1 --nocapture)
  printf '%s\n' "$raw" | window "$index" "$shape"
  index=$((index + 1))
done
