#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

# These suites use separate processes, private fixtures and ephemeral ports.
# Let their real transport deadlines run concurrently on the same native host.
run_loopback_suite() {
  local package="$1" suite="$2" started=$SECONDS
  cargo test --locked -p "$package" --features experimental-h3 --test "$suite" || return $?
  printf 'H3 suite %s: %ss\n' "$suite" "$((SECONDS - started))"
}

check_loopback() {
  local started=$SECONDS sdk_pid suite_status=0
  run_loopback_suite maverick-sdk connector &
  sdk_pid=$!
  run_loopback_suite maverick-cli h3_product || suite_status=$?
  wait "$sdk_pid" || suite_status=$?
  [[ "$suite_status" -eq 0 ]] || exit "$suite_status"
  printf 'H3 loopback suites together: %ss\n' "$((SECONDS - started))"
}

check_sdk() {
  local carrier policy
  for carrier in h3 auto; do
    for policy in allow_reliable native_required; do
      printf '==> SDK example %s %s\n' "$carrier" "$policy"
      cargo run --locked --quiet -p maverick-sdk --features experimental-h3 \
        --example connector_loopback -- "$carrier" "$policy"
    done
  done
  cargo clippy --locked -p maverick-sdk --features experimental-h3 --all-targets -- -D warnings
}

check_transport() {
  cargo test --locked -p maverick-tests --features experimental-h3 --test end_to_end \
    public_transport_apis_reject_incompatible_protection_before_connecting
  cargo test --locked -p maverick-tests --features experimental-h3 --test tcp_relay \
    open_tcp_initial_data_on_h3
  cargo test --locked -p maverick-tests --features experimental-h3 --test quic_initial_layout
  cargo clippy --locked -p maverick-tests --features experimental-h3 --test quic_initial_layout -- -D warnings
  cargo test --locked -p maverick-client -p maverick-server --features experimental-h3 --lib
  cargo test --locked -p maverick-core --no-default-features --lib quiche_h3
  cargo test --locked -p maverick-core --features experimental-h3,browser-tls --lib -- automatic_h3 h3_channel::
  cargo test --locked -p maverick-quiche --lib
}

check_cli() {
  cargo test --locked -p maverick-cli --features experimental-h3 --bin maverick quiche_h3
  cargo test --locked -p maverick-cli --features experimental-h3 --test user_smoke --test config_handoff
  cargo test --locked -p maverick-cli -p maverick-sdk \
    --features maverick-cli/experimental-h3 --test server_startup --test gui_readiness
  cargo clippy --locked -p maverick-cli -p maverick-client -p maverick-server \
    --features experimental-h3 --all-targets -- -D warnings
  local product_graph
  product_graph="$(cargo tree --locked -p maverick-cli --features experimental-h3 --edges normal,build --prefix none)"
  [[ "$(grep -Ecx 'boring-sys v5\.6\.1' <<<"$product_graph")" -eq 1 ]] || exit 1
  [[ "$(grep -Ecx 'quiche v0\.30\.1' <<<"$product_graph")" -eq 1 ]] || exit 1
}

check_upstream() {
  local manifest=crates/maverick-tests/fixtures/quiche-tls-auth/Cargo.toml
  cargo fmt --manifest-path "$manifest" -- --check
  cargo clippy --locked --manifest-path "$manifest" --features proxy --all-targets -- -D warnings
  cargo test --locked --manifest-path "$manifest" --features proxy
  cargo test --locked --release --manifest-path "$manifest" --features proxy \
    --test upstream_behavior --test proxy_logging logging
  cargo run --locked --manifest-path "$manifest" --features proxy --bin h3-proxy-smoke
  cargo tree --locked --manifest-path "$manifest" --features proxy --edges normal,build -i boring-sys
  cargo metadata --locked --manifest-path "$manifest" --features proxy \
    --format-version 1 | jq -e '
      [.resolve.nodes[] as $node | .packages[] | select(.id == $node.id) |
        {name, version, features: $node.features}] as $graph |
      ([$graph[] | select(.name == "log")] | length == 1) and
      ($graph[] | select(.name == "log") |
        .version == "0.4.35" and
        (.features | index("max_level_debug")) != null and
        ([.features[] | select(startswith("release_max_level_"))] | length == 0)) and
      ([$graph[] | select(.name == "quiche")] | length == 1) and
      ($graph[] | select(.name == "quiche") |
        .version == "0.30.1" and (.features | index("qlog")) == null)
    ' >/dev/null
}

usage() {
  echo "usage: $0 [loopback|sdk|transport|cli|upstream]" >&2
  exit 2
}

# Keep all five groups locally. CI runs upstream on each auxiliary host.
# A named check identifies the last group even if logs are lost.
case $# in
  0) set -- loopback sdk transport cli upstream ;;
  1) ;;
  *) usage ;;
esac
for group in "$@"; do
  before=$SECONDS
  case "$group" in
    loopback) check_loopback ;;
    sdk) check_sdk ;;
    transport) check_transport ;;
    cli) check_cli ;;
    upstream) check_upstream ;;
    *) usage ;;
  esac
  printf 'H3 %s completed in %ss\n' "$group" "$((SECONDS - before))"
done
