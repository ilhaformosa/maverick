# Short H2 transfers after 1.8.0

These are synthetic loopback comparisons of the published Apple Silicon
programs. The two roles used the same driver, fixtures, logging and
UDP settings. The driver checks data, order, EOF, flow count, one active
connection at the end, zero H3 queue drops and server drain. A real file
includes destination sync. The file system can cache both sides.

## What changed between the releases

The primary comparisons used a 500 ms pause before process startup and
another 500 ms on the same pair before the final transfer. Each trial
covered the first stream, a second stream, a 2 MiB upload followed by
three transfers, and one resumed stream. A first upload can itself
trigger extra receive credit. The measurements below include local
request setup and exclude CLI launch. A positive percentage means the
newer binary took longer.

The memory comparison hid one copy of 1.7.0 and two independently
labelled, identical copies of 1.8.0. Each copy appeared twice per
six-position block. The file comparison used both versions twice in
alternating four-position blocks. The first analysis compared all
labels before decoding. For memory, the table includes both copies
of 1.8.0 with equal weight. Each block contributes one log time ratio
using the trial medians. Intervals below resample whole blocks with
replacement, 9,999 draws. These are estimates on this machine with
no adjustment for the number of comparisons.

| Transfer | Blocks | First | Second | After upload | Resumed |
|---|---:|---:|---:|---:|---:|
| 64 MiB memory download | 12 | +0.31% | −1.56% | −3.95% | +0.87% |
| 64 MiB file download | 8 | +1.03% | −0.55% | −2.65% | −1.24% |
| 32 MiB memory upload | 12 | +4.85% | −1.62% | +0.18% | +6.40% |
| 32 MiB file upload | 8 | +7.31% | −16.34% | +0.81% | +2.79% |

For the 64 MiB download after priming, the estimated 95% intervals
were −6.40 to −1.38% for memory and −5.65 to +1.47% for files.
Individual repeat gaps were often larger than the change. There is
no stable reproduction of a 5.8% throughput regression here. There
is also no basis for a small speedup claim. Resumption remains noisy.

The 32 MiB first upload deserved a closer look. Its interval was
+2.97 to +6.84% for memory and +3.47 to +12.23% for files.
The two copies of 1.8.0 differed by 2.65% on the first memory upload.
The file medians were 45.58 and 48.03 ms. Setup time scarcely changed.
The large second-transfer difference reversed the first result.
A separate two-block screen across 37 more sizes and directions,
including 4 KiB files, is exploratory. It cannot establish equivalence.

### Switching one endpoint

Each of eight client and server combinations occupied every position
once. Returning to the default event interval used one explicit worker
per endpoint. The 32 MiB upload retained the two 500 ms pauses.
The 64 MiB download used no added pause. For the first upload with
the previous client and the new server, completion time rose by 6.05%
with the browser profile and 4.93% with rustls. With only the client
upgraded it changed by +1.47% and −2.76% respectively. This comparison
includes process and scheduling differences. It informed the isolated
checks below.

## What the server changed

A diagnostic build switched the initial and expanded receive windows,
the order of polling the server connection, pending target writes,
TCP buffer reuse, small response handling, the browser input size, the
client send queue and rustls windows. It kept one user, one outer
connection, the same frame format and the same authentication. The
switches stayed outside the product.

Disabling the growth request alone reduced first-upload completion time
by 4.07% (−8.06 to +0.19%) with the browser profile and by 8.57%
(−11.18 to −6.03%) with rustls. Disabling growth **and** restoring
the former initial stream window cut browser time by 7.14%. These
changes would give up an important benefit on delayed paths. The
controls isolate a cost, without qualifying any of them for release.

A second driver verified every 64 KiB and recorded memory transfer
progress at MiB boundaries. In another 12 blocks, the new packages
needed 16.94% more Unix system calls per MiB for the first 32 MiB
upload (+7.63 to +26.71%). Total time changed by +1.03% (−4.11 to
+5.55%). No single MiB boundary explained the elapsed time.

For a separate set of 12 real-file blocks, calls per MiB rose from
92.75 to 115.78 (+23.23%, higher in all 12). Proxy CPU rose 5.31%
(+0.73 to +10.18%). Completion including setup changed by +3.97%
(−0.91 to +9.18%). The paired changes in read, write and sync time
all had intervals containing zero. The client-only upgrade changed
calls by +0.60%, compared with +24.44% for the server alone.

In 12 more blocks of the instrumented **memory** test, disabling
receive-window growth reduced calls by 17.87% (−23.80 to −11.63%),
CPU by 8.23% (−11.68 to −4.96%) and first completion time by 5.55%
(−8.79 to −2.62%). A second label for the unmodified program differed
by +3.50%, −2.56% and −1.74% respectively. After 500 ms idle the
same change reduced calls by 12.30% and CPU by 8.58%.

