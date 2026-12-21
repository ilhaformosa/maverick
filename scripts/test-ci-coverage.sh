#!/usr/bin/env bash
# Exercise failure paths on the host's Bash, including macOS Bash 3.2.
set -euo pipefail
cd "$(dirname "$0")/.."
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export GITHUB_STEP_SUMMARY="$work/summary"
awk '/name: Require all applicable checks/ { gate=1 }
     gate && /run: \|/ { body=1; next }
     body && !/^          / { exit }
     body {print}' .github/workflows/ci.yml >"$work/gate"
grep -Fq 'VARIANTS_RESULT' "$work/gate"
grep -Fq 'RESEARCH_RESULT' "$work/gate"
gate() {
  SCOPE_RESULT=success DOCS_ONLY="$1" LINUX_RESULT="$2" MACOS_RESULT="$3" RESEARCH_RESULT="$4" VARIANTS_RESULT="$5" \
    bash "$work/gate"
}
gate true skipped skipped skipped skipped
gate false success success success success
for failure in failure skipped cancelled; do
  if gate false "$failure" success success success ||
    gate false success "$failure" success success ||
    gate false success success "$failure" success ||
    gate false success success success "$failure"; then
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

# Exercise record completeness without a network or a speed threshold.
jq -nr '
  (false,true) as $candidate
  | (0,0,0,10,10,20,20,40,40,60,60) as $delay
  | {candidate:$candidate,requested_pause_ms:$delay,
     pool:{connections_created:1,streams_reused:113},recovery:{udp_replies:1,tcp_us:5,udp_us:8},
     short_progress:{completed:32,completed_per_100ms:[range(14)|0]},
     host_delta:{receive_full:null,send_full:null,memory_denied:null},
     samples:[range(16)|{udp:{replies:999,at_target:999}}],
     delivery:{
       counts:({sent:16000,at_target:15984,at_app:15984} +
         (reduce range(11) as $i ({}; .[($i|tostring)]=15984))),
       transport:{client_loss:16,server_loss:0,client_queue_full:0,server_queue_full:0},
       late:{from_send:3,upload:1,echo:0,download:1,combined:1}}}
  | "native_shared " + tojson
' >"$work/observations"
jq -eRn -f scripts/check-shared-window.jq "$work/observations" >/dev/null
for mutation in '1d' '1s/"udp_replies":1/"udp_replies":0/' '1s/"from_send":3/"from_send":4/'; do
  sed "$mutation" "$work/observations" >"$work/partial"
  if jq -eRn -f scripts/check-shared-window.jq "$work/partial" >/dev/null; then
    echo "The shared upload check accepted incomplete evidence" >&2
    exit 1
  fi
done
