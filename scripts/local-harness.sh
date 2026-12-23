#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

# Local runs always include the delivery fixtures. CI runs this same group
# on the independent Linux build host, outside native package measurements.
delivery_checks() {
  echo "==> isolated test-server preparation checks"
  ./scripts/test-prepare-test-server.sh

  echo "==> hosted Linux tool installation checks"
  ./scripts/test-install-linux-tools.sh

  echo "==> security-tool installer checks"
  ./scripts/test-install-security-tools.sh

  echo "==> security inventory failure handling"
  ./scripts/test-security-dependency-inventory.sh

  echo "==> code scanning checks (offline fixtures)"
  ./scripts/test-code-scanning.sh

  echo "==> project-cache inventory checks"
  ./scripts/test-inspect-project-cache.sh

  echo "==> release publication gate checks"
  ./scripts/test-release-gates.sh

  echo "==> immutable release proof checks"
  ./scripts/test-release-proof.sh
}

case "$#:${1-}" in
  0:|1:--ci-product) ;;
  1:--ci-delivery) delivery_checks; exit 0 ;;
  *) echo "usage: $0 [--ci-product|--ci-delivery]" >&2; exit 2 ;;
esac

cargo_bin="${CARGO_BIN:-}"
if [[ -z "$cargo_bin" ]]; then
  if command -v cargo >/dev/null 2>&1; then
    cargo_bin="$(command -v cargo)"
  elif [[ -x "${HOME}/.cargo/bin/cargo" ]]; then
    cargo_bin="${HOME}/.cargo/bin/cargo"
  else
    echo "cargo was not found" >&2
    exit 1
  fi
fi

echo "==> native CI and consumer coverage checks"
./scripts/test-ci-coverage.sh

echo "==> formatting"
"$cargo_bin" fmt --all -- --check

echo "==> clippy"
"$cargo_bin" clippy --locked --workspace --all-targets -- -D warnings

echo "==> all optional core features"
"$cargo_bin" check --locked -p maverick-core --all-features

echo "==> B-002-S2 synthetic replay verifier"
"$cargo_bin" build --locked -p maverick-tests --bin quiche-fork-replay-verifier

echo "==> Rust tests"
"$cargo_bin" test --locked --workspace

echo "==> SDK packet runtime and loopback adapter"
"$cargo_bin" check --locked -p maverick-sdk --features tun-runtime
"$cargo_bin" test --locked -p maverick-tests --features tun-runtime --test tun_packet_runtime

echo "==> optional Noise handshake and published transcript"
"$cargo_bin" test --locked -p maverick-core --features noise-experimental --lib noise

echo "==> runnable public SDK example"
"$cargo_bin" run --locked --quiet -p maverick-sdk --example connector_loopback -- h2

echo "==> explicit rustls compatibility build"
"$cargo_bin" check --locked -p maverick-cli --no-default-features

echo "==> fixed H2 configuration compatibility (dual/auto defaults run in H3 gate)"
config_tmp="$(mktemp -d)"
trap 'rm -rf "$config_tmp"' EXIT
(
  cd "$config_tmp"
  "$cargo_bin" run --locked --quiet --manifest-path "$repo_root/Cargo.toml" \
    -p maverick-cli -- gen-config --h2 >/dev/null
  if [[ "$(uname -s)" == "Darwin" ]]; then
    [[ "$(stat -f '%Lp' client.generated.yaml)" == "600" ]] || exit 1
    [[ "$(stat -f '%Lp' server.generated.yaml)" == "600" ]] || exit 1
  else
    [[ "$(stat -c '%a' client.generated.yaml)" == "600" ]] || exit 1
    [[ "$(stat -c '%a' server.generated.yaml)" == "600" ]] || exit 1
  fi
  rg -q 'tls_fingerprint: "browser_mimic"' client.generated.yaml
  # Check the effective policy even when the starter omits default fields.
  for kind in client server; do
    rg -q 'carrier: "h2"' "$kind.generated.yaml"
    "$cargo_bin" run --locked --quiet --manifest-path "$repo_root/Cargo.toml" \
      -p maverick-cli -- check-config --kind "$kind" --explain \
      -c "$kind.generated.yaml" | rg -qx 'configured route: direct H2'
  done
)

echo "==> local product smoke"
CARGO_BIN="$cargo_bin" ./scripts/user-smoke.sh

