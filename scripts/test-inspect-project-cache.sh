#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
subject="$repo_root/scripts/inspect-project-cache.sh"
fixture_root="$(mktemp -d "${TMPDIR:-/tmp}/maverick-cache-test.XXXXXX")"
trap 'rm -rf -- "$fixture_root"' EXIT
export MAVERICK_CACHE_FIXTURE="$fixture_root"
export CARGO_BIN="$fixture_root/cargo"
export CARGO_TARGET_DIR="$fixture_root/shared target"
export MAVERICK_PILOT_BUILD_DIR="$fixture_root/missing-pilot"
mkdir -p "$CARGO_TARGET_DIR/debug/deps" "$fixture_root/workspace"

fail() { printf 'project-cache inspection test failed: %s\n' "$1" >&2; exit 1; }

cat >"$CARGO_BIN" <<'FAKE'
#!/usr/bin/env bash
set -euo pipefail
[[ $# -eq 8 && "$1" == metadata && "$2" == --locked && "$3" == --offline && "$4" == --no-deps && "$5" == --format-version && "$6" == 1 && "$7" == --manifest-path ]] || exit 97
case "$8" in
  */fixtures/quiche-tls-auth/Cargo.toml) metadata="$MAVERICK_CACHE_FIXTURE/fixture.json" ;;
  *) metadata="$MAVERICK_CACHE_FIXTURE/root.json" ;;
esac
jq --arg target "${CARGO_TARGET_DIR:-$MAVERICK_CACHE_FIXTURE/absent}" '.target_directory = $target' "$metadata"
FAKE
chmod 0755 "$CARGO_BIN"

jq -n --arg root "$fixture_root/workspace" '{workspace_root: $root, workspace_members: ["first"], packages: [
  {id: "first", name: "first", targets: [
    {name: "tool", kind: ["bin"], src_path: ($root + "/src/main.rs")},
    {name: "life-cycle", kind: ["test"], src_path: ($root + "/tests/lifecycle.rs")},
    {name: "speed", kind: ["bench"], src_path: ($root + "/benches/speed.rs")},
    {name: "first", kind: ["lib"], src_path: ($root + "/src/lib.rs")}]},
  {id: "third", name: "third", targets: [
    {name: "foreign", kind: ["bin"], src_path: ($root + "/third.rs")}]}]}' >"$fixture_root/root.json"
jq -n --arg root "$fixture_root/workspace" '{workspace_root: $root, workspace_members: ["fixture"], packages: [
  {id: "fixture", name: "fixture", targets: [
    {name: "proxy", kind: ["test"], src_path: ($root + "/tests/proxy.rs")},
    {name: "tool", kind: ["bin"], src_path: ($root + "/src/main.rs")}]}]}' >"$fixture_root/fixture.json"

artifact() {
  local path="$CARGO_TARGET_DIR/$1" source="$2"
  mkdir -p "$(dirname "$path")"
  printf 'fixture' >"$path"
  chmod 0755 "$path"
  printf '%s: %s\n' "$path" "$source" >"$path.d"
}
artifact debug/tool "$fixture_root/workspace/src/main.rs"
artifact debug/deps/tool-aabb src/main.rs
artifact debug/deps/life_cycle-abcd tests/lifecycle.rs
artifact debug/deps/speed-1234 benches/speed.rs
artifact debug/deps/proxy-abcd tests/proxy.rs
# Same name, wrong source; libraries, build scripts and non-hash files stay out.
artifact debug/deps/life_cycle-ffff /registry/other/tests/lifecycle.rs
artifact debug/deps/liblife_cycle-abcd tests/lifecycle.rs
artifact debug/deps/first-abcd src/lib.rs
artifact debug/deps/life_cycle-build tests/lifecycle.rs
artifact debug/foreign "$fixture_root/workspace/third.rs"
artifact debug/build/first/build-script-build src/build.rs
mkdir -p "$CARGO_TARGET_DIR/debug/tool.dSYM/Contents/Resources/DWARF"
printf 'symbols' >"$CARGO_TARGET_DIR/debug/tool.dSYM/Contents/Resources/DWARF/tool"
mkdir -p "$CARGO_TARGET_DIR/debug/deps/life_cycle-ffff.dSYM/Contents"
printf 'foreign symbols' >"$CARGO_TARGET_DIR/debug/deps/life_cycle-ffff.dSYM/Contents/Info.plist"

