# One block, not each nested transfer, contributes one paired change.
def median:
  sort | length as $n | (.[$n/2|floor]+.[($n-1)/2|floor])/2;
def pct: ((.-1)*10000|round)/100;
def span_pct: (max/min)|pct;
def metric($k; $v): {metric:$k,value:$v};
def cost($prefix; $unit; $client; $server):
  metric($prefix+"cpu_"+$unit; $client+$server),
  metric($prefix+"client_cpu_"+$unit; $client),
  metric($prefix+"server_cpu_"+$unit; $server);
def measure:
  if $workload=="bulk" and ($route=="h3" or $route=="auto")
    and any(.[]; .h3_pool and (.h3_pool.connections_created!=1 or .h3_pool.streams_reused!=36))
  then error("not a single reused H3 connection") else . end |
  if $workload == "paced" then
    (map(select(.phase=="baseline")) | first) as $start |
    (map(select(.phase=="drained-0")) | first) as $end |
    (map(select(.recovery=="passed")) | first) as $load |
    ($load.long_bytes/1048576) as $mib |
    cost(""; "ms_mib";
         ($end.client.cpu_seconds-$start.client.cpu_seconds)*1000/$mib;
         ($end.server.cpu_seconds-$start.server.cpu_seconds)*1000/$mib),
    metric("generator_cpu_ms_mib"; ($end.generator_cpu_seconds-$start.generator_cpu_seconds)*1000/$mib),
    metric("delivered_fraction"; $mib/($load.load_seconds*20))
  else
    (map(select(.mbit_s)) | group_by([.mib,.rate,.direction])[] |
      first as $s |
      metric(([$s.direction // "file", $s.mib // 256, $s.rate // 0] | join("_"))+"_gbps";
             (map(.mbit_s)|median)/1000)),
    (if $workload=="file" then
       if length != 3 or (map(.repeat)|sort)!=[0,1,2] then error("incomplete file repeats") else . end |
       metric("file_ms"; (map(.seconds)|median)*1000),
       cost("file_"; "s_gib"; (map(.file_cpu_s_gib[0])|add/3); (map(.file_cpu_s_gib[1])|add/3))
     else empty end),
    (.[] | select(.client_cpu_s_per_gib) |
     cost(""; "s_gib"; .client_cpu_s_per_gib; .server_cpu_s_per_gib)),
    (.[] | select(.client_server_cpu_s_gib and .rate==0) |
     cost(.direction+"_"+(.mib|tostring)+"_"; "s_gib";
          .client_server_cpu_s_gib[0]; .client_server_cpu_s_gib[1]))
  end;
def paired:
  group_by(.side) | map(map(.value)) |
  if (map(length)!=[2,2]) or any(.[][]; type!="number" or .<=0) then error("invalid block") else . end |
  map({center:((.[0]*.[1])|sqrt),drift:(max/min)}) |
  {a:.[0].center,b:.[1].center,change:(.[1].center/.[0].center),aa:.[0].drift,bb:.[1].drift};
[inputs | capture("(?:^| )(?:bulk|bulk_cpu|single|file_copy|soak|pacing|paced_reference) (?<data>\\{.*\\})$") |
  (input_filename | split("/") | last | split("-")) as $file |
  {block:($file[0]|tonumber),pos:$file[1],side:$file[2][0:1],row:(.data|fromjson)}]
| group_by([.block,.pos])
| if length != 4*$blocks then error("incomplete trial set") else . end
| if any(.[][]; (.row.route // .row.carrier // $route) != $route)
  then error("unexpected transport") else . end
| (if $workload=="paced" then
    map(.[0] as $r | map(.row) |
      (map(select(.shape))|first) as $plan |
      (map(select(.recovery=="passed"))|first) as $load |
      (map(select(.writes!=null))|last) as $last |
      if $last.writes*$load.block_bytes!=$load.long_bytes or $last.received_bytes!=$load.long_bytes
         or $plan.kib*1024!=$load.block_bytes or $plan.planned_mib!=20*$load.load_seconds
         or $load.concurrency!=16 or $load.timing==null
      then error("inconsistent pacing records") else . end |
      ($r | {block,pos,side}) + $plan + $load.timing +
      {late_pct:($last.over_5ms/$last.writes*10000|round/100),writes:$last.writes,groups:$last.groups}) |
    if (map([.shape,.kib,.planned_mib])|unique|length)!=1 then error("mixed pacing plans") else . end
   else [] end) as $timing
| any(.[][]; .row.recovery=="passed" and
       .row.short_flows != (4*.row.load_seconds)) as $short_mismatch
| map(first as $r | map(.row) | measure + ($r|{block,pos,side}))
| ([.[] | select(.metric=="delivered_fraction") | (.value-1) | fabs] | max) as $rate_error
| group_by(.metric) | map(
  .[0].metric as $metric |
  group_by(.block) | map(paired) |
  if length != $blocks then error("missing metric") else . end |
  (map(.change)|median|pct) as $change |
  (map(.aa)|median|pct) as $aa | (map(.bb)|median|pct) as $bb |
  (map(.a)|span_pct) as $span_a | (map(.b)|span_pct) as $span_b |
  (if $metric|contains("cpu") then 5 else 3 end) as $threshold |
  ([$aa,$bb]|max) as $gap |
  {metric:$metric,baseline:(map(.a)|median),candidate:(map(.b)|median),
   median_change_pct:$change,block_changes_pct:map(.change|pct),
   baseline_repeat_gap_pct:$aa,candidate_repeat_gap_pct:$bb,
   baseline_block_range_pct:$span_a,candidate_block_range_pct:$span_b,
   block_drift:(([$span_a,$span_b]|max) > $threshold),
   change_within_repeat_gap:(($change|fabs) <= $gap),
   noisy:($gap > $threshold),
   repeat_tier:(if $gap <= (if $threshold==5 then 5 else 2 end) then "tight"
                elif $gap <= (if $threshold==5 then 10 else 5 end) then "review"
                else "high variation" end)}
)
| if length!=({"bulk":15,"single":19,"file":5,"paced":5}[$workload])
  then error("incomplete metric set") else . end
| if ($controls|length)!=$blocks+1 then error("missing host reference") else . end
| ($controls[0] | keys | map(. as $key | [$controls[][$key]] |
    if $key=="file_s" and $workload!="file" then empty
    elif any(.[];type!="number" or .<=0) then error("invalid reference")
    else {metric:$key,samples:.,range_pct:span_pct} end)) as $drift
| {route:$route,workload:$workload,blocks:$blocks,identical_binaries:$identical,
   controls:$drift,measurements:.}
| if $workload=="paced" then
    if $rate_error==null then error("missing delivery rate")
    else . + {worst_rate_error_pct:($rate_error*10000|round/100),rate_mismatch:($rate_error>0.005),
              short_flow_mismatch:$short_mismatch,rate_review:($rate_error>0.002),timing:$timing}
    end
  else . end
