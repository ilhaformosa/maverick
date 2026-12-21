#!/usr/bin/env bash
set -euo pipefail

# Hosted Ubuntu runners also configure unrelated vendor repositories.
# Limit both operations to the image's signed Ubuntu sources. Keep mirror
# selection and security updates intact. Leave other index files alone.
install_tools() {
  local sources=/etc/apt/sources.list.d/ubuntu.sources
  [[ -s "$sources" ]] || { echo "Missing hosted Ubuntu package sources" >&2; exit 1; }
  local options=(-o "Dir::Etc::SourceList=$sources" -o Dir::Etc::SourceParts=/dev/null)
  sudo apt-get "${options[@]}" --error-on=any --no-list-cleanup update
  sudo apt-get "${options[@]}" install -y "$@"
}

# Verification and publication always request their original package sets.
# Product CI and dependency audits reuse tools available on the runner.
tools=(binutils clang cmake file ripgrep shellcheck)
case "$#:${1:-}" in
  0:) ;;
  1:--audit) tools=(ripgrep) ;;
  1:--release-verify) install_tools "${tools[@]}"; exit 0 ;;
  1:--release-publish) install_tools binutils file; exit 0 ;;
  *) echo "usage: $0 [--audit|--release-verify|--release-publish]" >&2; exit 2 ;;
esac
missing=()
for package in "${tools[@]}"; do
  case "$package" in
    binutils) commands=(readelf strings) ;;
    ripgrep) commands=(rg) ;;
    *) commands=("$package") ;;
  esac
  for tool in "${commands[@]}"; do
    if ! command -v "$tool" >/dev/null 2>&1; then
      missing+=("$package")
      break
    fi
  done
done

if [[ ${#missing[@]} -eq 0 ]]; then
  echo "Linux build and verification tools are already available"
else
  install_tools "${missing[@]}"
fi
