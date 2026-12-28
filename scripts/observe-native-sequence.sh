#!/usr/bin/env bash
# Run on a single native Mac after the installation and rollback drills.
set -euo pipefail
umask 077
start=$SECONDS
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 1 && ${MAVERICK_STAGE_SEQUENCE:-} == true && -n ${MAVERICK_VALIDATION_DEADLINE:-} &&
   -z ${TOKIO_WORKER_THREADS+x} && "$(uname -sm)" == "Darwin arm64" &&
   "$1" == "${RUNNER_TEMP:?}/native-sequence" && -d "$1" && ! -L "$1" ]] || exit 1
root=$1
for arg in driver stable candidate SHA256SUMS; do
  [[ -f "$root/$arg" && ! -L "$root/$arg" ]] || exit 1
done
digest() { shasum -a 256 <"$1" | awk '{print $1}'; }
check_inputs() { (cd "$root" && shasum -a 256 driver stable candidate | cmp -s - SHA256SUMS); }
check_inputs
stable=$(digest "$root/stable")
candidate=$(digest "$root/candidate")
[[ "$stable" == 05e7f4f02db1ab1f98515b2218cf630cba46bdc068aec39d0b8ae81a932c498a &&
   "$candidate" == 5ab4c5a518329bbbd078157d8a393a9691dd07b3439cce5b3f6a03b52c58bc8e ]] || exit 1
printf 'sequence_programs {"driver":"%s","stable":"%s","candidate":"%s"}\n' \
  "$(digest "$root/driver")" "$stable" "$candidate"
budget() { validation_seconds_left "$((720 - SECONDS + start))" 60; }
left=$(budget)
(( left > 550 )) || exit 124
scratch=$(mktemp -d "${RUNNER_TEMP:?}/sequence.XXXXXXXX")
finish() {
  local rc=$? elapsed
  trap - EXIT
  if ! check_inputs; then rc=1; fi
  if ! rm -rf "$scratch"; then rc=1; fi
  elapsed=$((SECONDS - start))
  if (( rc == 0 )) && { (( elapsed >= 720 )) || ! budget >/dev/null; }; then rc=124; fi
  printf 'sequence_finish {"exit":%d,"seconds":%d}\n' "$rc" "$elapsed"
  exit "$rc"
}
trap finish EXIT

# A stalled driver must not leave the two child programs running.
bounded() {
  local limit
  limit=$(budget)
  (( limit > 0 )) || return 124
  # shellcheck disable=SC2016
  perl -MPOSIX=setsid -e '
    my $limit = shift;
    my $pid = fork();
    exit 127 unless defined $pid;
    if ($pid == 0) { setsid() > 0 or exit 127; exec @ARGV; exit 127; }
    $SIG{ALRM} = sub { kill "KILL", -$pid; waitpid($pid,0); exit 124; };
    alarm $limit;
    my $child = waitpid($pid,0);
    my $rc = $?;
    alarm 0;
    exit 127 unless $child == $pid;
    exit(($rc & 127) ? 128 + ($rc & 127) : $rc >> 8);
  ' "$limit" "$root/driver" --exact "bulk::$1" --ignored --nocapture --test-threads=1
}

export TMPDIR="$scratch" MAVERICK_STARTUP_CASES=one,auto,auto-one MAVERICK_STARTUP_BLOCKS=2
batch=0
for pair in AB AA BB BA BA BB AA AB; do
  x=stable
  y=candidate
  case "$pair" in
    AA) y=stable ;;
    BB) x=candidate ;;
    BA) x=candidate; y=stable ;;
  esac
  export MAVERICK_SEQUENCE_BATCH=$batch
  export MAVERICK_BASELINE_CLI="$root/$x" MAVERICK_CANDIDATE_CLI="$root/$y"
  expected=20
  export MAVERICK_STARTUP_PAIR=different
  if [[ "$x" == "$y" ]]; then
    expected=16
    export MAVERICK_STARTUP_PAIR=same
  fi
  printf 'sequence_batch {"batch":%d,"pair":"%s"}\n' "$batch" "$pair"
  bounded sequence_controls | tee "$scratch/profile"
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$scratch/profile"
  [[ "$(grep -c 'sequence_profile {' "$scratch/profile")" == "$expected" ]] || exit 1
  # Keep these observations distinct from the mandatory package records.
  bounded startup_controls | sed -E 's/startup_([a-z_]+) [{]/sequence_pressure_\1 {/' | tee "$scratch/windows"
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$scratch/windows"
  jq -eRn '
    [inputs | capture("sequence_pressure_complete (?<v>[{].*[}])$").v | fromjson] ==
      [{"comparable":24,"windows":24}]
  ' "$scratch/windows" >/dev/null
  check_inputs
  batch=$((batch + 1))
done
