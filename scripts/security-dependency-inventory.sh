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

offline=false
case "$#:${1:-}" in
  0:) release_audit=false ;;
  1:--offline) release_audit=false; offline=true ;;
  1:--release-audit) release_audit=true ;;
  *) echo "usage: $0 [--offline|--release-audit]" >&2; exit 2 ;;
esac
require_cargo_subcommand audit

fixture="crates/maverick-tests/fixtures/quiche-tls-auth"
locks=(Cargo.lock "$fixture/Cargo.lock"
  crates/maverick-tests/fixtures/quiche-p1-candidate/Cargo.lock fuzz/Cargo.lock
  examples/connector-client/Cargo.lock)
# The daily check refreshes on its first audit. A release must fetch even
# when a runner already has a usable database from an earlier check.
if [[ "$release_audit" == true ]]; then
  audit_tmp="$(mktemp -d)"
  trap 'rm -rf -- "$audit_tmp"' EXIT
  db="$audit_tmp/advisory-db"
  git clone --quiet --depth 1 --branch main https://github.com/RustSec/advisory-db.git "$db"
  revision="$(git -C "$db" rev-parse --verify 'HEAD^{commit}')"
  echo "Release RustSec database revision: $revision"
  for lock in "${locks[@]}"; do
    "$cargo_bin" audit --db "$db" --no-fetch --file "$lock"
  done
  exit 0
fi

require_cargo_subcommand deny
echo "==> dependency advisories: cargo audit"
if [[ "$offline" == true ]]; then
  echo "Offline development inventory using cached advisories only. Refresh before release."
  "$cargo_bin" audit --no-fetch --file "${locks[0]}"
else
  "$cargo_bin" audit --file "${locks[0]}"
fi
for lock in "${locks[@]:1}"; do
  "$cargo_bin" audit --no-fetch --file "$lock"
done

echo "==> dependency policy: cargo deny check advisories bans licenses sources"
deny=("$cargo_bin" deny)
if [[ "$offline" == true ]]; then deny+=(--frozen); fi
"${deny[@]}" check advisories bans licenses sources
"${deny[@]}" --manifest-path "$fixture/Cargo.toml" check advisories bans licenses sources
"${deny[@]}" --manifest-path fuzz/Cargo.toml check advisories bans licenses sources
"${deny[@]}" --manifest-path examples/connector-client/Cargo.toml check advisories bans licenses sources

echo "==> first-party unsafe-code inventory"
unsafe_pattern='(^|[^[:alnum:]_])unsafe[[:space:]]*(\{|fn|impl|trait|extern)'
unsafe_pattern+='|#\[[[:space:]]*(allow|warn|deny)[[:space:]]*\([[:space:]]*unsafe_code[[:space:]]*\)'
unsafe_status=0
rg -n "$unsafe_pattern" crates examples fuzz conformance scripts -g '*.rs' \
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
