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
grep -Fq 'RESEARCH_RESULT' "$work/gate"
gate() {
  SCOPE_RESULT=success DOCS_ONLY="$1" LINUX_RESULT="$2" MACOS_RESULT="$3" RESEARCH_RESULT="$4" \
    bash "$work/gate"
}
gate true skipped skipped skipped
gate false success success success
for failure in failure skipped cancelled; do
  if gate false "$failure" success success ||
    gate false success "$failure" success ||
    gate false success success "$failure"; then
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