# Check all target content before/after capture, including excluded files.
find "$CARGO_TARGET_DIR" -type f -exec cksum {} \; | LC_ALL=C sort >"$fixture_root/checksums-before"
"$subject" capture "$fixture_root/before.json"
find "$CARGO_TARGET_DIR" -type f -exec cksum {} \; | LC_ALL=C sort >"$fixture_root/checksums-after"
cmp "$fixture_root/checksums-before" "$fixture_root/checksums-after" || fail target-was-modified
jq -e '.files | length == 6 and all(.[]; .root == "target-0")' "$fixture_root/before.json" >/dev/null || fail classification-or-deduplication
jq -e '[.files[] | select(.kind == "dsym")] | length == 1' "$fixture_root/before.json" >/dev/null || fail symbol-classification
if grep -F "$fixture_root" "$fixture_root/before.json"; then fail private-path-output; fi

# Changed size, replacement inode, timestamp-only change, removal and creation.
printf 'rewritten payload' >"$CARGO_TARGET_DIR/debug/tool"
printf 'fixture' >"$fixture_root/replacement"
chmod 0755 "$fixture_root/replacement"
mv "$fixture_root/replacement" "$CARGO_TARGET_DIR/debug/deps/tool-aabb"
touch -t 200001010000 "$CARGO_TARGET_DIR/debug/deps/speed-1234"
rm "$CARGO_TARGET_DIR/debug/deps/life_cycle-abcd"
artifact debug/deps/life_cycle-abce tests/lifecycle.rs
"$subject" capture "$fixture_root/after.json"
"$subject" compare "$fixture_root/before.json" "$fixture_root/after.json" >"$fixture_root/comparison"
awk -F '\t' '$1 == "TOTAL" { ok = ($2 == 6 && $3 == 42 && $4 == 6 && $5 == 52 && $6 == 3 && $7 == 2 && $8 == 1 && $9 == 1 && $10 == 21 && $11 == 14 && $12 == 7) } END { exit !ok }' "$fixture_root/comparison" || fail change-counts
if grep -F "$fixture_root" "$fixture_root/comparison"; then fail private-comparison-path; fi

CARGO_TARGET_DIR="$fixture_root/missing" "$subject" capture "$fixture_root/missing.json"
jq -e '.files == []' "$fixture_root/missing.json" >/dev/null || fail missing-target
"$subject" compare "$fixture_root/missing.json" "$fixture_root/missing.json" >"$fixture_root/empty-comparison"
grep -F $'TOTAL\t0\t0\t0\t0\t0\t0\t0\t0' "$fixture_root/empty-comparison" >/dev/null || fail empty-comparison

# The pilot override is independent of the ordinary Cargo target directory.
pilot_override="$fixture_root/override-pilot"
CARGO_TARGET_DIR="$pilot_override" artifact aarch64-apple-darwin/release/tool "$fixture_root/workspace/src/main.rs"
CARGO_TARGET_DIR="$pilot_override" artifact aarch64-apple-darwin/release/deps/tool-abcd src/main.rs
MAVERICK_PILOT_BUILD_DIR="$pilot_override" "$subject" capture "$fixture_root/pilot-override.json"
jq -e '.files | length == 8 and ([.[] | select(.root == "target-1")] | length == 2)' "$fixture_root/pilot-override.json" >/dev/null || fail pilot-override
MAVERICK_PILOT_BUILD_DIR="$CARGO_TARGET_DIR" "$subject" capture "$fixture_root/pilot-shared.json"
jq -e '.files | length == 6 and all(.[]; .root == "target-0")' "$fixture_root/pilot-shared.json" >/dev/null || fail shared-pilot-deduplication

# Copy only the subject so its default pilot directory stays inside this fixture.
nested_repo="$fixture_root/nested-repo"
mkdir -p "$nested_repo/scripts"
cp "$subject" "$nested_repo/scripts/inspect-project-cache.sh"
nested_target="$nested_repo/target"
mkdir -p "$nested_target/debug/deps"
CARGO_TARGET_DIR="$nested_target" artifact debug/tool "$fixture_root/workspace/src/main.rs"
CARGO_TARGET_DIR="$nested_target/pilot-artifact" artifact release/tool "$fixture_root/workspace/src/main.rs"
CARGO_TARGET_DIR="$nested_target/pilot-artifact" artifact release/deps/tool-abcd src/main.rs
CARGO_TARGET_DIR="$nested_target/pilot-artifact" artifact aarch64-apple-darwin/release/tool "$fixture_root/workspace/src/main.rs"
CARGO_TARGET_DIR="$nested_target/pilot-artifact" artifact aarch64-apple-darwin/release/deps/tool-abcd src/main.rs
mkdir -p "$nested_target/pilot-artifact/release/tool.dSYM/Contents/Resources/DWARF"
printf 'symbols' >"$nested_target/pilot-artifact/release/tool.dSYM/Contents/Resources/DWARF/tool"
(
  unset MAVERICK_PILOT_BUILD_DIR
  CARGO_TARGET_DIR="$nested_target" "$nested_repo/scripts/inspect-project-cache.sh" capture "$fixture_root/pilot-default.json"
)
jq -e '.files | length == 6 and ([.[] | select(.path | contains("aarch64-apple-darwin/release"))] | length == 2) and ([.[] | select(.kind == "dsym")] | length == 1)' "$fixture_root/pilot-default.json" >/dev/null || fail nested-pilot-deduplication
if grep -F "$fixture_root" "$fixture_root/pilot-default.json"; then fail private-pilot-path; fi

