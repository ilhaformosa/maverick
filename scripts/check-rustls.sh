#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

cargo check --locked \
  -p maverick-cli -p maverick-sdk -p maverick-tests \
  --all-targets --no-default-features
# Run the core examples without inheriting the browser backend from other crates.
cargo test --locked -p maverick-core --no-default-features --lib
retirement_tests="$(cargo test --locked -p maverick-tests --no-default-features \
  --test tcp_relay -- --list)"
grep -Fqx 'server_rejects_retired_v1_h3_config_with_fixed_error: test' \
  <<<"${retirement_tests}"
grep -Fqx 'bad_auth_reverse_proxy_fallback_preserves_path_query_and_available_body: test' \
  <<<"${retirement_tests}"
grep -Fqx 'auth_v2_private_client_rejects_rustls_fingerprint: test' \
  <<<"${retirement_tests}"
cargo test --locked -p maverick-tests --no-default-features \
  --test tcp_relay
# The two origin rotation drills have independent ten-second deadlines.
# Both expired in the same Linux job. Keep the deadlines and run these
# fixtures one at a time. Each drill still runs its full transport stack.
cargo test --locked -p maverick-tests --no-default-features --test end_to_end -- --test-threads=1
cargo test --locked -p maverick-tests --no-default-features --test tls_record_fragmentation
cargo test --locked -p maverick-sdk --no-default-features --test connector
cargo run --locked --quiet -p maverick-sdk --no-default-features --example connector_loopback -- h2
cargo test --locked -p maverick-cli --no-default-features --test config_handoff
cargo test --locked -p maverick-cli -p maverick-sdk --no-default-features --test server_startup
# The SDK retry test releases the selected SOCKS and DNS ports before
# startup. Keep the other local clients from taking them in that gap.
cargo test --locked -p maverick-cli -p maverick-sdk \
  --no-default-features --test gui_readiness -- --test-threads=1
cargo test --locked -p maverick-client --no-default-features tunnel::relay_tests
cargo test --locked -p maverick-client --no-default-features udp::tests
cargo test --locked -p maverick-client --no-default-features --lib bind_failure_
