# One block, not each nested transfer, contributes one paired change.
def median:
  sort | length as $n | (.[$n/2|floor]+.[($n-1)/2|floor])/2;
def pct: ((.-1)*10000|round)/100;
def metric($k; $v): {metric:$k,value:$v};
def cpu: .client.cpu_seconds+.server.cpu_seconds;
def measure:
  if $workload=="bulk" and ($route=="h3" or $route=="auto")
    and any(.[]; .h3_pool and (.h3_pool.connections_created!=1 or .h3_pool.streams_reused!=36))
  then error("not a single reused H3 connection") else . end |
  if $workload == "paced" then
    (map(select(.phase=="baseline")) | first) as $start |
    (map(select(.phase=="drained-0")) | first) as $end |
    (map(select(.recovery=="passed")) | first) as $load |
    ($load.long_bytes/1048576) as $mib |
    metric("cpu_ms_mib"; (($end|cpu)-($start|cpu))*1000/$mib),
    metric("delivered_fraction"; $mib/($load.load_seconds*20))
  else
    (map(select(.mbit_s)) | group_by([.mib,.rate,.direction])[] |
      first as $s |
      metric(([$s.direction // "file", $s.mib // 256, $s.rate // 0] | join("_"))+"_gbps";
             (map(.mbit_s)|median)/1000)),
    (.[] | select(.client_cpu_s_per_gib) |
     metric("cpu_s_gib"; .client_cpu_s_per_gib+.server_cpu_s_per_gib)),
    (.[] | select(.client_server_cpu_s_gib and .rate==0) |
     metric((.direction+"_"+(.mib|tostring)+"_cpu_s_gib"); (.client_server_cpu_s_gib|add)))
  end;
def paired:
  group_by(.side) | map(map(.value)) |
  if (map(length)!=[2,2]) or any(.[][]; type!="number" or .<=0) then error("invalid block") else . end |
  map({center:((.[0]*.[1])|sqrt),drift:(max/min)}) |
  {a:.[0].center,b:.[1].center,change:(.[1].center/.[0].center),aa:.[0].drift,bb:.[1].drift};
[inputs | capture("(?:^| )(?:bulk|bulk_cpu|single|file_copy|soak) (?<data>\\{.*\\})$") |
  (input_filename | split("/") | last | split("-")) as $file |
  {block:($file[0]|tonumber),pos:$file[1],side:$file[2][0:1],row:(.data|fromjson)}]
| group_by([.block,.pos])
| if length != 4*$blocks then error("incomplete trial set") else . end
| map(first as $r | map(.row) | measure + ($r|{block,pos,side}))
| group_by(.metric) | map(
  .[0].metric as $metric |
  group_by(.block) | map(paired) |
  if length != $blocks then error("missing metric") else . end |
  (map(.change)|median|pct) as $change |
  (map(.aa)|median|pct) as $aa | (map(.bb)|median|pct) as $bb |
  {metric:$metric,baseline:(map(.a)|median),candidate:(map(.b)|median),
   median_change_pct:$change,block_changes_pct:map(.change|pct),
   baseline_repeat_gap_pct:$aa,candidate_repeat_gap_pct:$bb,
   noisy:(([$aa,$bb]|max) > (if $metric|contains("cpu") then 5 else 3 end))}
)
| if length!=({"bulk":13,"single":11,"file":1,"paced":2}[$workload])
  then error("incomplete metric set") else . end
| {route:$route,workload:$workload,blocks:$blocks,measurements:.}
