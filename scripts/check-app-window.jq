# Both roles run the verified candidate. Keep late and non-comparable
# observations. Require complete timestamps without setting a speed limit.
def time_value: type == "number" and . >= 0;
def stamps:
  type == "array" and length == 32 and
  all(.[]; type == "array" and length == 5 and all(.[]; time_value) and . == sort);

def complete:
  .sample.app_driver as $driver |
  .block == 0 and .case == ("auto-one-" + ($driver.layout | ascii_downcase)) and
  $driver.spread == false and
  ($driver.workers | type == "array" and
    map(.role) == ({Local:[], Reader:["reader"], Split:["reader","sender"]}[$driver.layout]) and
    all(.[]; all((.clock_uncertainty_ns, .cpu_ms.total, .cpu_ms.user, .cpu_ms.system); time_value))) and
  (.sample |
    .route == "auto" and .listener == "dual" and .associations == 1 and
    has("requested_workers_per_process") and .requested_workers_per_process == null and
    (.coverage | map(.target) | sort) == [range(16)] and
    all(.coverage[]; .valid == true and .retained == "verified" and .sent_in_window == 1000) and
    .delivery.counts.sent == 16000 and .excluded_udp_exchanges == 17 and
    (.short.events_us | stamps) and (.short.local_setup_us | stamps) and
    .retained_progress.recovery_after_load == true and
    all((.delivery.ordered, .retained_progress.started_in_load, .comparable); type == "boolean") and
    .comparable == (.delivery.ordered and .retained_progress.started_in_load) and
    (.duplex_probe | .bytes_each_way == 4194304 and (.after_load_us | time_value) and
      (.seconds | type == "array" and length == 2 and all(.[]; time_value and . > 0)) and
      (.setup_ms | type == "array" and length == 2 and all(.[]; time_value))));

[inputs | capture("startup_(?<event>begin|window|complete) (?<data>.*)$") | .data |= fromjson]
| .[0].data as $begin | .[-1].data as $end
| map(.event) == (["begin"] + [range(12) | "window"] + ["complete"]) and
  ($executable | test("^[0-9a-f]{64}$")) and
  ($begin | .blocks == 1 and .windows == 12 and .comparison == "same" and
    .baseline == $executable and .candidate == $executable) and
  (map(select(.event == "window") | .data) |
    $end.windows == length and $end.comparable == ([.[] | select(.sample.comparable)] | length) and
    map(.order) == [range(12)] and map(.slot) == [0,1,0,1,0,1,2,3,2,3,2,3] and
    map(.candidate) == [false,true,true,false,false,true,true,false,false,true,true,false] and
    map(.sample.app_driver.layout) == ["Local","Local","Reader","Reader","Split","Split",
                                       "Split","Split","Reader","Reader","Local","Local"] and
    all(.[]; complete))
