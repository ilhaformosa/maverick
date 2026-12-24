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
  all)
    checks=(product rustls h3 quiche-candidate)
    if [[ "$(uname -sm)" == "Darwin arm64" ]]; then checks+=(macos); fi
    for check in "${checks[@]}"; do
      echo "==> $check"
      started=$SECONDS
      result=0
      ./scripts/check.sh "$check" || result=$?
      printf '==> %s exit=%d elapsed=%ds\n' "$check" "$result" "$((SECONDS - started))"
      if [[ "$result" -ne 0 ]]; then exit "$result"; fi
    done
    exit 0
    ;;
  *)
    echo "usage: $0 [quick|all|product|rustls|h3|quiche-candidate|macos|load]" >&2
    exit 2
    ;;
esac
