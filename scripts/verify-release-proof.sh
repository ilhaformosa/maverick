#!/usr/bin/env bash
# Verify one published release statement against all six pins in this checkout.
# No release program is run. The release identity is distinct from build provenance.
set -euo pipefail
export LC_ALL=C
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
[[ $# == 1 && "$1" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "usage: $0 vX.Y.Z" >&2; exit 2; }
tag="$1"
manifest="$repo/docs/releases/$tag.manifest"
[[ -f "$manifest" && ! -L "$manifest" ]] || { echo "Missing trusted release manifest" >&2; exit 1; }
object="$(git -C "$repo" rev-parse --verify "refs/tags/$tag^{tag}")"
commit="$(git -C "$repo" rev-parse --verify "refs/tags/$tag^{commit}")"
repository=ilhaformosa/maverick
gh release verify "$tag" --repo "$repository" --format json |
  jq -se --rawfile manifest "$manifest" --arg object "$object" --arg commit "$commit" \
    --arg tag "$tag" --arg repo "$repository" '
    ($tag[1:]) as $version |
    ("pkg:github/" + $repo + "@" + $tag) as $uri |
    ($manifest | split("\n") | if last == "" then .[:-1] else . end) as $lines |
    [$lines[3:][] | capture("^(?<sha256>[a-f0-9]{64})  (?<name>[^ ]+)$")
      | {name, digest:{sha256}}] as $files |
    [("aarch64-apple-darwin","x86_64-unknown-linux-gnu") as $target
      | (".tar.gz",".tar.gz.sha256",".cdx.json") as $suffix
      | "maverick-" + $version + "-pilot-" + $target + $suffix] as $names |
    length == 1 and ($lines|length)==9 and
    $lines[:3] == ["Maverick stable release manifest v1","version "+$version,"commit "+$commit] and
    ($files|map(.name)|sort) == ($names|sort) and
    (.[0].verificationResult.statement |
      .predicateType == "https://in-toto.io/attestation/release/v0.2" and
      .predicate.repository == $repo and .predicate.tag == $tag and .predicate.purl == $uri and
      (.subject | sort_by(.name)) == ($files + [{uri:$uri,digest:{sha1:$object}}] | sort_by(.name)))
    ' >/dev/null || {
      echo "Unable to verify the GitHub release, annotated tag and all six asset digests" >&2
      exit 1
    }
printf 'GitHub release proof matched %s, commit %s and six asset digests.\n' "$tag" "$commit"
