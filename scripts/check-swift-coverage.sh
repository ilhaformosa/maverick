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
awk -v scope=menu -f scripts/swift-coverage.awk "$work/manifest" "$work/paths" ||
  fail "review missing application sources"
