#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

# Publication still requires the exact tag, commit and CI artifacts.
# The package profile controls both the smoke tests and the SBOM graph.
query=channel
if [[ $# -eq 2 && "$1" == --profile ]]; then
  query=profile
  shift
fi
[[ $# -eq 1 ]] || { echo "release channel verification failed" >&2; exit 1; }
version="$1"
if [[ "$version" == 1.2.[012345678] || "$version" == 1.3.[0123] || "$version" == 1.4.0 || "$version" == 1.5.0 || "$version" == 1.6.[012] || "$version" == 1.7.0 || "$version" == 1.8.0 || "$version" == 1.9.0 || "$version" == 1.10.0 ]]; then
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
  echo "release channel verification failed" >&2
  exit 1
fi

if [[ "$query" == profile ]]; then
  echo "$profile"
else
  echo "$channel"
fi
