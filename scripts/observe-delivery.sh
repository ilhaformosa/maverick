#!/usr/bin/env bash
# Compare application receipts in both orders, outside the installed gates.
set -euo pipefail
umask 077
start=$SECONDS
# shellcheck source=scripts/validation-budget.sh
source scripts/validation-budget.sh
[[ $# == 3 && $(uname -s) == Darwin && -z ${TOKIO_WORKER_THREADS+x} &&
   -z ${MAVERICK_STARTUP_WORKER+x} && -z ${MAVERICK_FAIRNESS+x} &&
   -z ${MAVERICK_ROLE_COMPARISON+x} && -n ${MAVERICK_VALIDATION_DEADLINE:-} ]] || exit 1
for program in "$@"; do
  [[ "$program" == /* && -f "$program" && -x "$program" && ! -L "$program" ]] || exit 1
done
driver=$1
export MAVERICK_BASELINE_CLI="$2" MAVERICK_CANDIDATE_CLI="$3"
export MAVERICK_STARTUP_PAIR=different MAVERICK_STARTUP_BLOCKS=1
export MAVERICK_STARTUP_CASES=auto-one,auto,auto-one-local,auto-one-local-spread,auto-one-reader,auto-one-reader-spread,auto-one-split,auto-one-split-spread
digest() { shasum -a 256 <"$1" | awk '{print $1}'; }
runner=$(digest "$driver")
stable=$(digest "$2")
candidate=$(digest "$3")
[[ "$stable" != "$candidate" ]] || exit 1
report=$(mktemp "${RUNNER_TEMP:?}/delivery.XXXXXXXX")
finish() {
  local result=$? elapsed
  trap - EXIT
  if [[ "$(digest "$driver")" != "$runner" || "$(digest "$MAVERICK_BASELINE_CLI")" != "$stable" ||
        "$(digest "$MAVERICK_CANDIDATE_CLI")" != "$candidate" ]]; then
    echo "Delivery program changed" >&2
    if (( result == 0 )); then result=1; fi
  fi
  if ! rm -f "$report" && (( result == 0 )); then result=1; fi
  if (( result == 0 )) && ! validation_seconds_left 1 90 >/dev/null; then result=124; fi
  elapsed=$((SECONDS - start))
  if (( result == 0 && elapsed >= 520 )); then result=124; fi
  printf 'macudp_finish {"exit":%d,"seconds":%d}\n' "$result" "$elapsed"
  exit "$result"
}
trap finish EXIT
printf 'macudp_programs {"driver":"%s","stable":"%s","candidate":"%s"}\n' "$runner" "$stable" "$candidate"

observe() {
  local suite=$1 cap=$2 budget result=0 filtered=0
  budget=$(validation_seconds_left "$((520 - SECONDS + start))" 90)
  (( budget >= cap + 20 )) || exit 124
  # A runtime timeout cannot interrupt blocked process teardown. Bound
  # each driver and its own process group independently of its runtime.
  # shellcheck disable=SC2016
  perl -MPOSIX=setsid -e '
    my $limit = shift;
    my $pid = fork();
    exit 127 unless defined $pid;
    if ($pid == 0) {
      setsid() > 0 or exit 127;
      exec @ARGV; exit 127;
    }
    $SIG{ALRM} = sub {
      kill "KILL", -$pid;
      waitpid($pid, 0);
      exit 124;
    };
    alarm $limit;
    my $child = waitpid($pid, 0);
    my $rc = $?;
    alarm 0;
    exit 127 unless $child == $pid;
    exit(($rc & 127) ? 128 + ($rc & 127) : $rc >> 8);
  ' "$cap" "$driver" --exact "bulk::${suite}_controls" --ignored --nocapture --test-threads=1 \
    >"$report" 2>&1 || result=$?

  # Keep complete records on failure. Never log unstructured process output.
  jq -nRr --arg old "$stable" --arg new "$candidate" --arg suite "$suite" \
    --arg cases "$MAVERICK_STARTUP_CASES" '
    def safe:
      type == "object" and
      all(.. | objects | keys_unsorted[]; test("^[a-zA-Z0-9_,-]+$")) and
      all(.. | strings; . as $s |
        ([$old,$new,$cases,"macos","different","Cold","Local","Reader","Split","Standard",
          "app_eof","app_full","app_write","dual","duplex","upload","download","echo",
          "h2","h3","h3_native","id","in_load","started_late","completed_late","reader","sender","target_eof",
          "target_full","target_write","verified"] + ($cases | split(","))) | index($s) != null);
    [inputs | capture("^(?:test bulk::(?:delivery|startup)_controls [.]{3} )?(?<event>native_control(?:_start|_before|_after)?|short_failure|startup_(?:begin|before|window|after|complete|aborted|failure|failure_end)) (?<row>.*)$")
       | .row |= ((try fromjson catch null) | if safe then . else null end)] as $rows
    | ($rows[] | select(.row != null) | "macudp_" + .event + " " + (.row | tojson)),
      ($rows[0].row as $begin
       | if all($rows[]; .row != null) and $begin.baseline == $old and $begin.candidate == $new and
          (if $suite == "delivery" then
             $begin.windows == 96 and ($rows | map(.event)) ==
              (["native_control_start"] + [range(48) | "native_control_before","native_control","native_control","native_control_after"])
           else
             $begin.comparison == "different" and $begin.cases == $cases and $begin.blocks == 1 and
             $begin.windows == 32 and $rows[-1].row.windows == 32 and ($rows | map(.event)) ==
              (["startup_begin"] + [range(16) | "startup_before","startup_window","startup_window","startup_after"] + ["startup_complete"])
           end)
         then empty else error("incomplete delivery evidence") end)
  ' "$report" 2>/dev/null || filtered=$?
  if (( result != 0 )); then exit "$result"; fi
  (( filtered == 0 )) || exit 1
  grep -Fq 'test result: ok. 1 passed; 0 failed;' "$report"
}

(( $(validation_seconds_left "$((520 - SECONDS + start))" 90) >= 465 )) || exit 124
observe delivery 312
observe startup 120
