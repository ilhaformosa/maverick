#!/usr/bin/env bash
# Build a local app without developer credentials or changes to host networking.
set -euo pipefail
umask 077
MODE="${1:-run}"
case "$MODE" in
  run|--verify|--debug|--logs|--telemetry|--build|--package|--check-package) ;;
  *) echo "usage: $0 [run|--verify|--debug|--logs|--telemetry|--build|--package]" >&2; exit 2 ;;
esac
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
[[ "$(uname -sm)" == "Darwin arm64" ]] || { echo "Requires an Apple Silicon Mac" >&2; exit 1; }
pkg="$root/apps/macos"
build="$root/target/macos"
mkdir -p "$build"
expected="$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)"
version="$(<"$pkg/VERSION")"
identifier=io.github.ilhaformosa.Maverick
config=debug
scratch="$build/swift"
case "$MODE" in
  --package)
    config=release
    channel="Local delivery"
    dist="${MAVERICK_MAC_OUTPUT:-$root/dist/Maverick-Mac-$version}"
    ;;
  --check-package)
    # Only the test harness supplies an already checked core. Reuse its
    # debug Swift build and keep this bundle outside the delivery folder.
    channel="Package rehearsal"
    identifier+=.test
    scratch="${RUNNER_TEMP:-$build}/swift"
    dist="${MAVERICK_TEST_HOME:?Run script/test_macos.sh}/package"
    ;;
  *)
    channel=Development
    identifier+=.development
    dist="$build/$version/dist"
    ;;
esac
[[ "$dist" == /* ]] || { echo "Choose an absolute output directory" >&2; exit 1; }
mkdir -p "$dist"
app="$dist/Maverick.app"
contents="$app/Contents"
executable="$contents/MacOS/MaverickMenu"
zip="$dist/Maverick-Mac-$version.zip"

# Only restart a development instance launched from this checkout.
if [[ "$MODE" == --package || "$MODE" == --check-package ]]; then
  for file in "$app" "$zip" "$zip.sha256"; do
    [[ ! -e "$file" && ! -L "$file" ]] || {
      echo "Choose a fresh MAVERICK_MAC_OUTPUT directory for the local package" >&2
      exit 1
    }
  done
else
  /usr/bin/swift "$root/script/DevelopmentApp.swift" stop "$app"
  mkdir -p "$build/Profiles"
fi

tmp="$(mktemp -d "$build/stage.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
if [[ -n "${MAVERICK_MAC_ARCHIVE:-}" ]]; then
  [[ "${MAVERICK_MAC_ARCHIVE##*/}" == "maverick-$expected-pilot-aarch64-apple-darwin.tar.gz" ]] || {
    echo "Expected the Apple Silicon archive for Maverick $expected" >&2
    exit 1
  }
fi

# Check both ends of a delivery build. Never label a modified workspace
# as the exact committed source. Keep development builds available.
source_revision() {
  local revision changes prefix
  prefix="$(git rev-parse --show-prefix)" || return 1
  [[ -z "$prefix" ]] || { echo "Build from the root source checkout" >&2; return 1; }
  revision="$(git rev-parse --verify HEAD)" || return 1
  changes="$(git status --porcelain=v1 --untracked-files=normal)" || return 1
  if [[ -n "$changes" ]]; then
    if [[ "$MODE" == --package ]]; then
      echo "Package from a clean commit. Use --build to try local edits." >&2
      return 1
    fi
    revision+=" (modified)"
  fi
  echo "$revision"
}
menu_revision="$(source_revision)"
if [[ "$MODE" == --check-package ]]; then
  [[ -z "${MAVERICK_MAC_ARCHIVE:-}" ]] || exit 1
  core="${MAVERICK_TEST_CORE:?Run script/test_macos.sh}"
  core_origin="Test input"
  core_revision="See core digest"
elif [[ -n "${MAVERICK_MAC_ARCHIVE:-}" ]]; then
  ./scripts/verify-download.sh "$MAVERICK_MAC_ARCHIVE"
  tar -xzf "$MAVERICK_MAC_ARCHIVE" -C "$tmp" maverick-pilot/maverick \
    maverick-pilot/SOURCE.txt maverick-pilot/START_HERE.txt
  core="$tmp/maverick-pilot/maverick"
  core_origin="Published CLI"
  core_revision="$(git rev-parse --verify "refs/tags/v$expected^{commit}")"
else
  core_origin="Built from source"
  core_revision="$menu_revision"
  profile=dev
  if [[ "$config" == release ]]; then profile=release; fi
  cargo build --locked --profile "$profile" -p maverick-cli --no-default-features --features experimental-h3
  core="${CARGO_TARGET_DIR:-$root/target}/$config/maverick"
fi
[[ "$("$core" version | head -n 1)" == "maverick $expected" ]] || {
  echo "The core version does not match the checkout" >&2
  exit 1
}
"$core" doctor --help | grep -F -- '--session-preview' >/dev/null || {
  echo "The archive lacks private session review. Build from this checkout instead." >&2
  exit 1
}
"$core" config-uri import --help | grep -F -- '--json' >/dev/null || {
  echo "The archive lacks structured handoff checks." >&2
  exit 1
}
"$core" client --help | grep -F -- '--ephemeral-ports' >/dev/null || {
  echo "The archive predates the reference client. Build from this checkout instead." >&2
  exit 1
}
swift_args=(--package-path "$pkg" --scratch-path "$scratch" -c "$config" -Xswiftc -warnings-as-errors)
if [[ -n "${MAVERICK_SWIFT_JOBS:-}" ]]; then
  [[ "$MAVERICK_SWIFT_JOBS" =~ ^[1-9][0-9]*$ ]] || { echo "Expected a positive Swift job count" >&2; exit 2; }
  swift_args+=(--jobs "$MAVERICK_SWIFT_JOBS")
