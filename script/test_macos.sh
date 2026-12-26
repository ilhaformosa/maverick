#!/usr/bin/env bash
# The native job supplies its CLI after checking the package.
set -euo pipefail
umask 077
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
[[ "$(uname -sm)" == "Darwin arm64" ]] || { echo "Requires an Apple Silicon Mac" >&2; exit 1; }
core="${MAVERICK_CANDIDATE_CLI:-}"
driver_features=(--features experimental-h3)
if [[ -z "$core" ]]; then
  cargo build --locked -p maverick-cli --features experimental-h3
  core="${CARGO_TARGET_DIR:-$root/target}/debug/maverick"
else
  # Match the installed matrix. Reuse its driver build without changing
  # which verified executable the Mac test actually launches.
  driver_features=(--no-default-features --features experimental-h3)
fi
[[ -x "$core" ]] || { echo "Missing the candidate CLI" >&2; exit 1; }
MAVERICK_TEST_CORE="$(cd "$(dirname "$core")" && pwd)/$(basename "$core")"
MAVERICK_TEST_VERSION="$(awk -F'"' '/^version =/ { print $2; exit }' Cargo.toml)"
export MAVERICK_TEST_CORE MAVERICK_TEST_VERSION
[[ "$("$MAVERICK_TEST_CORE" version | head -n 1)" == "maverick $MAVERICK_TEST_VERSION" ]] || {
  echo "The candidate CLI version does not match the checkout" >&2
  exit 1
}
scratch="${RUNNER_TEMP:-$root/target/macos}"
mkdir -p "$scratch"
MAVERICK_TEST_HOME="$(mktemp -d "$scratch/menu-tests.XXXXXX")"
export MAVERICK_TEST_HOME
trap 'rm -rf "$MAVERICK_TEST_HOME"' EXIT
# The Swift package tests cover the test target. Type-check the separate
# utilities too, including both probe builds, without signing or running them.
swiftc -typecheck script/DevelopmentApp.swift
swiftc -typecheck -parse-as-library apps/macos/Sources/MaverickMenu/Views/BrandMark.swift script/RenderIcon.swift
printf 'import Foundation\nlet runID = UUID()\n' >"$MAVERICK_TEST_HOME/Run.swift"
for role in ORIGINAL REBUILT; do
  swiftc -typecheck -swift-version 6 -parse-as-library -D "$role" \
    "$MAVERICK_TEST_HOME/Run.swift" apps/macos/Tests/MaverickMenuTests/RevisionVault.swift script/KeychainProbe.swift
done
echo "Standalone Swift tools type-checked"
# On macOS Bash 3.2 a bare failed [[ ... ]] can continue under set -e.
# Reject a mismatched filename before attempting verification or execution.
if MAVERICK_MAC_OUTPUT="$MAVERICK_TEST_HOME" MAVERICK_MAC_ARCHIVE=wrong-version.tar.gz \
    ./script/build_and_run.sh --package >"$MAVERICK_TEST_HOME/result" 2>&1; then
  echo "Accepted a mismatched archive" >&2
  exit 1
fi
grep -Fxq "Expected the Apple Silicon archive for Maverick $MAVERICK_TEST_VERSION" "$MAVERICK_TEST_HOME/result"
./script/test_keychain.sh --check-status-map
# Reuse the loopback suite's isolated server, certificate and payload checks.
# A direct SwiftPM invocation without the fixture may skip this case. The
# full Mac checks require an actual successful exchange and shutdown.
MAVERICK_REVISION_DRIVER="$(
  cargo test --locked -p maverick-cli "${driver_features[@]}" --test h3_product \
    --no-run --message-format=json-render-diagnostics |
    jq -ers '
      [.[] | select(.reason=="compiler-artifact" and .target.name=="h3_product"
        and .target.kind==["test"] and .profile.test and .executable!=null) | .executable]
      | if length==1 then .[0] else error("missing or ambiguous revision driver") end'
)"
[[ -x "$MAVERICK_REVISION_DRIVER" ]] || exit 1
export MAVERICK_REVISION_DRIVER
swift_args=(--package-path apps/macos --scratch-path "$scratch/swift" -Xswiftc -warnings-as-errors)
if [[ -n "${MAVERICK_SWIFT_JOBS:-}" ]]; then
  [[ "$MAVERICK_SWIFT_JOBS" =~ ^[1-9][0-9]*$ ]] || { echo "Expected a positive Swift job count" >&2; exit 2; }
  swift_args+=(--jobs "$MAVERICK_SWIFT_JOBS")
fi
swift test "${swift_args[@]}"
if ! grep -Fxq passed "$MAVERICK_TEST_HOME/revision.result" 2>/dev/null; then
  echo "Missing the private revision exchange result" >&2
  exit 1
fi

# Exercise the assembly and ZIP round trip without launching an app.
MAVERICK_MAC_ARCHIVE='' ./script/build_and_run.sh --check-package
package="$MAVERICK_TEST_HOME/package"
bundle="$package/Maverick.app"
field() { plutil -extract "$1" raw "$bundle/Contents/Info.plist"; }
menu_revision="$(field MaverickMenuRevision)"
head="$(git rev-parse HEAD)"
[[ "$menu_revision" == "$head" || "$menu_revision" == "$head (modified)" ]] || exit 1
[[ "$(field MaverickChannel)" == "Package rehearsal" ]] || exit 1
[[ "$(field MaverickCoreVersion)" == "$MAVERICK_TEST_VERSION" ]] || exit 1
menu_version="$(<apps/macos/VERSION)"
(
  cd "$package"
  shasum -a 256 -c "Maverick-Mac-$menu_version.zip.sha256"
)

reject_bundle() {
  local reason="$1"
  shift
  if ./script/verify_macos.sh "$bundle" "$@" >"$MAVERICK_TEST_HOME/result" 2>&1; then
    echo "Accepted an invalid Menu package ($reason)" >&2
    exit 1
  fi
  grep -Fxq "Menu verification failed ($reason)" "$MAVERICK_TEST_HOME/result" || exit 1
}
core_revision="$(field MaverickCoreRevision)"
channel="Package rehearsal"
reject_bundle "channel" "$MAVERICK_TEST_CORE" "$menu_revision" "$core_revision"
reject_bundle "Menu revision" "$MAVERICK_TEST_CORE" invalid "$core_revision" "$channel"
reject_bundle "core revision" "$MAVERICK_TEST_CORE" "$menu_revision" invalid "$channel"
reject_bundle "core bytes" LICENSE "$menu_revision" "$core_revision" "$channel"
# A fresh ad hoc signature can seal an incorrect manifest.
plutil -replace MaverickCoreVersion -string invalid "$bundle/Contents/Info.plist"
codesign --force --sign - --timestamp=none "$bundle"
reject_bundle "core version" "$MAVERICK_TEST_CORE" "$menu_revision" "$core_revision" "$channel"
printf '\nChanged for the signature check\n' >>"$bundle/Contents/Resources/LICENSE.txt"
reject_bundle "bundle signature" "$MAVERICK_TEST_CORE" "$menu_revision" "$core_revision" "$channel"
codesign --force --sign - --timestamp=none "$bundle"
reject_bundle "license" "$MAVERICK_TEST_CORE" "$menu_revision" "$core_revision" "$channel"
echo "Menu packaging, ZIP contents and mismatch checks passed"
