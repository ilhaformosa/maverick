# One block, not each nested transfer, contributes one paired change.
def median:
  sort | length as $n | (.[$n/2|floor]+.[($n-1)/2|floor])/2;
def pct: ((.-1)*10000|round)/100;
def span_pct: (max/min)|pct;
# Two-sided Student intervals on log ratios, using one observation per
# block. With fewer than four blocks leave the interval unset.
def paired_interval:
  length as $n |
  if $n < 4 then null else
    [null,null,null,null,3.1824,2.7764,2.5706,2.4469,2.3646,2.3060,2.2622,2.2281,2.2010][$n] as $critical |
    (add/$n) as $avg |
    (($critical * ((map((.-$avg)*(.-$avg)) | add / ($n*($n-1)))|sqrt))) as $margin |
    [($avg-$margin),($avg+$margin)] | map(exp|pct)
  end;
def metric($k; $v): {metric:$k,value:$v};
def cost($prefix; $unit; $client; $server):
  metric($prefix+"cpu_"+$unit; $client+$server),
  metric($prefix+"client_cpu_"+$unit; $client),
  metric($prefix+"server_cpu_"+$unit; $server);
# Treat the three successive installed-profile repeats as one observation.
# Each cold/reuse cell uses its own CLI pair per invocation.
def h3_size_metrics:
  if length!=39 or any(.[];
      (.phase|IN("cold","reuse","profile")|not) or
      (.direction|IN("download","upload","duplex")|not) or
      (.mib|IN(8,32,64,128,256)|not) or (.phase=="profile" and .mib!=64) or
      .verified_bytes!=.mib*1048576*(if .direction=="duplex" then 2 else 1 end) or
      .queue_drops!=0 or (.cpu_ms|length)!=3 or
      any(.cpu_ms[]; .total|type!="number" or .<0) or
      any((.setup_ms,.transfer_ms,.launch_ms); type!="number" or .<=0))
  then error("invalid H3 size record") else . end |
  group_by([.phase,.direction,.mib]) |
  if length!=33 then error("incomplete H3 size matrix") else .[] end |
  .[0] as $s |
  if (map(.repeat)|sort)!=(if $s.phase=="profile" then [0,1,2] else [0] end)
  then error("wrong H3 size repeats") else . end |
  ([$s.phase,$s.direction,$s.mib]|join("_")+"_") as $p |
  metric($p+"setup_ms"; map(.setup_ms)|median),
  metric($p+"transfer_ms"; map(.transfer_ms)|median),
  metric($p+"total_ms"; map(.setup_ms+.transfer_ms)|median),
  metric($p+"gbps"; map(.verified_bytes*8/1e6/.transfer_ms)|median),
  (metric($p+"cpu_ms"; map(.cpu_ms[0].total+.cpu_ms[1].total)|median) +
    {coarse:any(.[]; .cpu_ms[0].total==0 or .cpu_ms[1].total==0)}),
  (["client","server","generator"] as $roles |
   range(3) as $i | metric($p+$roles[$i]+"_cpu_ms"; map(.cpu_ms[$i].total)|median) +
      {coarse:any(.[]; .cpu_ms[$i].total==0)});
