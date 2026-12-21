#!/usr/bin/env bash
# Read-only. Check the specified PR head or main after CodeQL finishes.
set -euo pipefail
export LC_ALL=C

fail() { echo "Code scanning check failed ($1)" >&2; exit 1; }
[[ $# == 1 || $# == 2 ]] || fail 'expected COMMIT [PR_NUMBER]'
sha="$1"
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || fail 'revision'
repo="${GITHUB_REPOSITORY:-ilhaformosa/maverick}"
[[ "$repo" =~ ^[A-Za-z0-9_-]+/[A-Za-z0-9_.-]+$ ]] || fail 'repository'
ref=refs/heads/main
if [[ $# == 2 ]]; then
  [[ "$2" =~ ^[1-9][0-9]*$ ]] || fail 'pull request'
  ref="refs/pull/$2/head"
fi

# An older commit's scan can finish after the current one. Verify the
# live reference independently before selecting analysis records by SHA.
gh api "repos/$repo/git/ref/${ref#refs/}" |
  jq -e --arg sha "$sha" --arg ref "$ref" '
    .ref == $ref and .object.type == "commit" and .object.sha == $sha
  ' >/dev/null || fail 'reference moved or unavailable'

# Results are newest first. Check the most recent result for each language
# at this exact revision, including failures that supersede older successes.
gh api --method GET "repos/$repo/code-scanning/analyses" \
  -f ref="$ref" -f tool_name=CodeQL -F per_page=100 |
  jq -e --arg sha "$sha" --arg ref "$ref" '
    def verified($language):
      [.[] | select(.tool.name == "CodeQL" and .category == ("/language:" + $language)
                    and .ref == $ref and .commit_sha == $sha)][0]
      | .error == "";
    type == "array" and verified("rust") and verified("actions") and verified("swift")
  ' >/dev/null || fail 'missing, stale or unsuccessful analysis'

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
