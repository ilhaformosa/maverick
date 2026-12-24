#!/usr/bin/env bash
# Compare an assembled or extracted local bundle with independently known
# inputs. Never execute the app or read a user profile.
set -euo pipefail
export LC_ALL=C
[[ $# == 4 || $# == 5 ]] || { echo "usage: $0 APP TRUSTED_CLI MENU_REVISION CORE_REVISION [CHANNEL]" >&2; exit 2; }
root="$(cd "$(dirname "$0")/.." && pwd)"
menu_version="$(<"$root/apps/macos/VERSION")"
core_version="$(awk -F'"' '/^version = / {print $2; exit}' "$root/Cargo.toml")"
app="$1"
core="$2"
info="$app/Contents/Info.plist"
helper="$app/Contents/Helpers/maverick"
resources="$app/Contents/Resources"
fail() { echo "Menu verification failed ($1)" >&2; exit 1; }
field() { plutil -extract "$1" raw "$info"; }
[[ -x "$app/Contents/MacOS/MaverickMenu" && -x "$helper" ]] || fail "executables"
[[ "$(field CFBundleExecutable)" == MaverickMenu && "$(field CFBundlePackageType)" == APPL ]] || fail "launch record"
codesign --verify --strict --deep "$app" || fail "bundle signature"
codesign --verify --strict "$helper" || fail "core signature"
codesign -dvvv "$app" 2>&1 | grep -Fx 'Signature=adhoc' >/dev/null || fail "signing type"
[[ "$(field CFBundleIconFile)" == Maverick.icns && -s "$resources/Maverick.icns" ]] || fail "icon"
cmp -s "$root/LICENSE" "$resources/LICENSE.txt" || fail "license"
[[ "$(field MaverickSignature)" == "Ad hoc" ]] || fail "signing record"
[[ "$(field CFBundleShortVersionString)" == "$menu_version" ]] || fail "Menu version"
[[ "$(field MaverickCoreVersion)" == "$core_version" ]] || fail "core version"
[[ "$(field MaverickChannel)" == "${5:-Local delivery}" ]] || fail "channel"
[[ "$(field MaverickMenuRevision)" == "$3" ]] || fail "Menu revision"
[[ "$(field MaverickCoreRevision)" == "$4" ]] || fail "core revision"
[[ "$(field CFBundleVersion)" =~ ^[1-9][0-9]*$ ]] || fail "build number"
case "$(field CFBundleIdentifier)/$(field MaverickChannel)" in
  "io.github.ilhaformosa.Maverick/Local delivery" | \
  "io.github.ilhaformosa.Maverick.development/Development" | \
  "io.github.ilhaformosa.Maverick.test/Package rehearsal") ;;
  *) fail "channel" ;;
esac
case "$(field MaverickCoreOrigin)" in
  "Published CLI")
    grep -Fxq "git_revision: $4" "$resources/CoreSource.txt" || fail "published revision"
    grep -Fxq "version: $core_version" "$resources/CoreSource.txt" || fail "published version"
    [[ "$4" =~ ^[0-9a-f]{40}$ ]] || fail "published revision"
    [[ "$(git -C "$root" rev-parse --verify "refs/tags/v$core_version^{commit}")" == "$4" ]] || fail "core tag"
    git -C "$root" show "$4:docs/STABLE_START_HERE.txt" |
      cmp -s - "$resources/CoreGuide.txt" || fail "core guide"
    ;;
  "Built from source") [[ "$3" == "$4" ]] || fail "source pair" ;;
  "Test input") [[ "$(field MaverickChannel)" == "Package rehearsal" ]] || fail "test input" ;;
  *) fail "core origin" ;;
esac
cmp -s "$core" "$helper" || fail "core bytes"
digest="$(shasum -a 256 <"$core" | awk '{print $1}')"
[[ "$(field MaverickCoreSHA256)" == "$digest" ]] || fail "core digest"
