#!/usr/bin/env bash
# Source from a check that already has a local limit. A parent may only
# shorten it. Count from preparation, even when an earlier attempt failed.
validation_seconds_left() {
  local limit=$1 reserve=$2 deadline="${MAVERICK_VALIDATION_DEADLINE-}" now left
  if [[ -n "${MAVERICK_VALIDATION_DEADLINE+x}" ]]; then
    [[ "$deadline" =~ ^[1-9][0-9]{0,9}$ ]] || { echo "Invalid validation deadline" >&2; return 2; }
    now=$(date +%s) || return 1
    left=$((deadline - now))
    (( left <= 3600 )) || { echo "Deadline exceeds the validation limit" >&2; return 2; }
    left=$((left - reserve))
    (( left > 0 )) || { echo "No validation time left before cleanup" >&2; return 124; }
    if (( left < limit )); then limit=$left; fi
  fi
  printf '%s\n' "$limit"
}
