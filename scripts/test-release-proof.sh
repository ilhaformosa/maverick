#!/usr/bin/env bash
# Exercise release binding and error propagation offline.
set -euo pipefail
umask 077
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/scripts" "$tmp/docs/releases"
cp "$repo/scripts/verify-release-proof.sh" "$tmp/scripts/"
cd "$tmp"
manifest=docs/releases/v1.8.0.manifest
cp "$repo/$manifest" "$manifest"
export ANNOTATION=1111111111111111111111111111111111111111
COMMIT="$(awk '$1=="commit"{print $2}' "$manifest")"
export COMMIT
cat >git <<'GIT'
#!/usr/bin/env bash
set -eu
case "$5" in
  'refs/tags/v1.8.0^{tag}') echo "$ANNOTATION" ;;
  'refs/tags/v1.8.0^{commit}') echo "$COMMIT" ;;
  *) exit 2 ;;
esac
GIT
cat >gh <<'GH'
#!/usr/bin/env bash
set -eu
[[ "$*" == 'release verify v1.8.0 --repo ilhaformosa/maverick --format json' ]] || exit 2
cat response
exit "${VERIFY_STATUS:-0}"
GH
chmod 700 gh git
export PATH="$tmp:$PATH"
jq -Rn --arg id "$ANNOTATION" '
  "pkg:github/ilhaformosa/maverick@v1.8.0" as $uri |
  {verificationResult:{statement:{
    predicateType:"https://in-toto.io/attestation/release/v0.2",
    predicate:{repository:"ilhaformosa/maverick", tag:"v1.8.0", purl:$uri},
    subject:([{uri:$uri,digest:{sha1:$id}}]+
      [inputs | select(test("^[a-f0-9]{64}  ")) | split("  ") | {name:.[1],digest:{sha256:.[0]}}])
  }}}' "$manifest" >fixture
cp fixture response
verify=./scripts/verify-release-proof.sh
"$verify" v1.8.0 >/dev/null
reject() {
  if "$verify" v1.8.0 >output 2>&1; then
    echo "accepted an inconsistent or unverified release" >&2
    exit 1
  fi
}
VERIFY_STATUS=1 reject
for change in '.subject |= .[:-1]' '.subject += [.subject[1]]' \
  '.subject[3].digest.sha256="wrong"' '.subject[0].digest.sha1="wrong"' \
  '.predicate.repository="another/project"' '.predicate.tag="v1.8.1"' \
  '.predicateType="unknown"'; do
  jq ".verificationResult.statement |= ($change)" fixture >response
  reject
done
cat fixture fixture >response
reject
cp fixture response
COMMIT=2222222222222222222222222222222222222222 reject
echo "Release proof checks passed (offline fixtures)"