fi
# Keep local source and object paths out of the delivered Menu binary.
if [[ "$MODE" == --package ]]; then
  swift_args+=(-debug-info-format none)
fi
swift build "${swift_args[@]}"
binary="$(swift build "${swift_args[@]}" --show-bin-path)/MaverickMenu"
mkdir -p "$tmp/Maverick.app/Contents/"{MacOS,Helpers,Resources}
dest="$tmp/Maverick.app/Contents"
install -m 755 "$binary" "$dest/MacOS/MaverickMenu"
install -m 755 "$core" "$dest/Helpers/maverick"
install -m 644 LICENSE "$dest/Resources/LICENSE.txt"
if [[ -n "${MAVERICK_MAC_ARCHIVE:-}" ]]; then
  install -m 644 "$tmp/maverick-pilot/SOURCE.txt" "$dest/Resources/CoreSource.txt"
  install -m 644 "$tmp/maverick-pilot/START_HERE.txt" "$dest/Resources/CoreGuide.txt"
fi
swiftc -parse-as-library "$pkg/Sources/MaverickMenu/Views/BrandMark.swift" \
  "$root/script/RenderIcon.swift" -o "$tmp/render-icon"
"$tmp/render-icon" "$tmp/Maverick.iconset"
iconutil -c icns "$tmp/Maverick.iconset" -o "$dest/Resources/Maverick.icns"
# UTC seconds distinguish package builds even when the Menu version
# stays the same. The two revisions and ZIP checksum identify the inputs
# and delivered archive independently.
build_number="$(date -u +%s)"
core_sha="$(shasum -a 256 <"$core" | awk '{print $1}')"
cat >"$dest/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>MaverickMenu</string>
  <key>CFBundleIdentifier</key><string>$identifier</string>
  <key>CFBundleName</key><string>Maverick</string>
  <key>CFBundleIconFile</key><string>Maverick.icns</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$build_number</string>
  <key>MaverickChannel</key><string>$channel</string>
  <key>MaverickMenuRevision</key><string>$menu_revision</string>
  <key>MaverickSignature</key><string>Ad hoc</string>
  <key>MaverickCoreVersion</key><string>$expected</string>
  <key>MaverickCoreOrigin</key><string>$core_origin</string>
  <key>MaverickCoreRevision</key><string>$core_revision</string>
  <key>MaverickCoreSHA256</key><string>$core_sha</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSUIElement</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
PLIST
plutil -lint "$dest/Info.plist" >/dev/null
codesign --verify --strict "$dest/Helpers/maverick"
codesign --force --sign - --timestamp=none "$tmp/Maverick.app"
./script/verify_macos.sh "$tmp/Maverick.app" "$core" "$menu_revision" "$core_revision" "$channel"
if [[ "$config" == debug && -d "$app" && ! -L "$app" ]]; then
  [[ "$(plutil -extract CFBundleIdentifier raw "$contents/Info.plist")" == "$identifier" ]] || {
    echo "Refusing to replace a different application" >&2
    exit 1
  }
  mv "$app" "$tmp/previous.app"
fi
if [[ "$MODE" == --package || "$MODE" == --check-package ]]; then
  archive="${zip##*/}"
  (
    cd "$tmp"
    ditto -c -k --keepParent Maverick.app "$archive"
    shasum -a 256 "$archive" >"$archive.sha256"
    shasum -a 256 -c "$archive.sha256"
    ditto -x -k "$archive" unpacked
    diff -qr Maverick.app unpacked/Maverick.app
  )
  ./script/verify_macos.sh "$tmp/unpacked/Maverick.app" "$core" "$menu_revision" "$core_revision" "$channel"
  final_revision="$(source_revision)"
  [[ "$final_revision" == "$menu_revision" ]] || { echo "Menu source changed during packaging" >&2; exit 1; }
  mv "$tmp/$archive" "$tmp/$archive.sha256" "$dist/"
  cat "$zip.sha256"
fi
[[ ! -e "$app" && ! -L "$app" ]] || { echo "Application path is occupied" >&2; exit 1; }
mv "$tmp/Maverick.app" "$app"
printf 'Maverick %s build %s (%s) with core %s\n' "$version" "$build_number" "$channel" "$expected"

launch() {
  /usr/bin/open -n --env "MAVERICK_TEST_HOME=$build/Profiles" "$app"
}
case "$MODE" in
  --package|--check-package|--build) ;;
  --debug) MAVERICK_TEST_HOME="$build/Profiles" lldb -- "$executable" ;;
  --logs) launch; /usr/bin/log stream --info --style compact --predicate 'process == "MaverickMenu"' ;;
  --telemetry) launch; /usr/bin/log stream --info --style compact --predicate "subsystem == \"$identifier\"" ;;
  --verify) launch; /usr/bin/swift "$root/script/DevelopmentApp.swift" verify "$app" ;;
  run) launch ;;
esac
