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
