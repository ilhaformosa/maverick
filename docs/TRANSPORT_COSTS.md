# H2 and H3 transfer costs after 1.8.0

The [short transfer investigation](SHORT_TRANSFERS.md) separates work
after an idle period from continuous delivery. This study uses 1.8.0
as the reference for new work. Unless stated otherwise the results
come from one shared Apple Silicon host, local test builds and
synthetic local traffic. The packaged controls were verified separately.
Independent devices and real networks remain untested.

**Decision.** Keep the 1.8.0 data path. The strongest small change
made two and four parallel downloads consistently faster, but
occasional short requests on the same connection took substantially
longer. Isolated reductions in TLS records and system calls also
failed to translate into stable savings for a paced CLI pair. The
SDK can avoid an application socket when the caller owns the stream.

* [Baseline and cost of a GiB](#baseline-and-calibration)
* [Connection age and send timing](#does-the-same-work-grow-more-expensive-over-time)
* [Socket, TLS and H2 work](#what-limits-local-h2-delivery)
* [High-rate delivery](#uncapped-single-stream-experiments)
* [Scheduling and the independent check](#scheduling-work-inside-a-connection)
* [SDK integration](#caller-owned-io)
* [Independent package results](#independent-check-of-the-published-packages)
* [Combined load and recovery](#combined-local-check)
* [Checking the comparisons](#verifying-the-comparison-tools)
* [Native checks](#reading-the-native-checks)
* [Decision criteria](#what-would-justify-another-change)

## Reading the comparisons

For speed, a positive change favors the change under study. For time,
CPU or calls, a negative change favors it. The CPU total covers both
proxy processes unless indicated. CPU seconds count work on the
processor. Elapsed time measures how long the caller waited. When
both endpoints are active, the former can be nearly twice the latter.

A block runs all choices close together. For comparisons in this
study we center repeats on each side with the geometric mean, divide
within a block, then give each log ratio equal weight. For eight or
more blocks, the 95% intervals use 9,999 resamples of whole blocks.
The [comparison script](LOCAL_VALIDATION.md#reading-a-comparison)
uses a t interval instead. Neither interval corrects for trying
many alternatives. We use the screens to select and reject approaches.
A different build, independent workload and identical-program control
matter more than the best result from a screen.

The test programs verified identity before and after comparisons and
checked delivery and process exit. Trials ran serially. We used a
private lock and measured host activity outside the timed inputs.
We tracked thermal state, memory pressure, swap, disk activity,
network allocation denials and overall host CPU. The monitor cannot
reserve processors, attribute every scheduling delay or separate all
other work on the machine. The two macOS process accounting
interfaces agreed to the displayed precision on all 16 large H2
downloads below. They can share the same underlying counters. We
also retained process runnable time. This does not isolate the wait
for any particular relay task. We used the system thermal state
without access to individual core temperatures.

For a small claim, look for same-program differences within 2% for
speed or 5% for sustained CPU. Review values up to 5% and 10%
respectively. Larger differences cannot support a small performance
claim. For pacing, review a delivery error above 0.2% and flag one
above 0.5%. Check each planned short request separately. Keep
incomplete and disturbed runs visible even when they preclude a
timing comparison.

## Baseline and calibration

Every row below comes from eight blocks with a fresh pair for each
route. A 64 MiB download after a 400 ms pause and a 16 MiB duplex
transfer preceded the large cases. Two labels used the identical H2
program. The table pools the 16 observations from those two labels
for H2 and uses the median for each route. Rates are decimal Gbit/s.
For duplex, the size is per direction and the rate is the sum. File
time includes sync. OS caching remains possible.

| Transfer | Direct | H2 | H2 rustls | H3 | Auto | H2 CPU s/GiB |
|---|---:|---:|---:|---:|---:|---:|
| 4 GiB download | 51.66 | 20.77 | 20.57 | 17.12 | 17.17 | 0.818 |
| 1 GiB upload | 48.55 | 20.70 | 20.26 | 17.06 | 17.23 | 0.803 |
| 1 GiB duplex | 52.96 | 20.47 | 19.78 | 18.01 | 18.16 | 0.813 |
| 256 MiB file download | 32.56 | 20.83 | 20.48 | 17.63 | 18.10 | 0.745 |

At 100, 500, 1,000, 2,500, 5,000 and 10,000 Mbit/s source limits the
median H2 share of same-block direct delivery was 99.57–99.95%.
The first three rates used four blocks. In those blocks a separate
1 GiB file download reached 21.59 Gbit/s with H2 and 34.15 direct.
Four simultaneous streams shared one outer connection. Aggregate H2
rates were 17.70 down, 20.23 up and 19.70 duplex. These tests use
[bounded test send buffers](LOCAL_VALIDATION.md#diagnosing-socket-memory-pressure).

The first H2 label appeared 3.16% faster for 4 GiB downloads than
the second label, with the difference in the same direction in
seven of eight blocks. A bootstrap interval of +1.16 to +5.49%
excluded zero despite identical executables. The eight blocks did
not complete two full six-position rotations. Neither an interval
alone nor a faster absolute result qualifies a small improvement.

### How much work would have to go away?

The following H2 medians use the same 16 measurements as the rates
above. Every column is per GiB delivered. The two endpoint columns
include system CPU, which is also shown separately for the pair.
Columns are summarized independently. They need not add exactly.

| Transfer | Client CPU s | Server CPU s | System CPU s | Billion instructions | Billion cycles | Unix calls | Context switches |
|---|---:|---:|---:|---:|---:|---:|---:|
| Download | 0.413 | 0.406 | 0.364 | 9.33 | 2.62 | 43,059 | 753 |
| Upload | 0.391 | 0.414 | 0.370 | 8.99 | 2.54 | 60,012 | 2,020 |
| Duplex | 0.394 | 0.418 | 0.352 | 9.00 | 2.57 | 54,360 | 1,696 |
| File download | 0.378 | 0.369 | 0.330 | 9.35 | 2.65 | 43,740 | 736 |

At 23 Gbit/s, one GiB takes 0.3735 seconds. A single worker at each
end could consume at most that much CPU per GiB. Even with perfect
overlap and no waits, download would require about 9.5% less client
CPU and 7.9% less server CPU in **this** comparison. At 25 Gbit/s
the reductions would be 16.7% and 15.3%. On upload the server alone
would need 9.8% and 17.0% respectively. These are necessary savings
on this host at this speed. They are not portable predictions.

Relative to direct, centering both H2 observations inside each
block gives 39.4% for download and 64.6% for files. The ratios of the
separate medians are 40.2% and 64.0%. Taking 85% of the direct
download median would require about 43.9 Gbit/s. Even the simple
two-process TCP control below fell well short of that rate.

## Where the work occurs

One GiB in each direction, 12 blocks per direction. Every control
ran at every position. The client and server used separate processes
and one network worker each. The generator remained separate. The
SDK case used caller-supplied verified I/O inside the client instead
of the local application socket. The table uses medians with the
browser TLS profile where applicable.

| Path | Down, Gbit/s | Up, Gbit/s |
|---|---:|---:|
| TCP forwarding through two processes | 28.39 | 29.01 |
| TLS forwarding | 21.45 | 19.27 |
| TLS and H2 with fixed message envelopes | 19.61 | 19.09 |
| Same with message validation | 19.48 | 19.10 |
| Complete CLI pair | 21.51 | 21.35 |
| SDK connection to the CLI server | 22.76 | 22.50 |

The forwarding controls used the same block sequence, payload,
direction, final byte check and 19-byte envelope. They are separate
synthetic paths. Buffering and scheduling still differ. Subtracting
rows would not isolate protocol overhead. In particular, real H2
outperformed the simpler H2 controls. The SDK improved paired speed
by 5.96% down and 4.13% up. Combined client and server CPU fell 4.91%
and 10.73% respectively. These totals include caller-side generation
or verification in the SDK client.

An earlier control started the application relay from the runtime's
calling thread in addition to the one configured worker. Its busiest
endpoint used 1.62 cores. The table uses only the corrected run,
where the endpoint peak was 1.00. Both runs and all delivery checks
were retained. Across 680 invocations including control checks there
were no failed exits, new network allocation denials or remaining
process groups. Very short trials sometimes had identical host CPU
counter snapshots. Host utilization for that interval was unknown.

## Does the same work grow more expensive over time?

Two independent client pools ran in one process on one worker against
one 1.8.0 CLI server. Each pool held one authenticated H2 connection
carrying 16 duplex streams. They took turns using the same input.
One was recreated for every pair. The other could stay, reset or
carry additional traffic before the comparison. The client used the
1.8.0 library in a test process so that its stream and connection
counters could be checked directly. This is a causality test. The
separate CLI comparisons below test the installed executables.

Each new pool warmed up with 2 MiB in each direction. Before each
measurement we checked the streams, ran one second at 20 MiB/s and
recorded cumulative counters. We verified payload and sequence in
each direction. Alternating the order gave both clients the first
turn equally often. The table shows paired changes for the older or
more heavily exercised pool relative to the fresh pool. CPU includes
both proxy endpoints. The generator is measured separately.

| Additional exposure | Pairs | CPU | Instructions | Unix calls | Generator CPU |
|---|---:|---:|---:|---:|---:|
| Keep one pool for 24 rounds | 24 | −0.40% | +0.16% | +1.87% | −0.42% |
| Wait another 12 seconds with brief stream checks | 8 | +1.92% | −0.18% | −0.81% | +1.50% |
| 128 extra short exchanges | 10 | +1.63% | +0.21% | +0.55% | +2.98% |
| Another 1 GiB across both directions | 10 | −2.06% | +0.10% | +1.24% | −2.09% |
| Independent starting offsets, reset both after eight rounds | 16 | −0.71% | +0.30% | +1.77% | −1.30% |
| 4 KiB groups with 128 extra requests per round, reset after five | 10 | −1.73% | +1.06% | +2.51% | −2.65% |

The first comparison used five-second windows. The others used four
seconds. The first five rows included four additional short requests
per second. The final row included none in the measured interval.
No late writes were dropped from the accounting. Nine starts with
independent offsets and 80 with the 4 KiB groups occurred after the
nominal window. These are fixed-work measurements.

The 24-round comparison reached 280 seconds of connection age before
the last observation. Over successive thirds, CPU changed by −0.90%,
−1.82% and +1.55% relative to the renewed connection. The corresponding
changes in calls were +4.23%, +1.19% and +0.25%. The whole-block 95%
resampling interval for CPU was −4.05 to +3.29%. Together the tests
give no clear sign that old pools accumulate a substantial processing
penalty at this scale. Small differences remain, including extra
calls for independent offsets. The two-client process and server held
47 and 45 descriptors respectively at the pre-measurement checks.

A test-driver time limit omitted the deliberate 12-second holds in
the second row. It stopped during the seventh pair. The six complete
pairs were retained. The process group was checked, its temporary
fixture removed, and the remaining two pairs ran in the original
overall budget. Treat that row as descriptive. Its interval still
allows a CPU increase of about 9%.

### Event count, spacing and bytes

Six orders of 16 four-second windows kept 16 warmed streams open
throughout each order. These trials used both 1.8.0 CLI processes.
The table gives medians. System calls count Unix calls during the
measurement interval. Source events are the generator's intended
application writes, which TCP can split or combine. Both directions
shared 20 MiB/s except where shown. No extra requests ran in these
windows.

| Input | Events in 4 s | CPU ms/MiB | Million instructions/MiB | Calls/MiB | Context switches/MiB |
|---|---:|---:|---:|---:|---:|
| 64 KiB synchronized | 1,280 | 5.33 | 9.69 | 85.8 | 12.2 |
| 64 KiB independent timers | 1,280 | 5.49 | 9.83 | 94.1 | 16.7 |
| 64 KiB offset by stream with both directions together | 1,280 | 9.05 | 10.87 | 155.7 | 59.7 |
| 64 KiB with all directions evenly spaced | 1,280 | 9.49 | 11.01 | 154.0 | 75.5 |
| 64 KiB with independent random offsets | 1,280 | 9.03 | 10.85 | 151.8 | 61.7 |
| 64 KiB with changing offsets | 1,280 | 8.73 | 10.81 | 149.0 | 59.5 |
| 4 KiB synchronized | 20,480 | 23.00 | 28.28 | 958.0 | 151.2 |
| 4 KiB in groups | 20,480 | 24.68 | 29.65 | 1,060.1 | 183.4 |
| 4 KiB evenly spaced | 20,480 | 29.28 | 32.12 | 1,262.6 | 244.7 |
| Changing sizes averaging 4 KiB | 20,480 | 24.51 | 27.43 | 926.5 | 121.4 |
| 4 KiB at 1.25 MiB/s | 1,280 | 97.22 | 47.79 | 2,091.1 | 1,119.4 |

Spacing alone raised CPU time by about 78% for the same number of
64 KiB writes. A second 64 KiB control used the same spacing as the
1.25 MiB/s case. It cost 10.32 ms/MiB, illustrating the repeat error.
With the same 1,280 planned times and one sixteenth as many bytes,
the smaller writes took about 41% less total proxy CPU (486 vs 826 ms)
but much more per MiB. An idle window cost about 0.12 ms **per second**
across both proxies. At 10 MiB/s in one direction, the 64 KiB tests
used 5.97 ms/MiB up and 6.44 down.

The results motivate measuring event costs at application I/O, TLS,
and H2 wakeups. They do not justify holding interactive traffic back
to create a more favorable pattern.

### Reversing a recorded schedule

Each trial did 3,600 MiB in 57,600 writes of 64 KiB across 16 duplex
streams, plus 720 short exchanges. The first H2 trial started an
independent 100 ms timer per sender with a delay after missed ticks.
We retained only the synthetic start offsets for replay. A direct
control had no proxy. The final H2 controls reversed all the recorded
offsets around the midpoint between the first and last start or used
one fixed common schedule. Neither required changes to the product
or system clock.

We compared the first and last three complete 15-second windows
after excluding the two outer windows. CPU and Unix calls use the
actual long-flow MiB started in the period. CPU covers both proxies
and includes the cost of the short exchanges. The number of active
milliseconds counts distinct millisecond slots containing writes.
Counts below use the real start times, including timer and scheduling
error. They are separate from the original plan.

| Trial | Active ms per window | CPU ms/MiB | CPU change | Calls/MiB change | Generator CPU change |
|---|---:|---:|---:|---:|---:|
| H2 independent timers | 717 → 1,365 | 5.71 → 6.24 | +9.32% | +16.96% | +11.02% |
| Replay, direct | 694 → 1,107 | — | — | — | +16.59% |
| Replay, H2 | 765 → 1,317 | 5.93 → 6.40 | +7.85% | +14.82% | +8.63% |
| Replay, auto | 772 → 1,326 | 8.27 → 8.78 | +6.17% | +20.48% | +1.96% |
| Replay, H2 rustls | 731 → 1,240 | 5.74 → 6.49 | +13.04% | +9.65% | +11.76% |
| Replay, H3 | 774 → 1,311 | 8.10 → 8.83 | +8.99% | +16.16% | +4.75% |
| Reversed replay, H2 | 1,138 → 704 | 6.28 → 5.77 | −8.16% | −14.94% | −4.40% |
| Common schedule, H2 | 485 → 518 | 5.32 → 5.77 | +8.32% | −4.85% | +8.77% |

The growing number of active slots came with more calls and more
CPU. Reversing the input reversed both trends. Even a fixed schedule
did not remove host variation. With the common schedule, instructions
per MiB fell 0.71%, system CPU rose 10.02% and user CPU rose 4.86%.
The generator also got slower. Overall 4,510 starts on that schedule
were more than five milliseconds late. All 460,800 writes in the
eight trials started within their 180-second windows. All 5,760
exchanges completed. These runs establish that source spacing can
cause a rising cost on an unchanged proxy. They do not explain
every change in CPU or bound the cost of a much longer connection.

## What limits local H2 delivery

We sampled only our two installed 1.8.0 processes. For a large transfer,
each column below uses a three-second sample inside the transfer. The
4 KiB case uses seven seconds of a grouped schedule at 20 MiB/s. The
percentages describe the non-idle innermost stack entries. System
calls may include time waiting inside the kernel. These samples
help set investigation priorities. They cannot predict CPU savings.

| Direction | Endpoint | Samples | Socket read + write | TLS | Copy | H2 |
|---|---|---:|---:|---:|---:|---:|
| Download | Client | 1,895 | 44.5% | 33.7% | 13.2% | 1.7% |
| Download | Server | 1,885 | 42.6% | 32.5% | 16.5% | 2.8% |
| Upload | Client | 1,729 | 50.3% | 37.0% | 7.3% | 0.7% |
| Upload | Server | 1,937 | 46.3% | 31.0% | 17.4% | 0.7% |
| 4 KiB duplex | Client | 330 | 62.1% | 9.1% | 2.4% | 4.5% |
| 4 KiB duplex | Server | 385 | 58.5% | 7.0% | 4.4% | 5.5% |

A separate diagnostic build counted byte lengths, call outcomes and
polls. One 1 GiB download took 8.23 outer reads and 6.90 application
writes per MiB at the client. Each write contained an average of 8.62
slices. About 83% of bytes used the direct fragment path. The server
did 16.15 target reads and 8.44 outer writes per MiB. Its internal
pipe wrote and read each byte. That makes the pipe an interesting
candidate even though an earlier replacement showed little benefit.

The same transfer had 7,782 pending send-capacity polls. The local
queue was already full in 7,456 of them, with 326 more at the stream
window limit. There were no additional stalls attributable to the
connection window. A poll can meet multiple conditions. The diagnostic
counts the first one in that order. Poll counts measure occurrences,
not time blocked. The 2 GiB upload also had more local queue stalls
than stream stalls at the client, 2.75 vs 0.41 per MiB. In duplex,
the stream contribution reached 1.84 per combined MiB at the client.

For 100 MiB of grouped 4 KiB input, 41 of 167 server connection polls
per MiB moved no measured socket or plaintext bytes. Such a poll may
still advance control traffic. The equivalent counts at the client
were 0.28 of 164. Lowering the server's threshold to consider every
small upload for immediate grouping found six extra messages across
51,167 small batches in five separate trials. There is little room
to combine more of these target writes without waiting for future data.

A closer look at three independent diagnostic transfers shows a
difference between clients. Counts cover the stated transfer on the
sending side for DATA frames and TLS records, and on the receiving
side for socket reads and application writes. Average TLS length
uses the record's encoded length field. These samples include
protocol setup and control traffic. They help locate work and are
separate from the release rates.

| Transfer | DATA frames | Mean payload bytes | TLS records | Mean record bytes | Outer reads | Application writes |
|---|---:|---:|---:|---:|---:|---:|
| Browser, 1 GiB down | 68,455 | 15,690 | 65,917 | 16,320 | 8,424 | 7,070 |
| Browser, 2 GiB up | 38,007 | 56,519 | 169,180 | 12,716 | 30,927 | 8,235 |
| Rustls, 2 GiB down | 33,097 | 64,903 | 131,172 | 16,396 | 136,263 | 11,346 |

For the 1 GiB download, 1,024.9 MiB went into the server pipe and
came back out. The H2 sender copied 16.1 MiB into its short write
buffer before the remaining payload. The client kept fragments
covering 853.3 MiB. We also counted 127.3 MiB of unfinished data
at batch boundaries and 43.5 MiB appended to the fallback decoder.
Boundary counts can include data counted again at a different
stage. They cannot be added to infer total physical memory traffic.
We could not measure every library or kernel copy.

On a separate 2 GiB browser download the client completed 16,857
outer reads. The rustls count in the table was about eight times
as high, despite delivering nearly all application bytes via retained
fragments. We checked the significance of that difference on paced
traffic as well as bulk transfers.

### Reading ahead on the rustls client

We tried the same 68 KiB bounded input buffer used on the server.
Twelve blocks crossed the two endpoints, with duplicate copies of
1.8.0 and a rebuild of the original for comparison. Over 4 GiB the
client change cut combined Unix calls 51.12% (−52.14 to −49.61%)
and changed combined CPU by −0.24% (−2.21 to +1.45%). Throughput
improved 1.15% with only the client changed, 0.38% with both
programs replaced and 0.98% with both programs simply rebuilt.
Only the client had a different input path.

We also isolated small transfers. The server was always the published
package. The tables for paced work compare to the geometric mean
of two identical controls per block. For this experiment each of the
eight schedules used eight blocks of four-second measurements.

| Schedule | Combined CPU | Unix calls | Instructions | Generator CPU |
|---|---:|---:|---:|---:|
| 64 KiB together | +8.73% | −22.46% | −0.03% | +7.86% |
| 64 KiB spread | +3.00% | −23.57% | −1.05% | +2.42% |
| 4 KiB grouped | +0.59% | −8.36% | −0.83% | −0.37% |
| 4 KiB spread | +2.33% | −9.16% | −1.40% | +1.73% |
| 64 KiB download only | +4.29% | −41.80% | −0.59% | +2.92% |
| 4 KiB download only | +1.72% | −15.82% | −1.05% | −1.37% |
| 64 KiB independent offsets | +2.01% | −23.78% | −1.05% | +1.53% |
| Sizes averaging 4 KiB | +0.62% | −6.31% | −0.11% | −1.79% |

The generator also slowed down in the comparison with the largest
CPU increase. It would be unsafe to assign all of that cost to the
buffer. Conversely, replacing some socket reads with a memory copy
did not give a convincing CPU saving.

A second check used 120 sparse echoes beside downloads. With one
and four downloads, p99 completion fell 2.94% and 4.09%. But with
400 more frequent requests and one busy duplex stream, p99 rose
21.19% (+2.01 to +44.34%). All 33,280 requests finished in their
windows. Over twelve blocks the first two 64 MiB file downloads
together used 43.23% fewer Unix calls, while total time changed by
−0.43% (−3.67 to +2.85%). Two 32 MiB uploads changed by −0.96%
(−3.63 to +1.42%). We rejected the extra buffer.

### Fewer TLS records

The browser client can give TLS the first record's worth of already
available H2 slices together. It need not wait for the next message.
In the counter build this lowered client TLS records from 25,818 to
13,014 for the grouped case. Outer writes only fell from 12,996 to
12,994. The TLS socket already has a buffered writer. Joining the
slices also copied another 0.51 MiB per combined MiB.

The next comparisons used a build without these counters. The large
transfer screen rotated six alternatives over twelve blocks. With
the full first record joined, 1 GiB download and upload rates changed
by −0.12% and −0.22%. Duplex with 512 MiB in each direction changed
by +0.91%. Each interval included zero.

A separate twelve-block comparison rotated two copies of the same
control, a change to the H2 write threshold and the joined record.
The table compares the joined record to the geometric mean of both
controls in each block. Trials used one warm second and four seconds
per schedule with 16 streams and four extra exchanges per second.

| Input | CPU | 95% interval | Instructions | Unix calls |
|---|---:|---:|---:|---:|
| 4 KiB in groups | +0.58% | −2.91 to +4.02% | −2.84% | −2.09% |
| 4 KiB spread | −1.88% | −6.30 to +2.60% | −1.40% | +0.79% |
| 64 KiB synchronized | +0.71% | −4.21 to +5.69% | +0.15% | −0.43% |
| 64 KiB spread | +1.69% | −3.71 to +6.93% | +0.26% | +0.09% |

All scheduled work was counted, including 426 of the 1,966,080 small
writes that started after their nominal end. Generating fewer records
saved some instructions. We found no convincing overall CPU benefit.

### Work after a reset notification

A client upload monitors an idle application's socket and the remote
stream. In the pinned H2 library, the reset listener and send-capacity
listener use the same task slot. A local capacity reservation can
schedule the uploader again while it is already running. The diagnostic
variant replaced the previous listener during a synchronous check
before reserving, then used normal capacity and reset waits. It also
tried this at the server when the request had ended or a target write
was pending.

In the following traces a relay poll made progress if it read or
wrote any local TCP payload or submitted a measured H2 chunk. Other
polls may have processed control messages. The byte count uses both
directions of local application I/O including short exchanges.

| Client input | Polls/MiB | No measured progress | Local bytes per poll |
|---|---:|---:|---:|
| 4 KiB upload only | 513 → 257 | 50.07 → 0.31% | 2,043 → 4,078 |
| 4 KiB download only | 257 → 257 | 0.37 → 0.31% | 4,075 → 4,079 |
| 4 KiB in groups | 368 → 251 | 31.77 → 0.26% | 2,866 → 4,211 |
| 4 KiB spread | 380 → 253 | 33.20 → 0.26% | 2,779 → 4,166 |
| 64 KiB spread | 27 → 18 | 36.05 → 5.09% | 39,518 → 58,054 |

The idle application sockets still need to wake the relay on real
input. A reduction in repeated polls need not change the number of
data transfers to the kernel.

Two more twelve-block comparisons removed the diagnostic counters.
With the client change alone, 1 GiB upload speed changed by +0.09%,
download by +0.03%. In the 4 KiB upload-only case, instructions per
MiB fell 1.15% and calls fell 0.39%. CPU changed by +2.66% (−1.03 to
+6.63%). Grouped 4 KiB CPU changed by −2.32% (−5.56 to +0.93%).
At 64 KiB, CPU rose 5.45% together and 4.31% spread. The generator's
CPU rose 4.93% and 4.70% in those same comparisons. A version checking
both endpoints on every message cut spread 4 KiB CPU by 3.44% with
a 3.34% change in generator CPU in the same direction. It increased
Unix calls by 1.31%. We kept the existing reset and capacity waits.

All 357 monitored invocations across these event cost experiments
exited successfully, as did the six separate profiling cases. In
the last paced comparison 650 writes started after their nominal
deadlines. We checked them as part of the fixed workload. The entire
experiment including builds and analysis took 2,911 seconds.

## Uncapped single-stream experiments

The screens below used eight complete blocks for each set of eight
implementations. Each program ran in each position once. The common
large cases used both directions for warmup and then rotated a
1.5 GiB download, a 1 GiB upload, 1 GiB each way and four concurrent
256 MiB downloads. All active streams shared the same outer connection.
Controls in these screens use the same compiled code with the
alternative selected at runtime. We kept experimental switches and
counters out of the published binaries.

* After a genuine upload FIN, a specialized response path saved 3.11%
  in combined download CPU and increased speed 1.57%. Reserving credit
  for up to three currently readable messages improved download speed
  1.90%, upload 1.71% and duplex 0.45%. These changes did not justify
  extra relay and cancellation paths.
* An application socket can read into up to four prepared destinations
  at once after consecutive full reads. Separate buffers came from a
  bounded pool and became immutable while H2 owned them. A dry socket
  returned to the normal waiting path. This cut download calls by
  21.47% and server CPU by 8.58%. Client CPU fell only 1.07%.
  Combined CPU fell 4.72% and speed rose 1.06%. Upload and duplex calls
  fell 18.84% and 23.86%. Their speeds changed +0.29% and +1.33%.
  This screen used a single control and included a socket split control,
  both endpoints individually, smaller groups and uncached storage.
* A separate screen included a repeat of the control. Reading into
  one allocation with gaps for checked headers and submitting messages
  individually reduced download calls 25.06%, combined CPU 3.94%
  and improved throughput 1.73%. Grouping those messages in a single
  H2 submission lost 9.64% down and 5.81% up. Aligning the message
  lengths to the peer's frame size still lost 8.15% down when submitted
  together. Reducing the number of calls to H2 can change fragmentation,
  capacity waits and the work at the receiver.

### Receiving data on the other endpoint

A 1 GiB browser download in the diagnostic build did not produce
a single full 16 KiB plaintext read into the H2 decoder. Its reads
usually had room for part of a record. Asking for up to three more
already-buffered TLS records in the same read lost 1.96% of download
throughput. Preallocating for the remaining validated message at
the fallback decoder changed throughput by −0.02%. Copying the
validated slices into a contiguous buffer lost 3.07%. Limiting each
write to a single validated message raised system calls by 24.70%.

We separately controlled how much H2 input the client can process
before yielding and how many ready messages can go into the next
application write. The initial comparison with 512 KiB and eight
messages improved the 2 GiB download by 4.08% and reduced client
CPU by 4.06%. In a new eight-block test we separated both effects.

| Read turn | Ready messages | 2 GiB download | Two downloads | Four downloads | Duplex |
|---|---:|---:|---:|---:|---:|
| 512 KiB | 4 | +1.05% | +6.50% | +2.35% | +0.34% |
| 256 KiB | 8 | −0.83% | +0.08% | −1.14% | +0.50% |
| 384 KiB | 6 | +2.13% | +3.95% | +2.40% | +0.03% |
| 512 KiB | 8 | +2.72% | +5.40% | +3.28% | +0.84% |

The comparison was against 256 KiB and four messages in the same
build. All eight blocks improved single-flow throughput with the
last combination. The interval was +1.86 to +3.55%. Increasing
the write limit alone did not help. Splitting the server DATA
payload so that each part and its header could fit one TLS record
did not give a consistent improvement either.

A diagnostic copy of the pinned H2 library asked the existing
length decoder to reserve additional space when little remained.
With 128 KiB of new space and a 16 KiB low-water mark, the 1.5 GiB
download was 4.30% faster. With the experimental grouped application
reads and 256 KiB reservations, throughput increased 6.05% down,
2.84% up and 4.40% duplex. This relies on controlling the library's
own buffer and adds memory retention. The size and scope of the
effect do not justify maintaining a dependency fork.

### Cost to other users

Another comparison combined the larger turns and writes on both
endpoints. With the application reads into prepared buffers, this
raised download speed 4.25%, upload 2.88% and duplex 2.76% and
reduced combined CPU 5.42%, 3.75% and 2.92% respectively. We then
tested four options with independent requests under sustained load.
One limited the next burst on reverse traffic, another also used
the grouped application reads. Each of the 25,600 requests finished
in the scheduled window. We measured from the scheduled start.

| Change | One busy stream, p95 | Four busy streams, p95 | Four busy streams, p99 |
|---|---:|---:|---:|
| Larger turns and writes | +9.52% | +7.40% | +26.44% |
| Also limit turns on writes | −4.27% | +4.25% | +16.10% |
| Also read groups at both endpoints | −19.44% | +19.86% | +29.20% |

The control p95 was 28.11 ms with one busy stream and 24.01 ms
with four. Both directions of the last change were distinct in
this screen. The p95 intervals were −29.19 to −9.64% and +4.27
to +40.35%. The other two options had wide intervals including
zero for p95. This is why total throughput and an average over all
stream counts are insufficient criteria.

## Scheduling work inside a connection

Three families of private prototypes used the same TLS validation,
channel binding and application frames. Each had bounded admission,
output and work per turn. A single-stream fast path could move its
work into a queue of ready relays as soon as another stream arrived.
Another version used a separate task for ready client relays with
no new OS worker. The server output tests compared the current pipe,
direct writes through the rustls writer, a bounded contiguous copy
and a mix that kept large writes direct. A blocked write still had
to make space for input and honor the write deadline.

| Change in an eight-block comparison | Single download | Upload | Duplex | Four downloads |
|---|---:|---:|---:|---:|
| Serve ready work and revisit H2 on both endpoints | +1.79% | +1.52% | +2.46% | +6.41% |
| Submit directly to the rustls writer | −2.89% | −0.09% | +3.09% | −0.56% |
| One bounded copy, one drain turn | +1.33% | −0.39% | +1.79% | −1.49% |
| Mix direct submission and one copy | +1.26% | −1.89% | +4.57% | +0.43% |

In four shorter blocks the first change appeared to cut grouped
4 KiB CPU by 10.46%. Generator CPU fell 9.81% and proxy instructions
actually rose 0.33%. The mixed output approach raised grouped CPU
8.40% and instructions 3.22%. Separate eight-block comparisons of
the client and server schedulers did not reproduce a large saving.
One combination cut calls 5.82% but raised CPU 2.57%.

The H2 writer also requests a flush between large DATA frames. We
tested handing the already encrypted output to the client's existing
68 KiB buffer and draining before the current connection poll
returned. A three-second grouped test saw 7,809 explicit drains with
the original flush policy, 7,578 with short writes drained at the
end of the turn and 4,532 when also processing the ready relays in
that turn. These counts exclude automatic flushes inside a full
writer. We never waited for another message to fill a batch.

In eight blocks without the length counters the combined approach
cut overall system calls by 7.32% grouped and 6.50% spread at
4 KiB. CPU changed −3.04% (−5.83 to −0.51%) and +1.07%
(−5.49 to +10.28%) respectively. At 64 KiB together, calls fell
1.46% and CPU rose 3.10%. These changes would add another layer of
scheduling, cancellation and write ownership without a consistent
reduction in total CPU. We excluded them from the product.

### Limits of replacing the TLS interface

The server uses the negotiated TLS session to bind authentication
to this connection. The public `ServerConnection` path in the pinned
rustls 0.23.48 exposes `export_keying_material`. The public
`UnbufferedServerConnection` and its dereference targets do not.
The latter still delivers received plaintext from owned chunks.
We ruled out replacing the server with that interface before a speed
trial. Dropping the binding, extracting secrets or maintaining a
private version of TLS would change the comparison and the supported
product. The direct writer experiments above retain the binding.

Earlier measurements of [additional workers](TRANSPORT_1_8.md) and
the small benefits of grouping ready work on one worker provide
little support for another parallel pipeline. One direct connection
and the ordinary relay remain the reference for new work.

### Sharing read turns

An experimental scheduler offered more read time to an active stream
if it was the only one on its connection. An eight-block comparison
against two controls measured +2.14% for download, +0.48% for upload,
+0.32% for duplex and +0.02% for four downloads. A larger write group
was also available to this candidate. Checking the active count
added shared state for little benefit.

With four busy streams the 99th percentile for scheduled requests
initially fell 22.84%. A separate comparison gave −18.98% (−39.56
to +4.91%). Increasing only the write group in that second test gave
−19.32% (−41.68 to +15.12%). These observations do not isolate a
benefit from tracking the number of active streams.

Instead, we tested extending a read turn after the first 256 KiB,
unless output blocked. With the original four-message writes, single
downloads were 2.05% faster and four downloads were 6.20% faster
in an eight-block comparison. In the scheduled test with four busy
streams, p95 completion rose 17.13% (+1.54 to +37.47%) and p99
rose 33.20% (+7.10 to +67.82%). The other identical control was
also 10.74% slower at p99. Across these three pressure tests 76,800
of 76,800 requests finished inside their windows. Completion alone
would have missed the increased wait.

A simpler direct H2 build gave the longer turn only after a full read burst
and restored the initial limit on an actual read wait. This used
the original write groups. We tested the release, another copy of
the release, a local rebuild, both single-endpoint changes and both
changes together in twelve blocks. With only the client changed, the
2 GiB download improved 1.95% (+1.23 to +2.63%), four downloads
improved 5.53% (+4.30 to +6.78%), upload changed −0.95% and duplex
−0.79%. With just the server changed the corresponding improvements
for download were −0.64% and +0.04%. The client alone also saved
3.51% (1.46 to 5.85%) on the sum of two successive 64 MiB file
downloads. A pair of 32 MiB uploads changed −0.36% (−3.49 to +3.09%).

In eight separate blocks with each program twice, the four-stream
p99 completion rose 14.99% (+2.66 to +28.40%). The slowest completion
per window rose 14.97% (+0.17 to +30.47%). All 25,600 scheduled
requests completed inside the windows. Restoring the old budget
after a read wait was insufficient to protect other users.

### A write also signals competition

A second client prototype kept the normal write groups, the 256 KiB
first turn and the reset on a pending read. After a full read turn
it could allow 512 KiB. Any successful, nonempty write reduced the
remaining allowance to at most 256 KiB. The normal rule for blocked
writes still applied. This version changed the direct H2
client on Apple Silicon. We measured it with the browser profile and an unmodified server.

The screen used two copies of the 1.8.0 package, a local rebuild of
the original and the client prototype. The server was always the
published one. Each block varied the order of the six workloads. Each
client ran in each position three times. CPU covers both endpoints.

| Workload | Rate change | 95% interval | CPU change |
|---|---:|---:|---:|
| 4 GiB down | +0.73% | +0.14 to +1.29% | −0.19% |
| 1 GiB up | +0.94% | −0.30 to +2.24% | −1.41% |
| 1 GiB each way | 0.00% | −0.76 to +0.74% | +0.43% |
| Two 1 GiB downloads | +5.35% | +3.93 to +6.79% | −3.08% |
| Four 512 MiB downloads | +4.66% | +3.74 to +5.57% | −3.56% |
| Eight 256 MiB downloads | +1.57% | +0.04 to +3.14% | −0.93% |

Two and four simultaneous downloads finished faster in every
block. A rebuild of the original differed from the published
program by +1.34% and −0.33% on those tasks. The evidence supported
looking for a gain on shared downloads. It gave little reason to
expect a material improvement for one file.

In twelve paired blocks, 57,600 short requests completed in their
five-second windows alongside one, four or eight busy duplex streams.
The change in p95 completion from the planned start was −0.26%,
+0.68% and −5.53%, respectively. The one-stream median was 8.59%
slower (+0.45 to +18.27%). We varied the planned spacing in an
independent test. Each request still had its own target and checked
the complete echo after half-close. One workload kept the bulk
streams moving in both directions. The other sent just one 64 KiB
upload on each and kept the downloads busy.

| Bulk workload | Completion p50 | Setup p95 | Completion p95 | Completion p99 | Bulk rate |
|---|---:|---:|---:|---:|---:|
| One duplex stream | +7.07% | +14.26% | +12.85% | +10.72% | −0.26% |
| Four duplex streams | −0.78% | +0.48% | +0.78% | +3.69% | +0.19% |
| One download | +0.81% | +16.27% | +17.38% | +17.82% | +2.60% |
| Four downloads | +14.14% | +8.96% | +7.97% | +11.12% | +5.11% |

Each pair of rows used another twelve blocks. All 76,800 additional
requests arrived inside their windows. For one download, the median
of the block control p95 times was 16.96 ms. The increase in p95
was +6.73 to +27.60% at 95% confidence. With four, the corresponding
interval was +4.60 to +11.90%. Much of the extra wait was already
visible during setup. The intervals for duplex p95 included zero.
Clamping a single turn after each write did not protect new requests.

### File size or position?

We tested the same version with no switches. Twelve blocks showed
a 1.01% shorter combined time for two 64 MiB file downloads and a
5.44% shorter time for two 32 MiB uploads. The upload change was
unexpected on a client read policy. We did not treat it as a fix.
For 256 MiB downloads, an eight-block estimate of −3.26% in rate
became +3.62% in twelve new blocks with two controls and a rebuild.
Both intervals included zero.

Each mixed file test scheduled seven transfers 12 ms apart during a
512 MiB transfer, all in one direction. The file sizes were 4, 64 and
256 KiB and 1, 4, 8 and 16 MiB. The first eight blocks showed a
29.21% increase in 64 KiB download time (+10.75 to +53.70%)
measured from the planned start. That file always started second.

We rotated the seven sizes through each slot, then repeated in
reverse order for fourteen blocks. The 64 KiB effect was then
−4.83% (−18.45 to +11.36%). The second slot changed +14.98%
(+0.55 to +34.02%), with a change of +7.90% even on the unchanged
rebuild. Recreating the fixed order over another twelve blocks
yielded +16.23% (−5.23 to +41.32%) for the second slot. All 1,176
smaller transfers in these tests completed during the large
transfer. The evidence warrants checking start position and load
together. It does not establish a size-specific slowdown.

### Waiting for sustained input

A separate prototype tracked how much plaintext arrived after a
blocked write or a write larger than 64 bytes. The byte count is
local to a connection. It does not inspect the payload or delay
delivery. Short writes such as window updates can be frequent.
Over roughly 2 GiB of downloads to one, two, four and eight targets
the client made only 2, 3, 5 and 9 writes over 64 bytes. There
were more than a thousand smaller writes in each case. The cutoff
is a scheduling heuristic. It cannot identify every new request.

With a 15 MiB threshold, the longer turn was available for about
99% of steady download bytes in that diagnostic. When running 400
additional echo requests with one or four busy downloads, this
fell to 28% or 17%. With duplex traffic it fell to zero. These
figures measure eligibility as the counter reached zero. Actual
long turns still required continuously readable input. We then
disabled the counters and compared thresholds of one and two
connection windows to two copies of the ordinary policy.

In the twelve-block screen, the two-window threshold improved
two simultaneous downloads by 5.66% and four by 5.40%. With the
400 unevenly spaced requests, p95 changed −9.05% for one busy
download and −0.15% for four. Neither interval ruled out a gain
or a loss. The one-window option showed a 12.28% longer p95
setup time with one busy download. We took the more conservative
two-window option into a separate release build.

### Why the faster build did not ship

The new build had no diagnostic switches or counters. It changed
only the scheduling of the direct browser H2 client on Apple Silicon.
The ordinary server was always the published 1.8.0 package. Each of
twelve blocks had two copies of the original client, an unchanged
local rebuild and the candidate. The comparison used larger transfers
than the screen.

| Transfer | Rate change | 95% interval | Combined CPU change |
|---|---:|---:|---:|
| 4 GiB down | +1.07% | +0.44 to +1.71% | −0.63% |
| 1 GiB up | −0.07% | −1.51 to +1.58% | +0.77% |
| 1 GiB each way | −0.65% | −1.37 to +0.27% | +0.54% |
| Two 1.5 GiB downloads | +6.86% | +5.83 to +8.12% | −4.31% |
| Four 768 MiB downloads | +5.23% | +3.74 to +6.72% | −3.82% |
| Eight 384 MiB downloads | +1.55% | +0.48 to +2.65% | −0.84% |

Every block had a higher rate and lower CPU for two and four
downloads. To test how the change affects a person using the same
connection for something else, we first used a schedule held out
from selection. It had 120 independent requests per five seconds.
We also checked the denser 400-request schedule on this clean build.
Each comparison gave the release and candidate two turns each in
every block, reversing the order across twelve blocks. The p95
reference is the median of the control centers across blocks.

| Starts | Downloads | Reference p95 | Setup p95 change | Completion p95 change | 95% interval |
|---|---:|---:|---:|---:|---:|
| 120 | 1 | 14.57 ms | +44.43% | +31.51% | +29.25 to +33.87% |
| 120 | 4 | 14.68 ms | +14.70% | +9.29% | +4.78 to +14.03% |
| 400 | 1 | 16.10 ms | +11.60% | +11.48% | +2.11 to +21.74% |
| 400 | 4 | 14.50 ms | +0.70% | +0.68% | −2.51 to +3.96% |

All 49,920 short requests completed on time. With one download
and 120 starts, p95 rose in all twelve blocks. The paired
p99 increase was 28.80%. More time between requests allows
the client to process enough bytes to return to its longer turn.
The later reduction in read allowance cannot undo time already
spent waiting. The separate [request schedules](LOCAL_VALIDATION.md#scheduled-short-requests)
let a future change be checked against both cases.

The results rule out this policy for the current client. They do
not prove which part of TCP buffering, stream admission or scheduling
accounts for each extra millisecond. All 248 monitored invocations
in this final scheduling comparison exited cleanly. No process
groups remained. We saw no new network allocation denials or changes in
swap activity.

## Caller-owned I/O

To test the local application boundary on paced input we used
`ProxyConnector::connect_tcp` and `TcpSession::relay` throughout.
One client process ran the connector, synthetic application and
target peers on one Tokio worker. The 1.8.0 CLI server ran separately.
Sixteen distinct destinations shared one authenticated H2 connection.
Counters verified one open and fifteen reuses, sixteen active streams,
then zero after both sides finished and the server drained.

We replaced only the application's short local TCP connection to the
SDK with a bounded in-process bidirectional stream. There were two
copies of the TCP control. One warm second preceded four four-second
intervals per trial. The 16 streams together offered 20 MiB/s with
the same number of writes, sequence and content checks. The results
use eight blocks. CPU here includes **both endpoints of the generator**
as well as the connector and the server. The comparison measures a
specific integration choice. It cannot predict a reduction in CLI
proxy CPU for a separate application.

| Input | CPU with 128 KiB per direction | 95% interval | Calls | Instructions | CPU with 16 KiB |
|---|---:|---:|---:|---:|---:|
| 64 KiB together | −17.44% | −20.27 to −14.45% | −37.99% | −10.41% | +0.72% |
| 64 KiB spread | −18.13% | −22.15 to −13.20% | −32.03% | −10.30% | +2.79% |
| 4 KiB groups | −5.29% | −10.96 to −0.15% | −41.71% | −25.13% | −2.07% |
| Sizes averaging 4 KiB | −8.62% | −14.20 to −4.00% | −42.59% | −25.69% | −3.01% |

Calls and instructions use the 128 KiB pair. The two TCP controls
differed by up to 5.29% in CPU. With the larger pair the server
itself used 0.95 to 8.47% more CPU. With the smaller pair it used
22.75% and 29.60% more in the 64 KiB cases. A small bridge can
split the application's writes.

Timing also changed. With the 128 KiB pair, p95 start lateness rose
3.67% to 16.32% across schedules. The TCP control was already about
6.86 ms late at p95 with synchronized input. In the four-second
measurements, 119 of 1,392,640 planned starts occurred after the
window. We included them and checked all the bytes. The first
preflight failed to find the fixture's CA file. We resolved the
path against its test directory and repeated the check with normal
certificate validation. The [integration guide](INTEGRATION.md)
describes where an in-process stream fits.

## Independent check of the published packages

We repeated the large-transfer comparison after the scheduling
experiments. Six coded roles occupied every position twice over
twelve blocks. The roles were 1.7.0, 1.8.0 twice, both mixed-endpoint
combinations and direct. We decoded the labels after completing
the blocks. Each trial began with a 500 ms pause before startup,
a 64 MiB download and a 16 MiB duplex exchange. Eight subsequent
workloads changed order between blocks. The table gives the
medians of the block results and the paired effects. The last
column is the median absolute gap between the two identical
1.8.0 roles, using the larger rate divided by the smaller.

| Transfer, Gbit/s | 1.7.0 | 1.8.0 | Paired change | 95% interval | Repeat gap |
|---|---:|---:|---:|---:|---:|
| First 64 MiB down | 10.67 | 10.46 | −1.32% | −4.45 to +1.83% | 6.22% |
| 4 GiB down | 20.61 | 20.80 | +1.26% | +0.37 to +2.18% | 0.77% |
| 1 GiB up | 20.43 | 20.46 | +0.07% | −1.14 to +1.21% | 1.62% |
| 1 GiB each way | 21.14 | 20.69 | −2.10% | −2.85 to −1.43% | 1.36% |
| 256 MiB file down | 20.71 | 20.44 | −2.72% | −5.60 to +0.27% | 4.92% |
| Two 1 GiB downloads | 21.47 | 21.65 | +1.13% | +0.28 to +2.08% | 0.70% |
| Four 512 MiB downloads | 19.01 | 19.30 | +2.09% | +1.04 to +3.25% | 0.90% |

For 1.8.0, combined download CPU was 0.816 s/GiB. At 4 GiB, the
same-block share of direct was 39.70%. At 2.5 and 10 Gbit/s source
limits it was 99.96% and 99.56%. For the 256 MiB file it was
62.65%. The file control labels differed by 6.92% on the paired
comparison. In the first block the identical programs took 150
and 101 ms, with 112 and 47 ms of cumulative file write time.
We kept both. Storage and transfer can overlap. There is too much
control variation to infer a small file rate change here.

Duplex throughput was lower in every block, with essentially flat
CPU cost per GiB (−0.03%). Upgrading the server alone changed rate
by −2.52%, the client alone by −0.14%. This small slowdown is in
the direction of the [earlier build comparison](TRANSPORT_1_8.md#uncapped-single-transfers).
The distribution of progress across directions also changed.

### Other work on the same connection

Eight blocks each used two trials per version and 400 independent
requests per five-second window. All 51,200 requests finished inside
their windows. The first two numeric columns give the median smaller
direction's share of verified bytes for 1.7.0 and 1.8.0 respectively.
The next columns use the paired changes from 1.7.0 to 1.8.0. The last
two columns are the slowest individual completions from planned start.

| Duplex streams | Old share | New share | Total rate | p95 completion | Old max ms | New max ms |
|---|---:|---:|---:|---:|---:|---:|
| 0 | — | — | — | −6.13% | 47.16 | 56.47 |
| 1 | 36.15% | 47.01% | −3.55% | +7.88% | 84.50 | 86.10 |
| 4 | 29.01% | 48.91% | −2.47% | −15.49% | 62.71 | 85.83 |
| 8 | 32.34% | 48.91% | −3.49% | −0.82% | 79.15 | 101.50 |

The interval for p95 with four streams was −23.32 to −7.68%.
The other three intervals included zero. Inspect the maxima too.
The four-stream rate change had an interval of −5.94 to +0.61%.
One and eight streams had intervals below zero. Higher total rate
in 1.7.0 could coexist with less progress in one direction.

In a separate check, each H2 profile, H3 and automatic mode delivered
a 64 MiB file over a new connection, again while warm, after a bulk
upload and after verified retirement and reconnection. Each also
completed seven smaller downloads within a 512 MiB file transfer.
Eight paired blocks with the processes already running measured
32 MiB uploads on browser H2. Time including setup changed +3.72%
for the new connection, +6.34% on immediate reuse, −0.65% after
another bulk upload and +0.72% on reconnection. The second transfer
interval here was +1.23 to +11.30%. It did not reproduce the large
second-transfer gain in the earlier cold-process comparison.

With one connection and 20 ms of simulated round-trip delay, both
H2 profiles advanced existing and new requests in both directions
while two destinations were paused. Existing probes took 12–14 ms,
new ones took 65–70 ms, and the pause was released after 423–426 ms.
With three stalled destinations, both probes had to wait. All
retained data was checked after release.

In the 100 ms simulation, four blocks of 32 MiB transfers showed
a 36.36% improvement in upload rate on browser H2 and 38.52% on
rustls H2. Browser download changed −2.07% and rustls download
+58.57%. The local delay relay holds the encrypted stream. It
does not simulate every property of a network. In additional tests
at this delay, 192 scheduled probes completed beside bulk work.

### Independent pacing check

In eight blocks, both packages ran twice per block in opposite
orders. Each trial warmed 16 duplex streams and ran four
five-second workloads. The changing sizes and offsets used seeds
reserved for this comparison. Each workload offered 20 MiB/s
plus four short exchanges per second. CPU includes both CLI
processes in ms/MiB. As in the throughput comparison, the two
levels are medians of block centers. The paired change uses
every block, including noisy ones.

| Input | 1.7.0 | 1.8.0 | CPU change | 95% interval | Generator CPU change |
|---|---:|---:|---:|---:|---:|
| Natural 64 KiB timers | 5.13 | 5.02 | +1.58% | −6.05 to +16.45% | +0.73% |
| 64 KiB random offsets | 8.27 | 7.95 | −3.59% | −6.59 to −0.97% | −2.13% |
| 8 KiB changing offsets | 18.99 | 18.65 | −7.66% | −15.09 to +0.13% | −7.31% |
| Variable sizes averaging 4 KiB | 21.76 | 20.39 | −4.54% | −8.20 to −0.88% | −3.18% |

The natural schedule illustrates the risk of choosing a statistic
after the fact. CPU fell in seven blocks, but one unusually low
control observation pulled the paired estimate above zero. The
larger improvements at 4 and 8 KiB also coincided with lower
generator CPU. Unix calls per MiB actually increased 6.62% and
3.22% respectively. Of 1,331,200 writes in the measured H2 windows,
61 started after the nominal end. They are included in the totals.

Two more blocks per route checked downloads, uploads, shared
transfers, files and pacing with rustls H2, H3 and automatic mode.
These short checks establish operation only. All 426 invocations
in the independent comparison exited cleanly. The observer used
a median 0.092% of a CPU. We saw no surviving process groups,
swap activity or increase in network allocation denials. Thermal
and memory-pressure states remained normal.

## Combined local check

The [manual load check](../scripts/check-local-load.sh)
used a release build of the unchanged transport. All 15 tests passed in
2,504 seconds with another 19 seconds for preparation, review and
process checks. The first part ran 16 long streams with 64 KiB writes
and four short connections per second. The overall CPU figure covers
both proxies, from the baseline through drain, divided by long-stream
MiB. The three inner intervals compare CPU per started MiB. They omit
setup and drain. The generator is measured separately.

| Mode | Seconds | Verified MiB | Short flows | CPU ms/MiB | CPU in three intervals | Writes >5 ms late |
|---|---:|---:|---:|---:|---|---:|
| H3 | 720 | 14,400 | 2,880 | 5.82 | 4.68, 6.37, 6.45 | 137 |
| Automatic | 600 | 12,000 | 2,400 | 5.66 | 5.20, 5.85, 5.95 | 104 |
| H2 | 360 | 7,200 | 1,440 | 4.18 | 4.00, 4.22, 4.31 | 82 |

All 537,600 planned writes were accounted for. The automatic run
admitted all 2,430 TCP flows through H3, including the recovery work
before client shutdown. No server queue drops were recorded. Between
the first and last H2 intervals the number of write groups per MiB
rose from 1.60 to 3.42. Generator CPU rose from 2.75 to 2.84 ms/MiB.
H3 also showed a substantial change in both pacing and CPU. This
single run cannot attribute the changes to connection age or prove
a saving relative to an earlier run.

The mixed test then delivered 180,000 verified UDP replies in each
of three 180-second windows. H3 and automatic used native datagrams.
H2 used the reliable carrier. The target and application both received
the full counts with no queue overflow. The three recovery cycles
included deliberate loss, interruption, process restart and client
suspension. During those cycles the clients logged three early stream
endings, two broken pipes and one H3 idle timeout. All twelve
recovery cases passed, including the checks for expired streams
and subsequent requests. All three routes also reconnected after two minutes idle.

No active flows, connections or admission permits remained at the
idle or stopped-client checks. The observer used 0.009% of one CPU.
We saw no additional network allocation denials, swap activity or
surviving test processes.

## Verifying the comparison tools

The [request comparison](LOCAL_VALIDATION.md#scheduled-short-requests)
now varies request timing and background traffic independently. We
used the same verified 1.8.0 CLI for both roles in six one-block
comparisons. These covered regular, varied and sparse starts, both
bulk directions together and downloads after a single request, both
H2 profiles, H3 and automatic mode across the set. All 22,080
requests finished in their windows with zero queue drops. Altered
records with a wrong upload count, missing flows, mixed plans or
incorrect admissions failed analysis. Later completions and queue
loss remained visible in separate fixture checks.

Another set covered all three schedules with competing uploads
and two controls with downloads and duplex traffic. These
five comparisons delivered all 17,280 requests in time without queue
drops. Together the two sets cover all nine combinations of timing
and direction across the tested routes. We also ran the final
analysis on the earlier raw logs and compared its summaries with
the independently checked results.

For the [overlap test](LOCAL_VALIDATION.md#small-files-during-a-large-transfer)
we checked all seven rotations on browser H2 uploads, plus one block
each for browser H2 downloads, rustls H2 uploads, H3 uploads and
automatic downloads. All 308 smaller files started and passed readback
during the larger copy. We recomputed the paired change in mean
completion from the scheduled start. The seven-block result for two
copies of the same CLI was −0.49%. In the other four one-block checks,
the absolute paired difference reached 6.96%. The parser rejected 13 altered
upload and overlap records. Separate fixtures with incomplete
overlap, a late request or a queue loss retained the warning in
the summary.

For the split pacing check, the two directions of each stream used
different deadlines. In each of four H2 trials at 4 KiB, the plan
contained 153,600 writes. Actual counts were 153,600, 153,596,
153,594 and 153,596. We verified all transmitted bytes. Displaying
a percentage to two decimal places hid the worst error. The updated
summary of the same records shows 0.0039% and includes planned as
well as actual counts. All four 64 KiB H3 trials had 9,600 writes
as planned.

The [short test](LOCAL_VALIDATION.md#comparing-transfers-after-an-idle-period)
adds the first and second completions before comparing trials. We
independently recomputed both control centers from the raw records
of a four-block file upload test. The paired effect for the same CLI
was −0.03%. In a separate synthetic example the first copy changed
from 10 to 6 ms, the next from 5 to 9 ms. The pair correctly showed
no change. A simulated clock with zero measured CPU for a short
file no longer invalidates the timing comparison. Missing or
negative CPU readings still fail.

## Reading the native checks

The [comparison tooling PR checks](https://github.com/ilhaformosa/maverick/actions/runs/50580194676)
and its [main revision](https://github.com/ilhaformosa/maverick/actions/runs/50582422732)
passed on the first run. Both runs verified 600 compatibility, upgrade and
recovery cases per platform against 20 releases. On each platform
the packaged CLI matched 1.8.0 byte for byte. The following observations
belong to these specific runs.

In the macOS main run, one shared H3 comparison paused the server for
60 ms. The control offered 16,000 datagrams. The client queue dropped
two before the target, which received and returned 15,998. Of those,
2,207 replies were late. The generator's longest gap was 154.477 ms.
In the unpaused shared windows both roles returned all 48,000 replies
each. The control still had 44 late replies. The identical candidate
had none in the unpaused windows. These are observations under
interruption and host variation. They do not identify a version effect.

On Linux, the main run recorded a receive buffer error. The increase
coincided with a single socket drop during an H3 upload in the
four-stream experiment with one worker per endpoint. The application
queue reported none there. The normal pressure comparisons returned
183,000 and 184,000 verified replies across their respective workloads.
The recorded CPU quota was unrestricted and the group did not report
throttling. Host resource pressure still changed. An application queue
count alone cannot rule out losses below the application.

## What would justify another change

* Test short upload credit with a change of delay on the active
  stream and a second file on the same connection. The
  [first-upload comparison](SHORT_TRANSFERS.md#how-extra-credit-affects-a-first-upload)
  found real additional work. We have no fix that also protects
  the next transfer and delayed paths.
* For paced CPU, compare old and new connections on the same clock
  and record the actual distribution of writes. A stable 15–25%
  reduction across CLI schedules remains unproven. Keep the SDK
  estimate separate.
* For a single stream, establish a reduction on **both** endpoints.
  The experiments did not establish 23–25 Gbit/s for one CLI stream
  or a path to 85% of the same-host direct rate. Low-rate delivery close to
  direct and maximum local throughput answer different questions.
* Check a new mechanism under occasional short requests before
  investing in extensive throughput tests. Preserve one connection,
  bounded buffering, authentication and the existing protocol.
  Revisit major changes with new evidence of a material end-to-end
  benefit. The current results do not justify a protocol fork, more
  workers, a runtime replacement or another broad parameter sweep.
