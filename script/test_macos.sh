#!/usr/bin/env bash
# The native job supplies its CLI after checking the package.
set -euo pipefail
umask 077
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
[[ "$(uname -sm)" == "Darwin arm64" ]] || { echo "Requires an Apple Silicon Mac" >&2; exit 1; }
core="${MAVERICK_CANDIDATE_CLI:-}"
if [[ -z "$core" ]]; then
  cargo build --locked -p maverick-cli --features experimental-h3
  core="${CARGO_TARGET_DIR:-$root/target}/debug/maverick"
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
swift test --package-path apps/macos --scratch-path "$scratch/swift" -Xswiftc -warnings-as-errors
