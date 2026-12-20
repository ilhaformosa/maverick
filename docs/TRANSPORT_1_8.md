# Maverick 1.8.0 transport measurements

Under 100 ms of simulated round-trip delay, paired upload throughput
rose 45.5% and rustls download throughput rose 50.7%. A busy browser
connection also shared capacity more evenly in both directions.
Throughput on an uncapped local socket and CPU during paced traffic are
separate questions. The measurements below use synthetic traffic on
Apple Silicon macOS. No independent device or real network was involved.

[Installed packages](#installed-macos-executables) · [Upgrade decisions](#which-upgrade-makes-a-difference) · [Uncapped transfers](#uncapped-single-transfers) · [Short requests](#request-timing-and-simultaneous-transfers) · [Paced CPU](#cpu-at-a-fixed-offered-rate) · [Mixed load](#combined-local-acceptance) · [Memory and slow readers](#direct-h2-receive-credit)

## How to read the evidence

- Use the official 1.7.0 archive for the control. Keep development
  executables, counters, experiments and published binaries separate.
- Hold reporting options, generator and traffic shape
  constant within a pair except for the chosen change. Reverse the order
  in the next pair. An independent observation is a complete block.
- Keep failures. Use the same binary on both sides to see how large a
  difference can arise without a code change. File copies include a
  destination sync. The OS can cache the source and destination.
- See [repeat variation](LOCAL_VALIDATION.md#reading-a-comparison),
  [request timing](LOCAL_VALIDATION.md#scheduled-short-requests) and
  [host buffer pressure](LOCAL_VALIDATION.md#diagnosing-socket-memory-pressure).
  The original unrestricted test writers caused incomplete runs.
  Changing their buffer budget changes the workload.

## 1.8.0 release build against the 1.7.0 package

The reference was the verified 1.7.0 macOS executable. The new program
was a local release build with the same product features. Neither
executable contained profiling counters or experimental settings.
The executables and each driver were checked before and after measurement.
Both endpoints ran the named version except in the upgrade table.

For the paired results, one block runs the reference twice and the new
program twice, in ABBA or BAAB order. The next block reverses the order.
Use one score per trial, taking the median when a trial contains three
repeats. The two version columns give medians of those scores. The
change is the geometric mean of the within-block ratios. The 95% interval
resamples whole blocks 9,999 times. These intervals describe this
sample and cannot remove drift on a shared host.

### Which upgrade makes a difference

The local relay added 100 ms of round-trip delay. Each row shows
medians over four blocks, in Mbit/s. Each first transfer uses a fresh
connection and a fresh stream. Each active direction transfers 48 MiB.

| Workload | Both 1.7.0 | Client only updated | Server only updated | Both 1.8.0 |
|---|---:|---:|---:|---:|
| Browser upload | 238 | 237 | 353 | 346 |
| Rustls download | 235 | 346 | 232 | 352 |
| Browser duplex total | 455 | 449 | 645 | 637 |

The first upload, download and duplex total improved by 45.5%, 50.7%
and 39.5% respectively in the paired comparison with both ends upgraded.
The first two changes followed the receiving endpoint. With four
simultaneous transfers sharing the 48 MiB, the last stream finished
sooner in all four blocks for each workload. Median times at the last
target fell from 836 to 597 ms on upload, 924 to 612 ms on download
and 732 to 550 ms for duplex. A later bulk transfer alongside twelve
short exchanges kept the 95th-percentile short-request time within
2% of the reference in the paired comparison. These are results for a
delayed local byte stream. They do not predict Internet throughput.

### Uncapped single transfers

| Direct H2, browser profile | 1.7.0 | 1.8.0 | Change | 95% interval |
|---|---:|---:|---:|---:|
| 256 MiB download, Gbit/s | 18.81 | 18.97 | +1.97% | −0.82 to +5.08% |
| 4 GiB download, Gbit/s | 18.88 | 19.36 | +2.40% | +0.57 to +4.31% |
| 4 GiB download, combined CPU s/GiB | 0.886 | 0.873 | −2.34% | −3.65 to −1.07% |
| 1 GiB upload, Gbit/s | 19.35 | 19.05 | −0.59% | −2.61 to +1.26% |
| 1 GiB each way, total Gbit/s | 19.47 | 19.32 | −1.11% | −2.07 to −0.10% |
| 256 MiB file, Gbit/s | 17.96 | 17.95 | +1.59% | −0.68 to +3.86% |
| 256 MiB file, ms | 119.57 | 119.63 | −1.56% | −3.71 to +0.68% |

All seven rows use eight blocks. A calibration block with 1.7.0 on
both sides had an apparent +2.07% change on the 4 GiB download and
−3.35% on the 256 MiB file. For the 4 GiB comparison above, the median
within-version gaps were 3.30% and 3.31%. At 1 GiB in both directions
they were 1.37% and 2.30%. Even the signed intervals in the table come
with effects smaller than normal repeat variation. The data do not
establish a consistent change to uncapped speed.

At 4 GiB the 1.8.0 client used about 0.44 CPU seconds/GiB and the
server 0.43. The median ratio to a direct socket in the same trial
was 38.8% at 4 GiB and 42.4% at 256 MiB. For a 256 MiB file the ratio
was 59.4%. In the four blocks that also included a 1 GiB file, median
times were 449 and 442 ms. The new program reached 19.45 Gbit/s,
60.8% of direct. File timings include destination sync. The filesystem
can still cache both source and destination.

At 100, 500 and 1,000 Mbit/s source limits, 32 MiB downloads reached
99.99%, 99.95% and 99.57% of same-trial direct in one block. At 2.5,
5 and 10 Gbit/s, 128 MiB downloads reached 99.87%, 99.90% and 99.85%
of same-trial direct over eight blocks. Results at the lower limits
are a delivery check. One block cannot establish a small difference.

### Request timing and simultaneous transfers

Use the [scheduled request comparison](LOCAL_VALIDATION.md#scheduled-short-requests).
Each five-second window includes 400 independently scheduled exchanges.
The following four-block comparison uses the browser profile. Each
block centers the two trials of a version using their geometric mean.
The table gives the median of those centers for first byte, completion
and bulk throughput. The last column is the single slowest completion
over all eight trials of a version. Latencies start at the scheduled
time, including the wait to submit.

| Busy duplex streams | Version | First byte p95, ms | Completion p95, ms | Completion p99, ms | Total Gbit/s | Worst, ms |
|---:|---|---:|---:|---:|---:|---:|
| 0 | 1.7.0 | 4.80 | 4.80 | 6.40 | — | 27.53 |
| 0 | 1.8.0 | 4.72 | 4.73 | 5.78 | — | 23.76 |
| 1 | 1.7.0 | 35.09 | 35.09 | 36.89 | 18.78 | 77.49 |
| 1 | 1.8.0 | 27.49 | 27.49 | 33.61 | 18.32 | 61.14 |
| 4 | 1.7.0 | 41.18 | 41.31 | 46.16 | 16.61 | 74.58 |
| 4 | 1.8.0 | 28.08 | 28.22 | 30.19 | 16.54 | 50.86 |

All 19,200 requests finished inside the window. With one or four busy
streams, completion p95 fell in all four blocks. The median paired
changes were −22.58% and −30.65%. The same-version repeat gap for the
new program reached 33.71% with one busy stream and 8.13% with four.
The four-stream comparison gives stronger evidence. With four streams
the smaller direction's share rose from 42.08% to 48.50%. Download
rose from 6.98 to 8.00 Gbit/s and upload fell from 9.57 to 8.50.
With one busy stream upload rose from 9.00 to 10.03 Gbit/s and download
fell from 9.68 to 8.27. The smaller share held near 45%.

A diagnostic driver also measured CPU and per-stream delivery with two
and eight busy streams. Across six four-run blocks per load the median
rate in the slower direction rose from 7.67 to 8.83 Gbit/s at two
streams and 7.04 to 7.45 at eight. With eight, the median ratio of the
least to the most bytes delivered by any stream was 98.8% on 1.8.0.
The worst was 95.9% on both versions.

The rustls profile had different tradeoffs. In two blocks with four
busy streams, the slower direction rose from 4.59 to 8.20 Gbit/s,
aggregate throughput fell about 5% and combined CPU per GiB rose about
8%. The lowest ratio across targets was 76%, down from 91%. With one
busy stream, the median completion p99 rose from 26 to 44 ms. Within
each version, repeat gaps in that percentile exceeded 80%. Keep these
exceptions visible. The two blocks do not establish a general change.
All 25,600 requests in the additional tests finished within the window.

### CPU at a fixed offered rate

For each of four blocks, send 20 MiB/s in 16 duplex streams, plus
four short requests per second, in each of four trials. With natural
64 KiB timing, all 16 trials delivered exactly 600 MiB and 120 short
requests and drained. Combined CPU medians were 4.167 and 4.175 ms/MiB.
The paired increase was 1.54%, with all four blocks higher. Repeat
gaps were 2.01% and 5.54%. Generator CPU rose 1.46%. These samples
do not demonstrate a stable CPU reduction.

A separate replay of four 12-second schedules measured 3.98 and
3.93 ms/MiB, with a paired 1.63% reduction in calls to the OS. In
six-second clustered 4 KiB trials CPU fell by 7.26%, generator CPU
fell by 5.96%, and OS calls rose by 4.74%. Four writes per trial
started after the nominal end. The operation count was fixed even
when those 64 writes across 16 trials started late. All bytes were
verified. Use the timed runs for delivery claims.

The observer's median CPU time was about 0.06% of elapsed time in the
lightweight sampling runs. Temperature and memory pressure stayed
nominal and no paging or further network allocation denials were
recorded. The ordinary forwarder's slowest run took 52% longer than its
fastest across 36 reference samples. Host CPU ticks did not advance
during four short reference calls, so their utilization is unknown.
Keep small effect estimates in perspective even on an apparently idle
machine.

## Combined local acceptance

All four configurations, loopback load, mixed traffic, recovery and
idle checks finished within 2,982 seconds including review. The paced
part used 16 duplex streams totaling 20 MiB/s plus four short requests
per second. Each column of intervals omits setup, the first partial
sample and drain. The denominator for an interval is payload started
during it. The whole-run figure uses all delivered long-flow bytes.
CPU values are ms/MiB and the proxies exclude the separate generator.

| Route | Seconds | MiB delivered | Short requests | Both proxies | Proxy intervals | Generator intervals |
|---|---:|---:|---:|---:|---|---|
| H3 | 720 | 14,400 | 2,880 | 4.76 | 5.07 / 4.77 / 4.43 | 2.61 / 2.41 / 2.19 |
| Automatic | 600 | 12,000 | 2,400 | 5.16 | 4.49 / 5.30 / 5.67 | 2.32 / 2.81 / 3.19 |
| H2 | 360 | 7,200 | 1,440 | 5.08 | 4.81 / 5.08 / 5.52 | 3.25 / 3.40 / 3.79 |

H2 ended about 15% higher than it started. Over the same intervals the
generator rose about 17%. Automatic also rose and H3 fell. Each route
ran at a different time. In an earlier complete pass, before the final
duplex scheduling change, H2 used 5.61 ms/MiB, automatic used 7.45,
and H3 used 6.79. In that pass H2 peaked in the middle. The H3 path
did not change between these checks. Keep both results and compare
the generator, send timing and same-program controls before attributing
a change to proxy code.

The highest sampled sums of client and server resident memory were
49.22, 52.28 and 37.78 MiB in table order. All three returned to zero
active connections, flows and pre-authentication requests at idle.
In a separate 180-second mixed window for each route, the target and
application received all 180,000 UDP messages per route. Each window
also delivered 1,453 TCP replies. H2 used the reliable path. H3 and
automatic used native UDP. No queue drops or additional system network
allocation denials were recorded. All three rounds of congestion, path
change, restart and suspension checks passed. Idle applications
reconnected. These tests cannot establish loss-free operation at higher
rates or on a remote network.

## Installed macOS executables

These results compare the qualified macOS executable for
[1.8.0](releases/v1.8.0.manifest) with
[1.7.0](releases/v1.7.0.manifest). The published file hashes matched the
qualified ones. The local development build used earlier in this report
was separate. The two comparison periods are independent and should not
be combined into a single average.

The first eight blocks alternated ABBA and BAAB. Each trial used the
native profile, a separate long-stream comparison and a 256 MiB file
with sync and verification. CPU at 4 GiB covers both proxies. The
interval uses whole blocks.

| Workload | 1.7.0 | 1.8.0 | Paired change | 95% interval |
|---|---:|---:|---:|---:|
| H2 64 MiB download, Gbit/s | 18.39 | 17.63 | −5.80% | −8.47 to −2.78% |
| H2 4 GiB download, Gbit/s | 18.33 | 18.20 | −0.30% | −1.83 to +1.22% |
| H2 4 GiB download, CPU s/GiB | 0.914 | 0.919 | +0.16% | −1.10 to +1.48% |
| H2 1 GiB upload, Gbit/s | 18.34 | 18.17 | −0.11% | −2.62 to +1.99% |
| H2 1 GiB each way, total Gbit/s | 18.80 | 18.74 | −1.54% | −3.61 to +0.36% |
| H2 file, Gbit/s | 17.68 | 17.78 | +1.06% | −3.06 to +4.62% |
| H3 64 MiB download, Gbit/s | 16.02 | 15.52 | −2.83% | −5.18 to −0.43% |
| H3 4 GiB download, Gbit/s | 16.02 | 16.12 | +0.55% | −0.42 to +1.49% |
| H3 file, Gbit/s | 16.38 | 16.95 | +1.60% | −1.16 to +3.78% |

Seven of eight H2 blocks had slower 64 MiB downloads. The 1.7.0
repeat gap was 9.65%, compared with 1.79% for 1.8.0. Even with
1.7.0 in both roles, a calibration block showed an apparent +4.24%.
A second comparison isolated the 64 MiB profile, mixed client and
server versions, repeated the same pair and tested both programs
with an explicit single worker. Each combination occupied every
position once across eight blocks.

With both ends upgraded, the second comparison gave 18.83 to 18.88
Gbit/s and a paired +1.34% (−2.54 to +5.22%). Changing just the
client or just the server did not reproduce a consistent slowdown.
With one worker specified, the change was +1.35% (−5.47 to +9.79%).
The [two hosted comparisons](LOCAL_VALIDATION.md#comparison-of-the-actual-executables)
and the first local result remain evidence of risk on short transfers.
A stable cause has not been isolated.

The H2 4 GiB and file rates reached 37.6% and 59.6% of direct throughput,
using the medians of same-trial ratios. In a separate four-block
paced comparison the two programs used 4.32 and 4.36 ms/MiB. The combined
paired change was +0.20% with repeat gaps of 4.39% and 3.31%. All 16
trials delivered 600 MiB and 120 short requests each. The thermal
state and memory pressure remained nominal. There were no additional
system network allocation denials during this local comparison.

## Development experiments

The rest of this report describes how the design was selected. Some
experiments used earlier builds, extra counters or deliberately
different scheduling. Use the installed executables above when
comparing released versions.

### Separating traffic shape from program age

Use the verified 1.7.0 executable for both ends. With 16 bidirectional
streams, four additional requests a second and 20 MiB/s total long-flow
traffic, the time spent on the same data depended strongly on when it
arrived. These are medians from four six-second windows per cell, with
64 KiB writes and the route order reversed on the second pass. All 16
streams stayed on one outer connection. The clocks cover the two
proxies and exclude the generator.

| Proxy CPU, ms/MiB | Together | In groups | Evenly offset |
|---|---:|---:|---:|
| H2 | 5.41 | 6.75 | 9.96 |
| H3 | 7.03 | 8.80 | 14.23 |
| Automatic | 7.10 | 8.53 | 14.53 |

Scheduling all writes together reduced the number of wakeups but made
the generator miss more start times by over 5 ms. Even spacing made
the two H2 proxies switch tasks about 70 times per MiB, up from 22.
Neither pattern represents all applications. No result here substitutes
for the natural delivery schedule in the combined check.

Four separate H2 sequences kept the same streams, replaced just the
application streams, restarted the client, or replaced both proxy processes.
Each sequence used all four changes in different orders and allowed a
warm interval before measuring again. Restarting both endpoints changed CPU by a median of
−0.5%, ranging from −13.4% to +25.5%. Restarting just the client gave
+1.5% (−7.6% to +47.8%). The generator and proxy CPU times moved
together across the 34 seven-second intervals per pattern, with
correlations of 0.94 (together) and 0.95 (offset). Instructions per MiB
varied much less. The samples do not establish a program cost that grows
with connection age or a benefit from periodic reconnects. Do not
subtract the generator difference from the proxy result.

Holding the event rate at 320 writes per second while raising the write
size from 4 to 64 KiB raised the payload rate from 1.25 to 20 MiB/s.
H2 CPU rose from about 102 to 165 ms per second. Fixed per-event costs
explain why the same comparison looks much worse in ms/MiB at low rates.

### An apparent CPU win that did not hold up

In a later screen, the same H2 control ran 16 offset streams with
64 KiB writes, four short requests per second and 100 MiB of verified
data per five-second interval. The application and the proxy used
separate processes. Their counters moved together within a few minutes.

| Control interval | Proxy CPU ms/MiB | System portion | Million instructions/MiB | Generator CPU ms/MiB | Host busy |
|---|---:|---:|---:|---:|---:|
| First | 6.34 | 3.84 | 11.04 | 3.28 | 11.7% |
| Second | 9.03 | 6.38 | 11.23 | 4.15 | 10.0% |
| Third | 8.66 | 5.95 | 11.01 | 4.01 | 9.1% |

An alternative measured 6.08 against 9.03 in the second interval.
Other implementations also measured near 6 in that block before the
control ran last. In the following block even the alternatives became
more expensive. A lower overall busy percentage by itself is an
inadequate readiness check. Preserve these samples, compare the
traffic generator and system time as well as instructions, and avoid
crediting a change to code when the whole schedule shifts.

## Why equal bytes did not settle the CPU question

A separate comparison against 1.7.0 alternated the two versions in
four-run blocks. The initial build had the new receive credit, the
Apple Silicon read buffer and the 31-task interval. It still used the
previous local send queues. The timing includes both proxies, setup,
cancellation and recovery through drain. The 15-second idle check is
outside the CPU interval. Each sample lasted 30 seconds under load with
16 duplex flows and 120 additional requests. The largest error in
offered long-flow bytes was 0.0026%. There were no queue drops.

| Traffic | Blocks | 1.7.0 ms/MiB | Initial build | Paired CPU | Generator CPU |
|---|---:|---:|---:|---:|---:|
| H2 natural, 64 KiB | 4 | 4.39 | 4.57 | +6.46% | +5.72% |
| H2 synchronized, 64 KiB | 2 | 4.31 | 4.31 | −0.60% | +1.09% |
| H2 in groups, 4 KiB | 2 | 18.31 | 17.67 | −4.45% | −1.64% |
| H3 natural, 64 KiB | 2 | 5.63 | 6.18 | +3.84% | +4.63% |

Natural H2 CPU rose in all four blocks. The candidate's median gap
between two runs of the same program was 11.73%. Its writes occupied
about 30% more distinct milliseconds. The correlation between proxy and
generator CPU was 0.987 across those 16 trials. Equal totals did not
mean equal work. A host CPU counter also failed to advance during one
0.55-second reference. Its utilization is unavailable.

To test timing directly, a diagnostic driver recorded eight synthetic
schedules, four per version. Each schedule contained both directions of
16 streams for 12 seconds. It replayed the 3,840 write times against
eight combinations of programs and worker settings, including a repeat
of the same build under another label. All 64 replays delivered 240 MiB
and 48 short requests each. The median trial's 95th-percentile start
error was 3.14 ms. Replaying a planned time cannot guarantee the exact
same instant at the socket.

The old and initial builds used 4.36 and 4.37 ms/MiB. The paired
change was +0.61% (95% block interval −1.05% to +2.39%), smaller than
the 1.18% median repeat gap. Calls to the OS declined by 3.39% across
the eight blocks, about 103 to 99 per MiB. In a separate clustered
4 KiB test, 236 of 1,966,080 writes started after the nominal endpoint.
All bytes were checked, including late starts. CPU fell by 4.25%, while
the number of system calls rose by 4.52%. This diagnostic finished
its fixed work and cannot substitute for a timed delivery test.

## Cost of moving data through H2

Two endpoints each have to keep up. At 23 Gbit/s on one fully occupied
worker each can spend at most 0.373 CPU seconds per GiB. At 25 Gbit/s
the budget falls to 0.344. The 1.7.0 package used 0.419 on the client
and 0.407 on the server in the previous 4 GiB download. Saving all of
the message parsing cost on just one side could not close both gaps.

Diagnostics used separate builds with temporary counters. Time-based
stack samples attributed about 45% of the 1.7.0 download samples at
both endpoints to socket reads and writes. TLS accounted for about
30% and copying for 14–16%. At 4 KiB in groups, socket reads and
writes accounted for about 60–67%. These approximate leaf samples
include time in system calls. They cannot predict the benefit of
removing a layer. A shorter cycle profile was a cross-check only.

At about 20 MiB/s duplex with 4 KiB writes, the H2 browser client read
about 128 application chunks and emitted 257 TLS records per combined
MiB. The opposite direction used about 90 server TLS records. Each
endpoint made about 128 large scratch allocations per MiB. In a separate
five-second offset run, letting small reads share unwritten space in
the preceding allocation reduced full buffer allocations from roughly
12,800 per endpoint to 51 and 40. A reference held by H2 prevents
reclaiming its bytes. This optimization does not combine writes by
delaying requests. Reusing the tail on every read also raised bulk
upload cost in the screening test. Limit the change to small reads
after waiting for data.

The existing client groups up to four validated response messages in
sixteen slices. A complete short TCP payload can use the same checked
path. Retaining incomplete fragments across calls saved about 1% on
downloads in screening. It needed additional state and a separate
fallback for exceptional messages. Keep the normal decoder for an
unfinished suffix. The server keeps the pending target write inside the
relay and resumes it across turns until completion or cancellation.

| Connection experiment | Observation | Decision |
|---|---|---|
| Replace generic TCP splitting, change reservation checks or rework relay timers | No convincing end-to-end improvement in the four-block screen | Keep the existing control flow |
| Replace the server pipe with one bounded copy | Browser download changed by less than 0.1% over six blocks | Keep the bounded 128 KiB pipe |
| Drive server encryption from the H2 task | About 2% higher duplex rate with higher CPU in the small-write comparison | Keep independent write progress and the existing deadlines |
| Pass all client writes through a second 128 KiB pipe | About 10% fewer calls for clustered 4 KiB writes, about 11% more CPU on bulk upload | Reject this tradeoff |
| Separate the application socket from the connection worker on both ends | About 39–49% lower download rate and 88–106% more CPU | Reject additional workers |

These screening results compare experimental settings within the same
build. They are not release speed comparisons. Fixed options, diagnostic
branches and temporary counters used to select implementations do not
belong in the CLI.

For the raw path controls, one 1 GiB application download through the SDK
reached about 22–23 Gbit/s with the browser profile. It skipped one local
TCP handoff. An SDK host that already owns the bytes may benefit, but it
is a different application boundary. In separate forwarding controls the
rank of plain TCP, TLS and H2 depended on buffering and task structure.
Do not subtract those rates to estimate a removable protocol cost.

Another experiment read beyond one message to see whether input was
still ready. With 64 KiB application writes, one byte of headroom cut
calls to the OS by about 19% on the synchronized schedule and 10% on
the offset schedule in four blocks. The CPU changes were +0.1% and
−5.5%, respectively. Combining both messages in one submission lost
about 9% on average, with lower download throughput in all six blocks. A version
that checked several ready TCP requests per H3 turn also saved some
system calls, but all four grouping strategies used more CPU with
offset 4 KiB writes. Keep the independent stream and packet scheduling.

One byte of extra room cut calls 10.9% at exactly 65,536 bytes in a
second test. At 65,535 and 65,537 bytes the reductions were only 1.2%
and 0.5%. The control drift above makes the corresponding CPU savings
uncertain. The release keeps the original read limits.

One client prototype let small writes share a buffer until the end of
the current connection turn and flushed large writes directly. Upload
throughput rose 3.6% over six blocks. When a single large transfer
shared the connection, the geometric mean of the four changes in
95th-percentile short-request completion time was **+31%**. With four
large transfers the direction reversed. All 16,000 requests across the
five tested options finished within their windows. The additional
buffering did not qualify.

A separate isolated control sent the same application bytes through
the same H2 and TLS stack in two processes. Both versions used the same
19 bytes of overhead per message, chunk sizes, flow control, buffering,
socket interfaces and end-to-end integrity checks. One used precomputed
headers and known message lengths. The other generated the headers and
checked the message format. In eight pairs per profile and direction
the checked browser download rate changed by −1.37% (a block bootstrap
interval of −3.05% to +0.34%), and the combined CPU cost by +1.07%
(+0.26% to +1.93%). The other three rate differences were within 0.6%.
This measures the incremental work on known messages. Both sides still
pay for H2 and TLS. It does not establish the cost of replacing either
library. Neither a replacement protocol nor a platform-specific kernel
TLS path has a demonstrated end-to-end gain here.

## Why the total rate is insufficient

Each scheduled trial opens 400 independent 4 KiB echo requests within a
five-second window. A late reply cannot postpone the next start. On the
first build, all 19,200 H2 requests arrived in the window. The slowest
completion with a single busy stream took 75.2 ms, compared with
52.8 ms in 1.7.0. The 95th percentile fell in all four blocks. A lower
percentile does not bound the maximum. The rustls H2, H3 and automatic
routes delivered another 7,200 of 7,200 on time.

With four competing streams the first build lost 19.78% of aggregate
rate in one block. To investigate, eight balanced blocks tested both
versions and mixed endpoints with the same scheduled traffic. Across
the blocks that first build lost 4.61% of the aggregate rate, while
95th-percentile request time fell by 21%. Using the earlier event
interval alone did not recover bulk throughput.

Reducing queued sends per stream from roughly six ordinary messages to
two improved the four-stream rate by 3.58% and 95th-percentile
completion by 16.95%. It also cut a single upload by 4.25%. Allowing a
full MiB of reads before yielding raised aggregate rate by 10.11% but
increased request time at the 95th percentile by 58%. Neither setting
qualified.

Another candidate limited both local send queues to four ordinary
messages. The four-stream total returned to within a percent of 1.7.0.
All 51,200 short requests in the browser-profile comparison completed
in the window. Yet when eight streams ran flat out, median download
share dropped from 47.3% to 20.4%. The least-served target received as
little as 75% of the busiest target's bytes. Report each direction, the
smaller share and the range across streams separately.

### Sharing the connection in both directions

A full H2 output pipe makes the order of work important. If the
connection runs again before the writer drains the previous batch,
another burst of uploads can advance while downloads wait. An experiment
that always cut the read turn in half also reduced single upload rate by
4.5%. A larger pipe used more memory per connection.

On direct H2 connections on Apple Silicon the server polls the output writer
first. When the pipe cannot accept a write, H2 uses the pipe's
128 KiB capacity as its read budget before yielding. A read can cross
that boundary. The usual 256 KiB turn returns after the yield or when a read
has to wait. Writes are still bounded by the same deadline. Each side
has room for six ordinary outgoing messages per stream. The client
aligns the send limit to avoid a partial seventh message. This local
queue is separate from the receive window that the peer sees.

In the screen, 16 approaches and then 12 combinations ran six blocks
each with one, four and eight busy streams. All 201,600 short requests
completed within their windows. The release comparison above uses a separate
build without the switches used for that screen.

## Local delay and stalled readers

The relay delayed the encrypted byte stream in each direction. It
did not reproduce remote TCP congestion control or Internet loss.
The main grid used one outer H2 connection and 48 MiB per direction
in four blocks, reversing delay order on alternate blocks. The
browser-profile receive settings stayed at 6 MiB for one stream and
15 MiB for the connection. The table
measures a single upload with two **server** receive limits.
Timing starts after both the connection and the flow have opened.

| Added round-trip delay | 4 MiB per stream | 6 MiB per stream |
|---|---:|---:|
| 0 ms | 20.36 | 20.38 |
| 2 ms | 4.71 | 6.74 |
| 10 ms | 1.70 | 2.42 |
| 20 ms | 0.93 | 1.43 |
| 50 ms | 0.41 | 0.66 |
| 100 ms | 0.22 | 0.35 |

Rates are median Gbit/s for a single upload. At 100 ms the paired
change was +54.8%. The browser download control changed by less than 1%.
With four uploads and 4 MiB per stream, reducing the connection limit
from 8 to 4 MiB cut aggregate throughput by about 46%. The two limits
affect different workloads.

Two paused destinations also showed why the 6 MiB single-stream test
cannot decide a default. At 8 MiB shared, both an existing 4 KiB
exchange and a fresh request could wait until those readers resumed.
The original 4 MiB per stream could also exhaust an 8 MiB limit. Each
reader eventually verified all 28 MiB, the direction close and the
reply in the other direction. A completed transfer alone would miss
this interruption.

### Direct H2 receive credit

A new direct server connection starts with 8 MiB total and 3.875 MiB per
request. When one authorized, admitted TCP upload reaches 1 MiB, the
server tries once to increase the stream window to 6 MiB and the
connection window to 12.25 MiB. The difference leaves 256 KiB after
two full windows. The grant applies to the connection, including later
requests. It still requires authentication and admission on each stream.
The server neither waits for a free slot nor retries a pending HTTP/2
settings change. Existing traffic continues with the smaller limits in
either case.

Each increase costs 4.25 MiB of possible outstanding credit. At most 15
active H2 connections on a server can take the increase at once, or
63.75 MiB in total. Closing a connection releases the slot. The cap applies to
extra credit. Buffer overhead, existing capacity, TLS, TCP and
memory in the applications are separate. Small requests and downloads
alone cannot trigger it. For direct downloads, the rustls client allows
6 MiB per stream and 12.25 MiB per connection from the start. The
browser profile keeps its 6 and 15 MiB settings. The protected and
fronted paths keep their earlier windows.

An early trial with four blocks showed why it matters to record each
target separately. The ratio of the shortest to the longest upload
duration at 100 ms could fall from 0.84 to 0.65. Even so, every paired
two- and four-upload comparison at both 20 and 100 ms finished sooner
at the slowest target. A policy that reduced all stream windows when
new requests arrived cut the companion bulk rate to 174 Mbit/s.
That policy did not qualify.

With two slow uploads in the candidate, all 32 probes completed before
the targets resumed. This included simultaneous stalls and a second
target arriving later. The same 32 probes with two stalled rustls
downloads also finished before resume. Two stalled uploads used about
22–23 MiB of sampled server memory with the larger allowance. Three
stopped readers can still consume all credit. All 16 probes per direction
then had to wait. The tests confirm recovery after readers resume.
A receiver that never drains still depends on cancellation and deadlines.

The integration test also measured actual HTTP/2 send credit using a
fresh request, first below the threshold and then after a 1 MiB upload.
All 15 grants fit. A sixteenth connection still delivered its data
on the smaller window. After one granted connection closed, a new
seventeenth connection got the larger window. All connections drained.