if [[ $# -eq 0 ]]; then
  delivery_checks
fi

echo "==> active-surface checks"
active_python="$(
  find . \
    \( -path './.git' -o -path './target' -o -path './fuzz/target' \
       -o -path './scripts/archive/python' \) -prune \
    -o -type f -name '*.py' -print
)"
if [[ -n "$active_python" ]]; then
  echo "Python tooling must live under scripts/archive/python" >&2
  printf '%s\n' "$active_python" >&2
  exit 1
fi

workspace_version="$(awk -F'"' '/^version =/ {print $2; exit}' Cargo.toml)"
release_note="docs/releases/v${workspace_version}.md"
release_manifests=(
  docs/releases/v1.3.2.manifest
  docs/releases/v1.3.3.manifest
  docs/releases/v1.4.0.manifest
  docs/releases/v1.5.0.manifest
  docs/releases/v1.6.0.manifest
  docs/releases/v1.6.1.manifest
  docs/releases/v1.6.2.manifest
  docs/releases/v1.7.0.manifest
  docs/releases/v1.8.0.manifest
  docs/releases/v1.9.0.manifest
  docs/releases/v1.10.0.manifest
)
active_docs=(
  AGENTS.md
  README.md
  STATUS.md
  ROADMAP.md
  CONFIG.md
  THREAT_MODEL.md
  SECURITY.md
  docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md
  docs/releases/v1.2.0-rc.3.md
  docs/releases/v1.2.0-rc.4.md
  docs/releases/v1.2.0-rc.5.md
  docs/releases/v1.2.0-rc.6.md
  "$release_note"
  docs/RC3_SECURITY_REVIEW.md
  docs/STABLE_RELEASE_TOOLING.md
  docs/STABLE_START_HERE.txt
  docs/releases/v1.4.0-beta.1-START_HERE.txt
  docs/TRANSPORT_ARCHITECTURE.md
  docs/END_TO_END_PROTECTION.md
  docs/INTEGRATION.md
  examples/connector-client/README.md
  docs/LOCAL_VALIDATION.md
  docs/LOCAL_RESULTS.md
  docs/CORE_TRANSPORT_1_4.md
  docs/TRANSPORT_1_5.md
  docs/TRANSPORT_1_6.md
  docs/TRANSPORT_1_7.md
  docs/TRANSPORT_1_8.md
  docs/SHORT_TRANSFERS.md
  docs/TRANSPORT_COSTS.md
  docs/QUICKSTART.md
  docs/CLIENT_SETUP.md
  apps/macos/README.md
  "${release_manifests[@]}"
  docs/DEPLOYMENT.md
  docs/OPERATOR.md
  docs/DEVELOPMENT.md
  docs/ACCEPTANCE_1_10.md
  docs/NATIVE_UDP_AND_SELECTION.md
  docs/TEST_SERVER_PREPARATION.md
  docs/YOUTUBE_PLAYBACK_DIAGNOSIS.md
  docs/archive/README.md
)
for doc_path in "${active_docs[@]}"; do
  [[ -f "$doc_path" ]] || {
    echo "missing active document: $doc_path" >&2
    exit 1
  }
done

active_privacy_pattern='/U''sers/|fi''le://|ssh''-rsa|BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY'
active_privacy_status=0
rg -q "$active_privacy_pattern" \
  AGENTS.md README.md STATUS.md ROADMAP.md CONFIG.md THREAT_MODEL.md SECURITY.md \
  docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md "$release_note" \
  docs/STABLE_RELEASE_TOOLING.md docs/STABLE_START_HERE.txt docs/releases/v1.4.0-beta.1-START_HERE.txt \
  docs/INTEGRATION.md docs/LOCAL_VALIDATION.md docs/QUICKSTART.md docs/CLIENT_SETUP.md docs/DEPLOYMENT.md docs/OPERATOR.md docs/DEVELOPMENT.md \
  docs/ACCEPTANCE_1_10.md deploy/maverick.service \
  docs/LOCAL_RESULTS.md docs/CORE_TRANSPORT_1_4.md docs/TRANSPORT_1_5.md \
  docs/TRANSPORT_1_6.md docs/TRANSPORT_1_7.md docs/TRANSPORT_1_8.md scripts/check-local-load.sh \
  scripts/test-stable-patch-interop.sh scripts/test-n-minus-one-release-drill.sh \
  docs/SHORT_TRANSFERS.md docs/TRANSPORT_COSTS.md scripts/linux-transport-context.sh \
  scripts/compare-transport.sh scripts/compare-transport.jq scripts/check-shared-window.jq \
  docs/TRANSPORT_ARCHITECTURE.md docs/END_TO_END_PROTECTION.md docs/NATIVE_UDP_AND_SELECTION.md docs/TEST_SERVER_PREPARATION.md \
  docs/YOUTUBE_PLAYBACK_DIAGNOSIS.md scripts/user-smoke.sh \
  scripts/verify-release-proof.sh scripts/test-release-proof.sh \
  scripts/build-pilot.sh scripts/verify-download.sh scripts/generate-cyclonedx-sbom.sh \
  "${release_manifests[@]}" \
  scripts/prepare-test-server.sh scripts/test-cyclonedx-sbom.sh \
  scripts/test-prepare-test-server.sh scripts/verify-pilot-artifact.sh \
  scripts/verify-cyclonedx-sbom.sh scripts/verify-release-tag.sh \
  scripts/test-release-gates.sh scripts/check-code-scanning.sh scripts/test-code-scanning.sh \
  scripts/release-channel.sh scripts/release-publication-flags.sh \
  scripts/test-stable-release-rehearsal.sh \
  apps/macos script .codex/environments/environment.toml \
  crates config fuzz/fuzz_targets examples/connector-client scripts/test-sdk-consumer.sh .github/workflows 2>/dev/null || active_privacy_status=$?
case "$active_privacy_status" in
  0)
    echo "active source contains a private path or key marker" >&2
    exit 1
    ;;
  1) ;;
  *)
    echo "unable to complete the active-source privacy scan" >&2
    exit 1
    ;;
esac

pilot_guide="$(
  sed -n "/^cat >.*START_HERE\\.txt.*<<'GUIDE'$/,/^GUIDE$/p" \
    scripts/build-pilot.sh
)"
for required_line in \
  "chmod 600 client.generated.yaml &&" \
  "shasum -a 256 -c SHA256SUMS" \
  "./maverick version &&" \
  "./maverick user-smoke &&" \
  "./maverick client -c ./client.generated.yaml"; do
  grep -Fq "$required_line" <<<"$pilot_guide" || {
    echo "pilot fast-start guide is missing: $required_line" >&2
    exit 1
  }
done

git diff --check
for script in scripts/*.sh script/*.sh; do
  bash -n "$script"
done
if command -v shellcheck >/dev/null 2>&1; then
  shellcheck -s bash scripts/*.sh script/*.sh
fi

echo "local harness OK"
