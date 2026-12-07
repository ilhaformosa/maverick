#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

cargo_bin="${CARGO_BIN:-}"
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

require_cargo_subcommand() {
  local name="$1"
  if ! "$cargo_bin" "$name" --help >/dev/null 2>&1; then
    echo "missing cargo-$name; install it before release security inventory" >&2
    exit 1
  fi
}

require_cargo_subcommand audit
require_cargo_subcommand deny

# Refresh once. All subsequent cargo-audit passes use that database snapshot.
echo "==> dependency advisories: cargo audit"
"$cargo_bin" audit

echo "==> dependency policy: cargo deny check advisories bans licenses sources"
"$cargo_bin" deny check advisories bans licenses sources

echo "==> H3 TLS integration fixture dependencies"
fixture="crates/maverick-tests/fixtures/quiche-tls-auth"
"$cargo_bin" audit --no-fetch --file "$fixture/Cargo.lock"
"$cargo_bin" deny --manifest-path "$fixture/Cargo.toml" \
  check advisories bans licenses sources

# This fixture's path dependency is assembled by its isolated test job.
# Advisory checks can read its committed lock without building that source.
echo "==> isolated QUIC fixture dependency advisories"
"$cargo_bin" audit --no-fetch --file crates/maverick-tests/fixtures/quiche-p1-candidate/Cargo.lock

echo "==> fuzz harness dependencies"
"$cargo_bin" audit --no-fetch --file fuzz/Cargo.lock
"$cargo_bin" deny --manifest-path fuzz/Cargo.toml \
  check advisories bans licenses sources

echo "==> first-party unsafe-code inventory"
unsafe_pattern='(^|[^[:alnum:]_])unsafe[[:space:]]*(\{|fn|impl|trait|extern)'
unsafe_pattern+='|#\[[[:space:]]*(allow|warn|deny)[[:space:]]*\([[:space:]]*unsafe_code[[:space:]]*\)'
unsafe_status=0
rg -n "$unsafe_pattern" crates fuzz conformance scripts -g '*.rs' \
  -g '!crates/maverick-tests/src/bin/maverick-tun-phase2/linux_tun.rs' || unsafe_status=$?
case "$unsafe_status" in
  0)
    echo "first-party unsafe Rust construct found; triage before release" >&2
    exit 1
    ;;
  1) ;;
  *)
    echo "unable to complete first-party unsafe-code inventory" >&2
    exit 1
    ;;
esac

echo "security dependency inventory OK"
