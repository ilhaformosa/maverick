#!/usr/bin/env bash
# Compare the downloaded set to a separately trusted source checkout.
# Never execute a downloaded program or load a manifest from the asset directory.
set -euo pipefail
export LC_ALL=C
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
fail() { echo "download verification failed: $1" >&2; exit 1; }
level=structural
github=false
while [[ $# -gt 0 ]]; do
  case "$1" in
    --full) level=full; shift ;;
    --github) github=true; shift ;;
    *) break ;;
  esac
done
[[ $# == 1 ]] || { echo "usage: $0 [--github] [--full] ARCHIVE.tar.gz" >&2; exit 2; }
archive="$1"
name="${archive##*/}"
[[ "$name" =~ ^maverick-([0-9]+\.[0-9]+\.[0-9]+)-pilot-(aarch64-apple-darwin|x86_64-unknown-linux-gnu)\.tar\.gz$ ]] || fail "unsupported filename"
version="${BASH_REMATCH[1]}"
target="${BASH_REMATCH[2]}"
manifest="$repo/docs/releases/v$version.manifest"
[[ -f "$manifest" && ! -L "$manifest" ]] || fail "no trusted manifest for this version"
revision="$(git -C "$repo" rev-parse --verify "refs/tags/v$version^{commit}" 2>/dev/null)" ||
  fail "release tag missing from source checkout"
[[ "$(head -n 3 "$manifest")" == "$(printf 'Maverick stable release manifest v1\nversion %s\ncommit %s' "$version" "$revision")" ]] ||
  fail "manifest and tagged commit disagree"

sbom="${archive%.tar.gz}.cdx.json"
for asset in "$archive" "$archive.sha256" "$sbom"; do
  [[ -f "$asset" && ! -L "$asset" ]] || fail "supply the archive, checksum and SBOM together"
  if command -v sha256sum >/dev/null 2>&1; then
    hash="$(sha256sum <"$asset")"
  else
    hash="$(shasum -a 256 <"$asset")"
  fi
  expected="$(awk -v name="${asset##*/}" '$2 == name { print $1 }' "$manifest")"
  [[ "$expected" =~ ^[0-9a-f]{64}$ && "${hash%% *}" == "$expected" ]] ||
    fail "file differs from trusted manifest"
done
if [[ "$github" == true ]]; then
  "$repo/scripts/verify-release-proof.sh" "v$version"
fi
common=(--expected-version "$version" --expected-revision "$revision" --expected-target "$target")
"$repo/scripts/verify-pilot-artifact.sh" --archive "$archive" "${common[@]}" --verification-level static
"$repo/scripts/verify-cyclonedx-sbom.sh" --sbom "$sbom" "${common[@]}" \
  --verification-level "$level" --source-root "$repo"
printf 'Matched trusted checkout: v%s %s %s (unsigned manifest, no code executed)\n' "$version" "$revision" "$target"
