#!/usr/bin/env bash
# Build each independent consumer once. Run every case with the real CLI.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
app=examples/connector-client
driver="${MAVERICK_CONSUMER_DRIVER:-}"
output="${CARGO_TARGET_DIR:-$root/target}"
mkdir -p "$output"
output="$(cd "$output" && pwd)"
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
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
  # Single-threaded libtest puts the test name on the first output line.
  local prefix='^(test consumer::external_client [.][.][.] )?independent consumer'
  local observed
  observed="$(grep -Ec "$prefix $MAVERICK_CONSUMER_BUILD [a-z0-9]+ [a-z_]+ OK$" "$log")" || return 1
  [[ "$observed" == "$expected" ]] || {
    echo "Incomplete SDK coverage for $MAVERICK_CONSUMER_BUILD against $label" >&2
    return 1
  }
}
for variant in minimal browser h3; do
  flags=(--manifest-path "$app/Cargo.toml" --locked --target-dir "$output" --no-default-features)
  if [[ "$variant" != minimal ]]; then flags+=(--features "$variant"); fi
  cargo build "${flags[@]}"
  export MAVERICK_CONSUMER_BIN="$output/debug/connector-client"
  export MAVERICK_CONSUMER_BUILD="$variant"
  expected=1
  if [[ "$variant" == h3 ]]; then expected=4; fi
  run_consumer candidate
  if [[ -n "${MAVERICK_BASELINE_CLI:-}" ]]; then
    MAVERICK_CANDIDATE_CLI="$MAVERICK_BASELINE_CLI" run_consumer published
  fi
done
