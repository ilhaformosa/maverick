#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dist_dir="${MAVERICK_PILOT_DIST_DIR:-$repo_root/dist}"
if [[ "$dist_dir" != /* ]]; then
  echo "MAVERICK_PILOT_DIST_DIR must be absolute" >&2
  exit 1
fi
output_dir="$dist_dir/maverick-pilot"
cargo_bin="${CARGO_BIN:-}"
rustc_bin="${RUSTC_BIN:-}"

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

if [[ -z "$rustc_bin" ]]; then
  if command -v rustc >/dev/null 2>&1; then
    rustc_bin="$(command -v rustc)"
  elif [[ -x "${HOME}/.cargo/bin/rustc" ]]; then
    rustc_bin="${HOME}/.cargo/bin/rustc"
  else
    echo "rustc was not found" >&2
    exit 1
  fi
fi

require_clean_checkout() {
  local source_status
  if ! source_status="$(git status --porcelain=v1 --untracked-files=normal 2>/dev/null)"; then
    echo "unable to verify clean source checkout" >&2
    exit 1
  fi
  if [[ -n "$source_status" ]]; then
    echo "refusing to build a pilot artifact from a dirty checkout" >&2
    exit 1
  fi
}

require_unchanged_source() {
  local current_revision
  if ! current_revision="$(git rev-parse HEAD 2>/dev/null)"; then
    echo "unable to verify source revision" >&2
    exit 1
  fi
  if [[ "$current_revision" != "$source_revision" ]]; then
    echo "refusing to package a changed source revision" >&2
    exit 1
  fi
  require_clean_checkout
}

version="$(awk -F'"' '/^version =/ {print $2; exit}' "$repo_root/Cargo.toml")"
target="${MAVERICK_PILOT_TARGET:-$("$rustc_bin" -vV | awk '/^host:/ {print $2}')}"
if [[ ! "$target" =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ || "$target" == *..* ]]; then
  echo "invalid pilot target name" >&2
  exit 1
fi
archive_name="maverick-${version}-pilot-${target}.tar.gz"
archive_path="$dist_dir/$archive_name"
build_dir="${MAVERICK_PILOT_BUILD_DIR:-$repo_root/target/pilot-artifact}"

if [[ -e "$output_dir" || -e "$archive_path" || -e "$archive_path.sha256" ]]; then
  echo "refusing to overwrite an existing pilot artifact" >&2
  exit 1
fi

cd "$repo_root"

if ! source_revision="$(git rev-parse HEAD 2>/dev/null)"; then
  echo "unable to determine source revision" >&2
  exit 1
fi
require_clean_checkout

# Use the same pair of path mappings in the native candidate and synthetic
# rehearsal. Cargo keys dependency builds on these flags, including CFLAGS.
source_roots=("$repo_root")
if [[ -n "${MAVERICK_PILOT_COMPANION_SOURCE:-}" ]]; then
  if [[ "$repo_root" < "$MAVERICK_PILOT_COMPANION_SOURCE" ]]; then
    source_roots+=("$MAVERICK_PILOT_COMPANION_SOURCE")
  else
    source_roots=("$MAVERICK_PILOT_COMPANION_SOURCE" "$repo_root")
  fi
fi
encoded_rustflags="${CARGO_ENCODED_RUSTFLAGS:-}"
c_prefix_map=""
for source in "${source_roots[@]}"; do
  encoded_rustflags+="${encoded_rustflags:+$'\x1f'}--remap-path-prefix=$source=<workspace>"
  c_prefix_map+="${c_prefix_map:+ }-ffile-prefix-map=$source=maverick-src"
done
encoded_rustflags+=$'\x1f'"--remap-path-prefix=${HOME}=<home>"
c_prefix_map+=" -ffile-prefix-map=${HOME}=build-home"

build_args=(build --locked --release -p maverick-cli --no-default-features --features experimental-h3)
if [[ -n "${MAVERICK_PILOT_TARGET:-}" ]]; then
  build_args+=(--target "$target")
fi
build_args+=(--target-dir "$build_dir")

cflags="${CFLAGS:-}"
cxxflags="${CXXFLAGS:-}"
[[ -z "$cflags" ]] || cflags+=" "
[[ -z "$cxxflags" ]] || cxxflags+=" "
cflags+="$c_prefix_map"
cxxflags+="$c_prefix_map"

CARGO_ENCODED_RUSTFLAGS="$encoded_rustflags" \
  CFLAGS="$cflags" \
  CXXFLAGS="$cxxflags" \
  "$cargo_bin" "${build_args[@]}"

binary_dir="$build_dir/release"
if [[ -n "${MAVERICK_PILOT_TARGET:-}" ]]; then
  binary_dir="$build_dir/$target/release"
fi

mkdir -p "$output_dir"
install -m 0755 "$binary_dir/maverick" "$output_dir/maverick"
install -m 0644 LICENSE "$output_dir/LICENSE"
(
  cd "$output_dir"
  ./maverick version >VERSION.txt
)

strings "$output_dir/maverick" >"$output_dir/.binary-strings"
if grep -E '/U[s]ers/|/home/[^/]+/' "$output_dir/.binary-strings" >/dev/null; then
  find "$output_dir" -maxdepth 1 -type f -name '.binary-strings' -delete
  find "$output_dir" -depth -delete
  echo "pilot binary contains a local build path; do not share it" >&2
  exit 1
fi
find "$output_dir" -maxdepth 1 -type f -name '.binary-strings' -delete

cat >"$output_dir/START_HERE.txt" <<'GUIDE'
Maverick owner pilot

Fast client start

Use this path only when a separately authorized pilot has already provided a
private client.generated.yaml beside the maverick binary. The public archive
never contains that file.

Open a terminal in this folder. Paste the whole block once; each step runs only
if the preceding step succeeded:

chmod 700 . &&
chmod 600 client.generated.yaml &&
(
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 -c SHA256SUMS
  else
    sha256sum -c SHA256SUMS
  fi
) &&
./maverick version &&
./maverick user-smoke &&
./maverick client -c ./client.generated.yaml

The final command keeps running. Stop it with Control-C.

Generate new local example configs

If no private client config was provided, generate fresh client and server
examples locally:

./maverick gen-config

The generated files are owner-only. Replace every example hostname and
certificate path before use, then validate both:

./maverick check-config --kind server -c server.generated.yaml
./maverick check-config --kind client -c client.generated.yaml

This full candidate includes H2 and H3. New direct configs select a dual H2/H3
server and an automatic client. UDP defaults to allow_reliable: prefer native
H3, and permit H2 only after eligible setup failures, before sending data.

For a fixed carrier, generate with --h2 or --quiche-h3 instead. To require native
UDP without reliable compatibility, add --udp-policy native_required to the
automatic or fixed H3 generator. Existing files are never overwritten and their
omitted settings keep their original behavior.

For a TLS-terminating intermediary, use --relay with --origin-name and
--origin-cert (and --origin-ca for private roots). This generates protected H2;
terminating-relay H3 is unsupported. No failed identity/authentication check
permits fallback. Existing sessions never migrate and packets are not replayed.

The source revision in SOURCE.txt identifies matching docs/INTEGRATION.md,
docs/DEPLOYMENT.md and deploy/maverick.service in the source repository. Native
H3 payloads are at most 1200 bytes; reliable H2 payloads are at most 65507 bytes.
SOCKS encapsulation and actual network path limits can lower usable sizes.

Real-network use still requires a separate owner decision about the environment
and any provider TLS termination. This candidate has local/CI validation only.

Point only the chosen application at Maverick's loopback SOCKS5 listener. Do
not change system proxy, DNS, routes, firewall, or VPN settings.

This artifact is experimental prerelease software, provided without warranty. It is
not production-ready, anonymous, censorship-resistant, or browser-identical.
GUIDE

if [[ "$version" == "1.2.0" ]]; then
  install -m 0644 crates/maverick-tests/fixtures/release/START_HERE.1.2.0.txt "$output_dir/START_HERE.txt"
elif [[ "$version" == 1.2.[12] ]]; then
  install -m 0644 crates/maverick-tests/fixtures/release/START_HERE.1.2.1.txt "$output_dir/START_HERE.txt"
elif [[ "$version" == 1.2.3 ]]; then
  install -m 0644 crates/maverick-tests/fixtures/release/START_HERE.1.2.3.txt "$output_dir/START_HERE.txt"
elif [[ "$version" == 1.2.4 ]]; then
  install -m 0644 crates/maverick-tests/fixtures/release/START_HERE.1.2.4.txt "$output_dir/START_HERE.txt"
elif [[ "$version" == 1.2.[5678] ]]; then
  install -m 0644 crates/maverick-tests/fixtures/release/START_HERE.1.2.5.txt "$output_dir/START_HERE.txt"
elif [[ "$version" == 1.3.0 ]]; then
  install -m 0644 crates/maverick-tests/fixtures/release/START_HERE.1.3.0.txt "$output_dir/START_HERE.txt"
elif [[ "$version" == 1.3.1 ]]; then
  install -m 0644 crates/maverick-tests/fixtures/release/START_HERE.1.3.1.txt "$output_dir/START_HERE.txt"
elif [[ "$version" == 1.3.2 ]]; then
  install -m 0644 crates/maverick-tests/fixtures/release/START_HERE.1.3.2.txt "$output_dir/START_HERE.txt"
elif [[ "$version" == 1.3.3 ]]; then
  install -m 0644 crates/maverick-tests/fixtures/release/START_HERE.1.3.3.txt "$output_dir/START_HERE.txt"
elif [[ "$version" == 1.4.0 || "$version" == 1.5.0 || "$version" == 1.6.[012] || "$version" == 1.7.0 || "$version" == 1.8.0 || "$version" == 1.9.0 ]]; then
  install -m 0644 "crates/maverick-tests/fixtures/release/START_HERE.$version.txt" "$output_dir/START_HERE.txt"
elif [[ "$version" == 1.10.0 ]]; then
  install -m 0644 docs/STABLE_START_HERE.txt "$output_dir/START_HERE.txt"
elif [[ "$version" == 1.4.0-beta.1 ]]; then
  install -m 0644 docs/releases/v1.4.0-beta.1-START_HERE.txt "$output_dir/START_HERE.txt"
fi

require_unchanged_source

{
  echo "repository: https://github.com/ilhaformosa/maverick"
  echo "git_revision: $source_revision"
  echo "source_state: clean"
  echo "version: $version"
  echo "target: $target"
} >"$output_dir/SOURCE.txt"

(
  cd "$output_dir"
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 LICENSE SOURCE.txt START_HERE.txt VERSION.txt maverick >SHA256SUMS
  else
    sha256sum LICENSE SOURCE.txt START_HERE.txt VERSION.txt maverick >SHA256SUMS
  fi
)

chmod 0755 "$output_dir" "$output_dir/maverick"
chmod 0644 \
  "$output_dir/LICENSE" \
  "$output_dir/SHA256SUMS" \
  "$output_dir/SOURCE.txt" \
  "$output_dir/START_HERE.txt" \
  "$output_dir/VERSION.txt"

tar_version="$(tar --version 2>/dev/null)"
if grep -qi 'bsdtar' <<<"$tar_version"; then
  COPYFILE_DISABLE=1 tar \
    --format ustar \
    --uid 0 \
    --gid 0 \
    --numeric-owner \
    --no-acls \
    --no-fflags \
    --no-xattrs \
    -czf "$archive_path" \
    -C "$dist_dir" \
    "$(basename "$output_dir")"
elif grep -qi 'GNU tar' <<<"$tar_version"; then
  tar \
    --format=ustar \
    --owner=0 \
    --group=0 \
    --numeric-owner \
    -czf "$archive_path" \
    -C "$dist_dir" \
    "$(basename "$output_dir")"
else
  echo "unsupported tar implementation; expected bsdtar or GNU tar" >&2
  exit 1
fi

(
  cd "$dist_dir"
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$archive_name" >"$archive_name.sha256"
  else
    sha256sum "$archive_name" >"$archive_name.sha256"
  fi
)
chmod 0644 "$archive_path.sha256"

echo "created pilot archive: $archive_name"
