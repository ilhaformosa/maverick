#!/usr/bin/env bash
# Offline fixtures check both references, pagination and fail-closed handling.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export GITHUB_REPOSITORY=example/maverick
export SHA=1111111111111111111111111111111111111111
export CASE REF
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export GITHUB_STEP_SUMMARY="$work/summary"
gh() {
  if [[ "$*" == "api repos/$GITHUB_REPOSITORY/git/ref/${REF#refs/}" ]]; then
    if [[ "$CASE" == unreadable ]]; then return 1; fi
    local ref_mode="$CASE"
    if [[ "$CASE" == moved_during_wait && -s "${TICKS:-}" ]]; then ref_mode=advanced; fi
    jq -cn --arg ref "$REF" --arg sha "$SHA" --arg mode "$ref_mode" '
      {ref:$ref, object:{type:"commit", sha:(if $mode=="advanced" then "other" else $sha end)}}'
    return
  fi
  [[ "$*" == *"ref=$REF"* ]] || return 1
  case "$*" in
    *'/code-scanning/analyses'*)
      local revision="$SHA" mode="$CASE"
      case "$mode" in
        delayed | delayed_pr | moved_during_wait) if [[ ! -s "$TICKS" ]]; then mode=no_swift; fi ;;
        later) if (( $(wc -l <"$TICKS") < 48 )); then mode=no_swift; fi ;;
        never) mode=no_swift ;;
        denied_analysis) return 1 ;;
      esac
      if [[ "$CASE" == stale ]]; then revision=old; fi
      jq -cn --arg ref "$REF" --arg sha "$revision" --arg mode "$mode" '
        ["rust", "actions", "swift"] |
        map(select((. != "actions" or $mode != "missing") and
                   (. != "swift" or ($mode != "no_swift" and $mode != "failed_while_pending")) and
                   (. != "rust" or $mode != "no_rust"))
        | {ref:(if $mode == "wrong_ref" then "other" else $ref end), commit_sha:$sha,
           category:("/language:" + .), tool:{name:"CodeQL"},
           created_at:(if . == "actions" then "PRIVATE_TEST_SENTINEL" else "2026-12-23T22:27:00Z" end),
           error:(if $mode == "failed" then "unavailable" else "" end)}) |
        if $mode == "late_upload" then [(.[1] | .commit_sha = "old")] + .
        elif $mode == "failed_while_pending" then .[0].error = "failed"
        elif $mode == "new_failure" then [(.[2] | .error = "failed")] + .
        else . end'
      ;;
    *'/code-scanning/alerts'*)
      [[ "$*" == *'--paginate --slurp'* && "$*" == *'state=open'* ]] || return 1
      case "$CASE" in
        denied) return 1 ;;
        malformed) echo '[[] , {}]' ;;
        low | medium | high | critical | unknown) jq -cn --arg level "$CASE" '
          [[], [{number:17, state:"open", message:"PRIVATE_TEST_SENTINEL",
             rule:{security_severity_level:$level}}]]' ;;
        *) echo '[[]]' ;;
      esac
      ;;
    *) return 1 ;;
  esac
}
export -f gh
fail_case() { echo "Unexpected result in scanning fixture $CASE" >&2; exit 1; }

for CASE in empty low medium high critical unknown stale missing failed denied malformed \
  late_upload new_failure no_swift no_rust wrong_ref advanced unreadable; do
  REF=refs/heads/main
  args=("$SHA")
  if [[ "$CASE" == low || "$CASE" == critical || "$CASE" == advanced ]]; then
    REF=refs/pull/7/head
    args+=(7)
  fi
  code=0
  result="$(bash scripts/check-code-scanning.sh "${args[@]}" 2>&1)" || code=$?
  [[ "$result" != *PRIVATE_TEST_SENTINEL* ]] || exit 1
  case "$CASE" in
    empty | low | medium | late_upload) test "$code" = 0 || fail_case ;;
    high | critical) [[ "$code" != 0 && "$result" == *'high_or_critical":[17]'* ]] || fail_case ;;
    *) test "$code" != 0 || fail_case ;;
  esac
done

export TICKS="$work/ticks"
# Advance the mocked API without adding real time to the suite.
sleep() {
  [[ "$1" == 10 ]] || return 1
  echo tick >>"$TICKS"
}
export -f sleep

for CASE in delayed delayed_pr later never moved_during_wait failed_while_pending denied_analysis; do
  : >"$TICKS"
  REF=refs/heads/main
  args=(--wait "$SHA")
  if [[ "$CASE" == delayed_pr ]]; then
    REF=refs/pull/7/head
    args+=(7)
  fi
  code=0
  result="$(bash scripts/check-code-scanning.sh "${args[@]}" 2>&1)" || code=$?
  ticks="$(wc -l <"$TICKS")"
  case "$CASE" in
    delayed | delayed_pr)
      [[ "$code" == 0 && "$ticks" -eq 1 && "$result" == *'CodeQL (swift,'* && "$result" == *'"open":[]'* ]] || fail_case ;;
    later)
      [[ "$code" == 0 && "$ticks" -eq 48 && "$result" == *'observed all analyses at'* &&
        "$result" == *'swift recorded 2026-12-23T22:27:00Z'* ]] || fail_case ;;
    never) [[ "$code" != 0 && "$ticks" -eq 48 ]] || fail_case ;;
    moved_during_wait) [[ "$code" != 0 && "$ticks" -eq 1 && "$result" == *'reference moved'* ]] || fail_case ;;
    failed_while_pending | denied_analysis) [[ "$code" != 0 && "$ticks" -eq 0 ]] || fail_case ;;
  esac
done
grep -Fxq -- '- swift recorded 2026-12-23T22:27:00Z' "$GITHUB_STEP_SUMMARY"
grep -Fxq -- '- actions recorded unknown' "$GITHUB_STEP_SUMMARY"
if grep -q PRIVATE_TEST_SENTINEL "$GITHUB_STEP_SUMMARY"; then exit 1; fi
# The default archive must contain all product sources. The comparison
# also checks a mode that requires tests and the standalone utilities.
printf '%s\n' apps/macos/Package.swift apps/macos/Sources/Menu.swift \
  apps/macos/Tests/Menu.swift script/Utility.swift >"$work/tracked"
swift_paths() {
  awk -v scope="$1" -f scripts/swift-coverage.awk "$work/tracked" "$work/paths" >"$work/coverage"
}
printf '%s\n' root/apps/macos/Package.swift root/apps/macos/Sources/Menu.swift \
  root/apps/macos/Sources/Menu.swift >"$work/paths"
swift_paths menu
grep -Fxq 'Swift archive coverage: 2/4' "$work/coverage"
grep -Fxq 'Absent from Swift archive: script/Utility.swift' "$work/coverage"
if swift_paths expanded; then exit 1; fi
for absent in Tests Utility; do
  grep -v "$absent" "$work/tracked" >"$work/paths"
  swift_paths menu
  if swift_paths expanded; then exit 1; fi
done
cp "$work/tracked" "$work/paths"
swift_paths expanded
grep -Fxq 'Swift archive coverage: 4/4' "$work/coverage"
for absent in Package Sources; do
  grep -v "$absent" "$work/tracked" >"$work/paths"
  echo nested/notapps/macos/Sources/Menu.swift >>"$work/paths"
  if swift_paths menu; then exit 1; fi
done
echo "Code scanning reference and severity checks passed"
