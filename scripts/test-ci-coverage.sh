#!/usr/bin/env bash
# Exercise failure paths on the host's Bash, including macOS Bash 3.2.
set -euo pipefail
cd "$(dirname "$0")/.."

# Users may follow the guide in a tag before a later manifest exists.
# Catch a release link or a download command left at the previous version.
guide_version="$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)"
previous="$(./scripts/release-channel.sh --list manifests |
  awk -v current="$guide_version" '$0!=current {last=$0} END {print last}')"
previous_guide="$(./scripts/release-channel.sh --guide "$previous")"
current_guides() {
  local readme=$1 quick=$2 url="https://github.com/ilhaformosa/maverick/releases/tag"
  grep -Fq "[Maverick $guide_version]($url/v$guide_version)" "$readme" &&
    grep -Fq "($url/v$previous)" "$readme" &&
    grep -Fq "($previous_guide)" "$readme" &&
    grep -Fq "(docs/releases/v$previous.manifest)" "$readme" &&
    grep -Fq "[$guide_version release]($url/v$guide_version)" "$quick" &&
    grep -Fxq "  base=\"maverick-$guide_version-pilot-\$target\"" "$quick" &&
    grep -Fxq "mkdir -m 700 maverick-$guide_version &&" "$quick" &&
    grep -Fxq "tar -xzf \"\$base.tar.gz\" -C maverick-$guide_version &&" "$quick" &&
    grep -Fxq "cd maverick-$guide_version/maverick-pilot &&" "$quick" &&
    grep -Fq "Expect \`maverick $guide_version\`" "$quick"
}
current_guides README.md docs/QUICKSTART.md || { echo "Update the version in the release guides" >&2; exit 1; }
if [[ $# == 1 && "$1" == --guides-only ]]; then exit 0; fi
[[ $# == 0 ]] || exit 2

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export GITHUB_STEP_SUMMARY="$work/summary"
for field in '/ release]/' '/base=/' '/mkdir -m 700 maverick-/' '/tar -xzf/' '/^cd maverick-/' '/^Expect /'; do
  sed "${field}s/[0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*/0.0.0/g" docs/QUICKSTART.md >"$work/stale"
  if current_guides README.md "$work/stale"; then echo "Stale guide accepted ($field)" >&2; exit 1; fi
done
sed 's|/tag/v[0-9.]*|/tag/v0.0.0|g' README.md >"$work/stale"
if current_guides "$work/stale" docs/QUICKSTART.md; then echo "Stale README accepted" >&2; exit 1; fi

(
  source scripts/validation-budget.sh
  unset MAVERICK_VALIDATION_DEADLINE
  [[ "$(validation_seconds_left 90 30)" == 90 ]] || exit 1
  date() { echo 2000000000; }
  export MAVERICK_VALIDATION_DEADLINE=2000000040
  [[ "$(validation_seconds_left 90 30)" == 10 ]] || exit 1
  [[ "$(validation_seconds_left 5 30)" == 5 ]] || exit 1
  for deadline in '' invalid 2000000030 2000000000 2000003601; do
    if MAVERICK_VALIDATION_DEADLINE="$deadline" validation_seconds_left 90 30 >/dev/null 2>&1; then
      echo "Invalid or exhausted budget accepted" >&2
      exit 1
    fi
  done
)
for check in quick load; do
  code=0
  MAVERICK_VALIDATION_DEADLINE=1 ./scripts/check.sh "$check" >"$work/expiry" 2>&1 || code=$?
  [[ "$code" == 124 ]] && grep -q 'No validation time left' "$work/expiry" || exit 1
done
printf 'Coverage tools: Bash %s and %s\n' "$BASH_VERSION" "$(jq --version)"

# Keep live installations on the package hosts. Run all four H3 groups
# on each platform's other host before its isolated candidate check.
awk '
  /^  [a-z-]+:$/ { job=$1 }
  /^      - / { matrix=0 }
  /^      - name: Verify published Stable baselines,/ { matrix=1 }
  /MAVERICK_STABLE_JOBS:/ { exit 1 }
  /test-stable-patch-interop[.]sh --all-published/ {
    if (!matrix || (job != "linux-gate:" && job != "macos-sbom-gate:")) exit 1
    live[job]++
  }
  /^      - &h3-(loopback|sdk|transport|cli)$/ {
    if (job != "linux-variants:" || candidate[job]) exit 1
    linux[substr($2,5)]++
  }
  /^      - [*]h3-(loopback|sdk|transport|cli)$/ {
    if (job != "macos-quiche-candidate:" || candidate[job]) exit 1
    mac[substr($2,5)]++
  }
  /check[.]sh quiche-candidate/ { candidate[job]++ }
  END {
    if (live["linux-gate:"] != 1 || live["macos-sbom-gate:"] != 1) exit 1
    if (candidate["linux-variants:"] != 1 || candidate["macos-quiche-candidate:"] != 1) exit 1
    split("loopback sdk transport cli", groups, " ")
    for (i in groups) if (mac[groups[i]] != 1 || linux[groups[i]] != 1) exit 1
  }
' .github/workflows/ci.yml || { echo "Unexpected native or H3 scheduling" >&2; exit 1; }

# An SDK snapshot tests a different pairing from old source with today's SDK.
awk '
  /^  [a-z-]+:$/ { job=$1 }
  /^      - / { upgrade=0; product=0 }
  /^      - name: Run the local product harness$/ {
    if (job != "linux-variants:") exit 1
    product=1
  }
  product && /^        id: product$/ { harness_id++ }
  product && $2 == "./scripts/local-harness.sh" && $3 == "--ci-product" { harness++ }
  /^      - name: Verify the latest Stable consumer source with the current SDK$/ {
    if (job != "linux-variants:") exit 1
    upgrade=1
  }
  upgrade && /^        id: consumer$/ { id_count++ }
  upgrade && /release-channel\.sh --list manifests/ { manifest++ }
  upgrade && /revision=.*docs\/releases\/v\$previous\.manifest/ { revision++ }
  upgrade && /git rev-parse --verify "refs\/tags\/v\$previous/ { tag++ }
  upgrade && /head -n 3 "docs\/releases\/v\$previous\.manifest"/ { header++ }
  upgrade && /test-sdk-consumer\.sh --upgrade-from "\$revision"$/ { command_count++ }
  END {
    if (harness_id != 1 || harness != 1 || id_count != 1 || manifest != 1 ||
        revision != 1 || tag != 1 || header != 1 || command_count != 1) exit 1
  }
' .github/workflows/ci.yml || { echo "Missing Linux product or Stable consumer source check" >&2; exit 1; }

# A product failure must stop before the offline fixtures start. After
# that, join both sides even on failure, before touching the backend.
combined="$work/combined"
mkdir -p "$combined/scripts" "$combined/script"
cp scripts/check.sh scripts/validation-budget.sh "$combined/scripts/"
cat >"$combined/scripts/local-harness.sh" <<'HARNESS'
#!/usr/bin/env bash
set -eu
case "$1" in
  --ci-delivery) [[ -f product.done ]] || exit 72; sleep 0.1; touch delivery.done; exit "$DELIVERY" ;;
  --ci-product) touch product.done; exit "$PRODUCT" ;;
  *) exit 73 ;;
esac
HARNESS
for entry in scripts/check-{rustls,h3,quiche-candidate}.sh script/test_macos.sh; do
  cat >"$combined/$entry" <<'STUB'
#!/usr/bin/env bash
set -eu
case "$0" in
  *check-rustls.sh) touch rustls.done; exit "$RUSTLS" ;;
  *check-quiche-candidate.sh) [[ -f delivery.done && -f product.done && -f rustls.done ]] || exit 74; touch isolated.done ;;
