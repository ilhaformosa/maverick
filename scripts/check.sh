#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
if [[ -n "${CARGO_BIN:-}" ]]; then
  cargo_directory="$(dirname "$CARGO_BIN")"
  export PATH="$cargo_directory:$PATH"
elif ! command -v cargo >/dev/null 2>&1 && [[ -x "$HOME/.cargo/bin/cargo" ]]; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi

# Bound the entire command once, including nested checks and process cleanup.
# The load script reserves its own five-minute tail.
if [[ -n "${MAVERICK_VALIDATION_DEADLINE+x}" && "${1:-all}" != load ]]; then
  source scripts/validation-budget.sh
  remaining=$(validation_seconds_left 3570 30)
  printf 'Validation budget %ss before cleanup\n' "$remaining"
  exec timeout -k 15 "$remaining" env -u MAVERICK_VALIDATION_DEADLINE ./scripts/check.sh "$@"
fi

# Catch product errors before starting the longer delivery fixtures.
# Join both remaining paths before the isolated backend fingerprints
# the working tree and build directory.
run_groups() {
  local step started result
  for step in "$@"; do
    echo "==> $step"
    started=$SECONDS
    result=0
    if [[ "$step" == product ]]; then
      ./scripts/local-harness.sh --ci-product || result=$?
    else
      ./scripts/check.sh "$step" || result=$?
    fi
    printf '==> %s exit=%d elapsed=%ds\n' "$step" "$result" "$((SECONDS - started))"
    if (( result != 0 )); then return "$result"; fi
  done
}

check_all() {
  local delivery_pid product=0 delivery=0
  run_groups product || return $?
  ./scripts/local-harness.sh --ci-delivery &
  delivery_pid=$!
  run_groups rustls h3 || product=$?
  wait "$delivery_pid" || delivery=$?
  printf '==> Joined product and delivery checks after %ds (exit %d and %d)\n' "$SECONDS" "$product" "$delivery"
  if (( product != 0 )); then return "$product"; fi
  if (( delivery != 0 )); then return "$delivery"; fi
  local remaining=(quiche-candidate)
  if [[ "$(uname -sm)" == "Darwin arm64" ]]; then remaining+=(macos); fi
  run_groups "${remaining[@]}"
}

case "${1:-all}" in
  quick)
    echo "==> development feedback only (full checks remain separate)"
    cargo fmt --all -- --check
    cargo test --locked -p maverick-cli --features experimental-h3 \
      --bin maverick --test user_smoke --test config_handoff
    cargo test --locked -p maverick-cli --features experimental-h3 \
      --test h3_product -- generated_config:: client_report:: \
      soak::load_budget_caps_the_entire_run_before_startup soak::reads_cpu_time \
      soak::fixed_reference_preserves_original_deadlines_and_rate \
      bulk::efficiency::request_plans_are_ordered_and_fit_the_window
    cargo run --quiet --locked -p maverick-sdk --features experimental-h3 \
      --example connector_loopback -- auto allow_reliable
    printf 'quick development checks OK in %ss\n' "$SECONDS"
    ;;
  macos) exec ./script/test_macos.sh ;;
  load) exec bash ./scripts/check-local-load.sh ;;
  product) exec ./scripts/local-harness.sh ;;
  rustls) exec ./scripts/check-rustls.sh ;;
  h3) shift; exec ./scripts/check-h3.sh "$@" ;;
  quiche-candidate) exec ./scripts/check-quiche-candidate.sh ;;
  all) check_all ;;
  *)
    echo "usage: $0 [quick|all|product|rustls|h3|quiche-candidate|macos|load]" >&2
    exit 2
    ;;
esac