The repeatable regression is extra work on short uploads. Wall time
also depends on recent activity and the generator. The earlier
download signal and the upload cost need separate decisions. Keep
the improved delay tolerance, small-window progress and capacity for
other streams in any proposed fix.

All 1,416 driver invocations in the short comparison exited successfully.
The external observer used a median 0.19% of one CPU during a trial.
The thermal and memory-pressure checks remained normal. We observed
no swap activity, new network allocation denials or surviving process
groups at the end. Background work on a shared host is still possible.

## How extra credit affects a first upload

The version comparison above found more work on
the server in 1.8.0. We counted operations on the same 32 MiB
workload in an instrumented build. The client and server started
after 500 ms of inactivity. Within each block the default and a
diagnostic with no window increase ran twice in opposite orders.
The table uses median counts per MiB. A pending read means it could
not immediately deliver data on that attempt.

| Client TLS and data | Blocks | Combined Unix calls | Client outer writes | Server outer reads | Server target writes |
|---|---:|---:|---:|---:|---:|
| Browser memory | 8 | 111.34 → 90.88 | 23.09 → 19.67 | 20.38 → 17.17 | 11.80 → 7.28 |
| Browser file | 8 | 112.91 → 96.30 | 23.25 → 19.84 | 19.61 → 17.56 | 12.17 → 7.86 |
| Rustls memory | 4 | 113.27 → 90.16 | 23.64 → 20.47 | 19.19 → 17.05 | 11.06 → 6.89 |

In the first row, stream credit stalls at the client actually rose
from 0.55 to 1.08 per MiB with growth off. But the client revisited
a pending application read 3.39 times instead of 13.14 per MiB.
Server outer reads returning pending fell from 18.00 to 9.61.
The original increase in calls comes with more fragmented work
at both endpoints, far beyond the few control frames needed to
change the window.

A rule that kept the base credit indefinitely for a stream judged
fast at the first MiB failed a change-of-delay check. We put a local
byte relay between the two TLS endpoints. The transfer began with
4 MiB and a two-way receipt. After the relay started imposing 50 ms
of round-trip delay, the test required a full delayed exchange on
that same stream before sending 32 MiB more. With the one-time rule,
the two transfers took 702 and 626 ms, against 430 and 445 ms with
the original behavior. Pausing for 450 ms after 128 KiB on a fixed
50 ms link also cost roughly 50% more for the later transfer.
The next stream could recover. That does not help the transfer
already in progress.

### Why the next transfer matters

Changing the connection credit alone left the first upload close to
the original small-window behavior. In twelve blocks with two control
labels, keeping the base stream credit while raising the connection
limit reduced calls by 17.68%. Repeating the original stream setting
instead of enlarging it also kept calls lower (−19.64% with expanded
connection credit). Changing the order of the two updates had much
less effect. Reducing the enlarged window by one byte did not help.
These are diagnostic switches. An implementation must still reserve
room for two blocked streams and new work.

We tested two ways of reconsidering an earlier decision. One used
measured arrival intervals. The other also asked for the extra
credit upon crossing 24 MiB on a stream that delivered the first MiB quickly
relative to the opening exchange. Both retained the original upper limits. One test
sent a 32 MiB file, verified it, then sent another 32 MiB file
immediately. A separate case set a common earliest start 75 ms
after the first start. Another case replaced just the second
transfer with a direct local file copy, leaving both proxy processes
running. There were twelve blocks with two copies of the control in
each. The percentages compare completion including setup to the
geometric mean of those controls per block.

| Second transfer | Approach | First | Second | Sum of both times |
|---|---|---:|---:|---:|
| H2 upload | Recheck intervals | −4.50% | +13.20% | +0.83% |
| H2 upload | Also limit deferral | −4.97% | +17.41% | +1.84% |
| Direct | Recheck intervals | −3.25% | +9.02% | −0.43% |
| Direct | Also limit deferral | −6.63% | +16.98% | −1.01% |
| H2 download | Recheck intervals | −3.92% | +8.32% | −0.10% |
| H2 upload with fixed earliest start | Recheck intervals | −6.72% | +11.36% | +0.19% |

The fixed-start sum excludes the wait. Control copies differed by
6.88% on the immediate second H2 upload and 10.33% on the direct
second transfer. The direct **second** transfer has no tunnel
state. So some of the measured changes after a faster first upload
are possible even outside the proxy. There is also evidence of more
work in the second H2 upload, including a 12.45% increase in calls
with interval rechecks. These trials do not isolate processor power
management from other effects of a busy shared machine.

In eight more blocks for each size, the interval method changed the
sum of both upload times by −3.71%, −0.16%, −0.58%, −4.91%, −5.03%
and −5.34% for first files of 8, 16, 24, 40, 48 and 64 MiB. The
second file was always 32 MiB. With first files of 40 MiB or larger
the intervals for the sum excluded zero. Even with that benefit, a
candidate needs separate checks of first use, back-to-back copies,
resumption and competition before it can qualify.

