#!/usr/bin/env bash
# Build a local app without developer credentials or changes to host networking.
set -euo pipefail
umask 077
MODE="${1:-run}"
case "$MODE" in
  run|--verify|--debug|--logs|--telemetry|--build|--package) ;;
  *) echo "usage: $0 [run|--verify|--debug|--logs|--telemetry|--build|--package]" >&2; exit 2 ;;
esac
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
[[ "$(uname -sm)" == "Darwin arm64" ]] || { echo "Requires an Apple Silicon Mac" >&2; exit 1; }
pkg="$root/apps/macos"
build="$root/target/macos"
mkdir -p "$build"
expected="$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)"
version=1.2.0
identifier=io.github.ilhaformosa.Maverick
config=debug
if [[ "$MODE" == --package ]]; then
  config=release
  dist="${MAVERICK_MAC_OUTPUT:-$root/dist/Maverick-Mac-$version}"
else
  identifier+=.development
  dist="$build/$version/dist"
fi
[[ "$dist" == /* ]] || { echo "Choose an absolute output directory" >&2; exit 1; }
mkdir -p "$dist"
app="$dist/Maverick.app"
contents="$app/Contents"
executable="$contents/MacOS/MaverickMenu"
zip="$dist/Maverick-Mac-$version.zip"

# Only restart a development instance launched from this checkout.
if [[ "$config" == debug ]]; then
  /usr/bin/swift "$root/script/DevelopmentApp.swift" stop "$app"
  mkdir -p "$build/Profiles"
elif [[ -e "$app" || -L "$app" || -e "$zip" || -L "$zip" ]]; then
  echo "Choose a fresh MAVERICK_MAC_OUTPUT directory for the local package" >&2
  exit 1
fi

tmp="$(mktemp -d "$build/stage.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
if [[ -n "${MAVERICK_MAC_ARCHIVE:-}" ]]; then
  [[ "${MAVERICK_MAC_ARCHIVE##*/}" == "maverick-$expected-pilot-aarch64-apple-darwin.tar.gz" ]] || {
    echo "Expected the Apple Silicon archive for Maverick $expected" >&2
    exit 1
  }
  ./scripts/verify-download.sh "$MAVERICK_MAC_ARCHIVE"
  tar -xzf "$MAVERICK_MAC_ARCHIVE" -C "$tmp" maverick-pilot/maverick \
    maverick-pilot/SOURCE.txt maverick-pilot/START_HERE.txt
  core="$tmp/maverick-pilot/maverick"
else
  profile=dev
  if [[ "$config" == release ]]; then profile=release; fi
  cargo build --locked --profile "$profile" -p maverick-cli --no-default-features --features experimental-h3
  core="${CARGO_TARGET_DIR:-$root/target}/$config/maverick"
fi
[[ "$("$core" version | head -n 1)" == "maverick $expected" ]] || {
  echo "The core version does not match the checkout" >&2
  exit 1
}
"$core" doctor --help | grep -F -- '--show-certificate-pins' >/dev/null || {
  echo "The archive lacks private certificate pin review. Build from this checkout instead." >&2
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
swift_args=(--package-path "$pkg" --scratch-path "$build/swift" -c "$config" -Xswiftc -warnings-as-errors)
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
  <key>CFBundleVersion</key><string>3</string>
  <key>MaverickCoreVersion</key><string>$expected</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSUIElement</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
PLIST
plutil -lint "$dest/Info.plist" >/dev/null
codesign --verify --strict "$dest/Helpers/maverick"
codesign --force --sign - --timestamp=none "$tmp/Maverick.app"
codesign --verify --strict --deep "$tmp/Maverick.app"
cmp "$core" "$dest/Helpers/maverick"
if [[ "$config" == debug && -d "$app" && ! -L "$app" ]]; then
  [[ "$(plutil -extract CFBundleIdentifier raw "$contents/Info.plist")" == "$identifier" ]] || {
    echo "Refusing to replace a different application" >&2
    exit 1
  }
  mv "$app" "$tmp/previous.app"
fi
[[ ! -e "$app" && ! -L "$app" ]] || { echo "Application path is occupied" >&2; exit 1; }
mv "$tmp/Maverick.app" "$app"
printf 'Local Maverick %s (%s) with core %s\n' "$version" "$config" "$expected"

launch() {
  /usr/bin/open -n --env "MAVERICK_TEST_HOME=$build/Profiles" "$app"
}
case "$MODE" in
  --package)
    ditto -c -k --keepParent "$app" "$zip"
    (cd "$dist" && shasum -a 256 "${zip##*/}")
    ;;
  --build) ;;
  --debug) MAVERICK_TEST_HOME="$build/Profiles" lldb -- "$executable" ;;
  --logs) launch; /usr/bin/log stream --info --style compact --predicate 'process == "MaverickMenu"' ;;
  --telemetry) launch; /usr/bin/log stream --info --style compact --predicate "subsystem == \"$identifier\"" ;;
  --verify) launch; /usr/bin/swift "$root/script/DevelopmentApp.swift" verify "$app" ;;
  run) launch ;;
esac
