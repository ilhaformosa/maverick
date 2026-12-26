# Use -nR --arg os linux|macos for the installed and startup logs together,
# or replay a saved job object with the same five arrays and native profiles.
# Use -nR --arg mode buffers for the separate Linux buffer_window controls.
def job:
  if . != null then . else
    reduce (inputs | capture("(?<kind>native_pressure|native_window|native_catchup|native_shared|native_profile|startup_window) (?<data>[{].*[}])$")) as $line
      ({os:$ARGS.named.os, pressure:[], window:[], catchup:[], shared:[], startup:[], profile:[]};
       .[($line.kind | ltrimstr("native_") | rtrimstr("_window"))] += [($line.data | fromjson)])
  end;

def count: type == "number" and . >= 0 and floor == .;
def recovery($kind):
  (if $kind == "startup" then [.fresh.result]
   elif $kind == "shared" then [.recovery]
   else [.samples[].recovery] end) as $checks |
  (if $kind == "startup" then 1 else .clients end) as $expected |
  (if $kind == "startup" then .retained_progress.recovery_after_load else true end) as $retained |
  if $retained == null or $expected == null or .delivery.recovery_replies == null or
     ($kind == "startup" and .fresh.start_us == null) or
     ($checks | length) != $expected or
     any($checks[]; .tcp_us == null or .udp_us == null or .udp_replies == null)
  then "unknown"
  elif $retained == true and ($expected | count and . > 0) and .delivery.recovery_replies == $expected and
       ($kind != "startup" or (.fresh.start_us | count and . >= 1400000)) and
       all($checks[]; .udp_replies == 1 and all((.tcp_us,.udp_us); count and . > 0))
  then $expected
  else "failed" end;

# Only incomplete targets trigger a socket lookup. A shared application
# socket is sampled once per affected target. Do not sum those copies or
# turn conflicting or unavailable readings into a measured zero.
def app_drops($kind):
  [.samples | to_entries[] | select(.value.udp.replies < .value.udp.sent_in_window) |
   {socket:(if $kind == "startup" then .value.app else .key end),
    drops:.value.udp.endpoint_socket_drops.app}]
  | group_by(.socket)
  | map((map(.drops) | unique) as $values |
        if (.[0].socket | count) and ($values | length) == 1 and ($values[0] | count)
        then $values[0] else null end);

def app_readings:
  {affected_app_sockets:length, unknown_app_readings:([.[] | nulls] | length),
   app_socket_drops:(if length > 0 and all(.[]; count) then add else null end)};

def timed($kind):
  (if $kind == "startup" or $kind == "shared" then 16 else .clients end) as $targets |
  {recovery:recovery($kind), sockets:app_drops($kind),
   timing:((.samples | length) == $targets and all(.samples[].udp;
     all((.in_load,.in_tail,.replies,.unanswered); count) and
     .sent_in_window == 1000 and .in_load + .in_tail == .replies and
     .replies + .unanswered == .sent_in_window))};

def native:
job |
(.os == "linux") as $linux |
(if $linux and .profile[0].parallelism > 1 then 7 else 4 end) as $fixed |
[(.window[] | timed("window")), (.catchup[] | timed("catchup")),
 (.shared[] | timed("shared")), (.startup[].sample | timed("startup"))] as $rows |
[$rows[].recovery | numbers] as $passed |
[$rows[].sockets[]] as $sockets |
{
  matrix_complete:((.os == "macos" or $linux) and
    (.pressure | length) == $fixed and (.shared | length) == 22 and
    (.catchup | map(.clients)) == [1] and
    (.window | map(.clients) | sort) == (if $linux then [1,1,4,4,4] else [1,1,4,4] end) and
    (.startup | length) == (if $linux then 56 else 24 end)),
  windows:((.pressure | length) + ($rows | length)),
  fixed_without_recovery:(.pressure | length),
  recovery_windows:($passed | length), recovery_pairs:($passed | add // 0),
  unknown_recovery:([$rows[] | select(.recovery == "unknown")] | length),
  failed_recovery:([$rows[] | select(.recovery == "failed")] | length),
  timing_complete:all($rows[]; .timing)
} + ($sockets | app_readings);

# A request can be capped. Keep all reported sizes for each topology and
# count each affected socket once per window, even when its index recurs.
def buffer_level:
  .[0].sample.app_buffer_goal as $goal |
  ([.[].sample.app_buffers[]] | unique) as $actual |
  {goal_bytes:$goal, actual_bytes:$actual, windows:length,
   status:(if ($actual | length) != 1 then "mixed"
           elif $actual[0] == $goal then "achieved"
           elif $actual[0] < $goal then "capped"
           else "above" end),
   missing_replies:([.[].sample.samples[].udp.unanswered] | add)}
  + ([.[].sample | app_drops("startup")[]] | app_readings);

def buffers:
  [inputs | capture("buffer_window (?<data>[{].*[}])$").data | fromjson] |
  if (map(.order)==[range(8)]) and
     (group_by([.case,.sample.app_buffer_goal])
      | map([.[0].case,.[0].sample.app_buffer_goal,length])) ==
       [["buffer-many",212992,2],["buffer-many",1048576,2],
        ["buffer-one",212992,2],["buffer-one",1048576,2]] and
     all(.[]; (.case == "buffer-one") as $shared | .sample |
         .associations == (if $shared then 1 else 16 end) and
         (.app_buffers | type == "array") and (.app_buffers | length) == .associations and
         all(.app_buffers[]; count and . > 0) and
         all(.samples | to_entries[]; .value.app == (if $shared then 0 else .key end)) and
         (timed("startup") | .timing and .recovery == 1))
  then group_by(.case) | map(
    .[0].case as $case |
    group_by(.sample.app_buffer_goal) | map(buffer_level) |
    .[0].actual_bytes as $low | .[1].actual_bytes as $high |
    {case:$case, levels:., separation:
      (if $low[-1] < $high[0] then "distinct"
       elif $high[-1] < $low[0] then "reversed"
       elif $low == $high and ($low | length) == 1 then "identical"
       else "overlap" end)})
  else error("Incomplete H3 receive-buffer observations") end;

if $ARGS.named.mode == "buffers" then buffers else native end
