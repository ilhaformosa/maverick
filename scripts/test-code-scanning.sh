#!/usr/bin/env bash
# Offline fixtures check both references, pagination and fail-closed handling.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export GITHUB_REPOSITORY=example/maverick
export SHA=1111111111111111111111111111111111111111
export CASE REF
gh() {
  [[ "$*" == *"ref=$REF"* ]] || return 1
  case "$*" in
    *'/code-scanning/analyses'*)
      local revision="$SHA"
      if [[ "$CASE" == stale ]]; then revision=old; fi
      jq -cn --arg ref "$REF" --arg sha "$revision" --arg mode "$CASE" '
        ["rust", "actions"] | map(select(. != "actions" or $mode != "missing")
        | {ref:$ref, commit_sha:$sha, category:("/language:" + .), tool:{name:"CodeQL"},
           error:(if $mode == "failed" then "unavailable" else "" end)})'
      ;;
    *'/code-scanning/alerts'*)
      [[ "$*" == *'--paginate --slurp'* && "$*" == *'state=open'* ]] || return 1
      case "$CASE" in
        denied) return 1 ;;
        malformed) echo '[[] , {}]' ;;
        empty) echo '[[]]' ;;
        *) jq -cn --arg level "$CASE" '
          [[], [{number:17, state:"open", message:"PRIVATE_TEST_SENTINEL",
             rule:{security_severity_level:$level}}]]' ;;
      esac
      ;;
    *) return 1 ;;
  esac
}
export -f gh

for CASE in empty low medium high critical unknown stale missing failed denied malformed; do
  REF=refs/heads/main
  args=("$SHA")
  if [[ "$CASE" == low || "$CASE" == critical ]]; then
    REF=refs/pull/7/head
    args+=(7)
  fi
  code=0
  result="$(bash scripts/check-code-scanning.sh "${args[@]}" 2>&1)" || code=$?
  [[ "$result" != *PRIVATE_TEST_SENTINEL* ]]
  case "$CASE" in
    empty | low | medium) [[ "$code" == 0 ]] ;;
    high | critical) [[ "$code" != 0 && "$result" == *'high_or_critical":[17]'* ]] ;;
    *) [[ "$code" != 0 ]] ;;
  esac
done
echo "Code scanning reference and severity checks passed"
