#!/usr/bin/env bash
# Build each independent consumer once. Run every case with the real CLI.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
app=examples/connector-client
driver="${MAVERICK_CONSUMER_DRIVER:-}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
log="$work/consumer.log"
default_output="$root/target"
if [[ $# -gt 0 ]]; then
  [[ $# -eq 2 && ( "$1" == --snapshot || "$1" == --upgrade-from ) ]] || {
    echo "usage: $0 [--snapshot TAG_OR_COMMIT | --upgrade-from TAG_OR_COMMIT]" >&2
    exit 1
  }
  # Keep snapshot-specific binaries out of the product dependency cache.
  default_output="$work/build"
  revision="$(git rev-parse --verify --end-of-options "$2^{commit}")"
  # Both checks run outside the source, with an independent lock and
  # the same SDK path relative to the temporary application.
  if [[ "$1" == --upgrade-from ]]; then
    echo "Testing consumer source $revision with the current SDK, manifest and lock"
    mkdir -p "$work/application/src"
    git archive "$revision:$app/src" | tar -xf - -C "$work/application/src"
    cp "$app/Cargo.toml" "$app/Cargo.lock" "$work/application/"
    ln -s "$root" "$work/source"
  else
    echo "Testing SDK source snapshot $revision"
    mkdir "$work/source"
    git archive "$revision" | tar -xf - -C "$work/source"
    mv "$work/source/$app" "$work/application"
  fi
  app="$work/application"
  sed 's|path = "../../crates/maverick-sdk"|path = "../source/crates/maverick-sdk"|' \
    "$app/Cargo.toml" >"$work/app.toml"
  grep -Fq 'path = "../source/crates/maverick-sdk"' "$work/app.toml"
  mv "$work/app.toml" "$app/Cargo.toml"
fi
# Enforce the independent workspace and SDK boundary in native CI too.
cargo metadata --manifest-path "$app/Cargo.toml" --locked --no-deps --format-version 1 |
  jq -e '.packages | length == 1 and .[0].name == "connector-client" and
    ([.[0].dependencies[].name | select(startswith("maverick-"))] == ["maverick-sdk"])' >/dev/null || {
  echo "Expected an independent consumer with only maverick-sdk as a direct Maverick dependency" >&2
  exit 1
}
output="${CARGO_TARGET_DIR:-$default_output}"
mkdir -p "$output"
output="$(cd "$output" && pwd)"
cargo fmt --manifest-path "$app/Cargo.toml" -- --check
run_consumer() {
  local label="$1"
  local args=(consumer::external_client --ignored --exact --nocapture)
  printf 'Client SDK %s against %s\n' "$MAVERICK_CONSUMER_BUILD" "$label"
  if [[ -n "$driver" ]]; then
    "$driver" "${args[@]}"
  else
    cargo test --locked -p maverick-cli --features experimental-h3 --test h3_product -- "${args[@]}"
  fi | tee "$log"
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$log"
  # Require each pair exactly once for this build and this server. Single-
  # threaded libtest puts the test name on the first line of test output.
  if ! awk -v variant="$MAVERICK_CONSUMER_BUILD" '
    BEGIN {
      if (variant == "h3") {
        need["h3 native_required"] = 1
        need["auto allow_reliable"] = 1
        need["auto native_required"] = 1
        need["fallback allow_reliable"] = 1
      } else {
        need["h2 allow_reliable"] = 1
      }
    }
    { sub(/^test consumer::external_client [.][.][.] /, "") }
    $1 == "independent" && $2 == "consumer" {
      pair = $4 " " $5
      if (NF != 6 || $3 != variant || $6 != "OK" || !(pair in need)) bad = 1
      delete need[pair]
    }
    END {
      for (pair in need) exit 1
      if (bad) exit 1
    }
  ' "$log"; then
    echo "Incomplete SDK coverage for $MAVERICK_CONSUMER_BUILD against $label" >&2
    return 1
  fi
}
for variant in minimal browser h3; do
  flags=(--manifest-path "$app/Cargo.toml" --locked --target-dir "$output" --no-default-features)
  if [[ "$variant" != minimal ]]; then flags+=(--features "$variant"); fi
  # Local failure classification is shared by the three builds.
  if [[ "$variant" == minimal ]]; then
    cargo test "${flags[@]}"
  fi
  cargo build "${flags[@]}"
  export MAVERICK_CONSUMER_BIN="$output/debug/connector-client"
  export MAVERICK_CONSUMER_BUILD="$variant"
  run_consumer candidate
  if [[ -n "${MAVERICK_BASELINE_CLI:-}" ]]; then
    MAVERICK_CANDIDATE_CLI="$MAVERICK_BASELINE_CLI" run_consumer published
  fi
done
