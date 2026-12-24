#!/usr/bin/env bash
# The native mode requires approval for two synthetic, local, non-synchronizing items.
set -euo pipefail
umask 077
if [[ $# != 1 || "$(uname -sm)" != "Darwin arm64" || $EUID == 0 ]]; then
  echo "Use --check-status-map or --isolated-local-items on an Apple Silicon Mac." >&2
  exit 2
fi
if [[ "$1" != --check-status-map ]]; then
  if [[ "$1" != --isolated-local-items || -n ${CI+x} || -n ${GITHUB_ACTIONS+x} ]]; then
    echo "Native testing requires explicit approval and --isolated-local-items outside CI." >&2
    exit 2
  fi
fi

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
mkdir -p target/macos
work="$(mktemp -d "$root/target/macos/keychain-probe.XXXXXXXX")"
if [[ "$1" == --check-status-map ]]; then
  trap 'rm -rf -- "$work"' EXIT
  /usr/bin/swiftc -parse-as-library -swift-version 6 -D STATUS_MAP_ONLY \
    script/KeychainProbe.swift -o "$work/status-map"
  "$work/status-map"
  exit 0
fi

identifier=io.github.ilhaformosa.Maverick.KeychainProbe
# This UUID only scopes the installation. The values are generated later,
# in memory, by the creator process and never enter this script.
printf 'import Foundation\nlet runID = UUID(uuidString: "%s")!\n' "$(/usr/bin/uuidgen)" > "$work/Run.swift"

build_probe() {
  local app="$work/$1.app" version="$2"
  shift 2
  mkdir -p "$app/Contents/MacOS"
  cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$identifier</string>
<key>CFBundleExecutable</key><string>Probe</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>$version</string>
</dict></plist>
PLIST
  /usr/bin/swiftc -parse-as-library -swift-version 6 "$@" "$work/Run.swift" \
    apps/macos/Tests/MaverickMenuTests/RevisionVault.swift script/KeychainProbe.swift \
    -o "$app/Contents/MacOS/Probe"
  /usr/bin/codesign --force --sign - --timestamp=none "$app"
  /usr/bin/codesign --verify --strict "$app"
}

{
  build_probe Original 1
  build_probe Update 2 -D REBUILT
  cp -R "$work/Original.app" "$work/Copy.app"
  /usr/bin/codesign --verify --strict "$work/Copy.app"
} >"$work/build.log" 2>&1
owner="$work/Original.app/Contents/MacOS/Probe"
cmp -s "$owner" "$work/Copy.app/Contents/MacOS/Probe"
if cmp -s "$owner" "$work/Update.app/Contents/MacOS/Probe"; then
  echo "Expected distinct builds" >&2
  exit 2
fi

echo "Local ad hoc builds checked"
status=0
"$owner" --exercise || status=$?
if [[ $status == 15 || -e "$work/active.created" || -e "$work/next.created" || $status -ge 128 ]]; then
  echo "Cleanup unconfirmed. Keep the original probe and its local receipts." >&2
  exit 15
fi
rm -rf -- "$work"
exit "$status"
