# Require every observation and the post-load exchanges. Absolute rates,
# loss and tail latency remain evidence, independent of machine speed.
def count: type == "number" and . >= 0 and floor == .;
def counters($names): (keys == ($names | sort)) and all(.[]; count);
# Bind the pause count before the conjunction. jq 1.7 and 1.8 group
# a variable binding after boolean operators differently.
def complete:
  (if .requested_pause_ms == null then 0 else 8 end) as $pauses |
  has("requested_pause_ms") and
  (.requested_pause_ms == null or (.requested_pause_ms | count)) and
  all((.server_pauses_us, .server_stop_lag_us);
    type == "array" and length == $pauses and all(.[]; count)) and
  .pool.connections_created == 1 and .pool.streams_reused == 113 and
  .recovery.udp_replies == 1 and (.recovery.tcp_us | count) and
  (.recovery.udp_us | count) and
  .short_progress.completed == 32 and
  (.short_in_window | count and . <= 32) and
  (.short_progress | (.first_start_lag_us | count) and
    (.longest_completion_gap_us | count) and (.tail_after_load_us | count)) and
  (.short_progress.completed_per_100ms | length == 14 and all(.[]; count)) and
  (.host_delta | has("receive_full") and has("send_full") and has("memory_denied")) and
  (.samples | length == 16) and
  .delivery.counts.sent == 16000 and
  (.delivery.counts | counters([
    "sent","local_received","local_queued","client_sent","server_received",
    "server_to_target","at_target","target_sent","server_from_target","server_sent",
    "client_received","client_replies","local_delivered","at_app"])) and
  .delivery.counts.at_app == ([.samples[].udp.replies] | add) and
  .delivery.counts.at_target == ([.samples[].udp.at_target] | add) and
  (.delivery.transport | counters([
    "client_loss","server_loss","client_queue_full","server_queue_full"])) and
  (.delivery.late | counters([
    "from_send","from_plan","plan_only","sender_over_100ms","upload","echo","download","combined"]) and
    .from_send == (.upload + .echo + .download + .combined));

[inputs | capture("native_shared (?<data>[{].*[}])$").data | fromjson]
| length == 22 and all(.[]; complete) and
  (group_by(.candidate) | map(.[0].candidate) == [false, true] and
    all(.[]; map(.requested_pause_ms // 0) | sort == [0,0,0,10,10,20,20,40,40,60,60]))
