#!/usr/bin/env bash
# Prepare the two Linux comparisons only after the normal package checks.
# The confirmation job must use the exact candidate from the first job.
set -euo pipefail
umask 077
export LC_ALL=C
SECONDS=0
step=1
exec 3>&1 >/dev/null 2>&1
report() {
  printf 'fair_stage {"step":%d,"exit":%d,"seconds":%d}\n' "$step" "$?" "$SECONDS" >&3
}
trap report EXIT

[[ $# == 1 && "${MAVERICK_STAGE_FAIR:-}" == true &&
   "${GITHUB_EVENT_NAME:-}" == pull_request && "${GITHUB_BASE_REF:-}" == main &&
   "${GITHUB_REPOSITORY:-}" == ilhaformosa/maverick && "${GITHUB_HEAD_REF:-}" == phase15/mixed-turns &&
   "${MAVERICK_PILOT_TARGET:-}" == x86_64-unknown-linux-gnu && "${RUNNER_TEMP:-}" == /* &&
   -d "$RUNNER_TEMP" && -n "${MAVERICK_VALIDATION_DEADLINE:-}" ]] || exit 1
source scripts/validation-budget.sh
budget=$(validation_seconds_left 540 1050)
bounded() {
  local remaining=$((budget - SECONDS - 5))
  (( remaining > 0 )) || return 124
  timeout -k 5 "$remaining" "$@"
}

case "$1:${GITHUB_JOB:-}" in
  fixed:linux-gate)
    candidate_dir=dist
    [[ "${GITHUB_OUTPUT:-}" == /* && -f "$GITHUB_OUTPUT" ]] || exit 1
    ;;
  matching:linux-mixed-confirmation)
    candidate_dir="${RUNNER_TEMP:-}/fair-candidate"
    [[ "${EXPECTED_CANDIDATE_ARCHIVE:-}" =~ ^[0-9a-f]{64}$ &&
       "${EXPECTED_CANDIDATE_CLI:-}" =~ ^[0-9a-f]{64}$ ]] || exit 1
    ;;
  *) exit 1 ;;
esac

# Baseline from Linux artifact 18197956144, run 52643308568.
base_revision=cc7f54feaa7e307b0060bcdd230b452eb735a207
base_archive=93d531b0c8c5d1337733df1815e1a6a146cc6ecb1ccabe0c3dad7319216aaf57
base_cli=b03955708d609cea0e9dcbc72170fdc4fd167a7f4c6ded022822e040de7a6832
revision="${MAVERICK_EXPECTED_REVISION:-}"
target="$MAVERICK_PILOT_TARGET"
version="$(awk -F'"' '/^version =/ {print $2; exit}' Cargo.toml)"
[[ "$version" == 1.16.0 && "$revision" =~ ^[0-9a-f]{40}$ && "$revision" != "$base_revision" &&
   "$(git rev-parse HEAD)" == "$revision" && "$(uname -sm)" == "Linux x86_64" &&
   "$(bounded rustc -vV | awk '/^host:/ {print $2}')" == "$target" ]] || exit 1
study="$RUNNER_TEMP/fair-progress"
mkdir -m 700 "$study"
name="maverick-$version-pilot-$target.tar.gz"
baseline="$RUNNER_TEMP/fair-baseline/$name"
candidate="$candidate_dir/$name"

digest() {
  sha256sum <"$1" | cut -d ' ' -f 1
}
extract_cli() {
  bounded ./scripts/verify-pilot-artifact.sh --archive "$1" --expected-version "$version" \
    --expected-revision "$2" --expected-target "$target" --verification-level static
  bounded tar -xzOf "$1" maverick-pilot/maverick >"$study/$3"
  chmod 700 "$study/$3"
}

step=2
[[ "$(digest "$baseline")" == "$base_archive" ]] || exit 1
extract_cli "$baseline" "$base_revision" baseline
[[ "$(digest "$study/baseline")" == "$base_cli" ]] || exit 1

step=3
candidate_archive="$(digest "$candidate")"
if [[ "$1" == matching ]]; then
  [[ "$candidate_archive" == "$EXPECTED_CANDIDATE_ARCHIVE" ]] || exit 1
fi
extract_cli "$candidate" "$revision" candidate
candidate_cli="$(digest "$study/candidate")"
[[ "$candidate_cli" != "$base_cli" ]] || exit 1
if [[ "$1" == matching ]]; then
  [[ "$candidate_cli" == "$EXPECTED_CANDIDATE_CLI" ]] || exit 1
fi

step=4
driver="$(bounded cargo test --release --locked --offline --no-default-features \
  --features experimental-h3 -p maverick-cli --test h3_product --no-run --message-format=json |
  jq -ers '
    [.[] | select(.reason=="compiler-artifact" and .target.name=="h3_product"
      and .target.kind==["test"])]
    | select(length == 1) | .[0]
    | select(.profile.test == true and .profile.debug_assertions == false
      and (.features | index("experimental-h3"))) | .executable')"
[[ "$driver" == /* && -f "$driver" && ! -L "$driver" && -x "$driver" ]] || exit 1
install -m 700 "$driver" "$study/driver"

step=5
bounded "$study/driver" --ignored --exact bulk::startup_controls --list |
  awk '$0=="bulk::startup_controls: test" {n++} END {exit n!=1}'
bounded "$study/driver" --list | awk '
  $0=="bulk::installed::startup::fair_study_pins_the_client_or_matches_each_server: test" {client++}
  $0=="bulk::installed::window::verified_bytes_exclude_each_segment_boundary: test" {segments++}
  END {exit client!=1 || segments!=1}'

step=6
[[ "$(git rev-parse HEAD)" == "$revision" && "$(digest "$baseline")" == "$base_archive" &&
   "$(digest "$candidate")" == "$candidate_archive" ]] || exit 1
(
  cd "$study"
  printf '%s  driver\n%s  baseline\n%s  candidate\n' \
    "$(digest "$driver")" "$base_cli" "$candidate_cli" >SHA256SUMS
  sha256sum --check --status SHA256SUMS
  printf '%s\n' "$revision" >revision
)
(( SECONDS < budget )) || exit 124
validation_seconds_left 540 1050 >/dev/null
if [[ "$1" == fixed ]]; then
  printf 'candidate_archive=%s\ncandidate_cli=%s\n' \
    "$candidate_archive" "$candidate_cli" >>"$GITHUB_OUTPUT"
fi