### Independent check without experimental options

The candidate requested the original increase at 1 MiB unless multiple
messages were ready together and delivery after the first batch took
at least twice as long as the wait for that batch. It rechecked once
per MiB, returning to the original behavior after a substantial change
in pace or a completed bulk upload. This kept authentication, the
base and maximum windows and the admission limit unchanged.

Across twelve position-balanced blocks the first 32 MiB file completed
7.60% faster with both ends on a local release build of this candidate.
Combined processing time fell 6.54% and system calls fell 16.60%.
The first memory upload also took 8.41% less time and 8.07% less CPU.
The two controls were the same 1.8.0 executable under two labels.
The other three comparisons used 1.7.0, a server rebuilt without the
change and a candidate server with the original client. The server-only
change also saved 7.23% on the first file, but the second took 12.08%
longer.

We then held the 1.8.0 client fixed. Sixteen blocks compared the
published server to the local candidate twice each with alternating
order. Each trial tested five first file sizes (28, 30, 32, 34 and
36 MiB), each followed immediately by a 32 MiB upload. A sixth
sequence used a direct copy after the first 32 MiB upload. Each
sequence had a separate client and server pair. Within each block
the six sequences rotated together. For the five H2 sequences, we
took the geometric mean of the five observations of each metric
before the paired comparison. The total uses the sum of the first
and second times per sequence.

| Measurement | First upload | Second upload |
|---|---:|---:|
| Completion including setup | −6.26% (−7.68 to −4.64%) | +12.05% (+7.67 to +16.88%) |
| CPU per MiB | −6.71% (−7.78 to −5.72%) | +6.04% (+3.53 to +8.69%) |
| Calls per MiB | −18.89% (−21.03 to −16.60%) | +10.18% (+6.39 to +14.30%) |

Combined time changed only −0.52% (−1.83 to +0.65%). The second
direct copy took 20.82% longer (+12.48 to +30.13%). The sum with a
direct second file changed +0.52% (−1.01 to +2.10%). This effect is
large enough to matter even though part of it occurs outside the
proxy. We did not adopt the credit policy on its own.

In separate simulated-delay tests the original and candidate endpoints
ran in four combinations. Each combination ran in each position twice.
Both TLS profiles kept the earlier high-delay improvement. At 100 ms
the paired effect of updating the server averaged +0.64% for browser
upload and −0.07% for rustls upload across both clients. The browser
duplex rate at 10 ms changed by −3.50% (−8.26 to +0.60%). These are
local byte-stream delays with one connection. Real networks can
produce different results.

The move from zero to 50 or 100 ms of delay and a 450 ms application
pause on a 100 ms link no longer produced the large slowdown on the
active stream. Differences there were within 1.5% for both profiles
across four blocks. On a following browser stream, the 0 to 100 ms
case was still 11.15% slower with both ends replaced. The gap
corresponds to about one delayed exchange. This small sample does
not rule out a cost on subsequent streams.

The final crossed-endpoint file checks used eight complete blocks per
profile. The first rustls upload used 5.86% less CPU with both ends
replaced. The first 64 MiB browser download took 0.19% longer
(−4.99 to +5.02%). The initial build of an extended test driver
reused objects from another experimental source tree and two helpers
were private to a sibling test module. We rebuilt the local workspace
crates and fixed test-only visibility before using that driver.
A conservative batch cutoff stopped the last comparison after five
rustls blocks. Only the missing blocks ran inside the remaining time
on the original clock. All 1,958 monitored invocations exited
successfully. The follow-up took 3,259 seconds including builds,
recovery, analysis and process checks.

