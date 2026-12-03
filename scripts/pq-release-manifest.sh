#!/usr/bin/env bash
# Offline stable-release manifest pilot. The caller supplies the trust anchor.
set -euo pipefail
umask 077
export LC_ALL=C
usage() {
  echo "usage: $0 create VERSION COMMIT ASSET_DIR | verify VERSION COMMIT ASSET_DIR TRUSTED_PUBLIC_PEM MANIFEST SIGNATURE" >&2
  exit 2
}
[[ $# -ge 4 ]] || usage
mode=$1 version=$2 revision=$3 assets=$4
case "$mode:$#" in create:4|verify:7) ;; *) usage ;; esac
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && $revision =~ ^[0-9a-f]{40}$ ]] || usage
crypto="${OPENSSL:-openssl}"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
{
  printf 'Maverick stable release manifest v1\nversion %s\ncommit %s\n' "$version" "$revision"
  for target in aarch64-apple-darwin x86_64-unknown-linux-gnu; do
    for suffix in tar.gz tar.gz.sha256 cdx.json; do
      name="maverick-$version-pilot-$target.$suffix"
      [[ -f "$assets/$name" ]] || { echo "missing release asset: $name" >&2; exit 1; }
      digest="$(shasum -a 256 < "$assets/$name")"
      printf '%s  %s\n' "${digest%% *}" "$name"
    done
  done
} > "$scratch/expected"
if [[ $mode == create ]]; then
  cat "$scratch/expected"
else
  cmp -s "$scratch/expected" "$6" || { echo "manifest differs from the expected release files or metadata" >&2; exit 1; }
  "$crypto" pkey -pubin -in "$5" -noout -text_pub > "$scratch/key-info"
  IFS= read -r algorithm < "$scratch/key-info"
  [[ "$algorithm" == 'ML-DSA-65 Public-Key:' ]] || { echo "expected an ML-DSA-65 public key" >&2; exit 1; }
  "$crypto" pkeyutl -verify -rawin -pubin -inkey "$5" -in "$scratch/expected" -sigfile "$7"
fi
