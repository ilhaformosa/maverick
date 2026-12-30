#!/usr/bin/env bash
# The caller verifies the binaries and bounds the entire process group.
# Keep only complete passing windows. Do not replay a failed position.
set -euo pipefail
umask 077
exec 2>/dev/null

index=0
shape=none
variant=0
stage=preflight
on_exit() {
  local rc=$?
  if ((rc != 0)); then
    printf 'h2slow_aborted {"index":%d,"shape":"%s","variant":%d,"stage":"%s","exit":%d}\n' "$index" "$shape" "$variant" "$stage" "$rc"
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
  jq -nRer --argjson index "$1" --arg shape "$2" --argjson variant "$3" --argjson sample_first "$4" '
    def check($ok): if $ok then . else error("invalid paced evidence") end;
    def numeric: type == "number" and isfinite and . >= 0;
    def stamp: numeric and floor == . and . < 9007199254740992;
    def marks($n): type == "array" and length == $n and all(.[]; stamp) and . == sort;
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
    def client:
      ({admitted,replies} | counters)
      + {pool:(.pool | {connections_created,streams_opened,streams_reused,reconnects,
              idle_retirements,closed_retirements,readiness_failures,stream_open_failures,
              timeout_retirements,handshake_timeouts} | counters),
         ends:(.ends | {graceful,reset,interrupted,idle_timeouts,cancelled,failures_after_reply} | counters)};
    def study:
      check(.stopped == [1,1,1] and (.final_flows | stamp) and .variant == $variant
            and .sample_first == $sample_first
            and (.load_us | stamp) and (.sample_us | marks(12))
            and (.churn_us | type == "array" and length > 0 and length <= 30 and all(.[]; marks(3))))
      | {stopped,final_flows,load_us,sample_us,churn_us,sample_first,
         initial:(.initial | client),resumed:(.resumed | client),
         write_us:(.write_us | check(type == "array" and length == 3) | map(percentiles))};
    def detail:
      check(.kind == "short" or .kind == "long")
      | (if .kind == "short" then 11 else 20 end) as $width
      | check((.offset | stamp) and (.rows | type == "array" and length > 0 and length <= 40)
          and all(.rows[]; type == "array" and length == $width and all(.[]; stamp)))
      | {index:$index,shape:$shape,variant:$variant,kind,offset,rows};

    [inputs]
    | check([.[] | select(startswith("test soak::paced_h2_reference ... "))] | length == 1)
    | check([.[] | select(startswith("test result: ok. 1 passed; 0 failed; 0 ignored;"))] | length == 1)
    | [.[] | capture("^h2phase (?<key>[a-z_]+) (?<value>[0-9]+)$") | .value |= tonumber] as $phases
    | check(($phases | map(.key)) == ["start","baseline","setup","load","drain","cancel",
          "interrupt","recover","idle","held","client_stop","restart","resume","restart_stop",
          "server_stop","complete"] and ($phases | map(.value) | marks(16)))
    | [.[] | select(startswith("h2rows ")) | ltrimstr("h2rows ") | fromjson | detail] as $details
    | [.[] | select(startswith("h2study ")) | ltrimstr("h2study ") | fromjson | study] as $reports
    | check(($reports | length) == 1)
    | [.[] | capture("(?:^| )(?<tag>paced_reference|soak|pacing) (?<data>[{].*[}])$") | .data |= fromjson]
    | check(map(.tag) == ["paced_reference","soak","pacing","soak","pacing",
                          "soak","soak","soak","soak","soak","soak"])
    | check(.[0].data == {shape:$shape, kib:64, planned_mib:600} and all(.[1:][]; .data.carrier == "h2"))
    | {index:$index, shape:$shape, variant:$variant, reference:.[0].data,
       study:($reports[0] + {phase_us:($phases | from_entries)}),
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
    | check(.study.initial.admitted == $drained+1 and .study.initial.replies == $drained-5
            and .study.resumed.admitted == 8 and .study.resumed.replies == 8
            and .study.final_flows == $drained+9)
    | [$details[] | select(.kind == "short")] as $parts
    | [$parts[].rows[]] as $short
    | [$details[] | select(.kind == "long")] as $long
    | check(($parts | map(.offset)) == [range(0;$load.short_flows;40)]
            and ($short | map(.[0])) == [range($load.short_flows)]
            and ($load.short_flows % 4) == 0 and $load.short_flows <= 120
            and ($long | length) == 1 and $long[0].offset == 0)
    | $long[0].rows as $directions
    | check(($directions | map(2*.[0]+.[1])) == [range(32)]
            and all($directions[]; .[2] == .[3] and .[2] == .[4]*65536 and .[4]+.[13] == 300)
            and ($directions | map(.[3]) | add) == $load.long_bytes
            and ($directions | map(.[5]) | add) == $load.timing.reads)
    # The load origin is relative to the phase clock. All sample, batch
    # and endpoint marks are microseconds relative to the load itself.
    | .study as $study | $study.sample_us as $sample | $study.churn_us as $churn
    | $study.phase_us as $phase | $study.load_us as $origin
    | .pacing[0] as $initial | ($initial.short_flows / 4) as $before
    | check($phase.load <= $origin and $phase.drain >= $origin + 30000000
            and $phase.held >= $phase.idle + 15000000
            and $origin + $sample[11] <= $phase.cancel
            and $sample[11] <= $load.transfer_seconds * 1000000 + 1
            and $sample[1] < 30000000 and $churn[0][0] <= $sample[0]
            and $sample[1] <= $initial.seconds * 1000000 + 1
            and $initial.seconds * 1000000 <= $sample[2] + 1
            and $origin + $sample[3] <= $s[1].elapsed_seconds * 1000000 + 1
            and $s[1].elapsed_seconds * 1000000 <= $origin + $sample[4] + 2)
    | check(($before | stamp) and $before <= ($churn | length)
            and ($before == 0 or $churn[$before-1][2] <= $sample[1])
            and ($before == ($churn | length) or
                ($sample[1] <= $churn[$before][1] and
                 ($variant >= 2 or $sample[11] <= $churn[$before][1]))))
    | check(4*($churn | length) == $load.short_flows and
        all(range($churn | length); . as $i |
            $churn[$i][0] >= 1000000*$i and $churn[$i][1] < 30000000 and
            $origin + $churn[$i][2] <= $phase.drain and
            ($i == 0 or ($churn[$i][0] >= $churn[$i-1][0] + 1000000 and
                         $churn[$i-1][2] <= $churn[$i][1]))))
    | check(all($short[]; . as $r | ($r[0]/4 | floor) as $i |
        $r[1] == 1000000*$i and $r[2] == $churn[$i][0] and
        $r[3] >= $churn[$i][1] and $r[10] <= $churn[$i][2] and
        ([$r[3,4,5,6,7,10]] | marks(6)) and ([$r[4,8,9,10]] | marks(4))))
    | check(all($directions[]; . as $r |
        $r[1] <= 1 and $r[4] > 0 and
        $r[18] == 100000 * ($r[4]-1) + 3125 * (2*$r[0]+(($r[1]+$variant)%2)) and
        $r[18] <= $r[8] and $r[8] < 30000000 and
        ([$r[7,8,9,11]] | marks(4)) and ([$r[7,17,10,12]] | marks(4)) and
        $r[6] <= $r[3] and $r[19] <= $r[2] and
        ([$r[14,15,16]] | marks(3)) and
        ([$r[11,12]] | max) <= $load.transfer_seconds * 1000000 + 1))
    | [($details[] | "h2slow_detail \(tojson)"), "h2slow_window \(tojson)"]
    | check(all(.[]; utf8bytelength < 10000)) | .[]
  '
}

# Low bit changes only the initial direction, high bit changes whether
# resource sampling runs independently. Mirror the complete first half.
shape='split'
for variant in 0 1 2 3  1 3 0 2  2 0 3 1  3 2 1 0; do
  stage=launch
  if ((index < 4 || index >= 12)); then
    sample_first=true
  else
    sample_first=false
  fi
  printf 'h2slow_begin {"index":%d,"shape":"%s","variant":%d}\n' "$index" "$shape" "$variant"
  raw=$(env -i PATH="$PATH" LC_ALL=C TMPDIR="${TMPDIR:-/tmp}" HOME="${TMPDIR:-/tmp}" \
    MAVERICK_H2_PACED_STUDY=1 MAVERICK_H2_PACED_CASE="$variant" MAVERICK_H2_SAMPLE_FIRST="$sample_first" \
    MAVERICK_CANDIDATE_CLI="$candidate" MAVERICK_SINGLE_ROUTES=h2 \
    MAVERICK_SOAK_SECONDS=30 MAVERICK_PACED_KIB=64 MAVERICK_PACED_SHAPE="$shape" \
    "$driver" --ignored --exact soak::paced_h2_reference --test-threads=1 --nocapture) || {
    rc=$?
    while read -r tag name _; do
      if [[ $tag == h2phase ]]; then
        case "$name" in
          start|baseline|setup|load|drain|cancel|interrupt|recover|idle|held|client_stop|restart|resume|restart_stop|server_stop|complete)
            stage=$name ;;
        esac
      fi
    done <<<"$raw"
    exit "$rc"
  }
  stage=validate
  printf '%s\n' "$raw" | window "$index" "$shape" "$variant" "$sample_first"
  index=$((index + 1))
done
printf 'h2slow_end {"windows":%d}\n' "$index"