Keep the 1.8.0 credit policy. It adds measurable processing work on
the first short upload. The tested alternatives move some of that cost
to subsequent transfers or give up delayed-path performance. A future
proposal should improve the [pair of transfers](LOCAL_VALIDATION.md#comparing-transfers-after-an-idle-period)
without delaying other work on the connection. See the separate
[throughput and scheduling study](TRANSPORT_COSTS.md).

## Smaller uploads beside a large upload

With the published programs, one 512 MiB file and seven smaller files
shared a connection. After a 2 MiB upload and 16 MiB download, the
seven files started at 12 ms intervals relative to the planned start
of the large file. They ran in ascending size order from 4 KiB to
16 MiB. We measured from the planned start of each small file to
completion including sync. Each trial contributed the arithmetic
mean of the seven times. Twelve blocks alternated the two releases,
with each release appearing twice in every block.

On upload the mean completion time rose 10.38% from 1.7.0 to 1.8.0
(+8.85 to +11.86%). It rose in all twelve blocks. Across trials the
raw means were 18.13 and 20.05 ms. The mean setup time rose 17.00%.
The large file time changed −0.11%. In the download direction
small file time changed +0.46% (−7.56 to +12.48%).

We then changed the size order fourteen times, covering every start
slot twice for each file. We crossed the two endpoints in every
block. Upgrading both changed mean completion by +9.13% (+3.43 to
+15.07%). The first two slots changed +22.64% and +35.06%.
Changing the client alone gave +4.61% and the server alone +6.69%
for all seven. Both individual intervals included zero, though the
setup change with only the new server was +15.76% (+1.19 to +32.61%).
All 1,064 small files in these checks finished before their large
transfer ended.

### Controlling the arrival pattern

A follow-up moved the seven starts to different fixed offsets between
16 and 151 ms. We also tried two groups of close arrivals, around
28 and 100 ms. In the memory control the large upload used generated
data, while all seven small files still used real files. All 1,288
small files finished during the large upload.

| Background upload | Schedule | Blocks | Mean short completion change | 95% interval |
|---|---|---:|---:|---:|
| File | Uneven | 14 | +4.50% | +0.42 to +9.23% |
| File | Two groups | 8 | +8.30% | +4.42 to +12.62% |
| Memory | Uneven | 8 | +14.34% | +2.62 to +26.20% |
| Memory | Every 12 ms | 8 | −11.22% | −22.16 to +0.36% |
| Memory at 10 Gbit/s | Uneven | 8 | −0.83% | −7.53 to +6.08% |

The effect is strongest in some saturated workloads. It does not
generalize to all traffic. In eight more blocks with 120 scheduled
echo requests per window, median completion fell 11.15% beside one
busy upload and rose 9.59% beside four. The p95 intervals included
zero in both cases. All 7,680 requests completed in time.

To separate changes within 1.8.0, an experimental build selected
twelve configurations over twelve blocks with a generated large
upload and the original 12 ms intervals. Preventing the server
window increase shortened mean setup by 22.17% and mean completion
by 11.22% (−19.64 to −2.43%). The duplicate control differed 1.05%
on completion. Changing just the server's runtime event policy back
raised mean completion by 9.46%. The effects of the release changes
can push in opposite directions.

In a separate six-way comparison over twelve blocks, disabling the
increase saved 9.94% (5.54 to 14.17%) beside a large file with
uneven starts. The earlier arrival-based prototype saved no
detectable time in the same comparison. Letting each stream decide
independently, even after a previous bulk upload ended, did not
reliably fix the delay either.

### Separating application wait from path delay

The large test stream opened 25 ms before its scheduled upload.
The older prototype included this deliberate wait in its path
estimate. In a diagnostic run the server waited 26.60 ms for the
first upload data, then saw the remainder of the first MiB in
0.47 ms. The clock could mistake an application pause for a long
network path.

Another prototype timed the existing server hello and the next
client open request. It added no messages. The interval still
includes scheduling and any data already queued on the connection.
Only a short control exchange and multiple ready upload messages
could defer the usual credit increase. The relay would reconsider
after every MiB, with the original maximum credit and admission
limit.

A four-millisecond opening threshold lost 30.78% of upload rate
with just 1 ms of simulated round-trip delay. With a two-millisecond
threshold, going from zero to 2 ms during a transfer made the next
32 MiB take 32.03% longer. These four-block checks ruled out adopting
the apparently faster settings. Preserving the benefit at 100 ms
alone is insufficient.

We then tried a one-millisecond opening threshold in a build without
experimental options. A subsequent MiB taking at least two milliseconds
restored the original grant. With the official client and this server,
the seven files improved 1.14% (−6.51 to +3.89% in completion
time) in fourteen blocks on the uneven schedule. The two groups
of close arrivals improved 1.21% (−6.04 to +4.26%). In twelve
blocks the first two 32 MiB uploads together took 1.01% less time
(−3.70 to +1.53%). The two identical controls in that last test
differed by 5.07%. The benefit in screening had not held up.

A final build raised the time threshold for a subsequent MiB to
eight milliseconds.
Beside a large file on the uneven schedule, small uploads finished
6.12% sooner (−9.17 to −2.56%). Four bulk uploads also gained
4.21% in rate. The first two 32 MiB uploads together changed only
−1.19% (−3.73 to +1.48%). But after the delay moved from zero to
1 ms during an established upload, the next 32 MiB took **34.98%
longer** with the new server and **20.80% longer** with both
programs rebuilt from the new source. Rebuilding the original
changed that result by +3.62%. The following stream could also
be slower.

Keep the existing credit policy. It has a measurable cost when
small uploads compete with an uncapped upload. A timing threshold
learned on this host cannot reliably separate a short path from
a change in network conditions. The [overlap test](LOCAL_VALIDATION.md#small-files-during-a-large-transfer)
lets another approach be checked without relying on this machine's
particular start order.
