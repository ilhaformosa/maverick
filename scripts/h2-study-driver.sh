#!/usr/bin/env bash
# Build a release test driver using the native job's existing pilot dependencies.
set -euo pipefail
umask 077
export LC_ALL=C
# Build diagnostics can contain private paths. Only the exit status is needed.
exec 2>/dev/null
[[ $# == 1 && "$1" == /* && ! -e "$1" && ! -L "$1" ]] || exit 1
out=$1
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
target=${MAVERICK_PILOT_TARGET:?}
build_dir=${MAVERICK_PILOT_BUILD_DIR:-$root/target/pilot-artifact}
[[ "$target" == aarch64-apple-darwin || "$target" == x86_64-unknown-linux-gnu ]] || exit 1
[[ "$(git rev-parse HEAD)" == "${MAVERICK_EXPECTED_REVISION:?}" &&
   "$(rustc -vV | awk '/^host:/ {print $2}')" == "$target" &&
   "$build_dir" == /* && -d "$build_dir" ]] || exit 1
profile="$(cd "$build_dir" && pwd -P)/$target/release"

# Match the ordered Rust and C path mappings from build-pilot.sh.
companion="${RUNNER_TEMP:?}/maverick-stable-rehearsal/source"
roots=("$root" "$companion")
if [[ "$companion" < "$root" ]]; then roots=("$companion" "$root"); fi
flags=${CARGO_ENCODED_RUSTFLAGS:-}
maps=""
for source in "${roots[@]}"; do
  flags+="${flags:+$'\x1f'}--remap-path-prefix=$source=<workspace>"
  maps+="${maps:+ }-ffile-prefix-map=$source=maverick-src"
done
flags+=$'\x1f'"--remap-path-prefix=$HOME=<home>"
maps+=" -ffile-prefix-map=$HOME=build-home"

driver=$(
  CARGO_ENCODED_RUSTFLAGS="$flags" CFLAGS="${CFLAGS:+$CFLAGS }$maps" CXXFLAGS="${CXXFLAGS:+$CXXFLAGS }$maps" \
    cargo test --locked --offline --release -p maverick-cli --test h3_product --no-run \
      --no-default-features --features experimental-h3 --message-format=json-render-diagnostics \
      --target "$target" --target-dir "$build_dir" |
    jq -ers --arg crate "$root/crates/maverick-cli" '
      [.[] | select(.reason == "compiler-artifact" and .manifest_path == ($crate + "/Cargo.toml")
        and .target.name == "h3_product" and .target.kind == ["test"]
        and .target.src_path == ($crate + "/tests/h3_product.rs")
        and .profile.test == true and .profile.opt_level == "3" and .profile.debug_assertions == false
        and (.features | index("experimental-h3") != null) and .executable != null) | .executable]
      | if length == 1 then .[0] else error("missing or ambiguous release test driver") end'
)
# Cargo 1.100 uses a per-package output directory. Accept only the reported
# artifact under this native release profile, including the older deps layout.
[[ "$driver" == /* && "${driver##*/}" =~ ^h3_product-[0-9a-f]+$ &&
   -f "$driver" && -x "$driver" && ! -L "$driver" ]] || exit 1
directory="$(cd "${driver%/*}" && pwd -P)"
[[ "$directory" == "$profile/deps" ||
   "$directory" == "$profile/build/maverick-cli/${driver##*-}/out" ]] || exit 1
tests=$("$driver" --ignored --list)
grep -Fxq 'bulk::efficiency::h2_idle::ordered_h2_idle: test' <<<"$tests"
grep -Fxq 'soak::paced_h2_reference: test' <<<"$tests"
[[ "$(git rev-parse HEAD)" == "$MAVERICK_EXPECTED_REVISION" ]] || exit 1
cp -n "$driver" "$out"
[[ -f "$out" && -x "$out" && ! -L "$out" ]] || exit 1
cmp -s "$driver" "$out"
