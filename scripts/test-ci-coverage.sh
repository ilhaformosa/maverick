#!/usr/bin/env bash
# Exercise failure paths on the host's Bash, including macOS Bash 3.2.
set -euo pipefail
cd "$(dirname "$0")/.."
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export GITHUB_STEP_SUMMARY="$work/summary"

# Users may follow the guide in a tag before a later manifest exists.
# Catch a release link or a download command left at the previous version.
current_guides() {
  local version=$1 root=$2 url="https://github.com/ilhaformosa/maverick/releases/tag"
  grep -Fq "[Maverick $version]($url/v$version)" "$root/README.md" &&
    grep -Fq "[$version release]($url/v$version)" "$root/docs/QUICKSTART.md" &&
    grep -Fxq "  base=\"maverick-$version-pilot-\$target\"" "$root/docs/QUICKSTART.md"
}
guide_version="$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)"
current_guides "$guide_version" . || { echo "Update the version in the release guides" >&2; exit 1; }
if current_guides 0.0.0 .; then echo "Stale guide accepted" >&2; exit 1; fi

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
awk '/name: Require all applicable checks/ { gate=1 }
     gate && /run: \|/ { body=1; next }
     body && !/^          / { exit }
     body {print}' .github/workflows/ci.yml >"$work/gate"
grep -Fq 'VARIANTS_RESULT' "$work/gate"
grep -Fq 'RESEARCH_RESULT' "$work/gate"
gate() {
  SCOPE_RESULT=success DOCS_ONLY="$1" LINUX_RESULT="$2" MACOS_RESULT="$3" RESEARCH_RESULT="$4" VARIANTS_RESULT="$5" DELIVERY_RESULT="${6-success}" \
    LINUX_UPSTREAM="${7-success}" MACOS_UPSTREAM="${8-success}" bash "$work/gate"
}
gate true skipped skipped skipped skipped ""
gate false success success success success
for failure in failure skipped cancelled ""; do
  if gate false "$failure" success success success ||
    gate false success "$failure" success success ||
    gate false success success "$failure" success ||
    gate false success success success "$failure" ||
    gate false success success success success "$failure" ||
    gate false success success success success success "$failure" ||
    gate false success success success success success success "$failure"; then
    echo "CI accepted incomplete native checks" >&2
    exit 1
  fi
done

# No builds or network access. A passing test without the expected exchanges
# must fail even when the next variant would succeed.
printf '#!/usr/bin/env bash\nexit 0\n' >"$work/cargo"
cat >"$work/driver" <<'DRIVER'
#!/usr/bin/env bash
echo 'test result: ok. 1 passed; 0 failed;'
if [[ "$MAVERICK_CONSUMER_BUILD" != minimal ]]; then
  echo "independent consumer $MAVERICK_CONSUMER_BUILD h2 allow_reliable OK"
fi
DRIVER
chmod +x "$work/cargo" "$work/driver"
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

# Keep the expected count but replace one result on the second server.
# A complete candidate run must never cover for the published server.
cat >"$work/driver" <<'DRIVER'
#!/usr/bin/env bash
printf 'test consumer::external_client ... '
if [[ "$MAVERICK_CONSUMER_BUILD" == h3 ]]; then
  echo 'independent consumer h3 h3 native_required OK'
  echo 'independent consumer h3 auto allow_reliable OK'
  echo 'independent consumer h3 auto native_required OK'
  if [[ "$MAVERICK_CANDIDATE_CLI" == previous ]]; then
    echo 'independent consumer h3 auto allow_reliable OK'
  else
    echo 'independent consumer h3 fallback allow_reliable OK'
  fi
else
  echo "independent consumer $MAVERICK_CONSUMER_BUILD h2 allow_reliable OK"
fi
echo 'test result: ok. 1 passed; 0 failed;'
DRIVER
if PATH="$work:$PATH" MAVERICK_CONSUMER_DRIVER="$work/driver" \
  MAVERICK_CANDIDATE_CLI=current MAVERICK_BASELINE_CLI=previous \
  CARGO_TARGET_DIR="$work" ./scripts/test-sdk-consumer.sh >"$work/duplicate" 2>&1; then
  echo "A repeated consumer result masked a missing fallback trial" >&2
  exit 1
fi
grep -Fxq 'Incomplete SDK coverage for h3 against published' "$work/duplicate"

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

# The rehearsal must wait for the successful peer and reject either failure.
mkdir -p "$work/source/scripts"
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
