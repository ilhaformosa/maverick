#!/usr/bin/env bash
# Match the current main database to tracked Swift files. Do not execute
# or extract source files, print runner paths or inspect user keychains.
set -euo pipefail
umask 077
export LC_ALL=C
cd "$(dirname "${BASH_SOURCE[0]}")/.."
api="repos/ilhaformosa/maverick/code-scanning/codeql/databases/swift"
fail() { echo "Swift analysis coverage: $1" >&2; exit 1; }
[[ $# == 1 && "$1" =~ ^[a-f0-9]{40}$ ]] || fail "expected a main commit"
sha="$1"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
revision() { gh api "$api" --jq '.commit_oid'; }
[[ "$(revision)" == "$sha" ]] || fail "no current database for that commit"
gh api -H 'Accept: application/zip' "$api" >"$work/database.zip"
[[ "$(revision)" == "$sha" ]] || fail "database changed during review"
unzip -p "$work/database.zip" '*/src.zip' >"$work/source.zip"
unzip -Z1 "$work/source.zip" >"$work/paths"
git ls-tree -r --name-only "$sha" | grep -E '\.swift$' >"$work/manifest"
[[ -s "$work/manifest" ]] || fail "no Swift files"
# Compare path suffixes because the archive includes the runner's prefix.
awk -F/ '
  FILENAME == ARGV[1] {
    for (i=1; i<=NF; i++) {
      if ($i == "apps" || $i == "script") {
        path=$i
        for (j=i+1; j<=NF; j++) path=path "/" $j
        seen[path]=1
      }
    }
    next
  }
  $0 in seen { included++; next }
  { print "Absent from Swift archive: " $0 }
  /^apps\/macos\/Sources\// || $0=="apps/macos/Package.swift" { missing++ }
  END {
    print "Swift archive coverage: " included+0 "/" FNR
    if (!included || missing) exit 1
  }
' "$work/paths" "$work/manifest" || fail "review missing application sources"