# Cargo 1.100 stores each compilation unit under build/<package>/<hash>/out.
new_target="$fixture_root/cargo-1.100-target"
CARGO_TARGET_DIR="$new_target" artifact debug/tool "$fixture_root/workspace/src/main.rs"
CARGO_TARGET_DIR="$new_target" artifact debug/build/first/aabb/out/tool src/main.rs
CARGO_TARGET_DIR="$new_target" artifact debug/build/first/abcd/out/life_cycle-abcd tests/lifecycle.rs
CARGO_TARGET_DIR="$new_target" artifact debug/build/first/eeff/out/speed-eeff benches/speed.rs
CARGO_TARGET_DIR="$new_target" artifact aarch64-apple-darwin/release/build/fixture/abcd/out/proxy-abcd tests/proxy.rs
CARGO_TARGET_DIR="$new_target" artifact debug/build/first/ffff/out/life_cycle-ffff /registry/other/tests/lifecycle.rs
CARGO_TARGET_DIR="$new_target" artifact debug/build/third/abcd/out/life_cycle-abcd tests/lifecycle.rs
CARGO_TARGET_DIR="$new_target" artifact debug/build/first/abcd/out/life_cycle-build tests/lifecycle.rs
CARGO_TARGET_DIR="$new_target" artifact debug/build/first/1234/out/first src/lib.rs
CARGO_TARGET_DIR="$new_target" artifact debug/build/first/5678/out/build-script-build src/build.rs
mkdir -p "$new_target/debug/build/first/abcd/out/life_cycle-abcd.dSYM/Contents/Resources/DWARF"
printf 'symbols' >"$new_target/debug/build/first/abcd/out/life_cycle-abcd.dSYM/Contents/Resources/DWARF/life_cycle"
find "$new_target" -type f -exec cksum {} \; | LC_ALL=C sort >"$fixture_root/new-checksums-before"
CARGO_TARGET_DIR="$new_target" "$subject" capture "$fixture_root/new-layout.json"
find "$new_target" -type f -exec cksum {} \; | LC_ALL=C sort >"$fixture_root/new-checksums-after"
cmp "$fixture_root/new-checksums-before" "$fixture_root/new-checksums-after" || fail new-target-was-modified
jq -e '.files | length == 6 and all(.[]; .root == "target-0") and ([.[] | select(.kind == "dsym")] | length == 1)' "$fixture_root/new-layout.json" >/dev/null || fail cargo-1.100-layout
if grep -F "$fixture_root" "$fixture_root/new-layout.json"; then fail private-new-layout-path; fi

# A release-only bump should reuse the dependency archive. Cargo must
# still see changes to versions from external sources, features and flags.
(
  unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE
  mkdir -p "$fixture_root/key/scripts" "$fixture_root/key/crates/demo"
  cd "$fixture_root/key"
  git init -q
  cp "$subject" scripts/
  printf '%s\n' '[features]' 'demo = []' > crates/demo/Cargo.toml
  write_inputs() {
    printf '%s\n' '[workspace.package]' "version = \"$1\"" > Cargo.toml
    cat > Cargo.lock <<LOCK
[[package]]
name = "maverick-core"
version = "$1"
dependencies = ["maverick-external"]

[[package]]
name = "maverick-external"
version = "$2"
source = "registry+test-fixture"
LOCK
    printf '%s\n' "build $3" "binary_dir=\"\$build_dir/release\"" "package guide $1" > scripts/build-pilot.sh
  }
  key() { ./scripts/inspect-project-cache.sh key; }
  write_inputs 1.0.0 1.0.0 default
  git add Cargo.toml Cargo.lock crates/demo/Cargo.toml
  initial="$(key)"
  [[ "$initial" =~ ^[0-9a-f]{64}$ ]] || fail cache-key-format
  write_inputs 1.0.1 1.0.0 default
  changed="$(key)"
  [[ "$changed" == "$initial" ]] || fail cache-release-only
  write_inputs 1.0.0 1.0.1 default
  changed="$(key)"
  [[ "$changed" != "$initial" ]] || fail cache-dependency
  write_inputs 1.0.0 1.0.0 changed
  changed="$(key)"
  [[ "$changed" != "$initial" ]] || fail cache-compiler-flags
  write_inputs 1.0.0 1.0.0 default
  echo 'extra = []' >> crates/demo/Cargo.toml
  changed="$(key)"
  [[ "$changed" != "$initial" ]] || fail cache-features
)

echo 'project-cache inspection focused tests OK'
