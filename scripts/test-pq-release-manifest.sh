#!/usr/bin/env bash
# Disposable signing identity. No test key is installed or published.
set -euo pipefail
umask 077
[[ $# -eq 3 ]] || { echo "usage: $0 VERSION COMMIT PUBLISHED_ASSET_DIR" >&2; exit 2; }
version=$1 revision=$2 assets=$3
tool="$(cd "$(dirname "$0")" && pwd)/pq-release-manifest.sh"
crypto="${OPENSSL:-openssl}"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
mkdir "$scratch/files"
for target in aarch64-apple-darwin x86_64-unknown-linux-gnu; do
  for suffix in tar.gz tar.gz.sha256 cdx.json; do
    name="maverick-$version-pilot-$target.$suffix"
    cp "$assets/$name" "$scratch/files/$name"
  done
done
cd "$scratch"
"$tool" create "$version" "$revision" files > manifest
for id in trial other; do
  "$crypto" genpkey -algorithm ML-DSA-65 -out "$id.key"
  "$crypto" pkey -in "$id.key" -pubout -out "$id.pub"
done
"$crypto" pkeyutl -sign -rawin -inkey trial.key -in manifest -out signature
verify() { "$tool" verify "$version" "$revision" files "$@"; }
reject() {
  if "$@" > /dev/null 2>&1; then echo "unexpected signature acceptance" >&2; exit 1; fi
}
verify trial.pub manifest signature
reject verify other.pub manifest signature
cp manifest changed
printf 'x' >> changed
reject verify trial.pub changed signature
cp signature broken
printf 'x' >> broken
reject verify trial.pub manifest broken
for file in files/*; do
  mv "$file" original
  { cat original; printf 'x'; } > "$file"
  reject verify trial.pub manifest signature
  mv original "$file"
done
"$crypto" genpkey -algorithm ED25519 -out classical.key
"$crypto" pkey -in classical.key -pubout -out classical.pub
"$crypto" pkeyutl -sign -rawin -inkey classical.key -in manifest -out classical.sig
reject verify classical.pub manifest classical.sig
wrong_revision="$(printf '%s' "$revision" | tr '0-9a-f' '1-9a-f0')"
reject "$tool" verify "$version" "$wrong_revision" files trial.pub manifest signature
verify trial.pub manifest signature
echo 'Offline ML-DSA-65 trial passed: six original assets accepted, six altered assets, wrong key, classical signature, wrong revision, altered manifest and altered signature rejected.'
