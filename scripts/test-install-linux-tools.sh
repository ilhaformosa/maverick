#!/usr/bin/env bash
# Exercise the runner tool selection without invoking a package manager.
set -euo pipefail
installer="$(cd "$(dirname "$0")" && pwd)/install-linux-tools.sh"
temp="$(mktemp -d)"
trap 'rm -rf -- "$temp"' EXIT
bash_bin="$(command -v bash)"
cd "$temp"
mkdir bin
# Redirect the system file check in a disposable copy. The real installer
# has no environment override for the privileged source selection.
sed 's|/etc/apt/sources.list.d/ubuntu.sources|./ubuntu.sources|g' "$installer" >install.sh
cat >bin/sudo <<'STUB'
#!/bin/bash
set -eu
printf '%s\n' "$*" >>calls
case " $* " in
  *" update "*) exit "${UPDATE_STATUS:-0}" ;;
  *" install "*) exit "${INSTALL_STATUS:-0}" ;;
  *) exit 99 ;;
esac
STUB
chmod +x bin/sudo
run() {
  : >calls
  PATH="$PWD/bin" "$bash_bin" ./install.sh "$@"
}
expect_install() {
  local options='apt-get -o Dir::Etc::SourceList=./ubuntu.sources -o Dir::Etc::SourceParts=/dev/null'
  printf '%s\n' "$options --error-on=any --no-list-cleanup update" \
    "$options install -y $*" | diff -u - calls
}

if run >/dev/null 2>&1; then echo "Missing Ubuntu sources accepted" >&2; exit 1; fi
test ! -s calls
printf 'Types: deb\n' >ubuntu.sources
run
expect_install binutils clang cmake file ripgrep shellcheck
for name in readelf strings clang cmake file rg shellcheck; do
  touch "bin/$name"
  chmod +x "bin/$name"
done
run
test ! -s calls
run --audit
test ! -s calls
run --release-verify
expect_install binutils clang cmake file ripgrep shellcheck
run --release-publish
expect_install binutils file

rm bin/strings bin/rg
run
expect_install binutils ripgrep
run --audit
expect_install ripgrep
if UPDATE_STATUS=100 run; then echo "Failed index refresh accepted" >&2; exit 1; fi
test "$(wc -l <calls)" -eq 1
if INSTALL_STATUS=100 run; then echo "Failed install accepted" >&2; exit 1; fi
expect_install binutils ripgrep
if run --unknown >/dev/null 2>&1; then echo "Unknown mode accepted" >&2; exit 1; fi
test ! -s calls
echo "Linux tool source and installation checks OK"
