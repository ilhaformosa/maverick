# H3 target startup and recovery

See the [Mac stress checks with 1.16.0](#mac-stress-checks-with-1160)
and the [short request and four-client checks](#short-requests-and-four-clients-after-1140).
The earlier [Mac scheduling study](#which-streams-wait-on-a-busy-mac-connection)
and [startup reserve](#intake-before-the-first-read) describe the
previous changes. The studies below retain their original baselines.

The earlier experiments used synthetic traffic on Apple Silicon and
hosted x86_64 Linux with the 1.11.0 release as a control. They do
not establish field delivery or behavior on other systems. The [reproduction guide](LOCAL_VALIDATION.md#isolating-target-startup-on-a-warm-h3-connection)
describes the retained controls. The [earlier evidence](ACCEPTANCE_1_11.md#h3-delivery-and-transfer-costs)
includes the historical outliers.

## Mac stress checks with 1.16.0

Two hosted Mac loopback runs used the published 1.16.0 CLI at both
ends. The test requested automatic transport selection, one shared
connection and 32 simultaneous two-way TCP transfers. It also sent
numbered UDP messages to 16 targets through one application socket.
The [first run](https://github.com/ilhaformosa/maverick/actions/runs/52425369625/job/162171523881)
completed 88 earlier windows. A [follow-up with more failure reporting](https://github.com/ilhaformosa/maverick/actions/runs/52430093564/job/162187284762)
started with the failing workload.

In each affected window, the local sends for all 16,000 numbered
messages returned successfully. The targets recorded none of those
messages during the 1.4 seconds of load or the following second.
The application recorded no replies to those messages by that cutoff.
Neither run produced the final reports needed to identify the last
successful handoff. The tests could not confirm the live connection
layout or whether data arrived later.

A [separate Mac run](https://github.com/ilhaformosa/maverick/actions/runs/52441679843/job/162226099761)
completed 144 windows before the first fixed H3 batch with 32 two-way
transfers. That batch had no concurrent UDP load. The supervisor reached
its 48-second limit without a window result. The number of admitted
streams and the last completed operation are unknown.

All three checks failed. The supervisors could not confirm that every
child process had exited, even though the jobs removed the staged
programs. These observations leave several questions open, including
whether the measurement process stalled, whether the two failures
share a cause and whether behavior changed between CLI versions.
Investigate admission, first reply, progress in each direction and
shutdown separately before drawing conclusions about transfer speed.

A [fourth check](https://github.com/ilhaformosa/maverick/actions/runs/52604300479/job/162778099475)
used the same two published 1.16.0 programs with an independent
supervisor. Four controls completed, including 16 two-way transfers,
32 uploads and 32 streams split evenly between upload and download.

On the first fixed H3 window with 32 two-way transfers, all 32 streams
connected. The targets verified six 64 KiB blocks and the applications
verified 23. Neither side recorded another complete block after the
first 19 ms of load. The first short request started about 153 ms into
the load and never reported a connection. A fresh recovery attempt
also failed. The test timer advanced while the sampled client and server
CPU totals stayed unchanged for about 19 seconds.

The window timed out after 20 seconds. The test driver did not exit
by the 48-second batch limit. The supervisor forced the group to stop
but could not verify that all its members exited. The study stopped
there. The test did not run the remaining controls, including the
automatic case with concurrent UDP. Local writes, partial blocks,
application receipt and process exit are separate observations.
The available evidence establishes a failure before teardown. It
does not identify where either program was waiting.

## Short requests and four clients after 1.14.0

The installed 1.14.0 CLI is the reference for the driver study. The
[clock changes](https://github.com/ilhaformosa/maverick/pull/264)
keep two exercises distinct. The echo waits for a whole request and
its end before replying. The duplex peer can send its own data while
it receives a request. Overlapping times must not be added together.
The SOCKS response is an upper bound on the time to remote admission.
It includes work required to return that answer.

### Which part of the request was late?

Across 288 local same-program windows, 9,216 short exchanges finished
during load and all 4,608,000 original datagrams arrived. The reverse
order did not confirm an initial decrease in speed. Some windows had
late datagrams. The private frame observer could itself alter the
latency distribution and is absent from the product.

* In five hosted echoes the delay after the first byte exceeded
  40 ms. Reading the rest of the bytes took under 0.1 ms. Waiting
  for the application to observe EOF took 45.8–183.2 ms.
* In a [separate hosted Mac run](https://github.com/ilhaformosa/maverick/actions/runs/52032006066/job/160880655679),
  a 1.14.0 duplex request took 667.0 ms including 451.1 ms waiting for
  the SOCKS response. Only 6 of 32 completed during load. UDP still
  progressed through the same connection. All 16,000 replies arrived,
  13,326 over 100 ms from submission. A development build in another
  position had a 164.7 ms gap. These positions do not establish an
  improvement or identify the cause of the original 411 ms gap.
* A [development build](https://github.com/ilhaformosa/maverick/actions/runs/52045887335/job/160925647409)
  had a 771.3 ms echo on one fixed H3 connection. The target read all
  request bytes, then waited 647.6 ms for EOF before replying. At least
  one fully timed UDP exchange per destination finished within this
  wait. Only 19 of 32 short requests finished during load, all 32
  eventually completed. The clocks do not identify the delayed task.

In that last window, 3,251 of 16,000 sends did not reach the local
proxy. All 12,749 remaining messages arrived at the application, 6,242
over 100 ms from send. In a separate automatic H3 window with a
dedicated reader, all 16,000 reached the target and were sent back to
the application socket, but the reader missed 313. The Mac host
receive-full counter rose by the corresponding amount in each window.
It covers all sockets on the host. Both single-client windows had
complete, timely replies to the first 250 messages per destination
and successful new TCP and UDP checks after load. Keep these
observations separate from the four-client losses below.

Offering more work to a new stream helped ordinary waits under 16
bulk transfers. With 32, the pooled p95 moved from 20.8 to 14.5 ms
while the p99 rose from 25.7 to 234.2 ms. Fourteen short requests in
two consecutive windows took over 100 ms. Other host work can affect
those counts. Keep the existing service order.

### Protect individual uploads as well as downloads

The 16-stream local controls compared eight combinations of opening
and service order. All 64 windows had first and last download quarter
means within 3.53% of each other when normalized by the overall mean.
The weakest download reached at least 94.23% of that mean at completion.
The same statistic on data received before the cutoff reached at least
94.12%. At 32 duplex streams an ordinary first-to-last comparison
could still hide a weak upload in the middle.

Two private comparisons used matched Apple Silicon release builds on
[ccd20625](https://github.com/ilhaformosa/maverick/commit/ccd20625176d2276caae3f9853ca4d203ed2b92d).
Each primary comparison started with 16 same-program windows followed
by 32 matched windows per treatment. Each of these 80 windows used
a 1.4 s load, 32 short probes (serial or requested at 35 ms intervals)
and 16 UDP targets with 1,000 messages each. We reversed program
positions and kept the final half separate. Additional server checks
included traffic without UDP. Aggregate bytes varied with speed.
No fixed-volume cost claim follows from these observations.

* **Mac server.** Give each client-initiated upload the same initial
  credit as the 128 KiB total. In the duplex comparison the weakest
  upload missed 90% of the mean in 17 windows with the old setting
  and none with this change. Its median paired rate rose 9.61% across
  16 blocks, 8.38% in the second half. But the unpaused shared
  workload in a different driver lost 3.02% in aggregate at the
  median of two opposite orders. Some short waits rose and the
  upload-only deficits remained.
* **Mac client.** Accept a ready 64 KiB upload in one read when the
  frame limit permits. In upload-only comparisons the weakest rate
  improved in 15 of 16 blocks. However, the median short wait increased
  in all 16. Among 1,024 short exchanges on each side the median moved
  from 5.77 to 6.97 ms, p95 from 9.00 to 10.04 ms and p99 from 24.47
  to 23.25 ms. Both the wait for admission and the time for the target
  to receive the request and its end increased.

Neither change is in the product.

### Four clients with their own targets

A later comparison used one UDP target and one connection per
client, with four simultaneous bulk transfers and short requests.
Each client sent 1,000 numbered messages. We tracked the first ten
on both inputs without retaining packet contents. Anonymous sender
positions include other traffic from the same client. A position
difference does not measure elapsed time, packets accepted by the
transport or their order inside the kernel.

* In a traced automatic H3 window, a client's messages 0–9 occupied
  seven segments. The operating system accepted the single send and
  returned both entries for each of the other six two-entry batches.
  All seven reached the primary and were handed to QUIC. The companion
  had already progressed 145–215 positions further in the client's
  output. Neither received-packet nor DATAGRAM totals increased for
  these segments.
* In a separate fixed H3 window the companion was behind. Two
  segments carrying messages 7–9 had both been submitted in full.
  The primary had already read traffic 136 and 134 sender positions
  later. Both batches were full. No additional listener yield was
  recorded while these segments waited in their input batch. Neither
  transport count advanced for them. The preceding five segments
  carrying messages 0–6 did advance, despite differences of 110–124
  positions at handoff.

The uninstrumented programs also showed missing messages, including
on staggered starts and after the first ten. Their application counters
cannot place the gap at a specific socket. A zero queue-drop count
does not establish delivery. Giving either input permanent priority
could delay the other. The earlier findings against resending data,
raising limits and disabling the connected sender still apply.

The ten-message boundary was a useful starting point for diagnosis.
It is not the end of the risk period. In the
[hosted observation](https://github.com/ilhaformosa/maverick/actions/runs/52036314451/job/160894551764)
a traced simultaneous window missed messages 16–19 on one client.
Another traced window missed twenty on one client even though the four
local applications sent their first messages about 2.5 ms apart.
The other uninstrumented gap could only be placed between client
transport and server transport counts. All 128 fresh checks passed.
These positions used the published 1.14.0 CLI and a separate observed
build of that revision.

A separate local experiment started the whole UDP series 20 or 100 ms
after the common start of TCP load. Each of the eight bulk endpoints
had already received and checked a whole block. All 240 windows are
included. Of 960,000 original messages, 52 did not reach the target.
In the instrumented cases the 41 missing messages belonged to 30
segments. They all had full system submission and reached the protocol
after a large difference in read order across the two inputs. In each
case the affected side had repeatedly filled its batch. The remaining
11 messages were sent by uninstrumented programs. Earlier starts
reduced the total number of large differences across all traffic
without establishing more reliable delivery to the application.

Keep checking numbered application replies, including after an idle
period. The receiving application's own socket can also fill. A
transport loss statistic alone cannot account for either result.

A separate bounded scheduling change gave the more persistently full
input up to two early turns while both had buffered work. Across 160
windows only one observed control missed messages. The uninstrumented
paired versions received all 128,000 originals each. Observed handoffs
without a packet count increase were less frequent in the combined
sample but more frequent on the primary. The two halves disagreed.
Keep the existing input selection and transport acceptance rules.

## What the controls establish

The 1.4 second exercise combines up to 16 two-way TCP transfers, 32
short TCP exchanges and 16 targets sending 1,000 numbered UDP messages
each. It checks the contents and target of every reply. The receiver
checks the original UDP targets again after load. It also requires a
midpoint marker and a final exchange on an existing TCP stream, then
fresh TCP and UDP work on the original H3 connection. A successful
recovery cannot repair a missing numbered message.

Cases ran alone with no project build competing for the local machine.
Other applications remained active. Each block reversed both condition
and program order. Differences below compare the two observations in
each role within the same condition and block. Each block supplies one
comparison, since packets share a connection and a pressure event. Development executables came
from matched optimized builds. Timing and forced stalls used disposable
builds. No instrumentation of packet contents ships in the product.

With the same release executable in both positions, the original
20 cases ran in 80 windows with each driver profile. This set includes
all four server-pause conditions and excludes the later `fixed-dual`,
`auto-fixed`, `fixed-single` and `auto-single` cases.

| Driver | Returned | Over 100 ms from send | Median absolute throughput difference | Combined proxy CPU difference |
|---|---:|---:|---:|---:|
| Optimized | 1,280,000 | 0 | 1.38% | 0.29% |
| Debug | 1,279,900 | 0 | 0.93% | 0.35% |

All 160 midpoint exchanges finished during load. The debug driver
missed 100 messages in one automatic, single-association window. The
client counted 100 fewer local arrivals. Host receive overflow also
rose by 100 but includes unrelated activity. Driver CPU in the cold
case was about 1,785 ms per debug window and 1,376 ms when optimized.
The driver affects timing. A single clean run cannot prove a fix.

In the optimized control, the median time to the slowest reply to
UDP message zero across 16 cold targets was 9.87 ms. With each target already warm it took
2.95 ms. With one local association the corresponding results were
9.52 and 3.17 ms. All used a warm outer connection. Advancing target
setup changes the experiment and adds traffic. The product sends no
such primers. The requested 60 ms server stops spanned a median of
61.9 ms and reached 62.8 ms, measured between signal returns.

A further 24 same-release windows measured the initial TCP setup
sequence and each resumption directly. Initial setup took 1.40 ms at
the median, versus 0.26 ms for the median of the following 15 setups.
This includes the local proxy and target. Over 64 server resumes,
960–1,120 previously sent messages were awaiting a reply at each
signal. All returned before the next stop or the receive cutoff. The
first observed reply took a median 1.01 ms (p95 4.41 ms), including
work sent earlier. The first reply to a newly sent message took
9.91 ms (p95 12.05 ms) including the wait for the next scheduled send.
These intervals start at signal return, which can precede an actual
application wakeup.

## Distinguishing two local limits

Holding one target's first consumption until a chosen point reproduced
a sharp boundary. Other targets kept running. Each row was repeated
four times with ten messages per target every ten milliseconds.

| First consumption delayed by | Queued | Rejected | Missing zero-based positions |
|---|---:|---:|---|
| 184 ms | 190 | 0 | None |
| 194 ms | 192 | 8 | 192–199 |
| 204 ms | 192 | 18 | 192–209 |

At the limit there were still 16,640 payload bytes available. This
explains how the old eight-message pattern can occur. The original
incident lacks a first-consumption timestamp. An isolated timing build separated
pool entry, stream assignment, authentication and the target-open reply.
For cold targets the p95 pool wait was 2.11 ms and stream assignment
0.52 ms. Median time to the first dequeue was 6.03 ms with bulk work,
1.38 ms without it and 6.88 ms with one local association. The largest
observed backlog at first consumption was 19 other messages without a
stop, or 69 under server pauses. These observations describe the
earlier 192-slot limit. See the [delayed admission comparison](#when-a-native-target-opens-late)
for the next change to the local input queue.

A separate limit precedes that queue. When a single SOCKS5 association
serves all 16 targets, consecutive bursts can arrive before macOS
reschedules the client. With the reader stopped, two bursts need
193,920 bytes of payload and local headers plus socket overhead. The
128 KiB socket delivered only 192–222 of 320 messages. At 196 KiB the
weakest result was 316. At 208 KiB all four payload rotations fit.
Larger bursts of 350 or 360 did not always fit.

This comparison introduced a step from 128 to 208 KiB at eight
native-capable targets. Linux still uses that threshold. On macOS it
applies when the [earlier startup request](#intake-before-the-first-read)
fails. At sixteen targets the Mac client can request
[1 MiB](#when-a-shared-input-stalls-during-transfer), then 768 KiB and
320 KiB if necessary. Each threshold is tried once per association.
The final fallback can request the initial size again. The allowance
lasts until the association closes. It cannot recover messages lost
before expansion. Explicit H2, direct SDK sessions and the server have
no such increase.

The targeted test stopped only its synthetic client, eight times for
roughly 15 ms at a time. The sender kept its deadlines. Each role below
had 16 windows and 256,000 sends, half fixed and half automatic H3, all
using one local association. Only missing local arrivals are shown.

| Comparison | Original | With reserve |
|---|---:|---:|
| 256 KiB experiment | 10,387 | 0 |
| 208 KiB experiment | 10,474 | 0 |
| Single attempt, 208 KiB, reversed roles | 10,302 | 0 |

The separate-association controls had no such gaps. In a different
64-window comparison without forced stops, doubling the batch to 20
messages per target every 20 ms kept total volume and rate constant.
The original role missed 52 local arrivals in a single window. The
candidate missed none. This rare event is supporting evidence only.

The 208 KiB trial increased the median longest gap between short TCP completions
in the stalled fixed-H3 case from 27.8 to 32.0 ms. Reversing roles with
the single-attempt code gave 27.6 to 28.8 ms. The receiver did more
useful work under this deliberate stall. Check the cost along with
the delivery gain.

Without stops, all 960,000 messages arrived in 60 confirmation windows.
Median paired changes for aggregate throughput (+0.76%) and combined
proxy CPU (+0.12%) were below identical-program absolute variation
(2.25% and 0.63% in 48 windows). The latter controls lost five local
arrivals. Short-request gap estimates changed sign between trials.
Identical-program gaps varied by 27.8% at the median. These observations
do not support a small speed claim.

## A longer gap on a shared Mac input

In a [hosted Mac run](https://github.com/ilhaformosa/maverick/actions/runs/51526197427/job/159241503949)
the 208 KiB program missed 588 of 64,000 messages across four shared
windows. All losses preceded local intake. The three affected windows
peaked at 460–471 sends in ten milliseconds. Another with 480 sends
lost none. Send density does not measure actual backlog.

A separate local experiment compared 208 KiB with one further request
for 320 KiB at the sixteenth destination. Without a reader, three
160-packet bursts delivered 335–389 of 480 messages at 208 KiB.
All eight trials at 320 KiB delivered 480, including both size orders.

The full proxy comparison used optimized builds of the same source
except for this reserve change. A test driver suspended only its client
eight times at 100 ms intervals, beginning 198 ms into the window.
The median suspension was about 26 ms. Independent send deadlines
remained in force. Fixed and automatic H3 ran with reversed roles.
The two columns below show missing messages. Sends are per role.

| Condition | Sends | 208 KiB | Two steps |
|---|---:|---:|---:|
| Shared input, short client stops | 256,000 | 17,545 | 0 |
| Separate inputs, short client stops | 128,000 | 0 | 0 |
| Shared input, no stops | 256,000 | 0 | 0 |

All 16 original shared windows with stops lost messages at intake,
including 8,687 in the first order and 8,858 in the reverse. The
paired changes under stops were −1.58% aggregate throughput, −0.66%
for the slowest stream, +1.57% combined proxy CPU per GiB and +4.53%
for the longest gap between short completions. The larger input did
more work. The slowest retained TCP check finished 12.52 ms after
pressure with the extra reserve and 3.75 ms without it.

Without stops the paired changes in throughput (+0.32%) and CPU per
GiB (−0.26%) were smaller than absolute variation in 32 identical-program
controls (1.06% and 1.05%). Across all 112 windows, no received reply
was over 100 ms late from send. All original TCP and UDP checks passed.
Memory pressure stayed normal with no increase in recorded swap activity.
The further request adds up to 112 KiB per qualifying local input and
lasts until that association closes. Fewer active destinations later
do not undo it. Longer gaps and losses further along the path remain
possible.

## Linux input drops with a shared association

In the [first Linux comparison](https://github.com/ilhaformosa/maverick/actions/runs/51520674562/job/159223589009),
both 1.11.0 and the reviewed build requested 128 KiB. Four fixed H3
windows lost 359 of 64,000 messages. Four automatic H3 windows lost 287
of 64,000. In each window the gap before local intake matched the
drop count on the client's SOCKS5 socket. The host receive overflow
counter rose by the same amount. These measurements describe one loss,
so do not add them. All 28 windows with separate inputs had complete
delivery.

The driver schedules ten messages per target every ten milliseconds.
The mix rotates over four payload sizes. The 16 targets alternate
between 64 and 96 large messages per 160-packet burst. Including the
local header, those bursts carry 82,048 and 111,872 bytes before OS
overhead. All 646 missing messages fell in 74 of the 400 larger bursts.
No burst lost more than 12. No first burst lost a message. These are
observed application sizes. The kernel's per-packet cost was not measured.

For a shared input, Linux now uses the 208 KiB step.
[Linux socket accounting](https://man7.org/linux/man-pages/man7/socket.7.html)
can report twice the requested size. If both requests are honored,
the limit rises from 256 to 416 KiB. This does not measure resident
memory. The request remains subject to the [host limit](https://docs.kernel.org/admin-guide/sysctl/net.html).
Maverick leaves the host settings unchanged.

Compare the loss and the last confirmed boundary in each window. Also
review the slowest stream, the gap between short replies and process
CPU time per GiB. A missing reply can extend the receive tail to the
cutoff. CPU percentage and the start time of the follow-up transfer
can both change for this reason.

## Competition across four clients

In 40 same-program controls we rotated the short-traffic owner and
covered one or four destinations per competing client, alongside
single-client references. There were no missing messages. Each
destination in those controls had its own local association. The
slowest client's throughput varied by up to 5.77% across the four
groups with four targets per client.

To exercise the shared input during contention we also kept all 16 UDP
targets on one association, distributing 16 bulk streams over four
clients, four apiece. We checked one H3 connection per client and
verified each transferred stream. This separate diagnostic driver ran
with and without the short stops of the client handling UDP.
On an unpaused, same-release control the application missed 50 messages
in one window. All 50 were submitted by the client. None were counted by
the server transport. In 48 paired windows the optional reserve removed
6,062 local input gaps under forced stops. Both roles still had seven
windows with later gaps (362 vs 275 messages). The slowest client's
median paired change was −3.31%. We do not attribute a small throughput
change to the reserve given variation between identical programs.

In two diagnostic runs we matched locally generated UDP segments with
the order in which the server handed them to its transport. The
diagnostic code used temporary equality labels, without recording
packet contents or altering any acceptance rule. We checked that every
label used to match a message was unambiguous. Timing and memory
figures from these builds are unsuitable for speed comparisons.

* In 32 windows the missing 194 messages belonged to 114 segments
  that all reached the server input. Later segments from the same
  client had already advanced by 127–242 positions for those segments across the affected
  windows. The receive count did not advance for the affected segments.
* A second 32-window observation identified both socket inputs. All
  169,998 message-bearing segments were accounted for. One window lost
  29 messages. All nine affected segments arrived via the primary input.
  Segments from the companion had advanced by 128–209 positions.

These are observations of local scheduling and delivery. The gap is
distinct from a full SOCKS5 receive buffer. No limit on accepted packets,
authentication check, retransmission behavior or trust setting changed.

## Changes rejected

* Allowing parallel stream requests on a single resident connection
  saved little time at the application boundary. Across 96 windows
  both roles delivered everything. Median first-reply improvement
  was smaller than variation in that measure. The default gate stays.
* Checking for one pending stream earlier in the driver's turn gave
  mixed results in 72 windows. Combining it with parallel requests
  improved some first arrivals but made others slower. The original
  role in one comparison and the experimental role in the other lost
  56 and 31 messages respectively before local intake. Both builds
  still used the original socket allowance.
* Restricting a fast Mac client to a short feedback interval after
  32 native sends with no new acknowledgments initially eliminated
  57 gaps. The reverse trial lost more. Over both trials, each role
  had seven affected windows out of 60 (251 vs 290 messages).
* Serving a busy primary batch in groups of three before polling the
  companion again increased windows with later gaps from 5 to 20
  out of 54 per role, with missing messages increasing from 184 to
  919. Static weighting can move the delay to the other input.
* Avoiding the connected batch sender on a busy server connection
  after receiving a DATAGRAM eliminated 60 missing messages across
  three affected windows, with 48 windows per role. The client
  handling UDP lost 2.69% throughput at the median. With UDP on all
  four clients and one target each, the slowest client lost 10.55%
  against same-program absolute variation of 1.49%. The measured
  cost ruled out adopting this change.

## Limits of this evidence

The earlier reports of concentrated delays in hosted measurements
were not reliably reproducible with the isolated local driver. The
only replies more than 100 ms late in this local series came from
intentionally holding the first consumption for over 180 ms. A missing
reply has no measured round-trip time. A transport loss count can
increase even when every numbered reply arrives. Retain both counts.

The 34 local Mac comparisons covered 1,620 windows, including 1,500 with
retained-stream checks. All 1,500 midpoint markers completed during load.
Forced failures, diagnostic builds, identical programs and competing
approaches share this count. Pooling their messages into one delivery
ratio would obscure the different experiments. Memory pressure stayed
normal and the recorded swap counters did not grow. Other applications
were active throughout. No long-distance network or independent device
was involved.

## Separate the application from the proxy

On one shared Mac, the verified 1.12.0 program filled both test
positions under the same loopback workload. Across
64 windows all 1,024,000 messages arrived. No actual-send round trip
exceeded 100 ms. The [application controls](LOCAL_VALIDATION.md#separate-the-local-sending-and-receiving-applications)
kept the same targets and application socket but separated the local
reader, or both reader and sender, from the parent.

A private driver also paused the application reader halfway through
16,000 replies. With a 65 ms request all messages arrived in eight
affected windows. With a 115 ms request 4,574 messages were missing
**after** the proxy reported a local send and 2,510 more arrived over
100 ms after sending. The host-wide receive overflow counter rose
by 4,574 in that series. It cannot identify the socket. A larger proxy
input cannot recover those replies.

Delaying the application sender by 70 ms had a different effect.
Immediately resuming its original deadlines left 1,336 messages missing
before proxy intake in one comparison. Spacing the remaining ten-packet
bursts at least 3 ms apart removed that gap in the corresponding driver
control. There is no application pacing or automatic replay in the proxy.

The slowest short TCP exchange in the study took 643.218 ms. It used
a shared H3 connection while the machine was fully busy at the sampled
boundaries. Of the 635.498 ms setup interval, 619.974 ms elapsed between
writing the SOCKS request and receiving confirmation. A separate timing
build recorded local waits, stream checkout, authentication and target
opening on 1,536 more short requests under the sender pause. No setup
in that follow-up exceeded 22.222 ms. Neither the isolated slow exchange
nor the previous 799 ms observation has a confirmed cause.

## Longer pauses and cold admission

A controlled comparison used two builds of the 1.12.0 source differing
only in the requested Mac receive reserve at the sixteenth destination.
Each window included 16 duplex TCP transfers, 32 short exchanges,
16,000 numbered UDP sends and a subsequent recovery check. Both fixed
and automatic routes used independent application processes, aligned
and staggered bursts and reversed program assignments. The counts are
missing replies per role.

| Workload | Sends | 320 KiB | 768 KiB |
|---|---:|---:|---:|
| No requested pause | 512,000 | 0 | 0 |
| Stop only the client for about 50 ms | 512,000 | 8,839 | 0 |
| Same stop with 224 MiB of TCP work | 256,000 | 4,223 | 0 |
| Sender catches up after 70 ms | 512,000 | 9,957 | 0 |

These differences occurred before local intake. A direct 640 versus
768 KiB comparison still left 440 messages missing at 640 KiB during
sender catch-up. The 768 KiB experiment requested up to 448 KiB more
socket space than 1.12.0 per qualifying association. The kernel may
refuse or cap it. This is separate from measured process memory.

The fixed-work comparison held the CPU sampling window through the
same tail. Median paired changes were within 0.1% for throughput,
the slowest TCP stream and combined proxy CPU per GiB. The unpaused
automatic case initially showed a 5.26% slowest-stream decline. Eight
additional reversed-order blocks gave a 1.04% decline. Identical
programs alone ranged from a 28.76% drop to a 13.12% gain. Keep all
observations. There is no speed claim. All 5,069 late replies in the
last row occurred in the one fully busy window with the slow TCP
request. There is no repeatable latency conclusion from that event.

A second experiment varied only the automatic target queue, keeping
the existing byte cap. Hold the native fixture server until intake or
use a silent UDP socket and wait for ordinary H2 fallback. Send up to
24 messages between intake checks. Compare one, four and 16 targets,
using 64-byte packets and the four mixed sizes. Each payload identified
both its destination and sequence number. After draining, send a new
marker to each target on the original association.

| Packets per target | Offers per role | Rejected at 192 positions | Rejected at 256 positions |
|---|---:|---:|---:|
| 192 | 32,256 | 0 | 0 |
| 250 | 116,000 | 26,912 | 0 |
| 264 | 2,112 | 576 | 64 |

At 250 all 116,000 candidate requests reached the targets and replies
were sent to the local socket. In one saturated 16-target window 124
were absent at the application. The separately scheduled reader
received all 32,000 candidate replies in its own mixed-size group.
The 184 trials, including identical-program controls, verified 1,288
recovery markers. No missing payload was resent. On equal admitted work
the median paired proxy CPU change was -0.48%. Carrying extra packets
still uses extra processing and memory. A full host and the intentional
automatic fallback delay both affect latency. Neither adjustment
guarantees lossless UDP or changes the carrier selection policy.

## When a native target opens late

In [one Mac job](https://github.com/ilhaformosa/maverick/actions/runs/51659790267/job/159686038151)
the 1.12.0 control received all local packets. One destination missed
numbers 192 through 220. The local input queue rejected exactly 29
messages. The first packet took about 227 ms to reach the target.
The cause of the delay remains unknown.

A separate loopback study used a warmed connection. Hold the test
server during admission, send ten packets every ten milliseconds
and observe the target and a separate receiving process. Compare
fixed H3 and automatic selection requiring native UDP. The three
client builds used the 1.12.0 source and the same local native
libraries. They differed only in the two local queue limits. With
221 mixed offers the older queue reproduced the same missing range.

| Offers per target | Offers per role | Missing at 192 slots, 128 KiB | 256 slots, 128 KiB | 256 slots, 150 KiB |
|---|---:|---:|---:|---:|
| 221 mixed | 15,912 | 2,088 | 72 | 0 |
| 250 mixed | 17,000 | 3,944 | 1,360 | 0 |
| 250 small | 4,000 | 928 | 0 | 0 |

The original role was run separately in both comparisons with the
same counts. Small packets carried 64 bytes. The mixed cycle used 4,
256, 1,024 and 1,100 bytes. At the new limit, 264 small offers still
lost eight and 133 full-size offers lost five per target. In 256 trials
with 238,080 offers, the only missing packets were those rejected on
entry. All 1,108 subsequent recovery messages arrived. Holding the
server delayed many replies by more than 100 ms. No accepted reply
took over 100 ms after release. This does not predict latency without
the deliberate pause.

At equal volume, an initial four-pair comparison with one fixed H3
target showed 24.30% more combined proxy CPU. All eight windows
overlapped other compilation. Additional balanced comparisons kept
the initial data. Across ten four-position blocks per case, median
CPU changes were −1.62% for 192 mixed messages and −1.30% for 109
maximum-size messages. Four and two blocks respectively still showed
increases over 10%. Identical programs alone varied by up to 26.87%.
Only one of twenty blocks had no interference flag. The cost increase
did not recur consistently. These data do not establish a speed or
CPU benefit.

Increasing just the slot count still lost 1,432 of the 36,912 offers.
The selected native-only limit adds up to 22 KiB of pending payload
per target, or 1.375 MiB across 64 fully occupied targets in one
association. Allow for queue metadata as well. The separate 192-slot
inbound handoff in each transport is unchanged. The proxy cannot
recover missing application reads or guarantee delivery under overload.

## Return traffic on a busy Mac connection

The [installed Mac comparison](https://github.com/ilhaformosa/maverick/actions/runs/51678676672/job/159748566797)
had a window with 16 independent SOCKS5 associations on one H3 connection.
Out of 16,000 sends, 243 were missing before local intake and 234 between
intake and queueing. All 15,523 that reached the targets got replies.
The server handed 15,523 replies to its transport. The client received
13,833. Its local app received the same 13,833. The server counted 1,690
lost datagrams on 231 lost QUIC packets. Host receive overflows rose by
474 during that window. One QUIC packet can carry multiple datagrams.
The host count includes all sockets. It cannot establish which socket
overflowed.

A separate Mac study varied the client's receive allowance while keeping
the same server behavior and 16 targets. Each window included 16 duplex
TCP transfers, short requests, 16,000 numbered datagrams and new TCP
and UDP recovery traffic on the original connection. The target could collect replies for 32 or 112 ms
while continuing to read incoming messages. The test could also stop
only its own client for 100 ms beginning 10 ms before those replies
were due. Controls included ordinary forwarding, eight short server
pauses, target delay only, a client stop only and the same program in
both positions. No original message was resent.

The first 384 windows compared three receive limits on the outer
client socket. A deliberately small 1 MiB request missed 3,042 of
448,000 replies across 28 windows. In the direct comparison between
the original 2 MiB and 4 MiB builds, each handled 1,920,000 offers.
The old limit missed 548 replies in five windows and the larger one
missed none. All five had both a target delay and a stopped client.
Other controls at 2 MiB also recorded loss. Increasing every client's
receive allowance to 4 MiB would have affected many untested workloads.

The next comparison requested extra room only on Mac client connections
with at least 16 concurrent requests including native datagrams. The
observation sampled the socket limits and queue occupancy on the two
test processes every 50 ms. A sample can miss a short peak. This
distinguishes the requested limit, the queued bytes observed during
a pause and the processes' resident memory. The last figure does not
capture the full cost to the kernel.

All 408 observed windows showed the intended socket limits. The table
uses matched roles within each comparison. The 2.5 MiB rows include
the additional checks of interaction timing. The 3 MiB comparison had
its own original positions.

| Workload | Sends per role | Missing at 2 MiB | Missing with the increase |
|---|---:|---:|---:|
| Ordinary forwarding, 2.5 MiB | 512,000 | 0 | 0 |
| Eight 10 ms server stops, 2.5 MiB | 256,000 | 0 | 0 |
| 32 ms batch and client stop, 2.5 MiB | 512,000 | 178 | 0 |
| 112 ms batch and client stop, 2.5 MiB | 512,000 | 407 | 0 |
| All four cases, 3 MiB | 1,024,000 | 358 | 0 |

The smaller increase adds up to 512 KiB of requested kernel space on
a qualifying client connection. One observed receive queue reached
2,116.283 KiB. Ten of 112 original positions lost replies, versus none
of 112 with the extra room. There were 89,633 and 89,537 replies over
100 ms respectively. All of those late replies were in the two
combined holds. In the shorter combined hold the late count increased
from 20,662 to 21,240. There is no general latency improvement here.

The first eight paired blocks for that shorter hold suggested a 4.33%
slowest-stream slowdown. Across all sixteen the median was 2.66% slower.
The 95th percentile of short-request time increased in twelve of those
blocks, by a median 2.180 ms (16.62%) over all sixteen. The seven
blocks in which all short requests completed before the deliberate
holds showed a median increase of 0.123 ms. This is a subset selected
by completion time. Keep the full result, including a possible cost
under pressure. Ordinary forwarding showed a median increase of
0.093 ms. In the longer hold the median fell by 0.261 ms.

Across all 56 paired blocks with the smaller increase, median changes
were +0.59% for throughput, +1.05% for the slowest stream and −0.29%
for combined proxy CPU per GiB. The paired median change in combined
process memory was +0.063 MiB. Only 18 of these blocks had no observed
interference. The separate identical-program positions varied, and
some also lost replies. Host activity precludes a speed claim.

The entire study retained 792 windows, including the smaller control,
deliberate stalls, both scheduling orders and all follow-ups. Every
window recovered on the same connection. All measured gaps were on
the return segment. This supports the smaller conditional request.
It does not establish which individual socket overflowed on the hosted
machine, guarantee UDP delivery, or justify resending application data.

## When a shared input stalls during transfer

After the first intake change, the [Mac PR](https://github.com/ilhaformosa/maverick/actions/runs/51690051608/job/159786099776)
and [main](https://github.com/ilhaformosa/maverick/actions/runs/51692419214/job/159794017466)
checks each had a gap in a control using the same program in both
positions. One missed 13 of 16,000 with separate sender and reader
processes. The other missed 280 with a separate reader. All were
after the first 250 messages per target and before local proxy intake.
The machine-wide UDP receive overflow count increased by 13 and 280,
respectively. During a 92.234 ms interval between application reads
in the second case, the driver sent 857,728 bytes including local
headers. These counters cannot locate a specific socket or determine
why the processes did not make progress together.

A local comparison kept the integrated source, automatic policy,
16 targets on one input, 16 duplex TCP streams, 32 short requests and
16,000 numbered datagrams per window. Only the local socket request
varied between builds. In the client-stop cases, the test paused only
its own client about 938 ms into the window, after the initial
exchanges. The pause lasted about 92 ms unless otherwise specified.
Independent sender and reader processes could keep working during the
pause. A separate case delayed the sender for 70 ms and then let it
catch up to the original schedule. This could
put earlier work inside the later stop. The test used a matched
observation interval even when delayed traffic needed a longer drain.

First, each case ran in two blocks of four with the same program.
Each alternative used eight blocks per case, reversing the assignment
of the outside two positions. The table shows end-to-end missing replies
per 256,000 offers in each column and row. Read the first two columns
together, then the last two. Each alternative has its own 768 KiB control.

| Traffic | First control (768 KiB) | 896 KiB | Second control (768 KiB) | 1 MiB |
|---|---:|---:|---:|---:|
| Independent reader | 0 | 0 | 0 | 0 |
| Independent sender and reader | 0 | 0 | 0 | 0 |
| 70 ms sender delay | 0 | 0 | 251 | 0 |
| Late client stop | 4,492 | 1,197 | 4,602 | 0 |
| Late stop with staggered input | 4,485 | 1,076 | 4,345 | 0 |
| Late stop with fixed TCP traffic | 5,520 | 2,211 | 5,461 | 0 |
| Sender delay and late client stop | 15,738 | 12,235 | 15,777 | 9,076 |
| 120 ms client stop | 11,674 | 7,885 | 11,502 | 4,521 |

In the three matching late-stop cases without an extra sender delay,
the two positions each received 768,000 offers. Increasing the request
from 768 to 896 KiB cut misses from 14,497 to 4,484. Going from 768 KiB
to 1 MiB in a separate comparison cut misses from 14,408 to zero.
The smaller socket missed input in all 48 of its windows. In the three
paired blocks without interference flags it missed 1,576 and the larger
one missed none. These were local input gaps. The host overflow count
matched the missing count in 41 of the 48 affected windows. No case
showed displacement to a later handoff.

The stops in that comparison lasted 92.454 to 95.789 ms. During them
the test handed 857,728 to 969,600 local bytes to the OS, according
to the application clocks. Samples of the proxy socket showed median
peak queued bytes of 786,388 and 898,504. The corresponding medians
of peak kernel memory charged to the queue were 3,641,856 and 4,162,048
bytes. The kernel's separate accounting ceiling rose from 6 to 8 MiB
on this system. Limits, sampled use and process memory are different.
Across the matched blocks the paired difference in the client's sampled
peak resident memory was +0.508 MiB at the median. Activity between
samples could be missed.

A larger local allowance cannot repair an arbitrary stall. Including
the extra sender delay in the late-stop group changes the comparison
to 30,185 versus 9,076 missing out of 1,024,000 per role. Across
**all eight conditions** it was 41,938 versus 13,597 out of 2,048,000.
Every remaining gap in the larger position was in one of the two
deliberately overloaded cases. Replies over 100 ms from send grew
from 12,797 to 13,221. The three matched stops saw 2,491
versus 2,571, with 26 and 13 classifications close enough to depend
on clock uncertainty. A packet that never arrives cannot count as
late. No decrease in late delivery is established.

All 576 initial windows had 16,000 sends during the load interval,
a verified retained TCP connection and fresh TCP and UDP recovery.
Each used one H3 connection with 116 stream reuses. All 18,432 short
requests completed. The system reported other compilation, high load
or another interference indicator around 512 of these windows. Across
the three matched stops the median paired differences for 1 MiB were
−0.02% in combined TCP rate, −0.06% on the slowest stream, +1.13% in
proxy CPU per GiB and +0.208 ms in the 95th percentile of short-request
time. These timing estimates have substantial same-program variation.

Two initial slowest-stream changes warranted a second comparison.
Staggered input fell 5.42%. With both the sender delay and the late
stop, the slowest stream fell 5.77% and total throughput fell 5.26%.
Four of eight blocks crossed the 5% slowest-stream threshold in each
case. Under the same deadline, the test reversed the paired positions
for eight more blocks per case. It also ran four blocks per case with
each program in both positions. The extra 128 windows recovered successfully.
All had interference indicators.

Over the combined 16 paired blocks per case, the slowest stream was
1.22% slower with staggered input and 4.86% slower with both delays.
In the latter case overall throughput was 4.60% lower and CPU per GiB
3.61% higher. The result depended on program order. Changes in the
slowest stream ranged from −27.33% to +47.92% with identical programs
in that case. A performance cost under heavy pressure remains possible.

The client now asks once for 1 MiB at 16 simultaneous targets on a
native-capable Mac SOCKS5 association. If declined, it tries 768 KiB
and then 320 KiB until one succeeds. The maximum request is 256 KiB
above the first integrated comparison and 704 KiB above 1.12.0 for
that socket. The allowance lasts until closure. The reason for the
change is the reduction in reproducible intake losses. No application
data is replayed. There is no new listener, larger per-target queue
or system-wide change from this adjustment.

## Which streams wait on a busy Mac connection?

The initial observation compared the last quarter of the TCP downloads
with the first quarter. It followed opening order when the stream labels
and task starts were independently reversed or shuffled. In 40 local
controls with the same optimized program in both positions, all 40
favored the first four of sixteen streams. The median difference was
12.76%. Start times spanned at most 0.023% of the window. Without UDP,
the difference was 0.21% in four controls. In a 3.5 second test the UDP
and short traffic still ran in the final 1.4 seconds only.

A busy UDP association can get an extra turn before normal application
polling. It may skip every TCP writer to find a ready datagram. Updating
the normal cursor as well repeatedly skipped the same ready responses.
Using a separate position on the Mac server reduced the median absolute
gap from 12.15% to 3.18% in eight pairs. The short-request p99 rose
from 12.28 to 14.38 ms. A separate reply budget lets the first two
frames use an empty output slot without waiting for the next normal
poll. The hello and admission reply usually fit. Padding consumes this
allowance too. All frames still use the same capacity and completion
checks. With competing traffic, the server also checks for feedback
after two full bulk bursts within a turn. This uses the existing pause,
acknowledgment and small-write rules. Competition includes multiple
Mac server connections sharing a socket, even when they carry only
TCP. The extra datagram turn still needs queued UDP messages.

### Local paired controls

The experimental programs were built from `c373a02` with one or more
isolated changes. Blocks used both execution orders. Each 1.4 second
mixed window used one connection, 16,000 numbered UDP messages and
32 short requests. Comparisons included both serial requests and
independently scheduled launches. The table shows absolute differences
between the first and last quarters by opening order and median paired
changes in rates and proxy CPU per GiB. A negative rate change means
less throughput.

| Duplex streams with UDP | Pairs | Earlier gap | Revised gap | Weakest download | Aggregate | CPU |
|---|---:|---:|---:|---:|---:|---:|
| 4 | 2 | 2.82% | 1.89% | −1.51% | −1.76% | +2.21% |
| 8 | 2 | 6.85% | 3.22% | +2.08% | −0.22% | +0.24% |
| 16 | 12 | 12.94% | 1.58% | +5.75% | −0.21% | +0.25% |
| 32 | 2 | 22.85% | 0.04% | +14.38% | −0.30% | +0.33% |
| 16 for 3.5 s | 2 | 5.62% | 0.55% | +4.63% | +0.89% | −0.92% |

All 12 revised 16-stream windows were within 5%, seven within 2%.
The median slowest stream went from 7.72% below the connection mean to
1.08% below. The pooled short-request p99 moved from 13.97 to 13.08 ms
for 384 requests on each side. No request crossed 100 ms. This cannot
measure a reduction in such events. Same-program absolute paired
variation was 0.94% for aggregate rate and 0.83% for CPU. Neither small
change establishes a speed or CPU benefit. The other shapes have few
pairs. In four download-only pairs with UDP, the weakest rate fell
7.56%, including one pair that improved. At 3.5 seconds it improved
10.01% across two pairs. No general claim about one-way transfers
follows from these observations.

### Alternatives and limits

Reversing response processing and enabling incremental HTTP responses
left the original bias. Rotating the request list could move the slow
position into the middle. Tracking cumulative service also failed to
help the weakest stream consistently. Halving the write size cost
21.67% of the weakest download. Checking feedback on every short burst
cut short-request time but cost 49.99% on the weakest stream and 10.58%
in aggregate. Prioritizing only the first 16 KiB at the QUIC layer
left a 13.06% gap. Giving an application poll priority over an otherwise
empty turn did not establish a latency improvement.

The full ordering study included 15 alternatives and combinations,
340 windows, 10,880 short requests and 5,056,000 UDP messages. All
numbered replies arrived with none over 100 ms from actual send.
The driver recorded memory pressure and thermal state, checked program
identities and verified retained streams and fresh requests. An early
reserve guard stopped one comparison before any traffic. The subsequent
comparison used the remaining time on the same clock. See the
[local procedure](LOCAL_VALIDATION.md) for the controls. Measurements
are limited to loopback on a shared host.

## Intake before the first read

A local control sent 160 numbered SOCKS packets per burst, ten per
target, with payloads cycling through 4, 256, 1,024 and 1,100 bytes.
Without a proxy or any concurrent reader, a single 128 KiB input missed
78–99 messages from two bursts. At 208 KiB it accepted two bursts
but lost 122–138 from three. At 320 KiB and 1 MiB it received all three.
Sixteen separate 128 KiB sockets also received everything. These 120
small controls reversed capacity order and varied the target interleaving.

The proxy test paused its client 85 ms after bulk startup.
The first three bursts were due at 100, 110 and 120 ms. Deliberate
pauses of 31 and 41 ms therefore cover about two and three bursts.
Early fixed and automatic H3 controls lost 2,843 messages on cold shared
inputs. Separate inputs, previously warmed targets and staged opening
had no such losses. There were no rejections by the per-target queue.

* In eight pairs a 208 KiB request before the first read reduced
  intake losses from 1,428 to 552. The shorter pause had no remaining
  loss. The longer one still overflowed the input.
* In sixteen pairs including warm and separate controls, a 320 KiB
  request at startup reduced 2,441 losses to zero. Each position
  offered 256,000 messages. All retained and fresh probes passed.
* A Mac SOCKS5 association eligible for native UDP can now request
  320 KiB before it announces the local endpoint. This adds up to
  192 KiB to the initial allowance. If the request fails, the original
  128 KiB request remains required. At eight targets the earlier
  208 KiB step applies only if the initial reserve failed. The existing
  16-target allowance and fallbacks remain in place. The OS controls
  actual capacity and resident memory. The socket is released
  on association closure. No per-target limit changes.

### Simultaneous pressure

The combined Mac study used 50 pairs of four-client, shared-input,
serial, scheduled, paused and catch-up controls. Both positions sent
704,000 messages and passed 74 recovery checks apiece. The original
program missed 712 messages before local intake in two forced-stall
comparisons. The candidate had no intake gap and seven missing messages
between client submission and server receipt in a different comparison
with four clients. The earlier program had also shown a five-message
gap there in a separate control. The affected clients missed part of
their first ten messages. Neither local queue counters nor a connection's
loss total can identify the exact cause.

In the 36 pairs with per-stream startup records, the absolute
first-to-last difference fell from 11.63% to 1.30%. All 36 revised
windows were within 5%. The short-request p99 across those conditions
moved from 61.55 to 58.54 ms. Both positions had zero responses above
100 ms from actual send. Delaying the generator still caused thousands
of late replies against the planned release time. In the comparison
with six pairs of ordinary arrivals the aggregate rate was 1.78%
lower. Across all 50 pairs the median changes in total throughput and
CPU per GiB were −0.59% and +0.31%. No general speedup is established.

In a separate four-client comparison without short requests, the first
launches were within 83 microseconds for synchronized starts and
6.96–7.95 ms apart for staggered starts. Both programs received all
messages in all 16 windows. This does not resolve the intermittent
gaps. A separate 117 ms sender delay with staggered traffic and
repeated server pauses lost 40 messages before intake once on the
earlier build. Neither position reproduced that occurrence in the paired
test. The early reserve cannot restore data already lost later in a run.

### Reaching a specific limit

The following cases intentionally stop the local fixture server before
target admission, one time per window. The capacities are the same for
both programs. Each row covers four windows and 64,000 messages.

| Requested pause | Payload bytes | Slot refusals | Byte refusals | Over 100 ms after send |
|---|---|---:|---:|---:|
| 205 ms | Mixed | 0 | 0 | 8,906 |
| 297 ms | Mixed | 2,256 | 720 | 16,022 |
| 205 ms | 1,100 | 0 | 4,145 | 8,428 |
| 297 ms | 1,100 | 0 | 10,306 | 8,896 |

All 17,427 missing messages matched local admission refusals. The first
affected zero-based sequence was 256 with mixed sizes and 139 with
1,100-byte payloads. The byte check runs before the slot check.
The two counters describe mutually exclusive refusals. A target can
hit both limits on different messages. All sixteen recovery checks
passed. This intentionally excessive workload is separate from the
40 ms pause tests.

### The receiving application

Fourteen Linux native jobs across seven merged changes ran 28 windows at
each actual capacity and input count. One socket at 208 KiB lost 302
responses across nine windows after a successful local write. All
302 matched the affected application sockets' drop counts, with each
socket counted once. One socket at 1 MiB and sixteen sockets at either
capacity lost none. All four combinations used 448,000 sends each.
The same executable ran in both buffer positions within a job.

On macOS the separate application reader started 35 ms after the first
scheduled burst. Four windows with one 208 KiB application socket lost
1,187 replies after a local write. A 1 MiB socket or sixteen separate
208 KiB sockets lost none. The Mac counts local handoffs. This test
does not identify drops for an individual Mac system socket.
See [receiving many UDP replies](INTEGRATION.md#receiving-many-udp-replies).

Yielding to the runtime after each local send to a shared native
association moved the missing count from 535 to 462 at a 24 ms reader
delay. At 35 ms the counts were 598 and 596, and one target still
missed 20. A scheduling yield cannot make a stopped reader drain its
queue. This experiment is excluded from the product.
