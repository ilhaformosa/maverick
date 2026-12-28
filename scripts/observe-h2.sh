#!/usr/bin/env bash
# Serial workloads on separate native runners, after the ordinary package checks.
set -euo pipefail
umask 077
start=$SECONDS
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 4 && ${MAVERICK_STAGE_H2:-} == true && -n ${MAVERICK_VALIDATION_DEADLINE:-} &&
   -z ${MAVERICK_H2_SMOKE+x} && -z ${TOKIO_WORKER_THREADS+x} ]] || exit 1
for arg in "$@"; do
  [[ "$arg" == /* && -f "$arg" && -x "$arg" && ! -L "$arg" ]] || exit 1
done
case "$(uname -s)/${MAVERICK_PILOT_TARGET:?}" in
  Darwin/aarch64-apple-darwin) mac=1 ;;
  Linux/x86_64-unknown-linux-gnu) mac=0 ;;
  *) exit 1 ;;
esac

digest() { shasum -a 256 <"$1" | awk '{print $1}'; }
budget() { validation_seconds_left "$((855 - SECONDS + start))" 55; }
scratch=$(mktemp -d "${RUNNER_TEMP:?}/h2-study.XXXXXXXX")
driver="$scratch/h3_product"
release=
finish() {
  local rc=$? elapsed
  trap - EXIT
  if [[ -f "$scratch/inputs" ]] && ! shasum -a 256 -c "$scratch/inputs" >/dev/null 2>&1; then
    if (( rc == 0 )); then rc=1; fi
  fi
  if [[ -n "$release" && "$(digest "$driver")" != "$release" && $rc == 0 ]]; then rc=1; fi
  if ! rm -rf "$scratch" && (( rc == 0 )); then rc=1; fi
  elapsed=$((SECONDS - start))
  if (( rc == 0 )) && { (( elapsed >= 855 )) || ! budget >/dev/null; }; then rc=124; fi
  printf 'h2bench_finish {"exit":%d,"seconds":%d}\n' "$rc" "$elapsed"
  exit "$rc"
}
trap finish EXIT
# Bound the driver and its descendants even if a runtime join stops progressing.
bounded() {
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
  ' "$@"
}

shasum -a 256 "$@" >"$scratch/inputs"
old=$(digest "$2")
stable=$(digest "$3")
candidate=$(digest "$4")
[[ "$old" != "$stable" && "$stable" != "$candidate" && "$old" != "$candidate" ]] || exit 1
printf 'h2bench_programs {"driver":"%s","old":"%s","stable":"%s","candidate":"%s"}\n' \
  "$(digest "$1")" "$old" "$stable" "$candidate"
left=$(budget)
reserve=440
if (( mac )); then reserve=375; fi
(( left > reserve + 90 )) || exit 124
build_rc=0
bounded "$((left - reserve))" bash scripts/h2-study-driver.sh "$driver" >"$scratch/build" 2>&1 || build_rc=$?
if (( build_rc != 0 )); then exit "$build_rc"; fi
release=$(digest "$driver")
printf 'h2bench_ready {"release":"%s","build_seconds":%d}\n' "$release" "$((SECONDS - start))"
shasum -a 256 -c "$scratch/inputs" >/dev/null 2>&1
mkdir "$scratch/runtime"
export TMPDIR="$scratch/runtime" MAVERICK_CANDIDATE_CLI="$4"
left=$(budget)
(( left >= reserve - 5 )) || exit 124
cap=$((left - 25))
if (( cap > 510 )); then cap=510; fi
rc=0
if (( ! mac )); then
  bounded "$cap" bash scripts/observe-h2-paced.sh "$driver" "$4" || rc=$?
  exit "$rc"
fi

export MAVERICK_OLD_CLI="$2" MAVERICK_BASELINE_CLI="$3"
bounded "$cap" "$driver" --ignored --exact bulk::efficiency::h2_idle::ordered_h2_idle \
  --test-threads=1 --nocapture >"$scratch/raw" 2>&1 || rc=$?
filtered=0
jq -nRr --arg a "$old" --arg b "$stable" --arg c "$candidate" '
  def safe:
    type == "object" and
    all(.. | objects | keys_unsorted[]; test("^[a-zA-Z0-9_]+$")) and
    all(.. | strings; . == $a or . == $b or . == $c or . == "macos");
  [inputs | capture("^(?:test bulk::efficiency::h2_idle::ordered_h2_idle [.]{3} )?h2idle_(?<kind>begin|window|complete|aborted) (?<data>.*)$")
    | .data |= ((try fromjson catch null) | if safe then . else null end)] as $rows
  | ($rows[] | select(.data != null) | "h2idle_"+.kind+" "+(.data|tojson)),
    (if ($rows | map(.kind)) == (["begin"]+[range(168)|"window"]+["complete"])
        and $rows[0].data == {programs:[$a,$b,$c],windows:168,smoke:false,repeats:16}
        and $rows[-1].data.windows == 168
        and [$rows[1:-1][].data.index] == [range(168)]
     then empty else error("incomplete H2 observation") end)
' "$scratch/raw" 2>/dev/null || filtered=$?
if (( rc != 0 )); then exit "$rc"; fi
(( filtered == 0 )) || exit 1
grep -Fq 'test result: ok. 1 passed; 0 failed;' "$scratch/raw"
