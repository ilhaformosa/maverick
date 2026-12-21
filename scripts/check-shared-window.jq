# Require every observation and the post-load exchanges. Absolute rates,
# loss and tail latency remain evidence, independent of machine speed.
def count: type == "number" and . >= 0 and floor == .;
def complete:
  .pool.connections_created == 1 and .pool.streams_reused == 113 and
  .recovery.udp_replies == 1 and (.recovery.tcp_us | count) and
  (.recovery.udp_us | count) and
  .short_progress.completed == 32 and
  (.short_progress.completed_per_100ms | length == 14) and
  (.host_delta | has("receive_full") and has("send_full") and has("memory_denied")) and
  (.samples | length == 16) and
  .delivery.counts.sent == 16000 and
  (.delivery.counts | length == 14 and all(.[]; count)) and
  .delivery.counts.at_app == ([.samples[].udp.replies] | add) and
  .delivery.counts.at_target == ([.samples[].udp.at_target] | add) and
  (.delivery.transport | length == 4 and all(.[]; count)) and
  (.delivery.late | all(.[]; count) and
    .from_send == (.upload + .echo + .download + .combined));

[inputs | capture("native_shared (?<data>[{].*[}])$").data | fromjson]
| length == 22 and all(.[]; complete) and
  (group_by(.candidate) | map(.[0].candidate) == [false, true] and
    all(.[]; map(.requested_pause_ms // 0) | sort == [0,0,0,10,10,20,20,40,40,60,60]))