esac
STUB
done
chmod +x "$combined"/{script,scripts}/*.sh
for failure in product delivery rustls none; do
  rm -f "$combined"/{delivery,product,rustls,isolated}.done
  result=0 product=0 delivery=0 rustls=0
  case "$failure" in
    product) product=26 ;;
    delivery) delivery=25 ;;
    rustls) rustls=27 ;;
  esac
  DELIVERY=$delivery PRODUCT=$product RUSTLS=$rustls "$combined/scripts/check.sh" >"$work/joined" 2>&1 || result=$?
  [[ -f "$combined/product.done" && $result == "$((product + delivery + rustls))" ]] || exit 1
  if [[ $failure == product ]]; then
    [[ ! -e "$combined/delivery.done" && ! -e "$combined/rustls.done" ]] || exit 1
  else
    [[ -f "$combined/delivery.done" && -f "$combined/rustls.done" ]] || exit 1
  fi
  if [[ $failure == none ]]; then
    [[ -f "$combined/isolated.done" ]] || exit 1
  else
    [[ ! -e "$combined/isolated.done" ]] || exit 1
  fi
done

# Feed short, synthetic process samples to the local load wrapper. Supply
# only a fixture driver, including on a Mac without GNU timeout.
samples="$work/load"
mkdir "$samples"
jq -nr '
  ("h3","auto","h2") as $r |
  def point($phase;$i):
    {cpu_seconds:$i,rss_kib:1024} as $p |
    "soak " + ({carrier:$r,phase:$phase,client:$p,server:$p,generator_cpu_seconds:$i,h3_packet_queue_drops:0}|tojson);
  def tick($i): "pacing " + ({carrier:$r,writes:$i,groups:$i,received_bytes:$i,seconds:$i,over_5ms:0}|tojson);
  point("baseline";0), (range(5) as $i | tick($i), point("load-0";$i)),
  tick(5), point("drained-0";5),
  ("soak " + ({carrier:$r,load_seconds:({h3:720,auto:600,h2:360}[$r]),block_bytes:1,
    long_bytes:5,short_flows:1,recovery:"passed"}|tojson)), ("load_complete " + $r)
' >"$samples/sustained"
jq -nr '("h3","auto","h2") as $r |
  "mixed_load " + ({configured:$r,carrier:(if $r=="h2" then "h2_reliable" else "h3_native" end),
    sent:180000,target_received:180000,app_received:180000,queue_full:0,h3_packet_queue_drops:0}|tojson)
' >"$samples/mixed"
cat >"$samples/cargo" <<'CARGO'
#!/usr/bin/env bash
jq -cn --arg exe "$SAMPLES/driver" '{target:{name:"h3_product"},executable:$exe}'
CARGO
cat >"$samples/driver" <<'DRIVER'
#!/usr/bin/env bash
set -eu
shift 4
case "$1" in
  soak::priority_load)
    cat "$SAMPLES/sustained"
    if [[ "$CASE" == duplicate ]]; then grep '"recovery"' "$SAMPLES/sustained"; fi ;;
  mixed_load::concurrent_applications)
    if [[ "$CASE" == missing ]]; then sed '2d' "$SAMPLES/mixed"
    else cat "$SAMPLES/mixed"; fi ;;
  mixed_load::idle_and_reconnect) if [[ "$CASE" == stopped ]]; then exit 24; fi ;;
esac
echo "test result: ok. $# passed; 0 failed;"
DRIVER
cat >"$samples/timeout" <<'TIMEOUT'
#!/usr/bin/env bash
shift 3
exec "$@"
TIMEOUT
chmod +x "$samples/cargo" "$samples/driver" "$samples/timeout"
for tool in lsof curl python3; do ln -s driver "$samples/$tool"; done
for scenario in complete missing duplicate stopped; do
  trial="$samples/$scenario"
  mkdir -p "$trial/scripts"
  cp scripts/check-local-load.sh scripts/validation-budget.sh "$trial/scripts/"
  result=0
  # Only canned inputs run here. Keep the caller's real deadline on the outer check.
  PATH="$samples:$PATH" SAMPLES="$samples" CASE="$scenario" env -u MAVERICK_VALIDATION_DEADLINE \
    bash "$trial/scripts/check-local-load.sh" \
    >"$trial/log" 2>&1 || result=$?
  outputs=("$trial"/runtime-evidence/local-load.*)
  summary="${outputs[0]}/summary.json"
  progress="${outputs[0]}/progress.log"
  if [[ "$scenario" == complete ]]; then
    [[ "$result" == 0 ]] || exit 1
    jq -e 'map(.carrier)==["auto","h2","h3"] and all(.[]; (.intervals|length)==3)' "$summary" >/dev/null
  else
    [[ "$result" != 0 && ! -f "$summary" ]] || exit 1
    grep -q ' load passed$' "$progress"
    if [[ "$scenario" == stopped ]]; then
      [[ "$result" == 24 ]] || exit 1
      grep -q ' idle incomplete exit=24$' "$progress"
    else
      grep -q ' summary incomplete exit=' "$progress"
    fi
  fi
done

awk '/name: Require all applicable checks/ { gate=1 }
     gate && /run: \|/ { body=1; next }
     body && !/^          / { exit }
     body {print}' .github/workflows/ci.yml >"$work/gate"
grep -Fq 'VARIANTS_RESULT' "$work/gate"
grep -Fq 'RESEARCH_RESULT' "$work/gate"
gate() {
  SCOPE_RESULT=success DOCS_ONLY="$1" LINUX_RESULT="$2" MACOS_RESULT="$3" RESEARCH_RESULT="$4" VARIANTS_RESULT="$5" DELIVERY_RESULT="${6-success}" \
    LINUX_UPSTREAM="${7-success}" MACOS_UPSTREAM="${8-success}" CONSUMER_RESULT="${9-success}" PRODUCT_RESULT="${10-success}" \
    LINUX_H3="${11-true}" MACOS_H3="${12-true}" bash "$work/gate"
}
gate true skipped skipped skipped skipped ""
# Nine required jobs or step outcomes, followed by the two H3 aggregates.
passing=(success success success success success success success success success true true)
gate false "${passing[@]}"
for failure in failure skipped cancelled false ""; do
  for index in "${!passing[@]}"; do
    outcomes=("${passing[@]}")
    outcomes[index]=$failure
    if gate false "${outcomes[@]}"; then
      echo "CI accepted incomplete native checks at position $index" >&2
      exit 1
    fi
  done
done

# No builds or network access. A passing test without the expected exchanges
# must fail even when the next variant would succeed.
cat >"$work/cargo" <<'CARGO'
#!/usr/bin/env bash
if [[ "$1" == metadata ]]; then
  printf '{"packages":[{"name":"connector-client","dependencies":[{"name":"maverick-sdk"}%s]}]}\n' "${EXTRA_TEST_DEPENDENCY:-}"
fi
CARGO
cat >"$work/driver" <<'DRIVER'
#!/usr/bin/env bash
echo 'test result: ok. 1 passed; 0 failed;'
if [[ "$MAVERICK_CONSUMER_BUILD" != minimal ]]; then
  echo "independent consumer $MAVERICK_CONSUMER_BUILD h2 allow_reliable OK"
fi
DRIVER
chmod +x "$work/cargo" "$work/driver"
if PATH="$work:$PATH" MAVERICK_CONSUMER_DRIVER="$work/driver" \
  EXTRA_TEST_DEPENDENCY=',{"name":"maverick-client","rename":"client"}' \
  CARGO_TARGET_DIR="$work" ./scripts/test-sdk-consumer.sh >"$work/dependency" 2>&1; then
  echo "A direct client dependency passed the SDK check" >&2
  exit 1
fi
grep -q '^Expected an independent consumer' "$work/dependency"
if PATH="$work:$PATH" MAVERICK_CONSUMER_DRIVER="$work/driver" \
  CARGO_TARGET_DIR="$work" ./scripts/test-sdk-consumer.sh >"$work/result" 2>&1; then
  echo "An empty consumer trial passed" >&2
  exit 1
fi
grep -q '^Client SDK minimal against candidate' "$work/result"
if grep -q '^Client SDK browser' "$work/result"; then
  echo "Consumer checks continued after a missing result" >&2
  exit 1
fi

# A complete candidate run cannot cover for the published server.
# Exercise missing and duplicate recovery evidence separately from a
# repeated route that would otherwise mask the missing fallback trial.
cat >"$work/driver" <<'DRIVER'
#!/usr/bin/env bash
printf 'test consumer::external_client ... '
if [[ "$MAVERICK_CONSUMER_BUILD" == browser ]]; then
  marker='Recovered all seven two-slot checkpoints after host exit'
  case "$SDK_FAULT:$MAVERICK_CANDIDATE_CLI" in
    missing:current) ;;
    repeated:previous) echo "$marker"; echo "$marker" ;;
    *) echo "$marker" ;;
  esac
fi
if [[ "$MAVERICK_CONSUMER_BUILD" == h3 ]]; then
  echo 'independent consumer h3 h3 native_required OK'
  echo 'independent consumer h3 auto allow_reliable OK'
  echo 'independent consumer h3 auto native_required OK'
  if [[ "$SDK_FAULT" == fallback && "$MAVERICK_CANDIDATE_CLI" == previous ]]; then
    echo 'independent consumer h3 auto allow_reliable OK'
  else
    echo 'independent consumer h3 fallback allow_reliable OK'
  fi
else
  echo "independent consumer $MAVERICK_CONSUMER_BUILD h2 allow_reliable OK"
fi
echo 'test result: ok. 1 passed; 0 failed;'
DRIVER
for fault in missing repeated fallback; do
  case "$fault" in
    missing) expected='browser against candidate' ;;
    repeated) expected='browser against published' ;;
    fallback) expected='h3 against published' ;;
  esac
  if PATH="$work:$PATH" MAVERICK_CONSUMER_DRIVER="$work/driver" SDK_FAULT="$fault" \
    MAVERICK_CANDIDATE_CLI=current MAVERICK_BASELINE_CLI=previous \
    CARGO_TARGET_DIR="$work" ./scripts/test-sdk-consumer.sh >"$work/consumer-$fault" 2>&1; then
    echo "The consumer check accepted incomplete coverage ($fault)" >&2
    exit 1
  fi
  grep -Fxq "Incomplete SDK coverage for $expected" "$work/consumer-$fault"
done

# A selected H3 group must report a failed command, including failure
# in either concurrent loopback suite. Wait for the other suite to exit.
cat >"$work/cargo" <<'H3'
#!/usr/bin/env bash
case " $* " in
  *" --test connector "*) suite=connector ;;
  *" --test h3_product "*) suite=h3_product ;;
  *) exit 21 ;;
esac
if [[ "$suite" == "$FAIL_SUITE" ]]; then exit 22; fi
sleep 0.1
touch "$H3_PEER"
H3
chmod +x "$work/cargo"
for suite in connector h3_product; do
  result=0
  CARGO_BIN="$work/cargo" FAIL_SUITE="$suite" H3_PEER="$work/peer-$suite" \
    ./scripts/check.sh h3 loopback >"$work/h3" 2>&1 || result=$?
  [[ "$result" == 22 && -f "$work/peer-$suite" ]] || {
    echo "H3 loopback lost the $suite failure or returned before its peer" >&2
    exit 1
  }
done
for group in sdk transport cli upstream unknown; do
  result=0
  expected=21
  if [[ "$group" == unknown ]]; then expected=2; fi
  CARGO_BIN="$work/cargo" ./scripts/check.sh h3 "$group" >"$work/h3" 2>&1 || result=$?
  [[ "$result" == "$expected" ]] || {
    echo "H3 selection failed for $group (status $result)" >&2
    exit 1
  }
done

# Exercise record completeness without a network or a speed threshold.
jq -nr '
  (false,true) as $candidate
  | (null,null,null,10,10,20,20,40,40,60,60) as $delay
  | [range(if $delay then 8 else 0 end)|1] as $pauses
  | {candidate:$candidate,requested_pause_ms:$delay,
     server_pauses_us:$pauses,server_stop_lag_us:$pauses,
     pool:{connections_created:1,streams_reused:113},recovery:{udp_replies:1,tcp_us:5,udp_us:8},
     short_in_window:0,
     short_progress:{completed:32,completed_per_100ms:[range(14)|0],
       first_start_lag_us:10,longest_completion_gap_us:2000000,tail_after_load_us:1000000},
     host_delta:{receive_full:null,send_full:null,memory_denied:null},
     samples:[range(16)|{udp:{replies:999,at_target:999}}],
     delivery:{
       counts:{sent:16000,local_received:16000,local_queued:16000,client_sent:16000,
         server_received:15984,server_to_target:15984,at_target:15984,target_sent:15984,
         server_from_target:15984,server_sent:15984,client_received:15984,
         client_replies:15984,local_delivered:15984,at_app:15984},
       transport:{client_loss:16,server_loss:0,client_queue_full:0,server_queue_full:0},
       late:{from_send:3,from_plan:4,plan_only:1,sender_over_100ms:1,
         upload:1,echo:0,download:1,combined:1}}}
  | "native_shared " + tojson
' >"$work/observations"
jq -eRn -f scripts/check-shared-window.jq "$work/observations" >/dev/null || {
  echo "Complete shared H3 observations rejected by $(jq --version)" >&2
  exit 1
}
for mutation in '1d' '1s/"udp_replies":1/"udp_replies":0/' '1s/"from_send":3/"from_send":4/' \
  '1s/local_queued/missing/' '1s/client_loss/missing/' '1s/from_plan/missing/' \
  '1s/longest_completion_gap_us/missing/' '4s/server_pauses_us/missing/'; do
  sed "$mutation" "$work/observations" >"$work/partial"
  if jq -eRn -f scripts/check-shared-window.jq "$work/partial" >/dev/null; then
    echo "The shared upload check accepted incomplete evidence ($mutation)" >&2
    exit 1
  fi
done

# Independent clients store one recovery each, including the single-client
# and sender-pause cases. Two missing replies share one application counter.
jq -nc '
  {tcp_us:3,udp_us:4,udp_replies:1} as $pair |
  {sent_in_window:1000,replies:1000,in_load:999,in_tail:1,unanswered:0} as $udp |
  def independent($n): {clients:$n,delivery:{recovery_replies:$n},
    samples:[range($n) | {udp:$udp,recovery:$pair}]};
  {os:"macos",pressure:[range(4) | {}],
   window:[(1,1,4,4) | independent(.)],catchup:[independent(1)],
   shared:[range(22) | {clients:1,delivery:{recovery_replies:1},recovery:$pair,
    samples:[range(16) | {udp:$udp}]}],
   startup:[range(24) as $i |
   {sample:{fresh:{start_us:1400000,result:$pair},retained_progress:{recovery_after_load:true},
    delivery:{recovery_replies:1},samples:[range(16) |
     {app:0,udp:(if $i == 0 and . < 2 then
       $udp + {replies:999,in_tail:0,unanswered:1,endpoint_socket_drops:{app:2}}
       else $udp end)}]}}]}
' >"$work/pressure"
jq -r '("pressure","window","catchup","shared") as $k |
  "native_" + $k + " " + (.[$k][] | tojson)' "$work/pressure" >"$work/native"
jq -r '.startup[] | "startup_window " + tojson' "$work/pressure" >"$work/startup"
jq -cenR --arg os macos -f scripts/summarize-h3.jq "$work/native" "$work/startup" |
  jq -e '.matrix_complete and .timing_complete and .windows == 55 and
    .fixed_without_recovery == 4 and .recovery_windows == 51 and .recovery_pairs == 57 and
    .unknown_recovery == 0 and .failed_recovery == 0 and
    .affected_app_sockets == 1 and .app_socket_drops == 2 and .unknown_app_readings == 0' >/dev/null
jq -c 'del(.window[0].samples[0].recovery) |
  .window[2].samples[0].recovery.udp_replies = 0 |
  .catchup[0].samples[0].udp.in_tail = 0 |
  .startup[0].sample.samples[0].udp.endpoint_socket_drops.app = 3 |
  .startup[1].sample.fresh.start_us = 1399999' "$work/pressure" |
  jq -ce -f scripts/summarize-h3.jq |
  jq -e '.matrix_complete and (.timing_complete | not) and
    .unknown_recovery == 1 and .failed_recovery == 2 and
    .unknown_app_readings == 1 and .app_socket_drops == null' >/dev/null

# Identical missing replies can belong to one shared socket or two
# independent sockets. The nominal high setting may be capped or overlap.
jq -r '
  range(8) as $i |
  (if $i < 2 or $i >= 6 then 1 else 16 end) as $n |
  (if $i % 4 == 0 or $i % 4 == 3 then 212992 else 1048576 end) as $goal |
  .startup[if $n==16 and $goal==1048576 then 1 else 0 end].sample as $s |
  {order:$i, case:(if $n==1 then "buffer-one" else "buffer-many" end),
   sample:($s + {associations:$n, app_buffer_goal:$goal,
     app_buffers:[range($n) | if $n==1 then ([$goal,425984] | min) else $goal end]}
     | .samples |= (to_entries | map(.key as $index | .value | .app=($index % $n)))
     | if $i==2 then .app_buffers[15]=212992
       elif $i==1 then .samples[0].udp.endpoint_socket_drops.app=null
       else . end)}
  | "buffer_window " + tojson
' "$work/pressure" >"$work/buffers"
jq -cenR --arg mode buffers -f scripts/summarize-h3.jq "$work/buffers" |
  jq -e '(.[] | select(.case=="buffer-one")) as $one |
    (.[] | select(.case=="buffer-many")) as $many |
    $one.separation=="distinct" and $one.levels[0].status=="achieved" and
    $one.levels[0].missing_replies==4 and $one.levels[0].app_socket_drops==4 and
    $one.levels[1].status=="capped" and $one.levels[1].actual_bytes==[425984] and
    $one.levels[1].unknown_app_readings==1 and $one.levels[1].app_socket_drops==null and
    $many.levels[0].app_socket_drops==8 and $many.levels[1].status=="mixed" and
    $many.levels[1].affected_app_sockets==0 and $many.levels[1].app_socket_drops==null and
    $many.separation=="overlap"' >/dev/null
if sed '1d' "$work/buffers" | jq -enR --arg mode buffers -f scripts/summarize-h3.jq >/dev/null 2>&1; then
  echo "Incomplete application buffer comparison accepted" >&2
  exit 1
fi

# The first window starts late and must remain in the comparison.
app_sha="$(printf '%064d' 1)"
jq -nr --arg sha "$app_sha" '
  ("startup_begin " + ({baseline:$sha,candidate:$sha,comparison:"same",blocks:1,windows:12}|tojson)),
  (range(12) as $i |
   ["Local","Reader","Split","Split","Reader","Local"][($i/2 | floor)] as $layout |
   {Local:[],Reader:["reader"],Split:["reader","sender"]}[$layout] as $roles |
   {order:$i,block:0,slot:($i%2 + (if $i<6 then 0 else 2 end)),
    candidate:([false,true,true,false][$i%4]),case:("auto-one-" + ($layout|ascii_downcase)),
    sample:{route:"auto",listener:"dual",requested_workers_per_process:null,associations:1,
      comparable:($i>0),retained_progress:{started_in_load:($i>0),recovery_after_load:true},
      app_driver:{layout:$layout,spread:false,workers:[$roles[] |
        {role:.,clock_uncertainty_ns:400,cpu_ms:{total:3,user:2,system:1}}]},
      coverage:[range(16)|{target:.,valid:true,retained:"verified",sent_in_window:1000}],
      delivery:{ordered:true,counts:{sent:16000}},excluded_udp_exchanges:17,
      short:{events_us:[range(32)|[1,2,7,8,9]],local_setup_us:[range(32)|[2,3,4,5,6]]},
      duplex_probe:{bytes_each_way:4194304,after_load_us:2000000,seconds:[1,2],setup_ms:[0,1]}}}
   | "startup_window " + tojson),
  ("startup_complete " + ({windows:12,comparable:11}|tojson))
' >"$work/app-windows"
app_windows() {
  jq -eRn --arg executable "$app_sha" -f scripts/check-app-window.jq "$1" >/dev/null
}
app_windows "$work/app-windows" || { echo "Complete H3 application evidence rejected" >&2; exit 1; }
for mutation in '1s/0000/1111/g' '2d' '2p' '2s/"comparable":false/"comparable":null/' \
  '2s/"valid":true/"valid":1/' '2s/2,3,4,5,6/null,null,null,null,null/' \
  '2s/1,2,7,8,9/1,2,7,8,-1/' '4s/"role":"reader"/"role":"sender"/' '4s/clock_uncertainty_ns/missing/' \
  '6s/"system":1/"system":null/' '14s/"comparable":11/"comparable":12/'; do
  sed "$mutation" "$work/app-windows" >"$work/partial"
  if app_windows "$work/partial"; then
    echo "Incomplete H3 application evidence accepted ($mutation)" >&2
    exit 1
  fi
done

# Keep the two missing application replies in this valid comparison.
for direction in forward reverse; do
  jq -r --arg direction "$direction" --arg sha "$app_sha" '
    def cpu: {total:1};
    [null,null] as $a | [null,1] as $s | [1,null] as $c |
    (if $direction == "forward" then [$a,$s,$s,$a,$c,$a,$a,$c]
     else [$a,$c,$c,$a,$s,$a,$a,$s] end) as $order |
    ("role_begin " + ({executable:$sha,direction:$direction,driver_workers:4} | tojson)),
    ($order[] as $w |
      (.window[2] | .workers=$w | .samples[] += {upload_bytes:1,download_bytes:1} |
       .delivery.counts={sent:4000,local_delivered:4000,at_app:4000} |
       .short_progress.completed=32 | .work_cpu_ms={driver:cpu,server:cpu,clients:[range(4)|cpu]} |
       "role_four " + tojson),
      ({carrier:"h3",client_workers:$w[0],server_workers:$w[1],verified_bytes:805306368,
        client_cpu_per_gib:1,server_cpu_per_gib:2,driver_cpu_per_gib:1,
        samples:[range(3)|{round:.,upload_mbps:3,download_mbps:2,duplex_mbps:1}]} |
       "role_profile " + tojson),
      (("fixed","auto") as $mode | .startup[0].sample | .workers=$w | .associations=16 |
       .delivery.counts={sent:16000,local_delivered:16000,at_app:15998} |
       .cpu_including_recovery_ms={driver:cpu,server:cpu,client:cpu} |
       .short={completed:32,events_us:[range(32)|[150000+.*35000]]} |
       .bulk.streams=[range(16)|{up:1,down:1}] |
       .route=(if $mode=="fixed" then "h3" else "auto" end) |
       .listener=(if $mode=="fixed" then "h3" else "dual" end) |
       "role_" + $mode + " " + tojson)),
    ("role_complete " + ({executable:$sha} | tojson))
  ' "$work/pressure" >"$work/roles"
  role_check=(jq -eRn --arg mode roles --arg direction "$direction" --arg executable "$app_sha"
              -f scripts/summarize-h3.jq)
  "${role_check[@]}" "$work/roles" >/dev/null || { echo "Rejected complete $direction role evidence" >&2; exit 1; }
  for mutation in '2d' '3p' '3s/805306368/1/' '4s/150000/150001/' '5s/15998/16000/' \
    '6s/"workers":\[[^]]*\]/"workers":[null,null]/' '2s/udp_replies/missing/' '34s/0000/2222/'; do
    if sed "$mutation" "$work/roles" | "${role_check[@]}" >/dev/null 2>&1; then
      echo "Incomplete worker comparison accepted ($mutation)" >&2
      exit 1
    fi
  done
done

# A failing release fixture must propagate after every peer has exited.
awk '/^finish_fixture_batch\(\)/ {show=1} show {print} show && /^}/ {exit}' \
  scripts/test-release-gates.sh >"$work/batch"
grep -Fq 'finish_fixture_batch()' "$work/batch"
cat >>"$work/batch" <<'BATCH'
fail_test() { exit 18; }
fixture_pids=()
fixture_labels=()
for action in pass fail late; do
  (
    case "$action" in
      fail) exit 1 ;;
      late) sleep 0.1; touch "$1/finished" ;;
    esac
  ) &
  fixture_pids+=("$!")
  fixture_labels+=("$action")
done
finish_fixture_batch
BATCH
result=0
bash -eu "$work/batch" "$work" >"$work/batch-log" 2>&1 || result=$?
[[ "$result" == 18 && -f "$work/finished" ]] || {
  echo "Release fixture failure or peer cleanup missing (status $result)" >&2
  exit 1
}
grep -Fxq 'Release fixture failed: fail' "$work/batch-log"

# Exercise the actual Stable scheduler without building or opening sockets.
awk '/^run_selected\(\)/ {show=1} show {print} show && /^}/ {exit}' \
  scripts/test-stable-patch-interop.sh >"$work/matrix"
cat >>"$work/matrix" <<'MATRIX'
scratch=$1 failure=$2
passed=0
test_baseline() {
  [[ "$2" == rev && "$3" == sha ]] || exit 41
  case "$1" in
    a) [[ "$passed" == 0 ]] || exit 42 ;;
    b) [[ -f "$scratch/a" && "$passed" == 1 ]] || exit 43 ;;
    current) [[ -f "$scratch/b" && "$passed" == 2 ]] || exit 44 ;;
    *) exit 45 ;;
  esac
  echo "$1" >>"$scratch/order"
  if [[ "$1" == "$failure" ]]; then return 23; fi
  touch "$scratch/$1"
}
run_selected "a rev sha" "b rev sha" "current rev sha"
[[ "$passed" == 3 ]] || exit 46
MATRIX
for failure in none a b current; do
  batch="$work/matrix-$failure"
  mkdir "$batch"
  result=0
  bash -eu "$work/matrix" "$batch" "$failure" >"$batch/log" 2>&1 || result=$?
  order="$(paste -sd' ' "$batch/order")"
  case "$failure" in
    none) [[ "$result" == 0 && "$order" == "a b current" && -f "$batch/current" ]] || exit 1 ;;
    a) [[ "$result" == 23 && "$order" == a ]] || exit 1 ;;
    b) [[ "$result" == 23 && "$order" == "a b" ]] || exit 1 ;;
    current) [[ "$result" == 23 && "$order" == "a b current" ]] || exit 1 ;;
  esac
done
result=0
MAVERICK_STABLE_JOBS=2 ./scripts/test-stable-patch-interop.sh x y >"$work/overlap" 2>&1 || result=$?
[[ "$result" == 2 ]] && grep -Fxq 'Use one live installation at a time' "$work/overlap" || exit 1

# Offline archive failures still have to join the rest of their batch.
awk '/^wait_for_archives\(\)/ {show=1} show {print} show && /^}/ {exit}' \
  scripts/test-stable-patch-interop.sh >"$work/archives"
cat >>"$work/archives" <<'ARCHIVES'
pids=()
(exit 3) &
pids+=("$!")
(sleep 0.1; touch "$1/reaped") &
pids+=("$!")
if wait_for_archives; then exit 1; fi
[[ -f "$1/reaped" && "${#pids[@]}" == 0 ]] || exit 1
ARCHIVES
bash -eu "$work/archives" "$work"

# The rehearsal must wait for the successful peer and reject either failure.
mkdir -p "$work/source/scripts"
# An unavailable status query must not look like a clean repository.
awk '/^require_clean_source\(\)/ {show=1} show {print} show && /^}/ {exit}' \
  scripts/test-stable-release-rehearsal.sh >"$work/clean-source"
cat >>"$work/clean-source" <<'SOURCE'
repo_root=fixture
git() { return 42; }
fail() { exit 23; }
require_clean_source
SOURCE
result=0
bash -eu "$work/clean-source" || result=$?
[[ "$result" == 23 ]] || { echo "Could not confirm rehearsal source status" >&2; exit 1; }

awk '/^build_and_check\(\)/ {show=1} show {print} show && /^}/ {exit}' \
  scripts/test-stable-release-rehearsal.sh >"$work/rehearse"
cat >>"$work/rehearse" <<'REHEARSE'
fixture="$1/source"
repo_root="$1"
record_time() { :; }
build_and_check
REHEARSE
for program in build-pilot test-cyclonedx-sbom; do
  cat >"$work/source/scripts/$program.sh" <<'TOOL'
#!/usr/bin/env bash
[[ "${0##*/}" != "$FAIL.sh" ]] || exit 23
sleep 0.1
touch "$READY"
TOOL
  chmod +x "$work/source/scripts/$program.sh"
done
for failure in build-pilot test-cyclonedx-sbom; do
  result=0
  FAIL="$failure" READY="$work/finished-$failure" \
    bash -eu "$work/rehearse" "$work" >"$work/rehearsal-log" 2>&1 || result=$?
  [[ "$result" == 23 && -f "$work/finished-$failure" ]] || {
    echo "Rehearsal lost the $failure failure or did not wait for both jobs" >&2
    exit 1
  }
done
