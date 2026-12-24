#!/usr/bin/env bash
# Read-only. Check the specified PR head or main revision.
set -euo pipefail
export LC_ALL=C

fail() { echo "Code scanning check failed ($1)" >&2; exit 1; }
waits=0
if [[ "${1-}" == --wait ]]; then waits=12; shift; fi
[[ $# == 1 || $# == 2 ]] || fail 'expected [--wait] COMMIT [PR_NUMBER]'
sha="$1"
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || fail 'revision'
repo="${GITHUB_REPOSITORY:-ilhaformosa/maverick}"
[[ "$repo" =~ ^[A-Za-z0-9_-]+/[A-Za-z0-9_.-]+$ ]] || fail 'repository'
ref=refs/heads/main
if [[ $# == 2 ]]; then
  [[ "$2" =~ ^[1-9][0-9]*$ ]] || fail 'pull request'
  ref="refs/pull/$2/head"
fi

# Only product CI opts into the wait. A completed analysis can reach GitHub
# after the last package job. Never retry a reported failure or an API error.
while :; do
  gh api "repos/$repo/git/ref/${ref#refs/}" |
    jq -e --arg sha "$sha" --arg ref "$ref" '
      .ref == $ref and .object.type == "commit" and .object.sha == $sha
    ' >/dev/null || fail 'reference moved or unavailable'

  # Results are newest first. A late upload for an older SHA cannot satisfy
  # the gate or hide a newer failure for the selected revision.
  missing="$(
    gh api --method GET "repos/$repo/code-scanning/analyses" \
      -f ref="$ref" -f tool_name=CodeQL -F per_page=100 |
      jq -er --arg sha "$sha" --arg ref "$ref" '
        if type != "array" then error("invalid analysis list") else . end
        | . as $reports
        | ["rust", "actions", "swift"]
        | map(. as $language
            | [$reports[] | select(.tool.name == "CodeQL" and .category == ("/language:" + $language)
                                 and .ref == $ref and .commit_sha == $sha)][0]
            | if . == null then $language
              elif .error == "" then empty
              else error("unsuccessful analysis") end)
        | join(" ")'
  )" || fail 'unsuccessful analysis or unavailable evidence'
  [[ -n "$missing" ]] || break
  (( waits > 0 )) || fail "missing current analysis for $missing"
  echo "Waiting 10 seconds for CodeQL ($missing, $waits checks left)" >&2
  sleep 10
  waits=$((waits - 1))
done

# Only counts and numeric IDs enter logs. Never auto-dismiss an alert.
report="$(
  gh api --method GET "repos/$repo/code-scanning/alerts" --paginate --slurp \
    -f ref="$ref" -f state=open -F per_page=100 |
    jq -ec '
      select(type == "array" and length > 0 and all(.[]; type == "array"))
      | [.[][]] | select(all(.[];
          .state == "open" and (.number | type == "number") and
          (.rule | has("security_severity_level")) and
          (.rule.security_severity_level as $s |
            [null, "low", "medium", "high", "critical"] | index($s) != null)))
      | . as $alerts
      | [.[] | select(.rule.security_severity_level == "high" or
                      .rule.security_severity_level == "critical") | .number] as $blockers
      | {open: ($alerts | map(.number) | sort), high_or_critical: ($blockers | sort)}
    '
)" || fail 'alert inventory unavailable or malformed'
echo "$report"
jq -e '.high_or_critical | length == 0' <<<"$report" >/dev/null ||
  fail 'review high or critical alerts'