def measure:
  if $workload=="bulk" and ($route=="h3" or $route=="auto")
    and any(.[]; .h3_pool and (.h3_pool.connections_created!=1 or .h3_pool.streams_reused!=36))
  then error("not a single reused H3 connection") else . end |
  if $workload == "h3-size" then h3_size_metrics
  elif $workload == "short" then
    if (map(.phase) | sort) != ["first","primed","resume","reuse"] or
       (map(.launch_ms)|unique|length)!=1 or
       any(.[]; (.samples|length) != (if .phase=="primed" then
           ([32,([3,((65536/.kib)|floor)]|max)]|min) else 1 end)
           or (.launch_ms|type!="number" or .<=0)
           or (.batch_cpu_ms|length)!=3
           or any(.batch_cpu_ms[];type!="number" or .<0)
           or any(.samples[]; ([.setup_ms,.transfer_ms,.total_ms]|any(.[]; type!="number" or .<=0)) or ((.total_ms-.setup_ms-.transfer_ms)|fabs)>1e-6))
    then error("incomplete short transfer") else . end |
    # A faster first upload can change the cost of the next one, even
    # on the same pair. Sum within a trial before comparing programs.
    map(select(.phase=="first" or .phase=="reuse")) as $pair |
    metric("first_pair_total_ms"; ($pair | map(.samples[0].total_ms) | add)),
    cost("first_pair_"; "ms"; ($pair | map(.batch_cpu_ms[0]) | add);
                              ($pair | map(.batch_cpu_ms[1]) | add)),
    metric("first_pair_generator_cpu_ms"; ($pair | map(.batch_cpu_ms[2]) | add)),
    metric("launch_ms"; .[0].launch_ms),
    metric("first_including_launch_ms"; (.[] | select(.phase=="first") | .launch_ms+.samples[0].total_ms)),
    (.[] | .phase as $p |
      metric($p+"_setup_ms"; (.samples | map(.setup_ms) | median)),
      metric($p+"_transfer_ms"; (.samples | map(.transfer_ms) | median)),
      metric($p+"_total_ms"; (.samples | map(.total_ms) | median)))
  elif $workload == "overlap" then
    if length!=1 or .[0].mib!=512 or
       (.[0].direction!="upload" and .[0].direction!="download") or
       (.[0].samples | map(.kib) | sort)!=[4,64,256,1024,4096,8192,16384] or
       (.[0].overlapped|type!="number" or .<0 or .>7) or
       any(.[0].samples[];
         (.due_us|type!="number" or .<=0) or
         ([.start_delay_ms,.prepare_ms]|any(.[]; type!="number" or .<0)) or
         ([.setup_ms,.transfer_ms,.from_plan_ms]|any(.[]; type!="number" or .<=0)) or
         ((.from_plan_ms-.start_delay_ms-.setup_ms-.prepare_ms-.transfer_ms)|fabs)>1e-6)
    then error("incomplete overlapping transfer") else .[0] end |
    metric("bulk_file_ms"; .bulk_ms),
    (.samples |
      metric("average_setup_ms"; (map(.setup_ms)|add/length)),
      metric("average_transfer_ms"; (map(.transfer_ms)|add/length)),
      metric("average_from_plan_ms"; (map(.from_plan_ms)|add/length)),
      (.[] | metric("file_"+(.kib|tostring)+"_kib_from_plan_ms"; .from_plan_ms)))
  elif $workload == "requests" then
    if (map(.bulk_streams) | sort) != [0,1,4] or any(.[];
        (.bulk_load!="duplex" and .bulk_load!="download" and .bulk_load!="upload")
        or (.request_timing!="regular" and .request_timing!="varied" and .request_timing!="sparse")
        or .requests != (if .request_timing=="sparse" then 120 else 400 end)
        or .window_seconds != 5 or .connections_after_load != 1
        or (.setup_ms|length) != 4
        or (.bulk_load=="download" and any(.bulk_upload_download_bytes[]; .[0] != 65536))
        or (.bulk_load=="upload" and any(.bulk_upload_download_bytes[]; .[1] != 65536))
        or .percentiles != [50,95,99,100]
        or (.bulk_upload_download_bytes | length) != .bulk_streams
        or any(.bulk_upload_download_bytes[];
          length != 2 or any(.[]; type!="number" or .<=0))
        or ((.bulk_upload_download_bytes | flatten | add) // 0) != .verified_bytes
        or .in_window < 0 or .in_window > .started_in_window or .started_in_window > .requests
        or (if $route=="h3" or $route=="auto" then .h3_admitted else .h2_admitted end)
           != 1+.requests+.bulk_streams)
    then error("incomplete scheduled requests") else . end |
    .[] | ("busy_"+(.bulk_streams|tostring)+"_") as $prefix |
    (range(4) as $i | (.percentiles[$i]|tostring) as $p |
      metric($prefix+"setup_p"+$p+"_ms"; .setup_ms[$i]),
      metric($prefix+"first_p"+$p+"_ms"; .first_from_plan_ms[$i]),
      metric($prefix+"complete_p"+$p+"_ms"; .from_plan_ms[$i])),
    (if .bulk_streams > 0 then
      # The sum can hide a slow direction or one poorly served target.
      (.bulk_upload_download_bytes | map(.[0]) | add) as $up |
      (.bulk_upload_download_bytes | map(.[1]) | add) as $down |
      (.bulk_upload_download_bytes | map(add)) as $flows |
      metric($prefix+"bulk_gbps"; .verified_bytes*8/1e9/.bulk_seconds),
      metric($prefix+"upload_gbps"; $up*8/1e9/.bulk_seconds),
      metric($prefix+"download_gbps"; $down*8/1e9/.bulk_seconds),
      (if .bulk_load=="duplex" then
         metric($prefix+"slower_share_pct"; ([$up,$down]|min)*100/.verified_bytes)
       else empty end),
      (if .bulk_streams > 1 then
        metric($prefix+"smallest_to_largest_pct"; ($flows|min)*100/($flows|max))
       else empty end)
     else empty end)
  elif $workload == "paced" then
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
       if length != 3 or (map(.repeat)|sort)!=[0,1,2] or
          any(.[]; (.seconds|type!="number" or .<=0) or
            (.mbit_s|type!="number" or .<=0) or (.file_cpu_s_gib|length)!=2 or
            any(.file_cpu_s_gib[]; type!="number" or .<0))
       then error("incomplete file repeats") else . end |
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
  group_by(.side) | map(sort_by(.copy) | map(.value)) |
  if (map(length)!=[2,2]) or any(.[][]; type!="number" or .<=0) then error("invalid block") else . end |
  map({center:((.[0]*.[1])|sqrt),drift:(max/min),control:(.[1]/.[0])}) |
  {a:.[0].center,b:.[1].center,change:(.[1].center/.[0].center),aa:.[0].drift,bb:.[1].drift,
   a_control:.[0].control,b_control:.[1].control};
def self_comparison($field):
  map(.[$field]|log) as $pairs |
  {change_pct:($pairs|add/length|exp|pct),interval_95_pct:($pairs|paired_interval)};
[inputs | capture("(?:^| )(?:bulk|bulk_cpu|single|file_copy|soak|pacing|paced_reference|scheduled_requests|short_transfer|h3_size|overlap) (?<data>\\{.*\\})$") |
  (input_filename | split("/") | last | split("-")) as $file |
  {block:($file[0]|tonumber),pos:$file[1],side:$file[2][0:1],row:(.data|fromjson)} |
  if $workload=="h3-size" then
    .side as $code | ($ARGS.named.size_key|index($code)) as $arm |
    if $arm==null or .row.block!=.block then error("unmatched size trial")
    else .side=(if $arm<2 then "A" else "B" end) | .copy=($arm%2) end
  else . end]
| group_by([.block,.pos])
| if length != 4*$blocks then error("incomplete trial set") else . end
| if $workload=="h3-size" and
    (any(group_by(.[0].block)[]; (map(.[0]|[.side,.copy])|sort)!=[["A",0],["A",1],["B",0],["B",1]]) or
     any(group_by([.[0].side,.[0].copy,.[0].pos])[]; length!=$blocks/4))
  then error("unbalanced blinded controls") else . end
| if any(.[][]; (.row.route // .row.carrier // $route) != $route)
  then error("unexpected transport") else . end
| (if $workload=="requests" then
    map(.[] | {block,pos,side} + .row) |
    if (map([.bulk_load,.request_timing])|unique|length)!=1
    then error("mixed request plans") else . end
   elif $workload=="overlap" then
    map(.[] | {block,pos,side} + .row) |
    if (map(.direction)|unique|length)!=1 or any(.[]; .rotation!=(.block%7)) or
       any(group_by(.block)[]; (map(.samples|map([.kib,.due_us]))|unique|length)!=1)
    then error("mixed file plans") else . end
   elif $workload=="short" then
    map(.[] | {block,pos,side} + .row) |
    if (map([.kind,.kib,.idle_ms,.reconnect_after_idle,.report,.reliable]) | unique | length)!=1
    then error("mixed short transfer settings") else . end
   elif $workload=="paced" then
    map(.[0] as $r | map(.row) |
      (map(select(.shape))|first) as $plan |
      (map(select(.recovery=="passed"))|first) as $load |
      (map(select(.writes!=null))|last) as $last |
      if $last.writes*$load.block_bytes!=$load.long_bytes or $last.received_bytes!=$load.long_bytes
         or $plan.kib*1024!=$load.block_bytes or $plan.planned_mib!=20*$load.load_seconds
         or $load.concurrency!=16 or $load.timing==null
      then error("inconsistent pacing records") else . end |
      ($r | {block,pos,side}) + $plan + $load.timing +
      {planned_writes:($plan.planned_mib*1024/$plan.kib),writes:$last.writes,
       late_pct:($last.over_5ms/$last.writes*10000|round/100),groups:$last.groups}) |
    if (map([.shape,.kib,.planned_mib])|unique|length)!=1 then error("mixed pacing plans") else . end
   else [] end) as $timing
| any(.[][]; .row.recovery=="passed" and
       .row.short_flows != (4*.row.load_seconds)) as $short_mismatch
# A short file copy may finish within one process clock tick.
| ($workload=="file" and all(.[][]; .row.mib>0 and .row.mib<256)) as $small_file
| map(first as $r | map(.row) | measure + ($r|{block,pos,side}) +
      (if $workload=="h3-size" then {copy:$r.copy} else {} end))
| (($small_file or $workload=="short") and
    any(.[]; (.metric|contains("cpu")) and .value==0)) as $coarse
| ([.[] | select(.metric=="delivered_fraction") | (.value-1) | fabs] | max) as $rate_error
| group_by(.metric) | map(
  .[0].metric as $metric |
  if ($coarse or ($workload=="h3-size" and any(.[]; .coarse or .value==0))) and ($metric|contains("cpu")) then
    if length!=4*$blocks or any(group_by(.block)[]; (map(.side)|sort)!=["A","A","B","B"])
    then error("incomplete CPU samples") else . end |
    {metric:$metric,clock_resolution_limited:true,noisy:true,observations:.,
     paired_change_pct:null,paired_interval_95_pct:null}
  else
    . as $trials | group_by(.block) | map(paired) |
    if length != $blocks then error("missing metric") else . end |
    (map(.change)|median|pct) as $change |
    # Equal weight for each complete block. Keep the historical median too.
    (map(.change|log)) as $ratios |
    (($ratios | add/length)|exp|pct) as $paired |
    (map(.aa)|median|pct) as $aa | (map(.bb)|median|pct) as $bb |
    (map(.a)|span_pct) as $span_a | (map(.b)|span_pct) as $span_b |
    (if $metric|contains("cpu") then 5 else 3 end) as $threshold |
    (if $workload=="h3-size" then
       ($trials | group_by(.side) | map(map(.value)|median)) as $medians |
       {baseline_control:self_comparison("a_control"),candidate_control:self_comparison("b_control"),
        run_median_change_pct:($medians[1]/$medians[0]|pct)}
     else {} end) as $checks |
    ([$aa,$bb,($checks.baseline_control.change_pct//0|fabs),
      ($checks.candidate_control.change_pct//0|fabs)]|max) as $gap |
    $checks +
    {metric:$metric,baseline:(map(.a)|median),candidate:(map(.b)|median),
     paired_change_pct:$paired,paired_interval_95_pct:($ratios|paired_interval),
     median_change_pct:$change,block_changes_pct:map(.change|pct),
     baseline_repeat_gap_pct:$aa,candidate_repeat_gap_pct:$bb,
     baseline_block_range_pct:$span_a,candidate_block_range_pct:$span_b,
     block_drift:(([$span_a,$span_b]|max) > $threshold),
     change_within_repeat_gap:(($change|fabs) <= $gap),
     paired_within_repeat_gap:(($paired|fabs) <= $gap),
     noisy:($gap > $threshold),
     repeat_tier:(if $gap <= (if $threshold==5 then 5 else 2 end) then "tight"
                  elif $gap <= (if $threshold==5 then 10 else 5 end) then "review"
                  else "high variation" end)}
  end
)
| (if $timing[0].bulk_load=="duplex" then 45 else 43 end) as $request_metrics
| if length!=({"bulk":15,"single":19,"file":5,"overlap":11,"paced":5,"requests":$request_metrics,"short":19,"h3-size":264}[$workload])
  then error("incomplete metric set") else . end
| if ($controls|length)!=$blocks+1 then error("missing host reference") else . end
| if $workload=="h3-size" and any($controls[]; ([keys[] | select(startswith("direct_"))]|length)!=15)
  then error("missing direct TCP control") else . end
| ($controls[0] | keys | map(. as $key | [$controls[][$key]] |
    if $key=="file_s" and $workload!="file" and $workload!="overlap" and
       (($timing[0].kind // "") | startswith("file-") | not) then empty
    elif any(.[];type!="number" or .<=0) then error("invalid reference")
    else {metric:$key,samples:.,range_pct:span_pct} end)) as $drift
| {route:$route,workload:$workload,blocks:$blocks,identical_binaries:$identical,
   controls:$drift,measurements:.}
| if $workload=="requests" then
    . + {timing:$timing,late_start_or_finish:any($timing[];
           .started_in_window != .requests or .in_window != .requests),
         queue_drops:($timing|map(.queue_drops)|add)}
  elif $workload=="overlap" then
    . + {timing:$timing,incomplete_overlap:any($timing[]; .overlapped!=7)}
  elif $workload=="short" then . + {timing:$timing}
  elif $workload=="paced" then
    if $rate_error==null then error("missing delivery rate")
    else . + {worst_rate_error_pct:($rate_error*1000000|round/10000),rate_mismatch:($rate_error>0.005),
              short_flow_mismatch:$short_mismatch,rate_review:($rate_error>0.002),timing:$timing}
    end
  else . end
