#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

# The first eleven Stable packages have inline pins in the interop script.
# During qualification append one version after the manifests in stable_versions.
# Move it to manifest_versions only after checking all six public downloads.
manifest_versions=(1.3.2 1.3.3 1.4.0 1.5.0 1.6.0 1.6.1 1.6.2 1.7.0 1.8.0 1.9.0 1.10.0 1.11.0 1.12.0 1.13.0 1.14.0 1.15.0)
stable_versions=(
  1.2.0 1.2.1 1.2.2 1.2.3 1.2.4 1.2.5 1.2.6 1.2.7 1.2.8 1.3.0 1.3.1
  "${manifest_versions[@]}"
  1.16.0
)

fail() { echo "release channel verification failed" >&2; exit 1; }
is_stable() {
  local allowed
  for allowed in "${stable_versions[@]}"; do
    if [[ "$1" == "$allowed" ]]; then return 0; fi
  done
  return 1
}

# Publication still requires the exact tag, commit and CI artifacts.
# List queries always take two arguments. A version alone must classify.
query=channel
if [[ $# -eq 2 ]]; then
  case "$1" in
    --list)
      case "$2" in
        stable) printf '%s\n' "${stable_versions[@]}" ;;
        manifests) printf '%s\n' "${manifest_versions[@]}" ;;
        *) fail ;;
      esac
      exit 0
      ;;
    --profile) query=profile ;;
    --guide) query=guide ;;
    *) fail ;;
  esac
  shift
fi
[[ $# -eq 1 ]] || fail
version="$1"
if is_stable "$version"; then
  channel=stable
  profile=full
elif [[ "$version" == 1.4.0-beta.1 ]]; then
  channel=beta
  profile=full
elif [[ "$version" =~ ^1\.2\.0-beta\.[1-9][0-9]*$ ]]; then
  channel=beta
  profile=legacy
elif [[ "$version" =~ ^1\.2\.0-rc\.[1-9][0-9]*$ ]]; then
  channel=rc
  profile=legacy
  if [[ "$version" == 1.2.0-rc.[3-7] ]]; then profile=full; fi
else
  fail
fi

if [[ "$query" == profile ]]; then
  echo "$profile"
elif [[ "$query" == guide ]]; then
  # Older patches shared a guide. Keep separate immutable digests in the
  # verifier. The original full RC builds use the packager's embedded text.
  if [[ "$version" == 1.4.0-beta.1 ]]; then
    echo "docs/releases/v1.4.0-beta.1-START_HERE.txt"
  elif [[ "$channel" == stable ]]; then
    if [[ "$version" == "${stable_versions[${#stable_versions[@]}-1]}" ]]; then
      echo "docs/STABLE_START_HERE.txt"
    else
      case "$version" in
        1.2.2) version=1.2.1 ;;
        1.2.[678]) version=1.2.5 ;;
      esac
      echo "crates/maverick-tests/fixtures/release/START_HERE.$version.txt"
    fi
  fi
else
  echo "$channel"
fi
