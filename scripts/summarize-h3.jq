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

# An extra same-program comparison must not replace any installed trials.
# Check the order, measured work and recovery, without filtering slow or
# lossy windows or using a host speed as a qualification threshold.
def positive: type == "number" and . > 0;
def cpu: type == "number" and . >= 0;
def role_sample($kind; $workers):
  if $kind == "profile" then
    has("client_workers") and has("server_workers") and
    [.client_workers,.server_workers] == $workers and .carrier == "h3" and
    .verified_bytes == 805306368 and [.samples[].round] == [0,1,2] and
    all(.samples[]; all((.upload_mbps,.download_mbps,.duplex_mbps); positive)) and
    all((.driver_cpu_per_gib,.client_cpu_per_gib,.server_cpu_per_gib); cpu)
  else
    .workers == $workers and .delivery.counts.at_app == ([.samples[].udp.replies] | add) and
    (.delivery.counts.local_delivered | count) and
    (if $kind == "four" then
      .clients == 4 and .delivery.counts.sent == 4000 and
      (timed("window") | .timing and .recovery == 4) and
      all(.samples[]; (.upload_bytes | positive) and (.download_bytes | positive)) and
      .short_progress.completed == 32 and
      (.work_cpu_ms | (.clients | length) == 4 and all((.driver,.server,.clients[]); .total | cpu))
    else
      [.route,.listener] == (if $kind == "fixed" then ["h3","h3"] else ["auto","dual"] end) and
      .associations == 16 and .delivery.counts.sent == 16000 and
      (timed("startup") | .timing and .recovery == 1) and
      (.bulk.streams | length == 16 and all(.[]; (.up | positive) and (.down | positive))) and
      .short.completed == 32 and [.short.events_us[][0]] == [range(32) | 150000 + . * 35000] and
      (.cpu_including_recovery_ms | all((.driver,.server,.client); .total | cpu))
    end)
  end;

def roles:
  [null,null] as $a | [null,1] as $s | [1,null] as $c |
  (if $ARGS.named.direction == "forward" then [$a,$s,$s,$a,$c,$a,$a,$c]
   elif $ARGS.named.direction == "reverse" then [$a,$c,$c,$a,$s,$a,$a,$s]
   else error("Expected worker comparison order") end) as $order |
  [inputs | capture("role_(?<kind>begin|four|profile|fixed|auto|complete) (?<data>.*)$")
          | .data |= fromjson] |
  map(.kind) == (["begin"] + [range(8) | "four","profile","fixed","auto"] + ["complete"]) and
  ($ARGS.named.executable | test("^[0-9a-f]{64}$")) and
  .[0].data.executable == $ARGS.named.executable and .[-1].data.executable == $ARGS.named.executable and
  .[0].data.direction == $ARGS.named.direction and .[0].data.driver_workers == 4 and
  all(.[1:-1] | to_entries[]; $order[(.key / 4 | floor)] as $workers |
      .value.kind as $kind | .value.data | role_sample($kind; $workers));

if $ARGS.named.mode == "buffers" then buffers
elif $ARGS.named.mode == "roles" then roles
else native end
