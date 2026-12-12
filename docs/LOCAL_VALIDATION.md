# Local measurement and recovery

These checks exercise loopback only. No system proxy, DNS, interface,
routing, VPN, firewall or network service changes are needed. Use a release
build for measurements. Tests create temporary credentials and certificates,
bind loopback on OS-assigned ports, and verify the payload at the endpoints.
Keep raw output private. The observations below are development evidence,
not a field qualification or a promise about Internet performance.

## What the local checks cover

The final runtime in this study is `18b1b685bddc86cb2979f6c009647152fa757a37`.
The change after `7773240` only affects dual-listener startup. Tests and
workflow labels at `389d577` leave the product unchanged. Earlier
measurements below identify their control or development build. Timings
vary with other work on the machine. In particular, mixed traffic and
endurance tests ran during some of the short measurements.

| Question | Evidence |
|---|---|
| Which route suits repeated connections and file transfers? | [Six routes and both paced and uncapped workloads](#choosing-a-path-for-tcp) |
| Why change H3? | [Receive bursts](#server-receive-bursts) and [window tradeoffs](#choosing-the-final-receive-window) |
| What happens during disruption? | [Suspension, certificate changes and packet loss](#concurrent-applications-and-recovery) |
| Which measurements cover lasting use? | [Continuous load, idle periods and resource release](#endurance-and-release-of-resources) |
| What is verified for delivery? | [Package and workflow checks](#package-and-workflow-checks) and [starter compatibility](#starter-compatibility) |

## One-hour validation limit

Effective 2026-12-12, reserve at most **one hour of elapsed time for an
entire validation**. This is the routine endurance budget and the upper
limit for every other check until the owner changes it. Count time already
spent on builds, setup, every stage, pauses, repeated attempts and cleanup.
Do not split a workload or reset its clock. Select a shorter duration if
the remaining budget requires it. The test timers cannot see time spent
outside the test process.

| One workload | Parameter | Largest setting for a fresh test process | Time accounted for |
|---|---|---:|---|
| Automatic endurance | `MAVERICK_SOAK_SECONDS` | 3,360 s | One load period and 240 s for setup, recovery and cleanup |
| Fixed H2 and H3 together | `MAVERICK_SOAK_SECONDS` | 840 s | Three one-third H2 periods, three H3 periods and 240 s for the remaining steps |
| Mixed applications | `MAVERICK_MIXED_SECONDS` | 1,180 s | Three routes and 60 s for startup, late replies and shutdown |

The two manual endurance tests default to the respective maximum if
the seconds setting is absent. Mixed load defaults to five seconds per
route. Oversized settings fail before listener startup. The delay matrix
also has one overall deadline across all requested delays, transports
and directions. Do not combine the example commands into an extended
campaign. No 24–72 hour work is scheduled.

## Owner-requested stop

At 18:23 Taipei time on 2026-12-12, all eight running groups stopped when
the owner shortened the active round. Time already spent counted. The
longest group had run for about 2 h 45 min. No long run was restarted.
The durations below describe the prior run, not future instructions.
Groups overlapped and their durations must not be added together.

| Group | Wall time at stop | Last observation or completed part |
|---|---:|---|
| Fixed control `3eecabd` | 2 h 44 min 55 s | First H2 cycle verified 25,200 short flows and 15,747.5 MiB of long-flow payload. Stopped during the next H2 cycle. |
| Fixed `461b51c` | 2 h 05 min 59 s | First H2 cycle verified 25,600 short flows and 15,997.375 MiB. Stopped during the next H2 cycle. |
| Fixed `241f6f3` | 1 h 46 min 20 s | First H2 cycle in progress. Last sampled TCP flow counter 25,441. |
| Fixed `b18ecf9` | 1 h 22 min 41 s | First H2 cycle in progress. Last sampled TCP flow counter 19,801. |
| Fixed `7773240` | 43 min 12 s | First H2 cycle in progress. Last sampled TCP flow counter 10,322. |
| Automatic `18b1b68` | 31 min 49 s | The 1,890 s sample showed 7,561 TCP flows and one active flow. No final admission report or restart check. |
| Mixed `18b1b68` | 31 min 48 s | H2 completed. Stopped during H3. The automatic phase had not begun. |
| Idle applications `18b1b68` | 15 min | Initial downloads and ten-minute resource samples completed. The post-idle downloads and final reports were not collected. |

Both completed H2 cycles passed cancellation and recovery checks. Their
idle samples showed zero flows, connections and pre-auth reservations.
The longer fixed comparisons did not reach their H3 phases. Intermediate
TCP counters do not prove payload delivery. The retained logs show
nonzero exits from stopping live streams and waiting applications.
These are **interrupted runs**, excluded from pass totals.

The stop procedure identified each test executable and its parent,
signaled only owned clients, and allowed the runners to release their
children. All 20 client/server processes and eight test runners exited.
The 41 observed loopback bindings belonged to those processes. No
original process ID remained at the follow-up check. The local evidence
retains 1,131 complete records from the five fixed runs, one automatic
run and the idle check, plus the mixed-load log and shutdown record.

## Compare direct TCP and SOCKS

```sh
cargo build --locked --release -p maverick-cli --features experimental-h3
./target/release/maverick bench-local --bytes 1048576 --rounds 5 --concurrency 4
./target/release/maverick bench-local --bytes 1048576 --rounds 5 --concurrency 4 --quiche-h3
```

Run the same command with `--client-shaping` or `--server-shaping` to
isolate that endpoint. Use `--mode stable` for the shaping-disabled control.
This command measures fixed H2 or fixed H3 and never uses deployment YAML.

- Each round runs one direct and one proxied batch with the same number of
  flows. The first path alternates. The client stays alive across rounds,
  so H2 can reuse a connection. The first connection is included.
- For more than 1024 flows per path the default pause between rounds is
  25 ms times concurrency. `--pause-ms` overrides it. Pauses are excluded
  from batch throughput. At the first failed round both paths report their
  actual counts and failure classes, and the benchmark exits nonzero.
  Each pair of flows uses at least three local TCP connections. Consecutive
  bursts can temporarily consume the host's available ephemeral ports.
- Each flow starts its own clock immediately before opening TCP. Connect
  includes SOCKS negotiation and target admission on the proxy path.
  First byte runs from the same start through the first echoed byte.
  Transfer covers the interval after connect through verified echo.
  Total is connect plus transfer. First byte overlaps these intervals.
- Each distribution reports the arithmetic mean and nearest-rank p50, p95
  and p99 in milliseconds. Read the sample counts. At small sample sizes
  the reported tail can be a single observation.
- Echo MiB/s divides verified payload bytes, counted once per successful
  round trip, by the sum of batch wall times. This includes scheduling
  overhead. Failed flows are counted separately and cause a nonzero exit.
  Never divide batch time by concurrency to estimate individual latency.
- The old `overhead_ratio` and `maverick_socks_avg_per_flow_ms` mixed
  different time boundaries. Consumers should switch to the per-path
  distributions. `user-smoke` reports functional checks separately.

## Controlled delay

```sh
cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product delayed_path::compare_delayed_paths -- --ignored --exact --nocapture
```

Each sample starts fresh local client and server processes. A test-only relay
delays the encrypted traffic in both directions by half the selected RTT.
H3 delays complete UDP datagrams, including acknowledgments. H2 delays TLS
bytes between two local TCP sockets. TCP still acknowledges locally. The
H2 sample is useful for studying protocol round trips but cannot estimate
the relative performance of the two carriers on a real network.

- `MAVERICK_RTT_MS` selects a comma-separated sequence of 1–200 ms RTTs.
  Repeat an entry to take independent samples.
- `MAVERICK_DELAY_MIB` selects 1–32 MiB per direction, default 2. Use a
  larger transfer to measure sustained rates after the initial ramp-up.
  Each flow has a 30-second deadline. Use shorter transfers for slow paths.
- `MAVERICK_DROP_EVERY` drops every Nth datagram across the two directions
  (N at least 20). Zero disables loss. Only H3 runs with injected loss.
  This is deterministic packet loss, not an Internet loss distribution.
- `MAVERICK_CANDIDATE_CLI` can select an absolute path to a trusted local
  binary. Both processes use that binary. Keep the measurement code fixed
  when comparing the same workload on different binaries.
- A one-byte signal after SOCKS admission starts the transfer. Timing ends
  after **both** endpoints check the byte count, content and EOF. The
  result includes startup of the data phase and uses decimal Mbit/s.
- After timing, the fixture reads `h3_packet_queue_drops` on the local
  server. A null value means the binary predates this counter. Zero does
  not rule out loss in the test relay, socket buffers or network.

## Window comparison

Development measurements from the same machine, with the unmodified
`f9f89416e0d2` binary as control. Only the flow-control caps changed in
the two comparison builds. Initial stream credit stayed at 64 KiB and
connection credit at 128 KiB. Each pair below is upload/download in Mbit/s,
one 2 MiB sample per direction, with no intentional packet loss.

| Injected RTT | Fixed 64 KiB | Up to 512 KiB | Up to 1 MiB |
|---:|---:|---:|---:|
| 20 ms | 12.05 / 11.64 | 56.89 / 50.70 | 64.38 / 79.31 |
| 50 ms | 5.79 / 5.42 | 27.28 / 23.80 | 30.03 / 26.13 |
| 100 ms | 3.10 / 2.91 | 14.58 / 12.86 | 17.93 / 17.20 |
| 200 ms | 1.55 / 1.48 | 7.65 / 6.69 | 8.43 / 7.27 |

For 8 MiB at 100 ms, three-sample medians were 17.70 / 16.97 Mbit/s
(512 KiB) and 29.06 / 27.15 Mbit/s (1 MiB). A 50 ms upload at 1 MiB
was unusually slow (12.65 Mbit/s). Three further samples ranged from
47.05 to 49.35 Mbit/s. These short runs do not establish tail reliability.

The first change used 1 MiB per stream and 2 MiB per connection.
[Larger transfers and concurrent clients](#choosing-the-final-receive-window)
informed the subsequent choice of 2 MiB and 4 MiB. The QUIC
library grows credit with consumption. More outstanding data can increase
memory use on busy connections. The initial allowance, the one-request
model, application channel limits, native UDP limits and transport selection
are unchanged.
This tests flow control, not the merits of a new automatic selection policy.

For a separate paced comparison, each build ran three 30 s H2 cycles and
three 90 s H3 cycles at 16 simultaneous flows, with short-flow churn and
restarts. Each verified 7200 MiB of bidirectional long-flow payload.
All twelve drain points reached zero active flows. File descriptor counts
after each drain stayed at 12 per process on H2 and 11 on H3. Maximum
sampled H3 client/server RSS was 25,712 / 24,176 KiB for the original
build and 24,832 / 23,664 KiB for the 1 MiB cap. These are samples on a
low-delay host. They do not bound worst-case memory on delayed links.

## Server receive bursts

With the 1 MiB stream cap in packaged revision `241f6f3`, three 8 MiB
uploads at 100 ms took very different amounts of time. Rates were 8.48,
7.59 and 32.21 Mbit/s. Downloads were 30.08, 31.45 and 30.08 Mbit/s.
No intentional loss was applied. A test build of that revision marked
the first full server receive queue in each process. Six runs per size
alternated ascending and descending order, with a fresh process per
direction. Every driver kept its 64-packet limit per receive turn.

| Queue capacity | Uploads with overflow | Upload min / median / max in Mbit/s | Downloads with overflow | Download median in Mbit/s |
|---:|---:|---:|---:|---:|
| 64 | 6/6 | 10.03 / 21.34 / 29.27 | 6/6 | 27.84 |
| 128 | 0/6 | 29.26 / 30.23 / 31.04 | 2/6 | 28.81 |
| 256 | 0/6 | 29.19 / 29.89 / 30.86 | 0/6 | 28.68 |

The development server allows 256 packets, the smallest tested capacity
without observed overflow in either direction. At the 1,350-byte packet
limit, a full queue can hold 337.5 KiB of payload per connection, up by
253.125 KiB, excluding metadata. It allocates payloads on arrival. The
shared listener still drops packets when full. The delay fixture can
release bursts together, so these counts describe this workload only.

## Optional client shaping

One 1 MiB echo per round, three rounds on each fixed carrier. The median
total time with client shaping enabled went from 1431.3 to 49.6 ms on H2
and from 1438.1 to 56.7 ms on H3 after the upload loop began collecting
more frames during the delay. The unshaped control medians for the two
builds were 7.8 / 4.5 ms (H2) and 17.1 / 14.7 ms (H3). All samples used
the corrected benchmark and 1 MiB stream cap. This verifies the cost of
sequential waiting. It does not demonstrate a privacy benefit.

A second comparison used five interleaved runs of each scenario per
carrier, alternating carrier and scenario order. Each process ran three
1 MiB echoes directly and three through SOCKS, with one flow per batch.
All 480 echoes passed. First-byte and total times are medians of the
five per-process p50s. Echo rates are median verified MiB/s. CPU is the
median user plus system time in milliseconds for the **whole child
process**, including startup, direct controls, server and client. It
comes from the change in `getrusage(RUSAGE_CHILDREN)` around each
invocation, with no other children of that measurement process. All
measurements used mode `auto` with a fixed carrier.

| Client batching comparison | First byte (ms) | Total (ms) | Echo MiB/s | Process CPU (ms) |
|---|---:|---:|---:|---:|
| H2 before, client shaping | 46.81 | 1438.37 | 0.69 | 220.83 |
| H2 after, client shaping | 25.96 | 48.45 | 20.51 | 61.54 |
| H3 before, client shaping | 49.56 | 1445.47 | 0.69 | 514.81 |
| H3 after, client shaping | 24.25 | 54.89 | 17.90 | 146.15 |

With shaping disabled the corresponding before/after medians were 4.45 /
4.67 ms for H2 and 15.47 / 13.74 ms for H3. The initially measured
improvement persists in package `b18ecf9`. Each cell below is H2 / H3.

| Shaping enabled on | First byte (ms) | Total (ms) | Echo MiB/s | Process CPU (ms) |
|---|---:|---:|---:|---:|
| Neither | 3.40 / 1.60 | 6.32 / 10.31 | 144.75 / 87.28 | 65.12 / 123.82 |
| Client | 27.01 / 23.82 | 49.89 / 54.77 | 20.09 / 18.06 | 65.76 / 133.95 |
| Server | 2.59 / 1.67 | 4.79 / 11.06 | 152.80 / 78.67 | 64.10 / 133.47 |
| Both | 26.61 / 24.03 | 48.25 / 55.87 | 20.64 / 17.82 | 61.37 / 145.73 |

The batch timer affects client uploads. Server shaping uses its own
padding rules. Short local runs can change order with scheduling, so a
faster server-only sample is insufficient evidence of a speedup.
Client shaping still adds visible delay. Leave it disabled by default.

## Many small transfers

The development build ran `bench-local --bytes 4096 --rounds 375 --concurrency 8`,
then the same command with `--quiche-h3`. Each row has 3,000 verified
transfers, with zero failures. Pauses between rounds were 200 ms. Times
are milliseconds. H2 can reuse the underlying TLS connection. H3 currently
opens one QUIC connection per flow. Both still authenticate every flow.

| Path | Connect p50 | First byte p50 | Total p50 | Total p95 | Total p99 |
|---|---:|---:|---:|---:|---:|
| Direct TCP with H2 run | 0.419 | 0.692 | 0.695 | 1.475 | 3.186 |
| SOCKS over H2 | 2.277 | 2.882 | 2.887 | 5.021 | 6.754 |
| Direct TCP with H3 run | 0.493 | 0.846 | 0.849 | 1.609 | 2.316 |
| SOCKS over H3 | 8.409 | 9.441 | 9.444 | 14.308 | 17.209 |

An earlier back-to-back run without pauses had 572 direct and 584
proxied failures in the second run. The host had 16,278 loopback TCP
sockets in TIME_WAIT and a 16,384-port dynamic range. This affected the
control as well. After the OS reclaimed ports normally, the paced run
above completed. Keep failures in the record and check both controls.
The samples share a host, run and connection pool. They cannot establish
a 99.9% field success rate. For many short TCP requests, fixed H2 is the
lower-cost option in this workload. Native UDP needs H3. The loopback
results alone do not justify changing automatic selection.

The installed `18b1b68` executable repeated this test with 200 ms pauses
and 3,000 transfers per row. Every echo passed. These measurements
overlapped other local checks. Both direct control rows also show a
longer tail than in the earlier run.

| Path | Connect p50 | First byte p50 | Total p50 | Total p95 | Total p99 |
|---|---:|---:|---:|---:|---:|
| Direct TCP with H2 run | 0.455 | 0.827 | 0.829 | 1.848 | 12.380 |
| SOCKS over H2 | 1.862 | 2.529 | 2.531 | 5.066 | 14.981 |
| Direct TCP with H3 run | 0.397 | 0.759 | 0.761 | 1.348 | 7.918 |
| SOCKS over H3 | 3.687 | 4.556 | 4.557 | 8.694 | 22.554 |

## Delayed transfers with injected loss

One verified 1 MiB upload and download per cell, in Mbit/s. Each column
uses a different `MAVERICK_DROP_EVERY` setting. Each row uses fixed H3.
All 30 transfers completed. The path-wide drop schedule includes handshake
and control traffic. Measured goodput still falls sharply with loss.

| RTT | Every 200th | Every 100th | Every 50th |
|---:|---:|---:|---:|
| 20 ms | 27.54 / 21.39 | 16.57 / 16.43 | 8.49 / 7.17 |
| 50 ms | 17.00 / 11.28 | 7.86 / 7.71 | 3.33 / 3.31 |
| 100 ms | 6.79 / 5.70 | 4.00 / 4.11 | 1.62 / 1.99 |
| 150 ms | 4.67 / 4.86 | 3.26 / 2.99 | 1.31 / 1.32 |
| 200 ms | 4.77 / 4.08 | 2.48 / 2.40 | 1.04 / 1.08 |

The last two RTTs were added with runtime `3eecabd`, using the same fixture.
A later result can exceed an earlier one. Each cell is a single pair.

## Choosing a path for TCP

```sh
cargo test --locked --release -p maverick-tests --features experimental-h3 \
  --test end_to_end route_comparison::same_workload_across_routes -- --ignored --exact --nocapture
```

Five release runs with the runtime from `3eecabd`. Each cell is the median
of five per-run statistics. A separate two-flow endurance test was active
on the same host. Do not compare the absolute numbers to other machines.

- First open includes process-local initialization. The order is fixed,
  and some initialization can be shared across paths. Next are 50 serial
  4 KiB downloads per route. Times below are in ms from the start of each
  connection. Reply means the first application byte.
- The remaining columns use Mbit/s. Each trial downloads 8 MiB in total
  as one file, four concurrent files, or one file from a source paced at
  100 Mbit/s. A run takes the median of five trials per case. Batch time
  includes local listener setup, connections, reads, content verification
  and shutdown. Source pacing leaves latency and congestion local.

| Route | First open | Open p50 | p95 | Reply p50 | p95 | One file | Four files | Paced |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Direct | 0.22 | 0.10 | 0.14 | 0.19 | 0.23 | 18946 | 23243 | 99.63 |
| TLS 1.3 | 1.63 | 0.75 | 0.99 | 0.94 | 1.27 | 7246 | 19335 | 99.34 |
| H2 | 7.67 | 0.54 | 1.11 | 0.84 | 1.56 | 8246 | 10487 | 99.44 |
| H3 | 3.44 | 1.23 | 2.50 | 1.49 | 3.06 | 1275 | 1267 | 99.08 |
| Automatic | 2.88 | 1.22 | 1.93 | 1.49 | 2.25 | 1220 | 1184 | 99.13 |
| Protected H2 | 11.79 | 0.51 | 1.20 | 0.69 | 1.66 | 6026 | 7399 | 99.36 |

The TLS control uses a fresh authenticated TLS 1.3 server connection to
a fixed local destination, with no resumption or client authentication.
Automatic used H3 on every connection to the H3-capable server. Protected
H2 used a local TLS-terminating intermediary with independent outer and
inner trust. The timing fixture turns off capture of the intermediary's
traffic. The separate protection tests retain capture and content checks.

The exploratory 85% of direct goodput goal was met for the paced source.
**No proxy path met it in the uncapped test.** H2 achieved about 44% of
the single-file direct result and H3 about 7%. H2 is a useful choice for
many small TCP requests or high-throughput local transfers. Fixed H3 can
reduce the first open cost here and supplies native UDP. Protected H2
serves a different trust requirement. Select it when an intermediary
terminates TLS. Use automatic when the pre-response H2 fallback is useful.
These tests cannot rank paths on the public Internet.

The same benchmark on the final source ran five more times alongside
local endurance and mixed traffic. Columns use the same units as above.

| Route | First open | Open p50 | p95 | Reply p50 | p95 | One file | Four files | Paced |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Direct | 0.20 | 0.09 | 0.13 | 0.16 | 0.21 | 19586 | 45364 | 99.66 |
| TLS 1.3 | 1.16 | 0.63 | 0.86 | 0.78 | 1.04 | 6994 | 16671 | 99.52 |
| H2 | 4.39 | 0.46 | 0.72 | 0.71 | 0.99 | 9667 | 11264 | 99.50 |
| H3 | 2.48 | 1.11 | 1.79 | 1.35 | 2.25 | 1204 | 1186 | 99.35 |
| Automatic | 2.20 | 1.03 | 1.84 | 1.25 | 2.21 | 1229 | 1187 | 99.32 |
| Protected H2 | 8.67 | 0.50 | 1.03 | 0.72 | 1.46 | 5424 | 6840 | 99.42 |

Every proxy path exceeded 99% of the paced control. Single-file goodput
without pacing reached 49.4% of direct for H2 and 6.1% for H3. The 85%
goal remains unmet without pacing. In a separate CLI exercise, eight
concurrent requests per batch with a 100 ms pause completed 2,208 H2
and 2,040 H3 flows in about 30 seconds per carrier. Both then recovered
from eight interrupted flows and transferred on eight fresh connections.

## Concurrent applications and recovery

```sh
cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product mixed_load::concurrent_applications -- --ignored --exact --nocapture
```

On each carrier a low-frequency HTTP CONNECT flow ran with 40 SOCKS flows
in batches of four, alternating 4 KiB and 1 MiB in each direction. All
41 had a verified reply. At the same time each UDP client sent 5,000
four-byte messages, ten per 10 ms tick. Both H2 reliable and H3 native
delivered all 5,000 to the target and returned all 5,000 to the application.
This was one low-delay run with no injected loss. Local queue counts do
not establish delivery by themselves.

The current fixture runs fixed H2, fixed H3 and automatic in that order.
Set `MAVERICK_MIXED_SECONDS` from 1 to 1,180 for a longer run on each
route. The default is five seconds. The test offers 1,000 datagrams per
second, waits one extra second for replies and checks for invalid or
duplicate payloads. It verifies one persistent UDP admission and alternates
four concurrent small and large transfers twice per second. Report the
actual send time and both endpoints' counts, including any missing replies.
On a healthy dual server the automatic client must report H3 admissions
for TCP and native H3 for UDP. Server packet drops apply to all QUIC
traffic. Application loss is measured with independent message numbers
at the target and the local application.

Before the time-limit change, a two-route comparison on `5dfe3b1` ran
for 3,608.5 s. Each carrier produced 14,401 TCP replies and returned
all 1,800,000 UDP messages to the application. On `18b1b68`, the
completed H2 part of the interrupted comparison also returned 1,800,000
of 1,800,000 messages and verified 14,401 TCP replies. Only the separate
five-second trial completed all three routes on that package. Each route
verified 41 TCP replies and all 5,000 UDP responses. The H3 and automatic
servers reported 45 and 132 QUIC packet queue drops respectively. That
counter includes traffic for concurrent TCP streams. It cannot identify
individual lost application datagrams.

### Independent local applications

Three private generated profiles were exported, imported and started
with local certificates and ephemeral listeners. System curl used SOCKS5
and Python `http.client` used HTTP CONNECT to fetch the same 256 KiB
loopback page concurrently. A short rehearsal verified all twelve
downloads before and after eight seconds of inactivity, including four
TCP replies per client report. The automatic client reported H3. No
outside host or system proxy setting was involved.

In the interrupted idle observation, the first six downloads passed.
Over the first ten minutes, each client's cumulative CPU time increased
by approximately 0.03 s. Each server showed no increase at the precision
of `ps`. These two sample points do not establish long-term stability.

The Unix CLI integration tests also exercise the following cases on both
carriers. They use private files and only signal child processes they own.

- Suspend the client until the server releases the idle flow. Resume it,
  verify the old stream terminates and open fresh SOCKS and HTTP flows.
  This leaves the host awake and does not exercise device sleep.
- Change the server certificate and issuer at the same endpoint. With
  the correct new issuer but old leaf pin, a fresh connection must fail
  with the TLS category before reaching its target. Verify the matching
  client, restore the original server, and use the original client again.

### One changing path

The H3 integration suite also changes the minimum round-trip delay on
one established TCP flow from 20 to 100, 200 and 50 ms. The relay keeps
packet order. An older packet can delay a later one when the setting
decreases. During a one-second interruption the relay drops incoming
packets in both directions. Both endpoints have a distinct outstanding
byte. They must stay open without receiving that byte until forwarding
resumes. Check both bytes, another 256 KiB each way, a single server
admission and release of all reservations.

Ten repetitions on the installed development build `b18ecf9` dropped
four packets per interruption. Both bytes arrived 105–146 ms after
restoration, with a median of 113 ms. No server queue overflow was
observed. UDP endpoints stayed fixed. This does not exercise a change
of network interface or an IP address change.

### Concurrent delayed transfers

```sh
cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product delayed_path::compare_delayed_duplex -- --ignored --exact --nocapture
```

This test requires `ps` and `lsof`. At 100 ms injected RTT, one server
handles one or four independent clients. Each client has a dedicated
packet relay. The total payload is 16 MiB **each way** in both cases,
split evenly. All connections open before timing. Combined Mbit/s counts
both directions and ends after both endpoints verify all bytes and EOF.
The resource samples describe the server just before and after transfer.
Subtract cumulative CPU seconds. Resident memory samples cannot establish
a peak or a hard memory bound.

The final `18b1b68` package completed five paired trials. One and four
connections reached median combined rates of 74.60 and 184.48 Mbit/s,
respectively. Two four-connection trials recorded 114 and 134 server
queue drops. All payloads were verified. Ten changing-path checks on
this package received the outstanding bytes 106–197 ms after restoration.

### Packaged H3 results after the queue change

The macOS arm64 development archive at `b18ecf9` supplied both endpoints.
At 100 ms RTT, the six 8 MiB uploads ranged from 30.18 to 32.00 Mbit/s
(median 31.71) and the downloads from 29.77 to 31.27 (median 31.08).
No overflow was reported in the twelve samples. The short 2 MiB series
at 20, 50, 100, 150 and 200 ms also reported zero overflows in ten samples.

Using 1 MiB per direction, the 100 ms sample without intentional loss
reached 11.79 / 11.25 Mbit/s. Dropping every 200th, 100th or 50th
packet produced 7.53 / 6.57, 3.52 / 4.40 and 1.68 / 2.08 Mbit/s.
All 30 transfers with injected loss across the five RTTs completed
without a server queue overflow. Higher queue capacity did not remove
the cost of actual packet loss. These are individual measurements,
and variation can be significant even on the same machine.

The duplex comparison used five complete trials per build, alternating
the order of the four builds. Other local tests were running. Rates are
medians in Mbit/s. Server CPU is the median change in cumulative CPU
milliseconds over a transfer. Memory is median resident KiB sampled at
the end. Each cell gives the one-connection and four-connection results.

| Build | Combined rate | Server CPU | Server memory |
|---|---:|---:|---:|
| Original `f9f8941` | 5.45 / 21.45 | 590 / 650 | 11,360 / 13,840 |
| Original with only the 1 MiB stream and 2 MiB connection caps | 57.82 / 140.43 | 490 / 450 | 14,352 / 20,048 |
| Package `241f6f3`, 64 packets | 53.28 / 155.06 | 500 / 430 | 14,320 / 20,720 |
| Package `b18ecf9`, 256 packets | 63.02 / 167.94 | 450 / 420 | 14,144 / 19,184 |

The window-only comparison isolates the change in flow control. The
package at `b18ecf9` includes other fixes too. Its five single-connection
trials ranged from 57.22 to 64.94 Mbit/s, and its four-connection trials
from 143.25 to 179.26. No server queue overflow was reported. An extra
attempt at `241f6f3` produced a single-connection result and failed
before reporting the four-connection result. That first run did not
retain enough error detail to identify the cause. The incomplete pair
is excluded from the timing table and remains a recorded failure.

A follow-up interleaved ten more trials each for `241f6f3` and
`b18ecf9`. All 20 one-connection and 20 four-connection transfers
completed. One-connection rates ranged from 17.52 to 65.22 Mbit/s before
the queue change and 47.21–65.79 Mbit/s after. The development package
reported no overflows. Separate capacity trials did observe queue
overflow with multiple connections.

### Choosing the final receive window

A second controlled comparison held the 256-packet queue and driver
fixed at `b18ecf9`. Only two values varied. For stream caps of 1, 2 and
4 MiB, the connection caps were 2, 4 and 8 MiB. Initial credit stayed
at 64 KiB per stream and 128 KiB per connection. Builds were tested in
alternating ascending and descending order. Other local tests ran on the
same host. Use a separate Cargo target directory for each source tree
to avoid picking up artifacts from a different checkout.

Upload / download in Mbit/s, with no intentional loss. Each value is
the median of four runs for 8 MiB or three runs for 32 MiB.

| Data per direction | RTT | 1 MiB cap | 2 MiB cap | 4 MiB cap |
|---|---:|---:|---:|---:|
| 8 MiB | 50 ms | 54.86 / 55.65 | 76.54 / 69.78 | 75.39 / 68.18 |
| 8 MiB | 100 ms | 29.97 / 28.41 | 40.90 / 37.91 | 41.20 / 38.87 |
| 8 MiB | 200 ms | 15.77 / 15.16 | 21.68 / 20.20 | 21.62 / 20.59 |
| 32 MiB | 50 ms | 64.21 / 64.17 | 105.49 / 109.35 | 141.38 / 137.93 |
| 32 MiB | 100 ms | 34.48 / 34.11 | 58.24 / 55.68 | 79.88 / 80.47 |
| 32 MiB | 200 ms | 18.46 / 17.85 | 30.90 / 29.89 | 39.66 / 43.78 |

All 126 one-way H3 transfers completed. One 32 MiB download with a
4 MiB cap at 50 ms recorded 164 server queue drops. Upload rates in
that cell ranged from 62.34 to 142.12 Mbit/s. A large median can hide
substantial variation.

For simultaneous upload and download, each cap had six trials per
connection count. Each cell gives one / four connections. Rates, process
CPU and memory are medians. Drops are packet totals across trials.

| Stream cap | Combined Mbit/s | Server CPU (ms) | Server memory after (KiB) | Server queue drops |
|---|---:|---:|---:|---:|
| 1 MiB | 62.25 / 157.58 | 505 / 430 | 13,904 / 19,240 | 0 / 124 |
| 2 MiB | 63.74 / 173.83 | 545 / 470 | 17,288 / 23,120 | 0 / 339 |
| 4 MiB | 57.75 / 186.66 | 570 / 445 | 19,464 / 23,232 | 166 / 0 |

Four of the 36 duplex trials recorded drops, including one four-client
run with the 2 MiB cap. All completed. Each cap passed the separate
slow-reader isolation, cancellation, changing-path and 32-flow checks.

**Use 2 MiB per stream and 4 MiB per connection.** This improves
one-way transfer at all three delays while keeping the best observed
single-connection duplex median. The largest cap helped 32 MiB transfers
and four simultaneous connections. It offered little benefit at 8 MiB,
used more memory on the one-client test and had a lower single-connection
duplex median. The selected cap still permits more outstanding data per
busy stream. Further increases need representative network and memory
measurements. A bounded queue can still overflow.

### Confirmation on the selected settings

With the selected caps in the `7773240` macOS package, the 100 ms RTT
test delivered 18.71 / 17.74 Mbit/s for 2 MiB, 43.08 / 44.50 for 8 MiB
and 63.56 / 64.61 for 32 MiB. Upload comes first. The 8 MiB values are
medians of six trials per direction. The other sizes had one trial per
direction. The original 2 MiB reference was 3.10 / 2.91 Mbit/s.
These checks overlapped other work and do not isolate every code change.

The separate 1 MiB loss series completed all 30 H3 transfers. With a
100 ms RTT it reached 7.65 / 7.74 Mbit/s dropping every 200th packet,
4.57 / 2.96 dropping every 100th and 1.64 / 2.11 dropping every 50th.
No server packet queue overflow appeared in these one-way samples.
The ceiling on a lossy real network remains unknown.

## Endurance and release of resources

The [combined time limit](#one-hour-validation-limit) applies. These are
alternative examples. The earlier long comparison was stopped by the owner.

Use a trusted local release build. Supply `MAVERICK_CANDIDATE_CLI` for an
installed executable. Both commands need `ps` and `lsof`. The test uses
loopback and temporary files. Keep machine-specific resource output local.

```sh
MAVERICK_SOAK_SECONDS=90 MAVERICK_SOAK_CONCURRENCY=16 \
  cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product soak::long_running_carrier_resources -- --ignored --exact --nocapture

MAVERICK_SOAK_SECONDS=300 MAVERICK_SOAK_CONCURRENCY=1 \
  cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product soak::long_running_automatic -- --ignored --exact --nocapture
```

The fixed test runs three H2 cycles at one third of the specified
duration each, followed by three H3 cycles at the full duration each.
The automatic test runs one continuous cycle at the specified duration
on the dual listener. It checks the shutdown report against the server's
admission count. In this healthy loopback setup, every automatic TCP
connection must use H3. The separate selection tests cover H2 fallback.

Each long connection offers 64 KiB every 100 ms in both directions.
Another four short connections start roughly once per second. After
verifying all long payloads, the fixture cancels a request, interrupts
four others, checks eight new flows and waits for the server to release
all request slots. A pooled H2 connection can retain one connection
slot and its associated admission until idle expiry. Each cycle adds
15 idle seconds. At the end, stop the client with an open request, verify
target release, restart the client and transfer on eight fresh flows.
Allow time for setup, checks and shutdown in addition to the load time.

A separate completed 16-flow check on `7773240` verified 7,200 MiB
of long-flow data and 1,444 short flows. All six drain checks reached
zero active flows. Every idle sample returned to 11 descriptors per
process. Maximum sampled H3 client/server memory was 24,896 / 24,256 KiB.
Both clients restarted and transferred fresh data. The short automatic
rehearsal on `18b1b68` verified 20 MiB on two long flows, 32 short flows
and all eight transfers after restart.

## Starter compatibility

Use a trusted local build of the previous full CLI. Set
`MAVERICK_BASELINE_CLI` to its absolute path, then run

```sh
cargo test --locked -p maverick-cli --features experimental-h3 --test config_handoff \
  portable_profile::starter_settings_match_full_templates -- --ignored --exact
```

Both generators create temporary client/server pairs. Check credential
agreement within each pair and compare all serialized settings with secrets
redacted. The development generator and unmodified 1.3.3 source build agreed
for H2, automatic and H3 with both permitted UDP policies, and protected
H2 with and without a separate CA file. A first comparison caught a
difference in the disabled intermediary's carrier. Keeping H2 explicit
restored parity without changing the defaults of older files.

The regular handoff suite checks the seven round trips and rejects changed
links, swapped credential files, incorrect CA files and existing outputs.
The CLI process tests use imported profiles, replacing only local client
listener settings after import. They exercise SOCKS, HTTP CONNECT and UDP
on all four routes. For this test, protected H2 terminates both TLS layers
at the local test origin. The separate intermediary tests cover forwarding.
Each pooled protected H2 connection holds two admission permits until
client shutdown. All counters must drain after shutdown.

## Package and workflow checks

The local macOS arm64 package was built from the clean `18b1b68`
checkout. The inventory and archive were verified against that revision.
The extracted CLI matched the executable used in the installed tests.
These SHA-256 digests identify the local experimental build only.
The development package still displays 1.3.3. The published 1.3.3
archive is a different artifact.

| Item | Local SHA-256 |
|---|---|
| Archive | `8f3e199b695501aa14a3b70e08f8acb4d48e62d93cc38db80ef7eca09fe8bd0c` |
| Extracted executable | `f685a0b2c0d544560a2500bdb1922142ceb82a3e156384067c75fb4b9fc05ea4` |
| CycloneDX inventory | `790d4612797e5f0f564e9ea99c1416499d0e4ac7b96e74d7f0ac2261e6c19fcb` |

- The 177 dependency name/version pairs matched published 1.3.3.
  All four lockfiles matched the baseline. The refreshed RustSec
  check during development used `9af89d8dc6de67777f9d58b78106c8add835ea2b`.
  The final cached advisory, source, license and dependency checks passed.
  Unused license allowances still produced warnings. Refresh before any
  release. No new release was signed or published.
- Thirteen verified macOS releases, 1.2.0–1.2.8 and 1.3.0–1.3.3, each
  exercised six routes. Each route used the original pair, a new client,
  a new server, both upgraded and both restored with their original YAML.
  TCP and UDP passed in all 390 combinations. The five hybrid-capable
  releases also passed strict mixed-version checks. The suite checked
  legacy 1.2.6 link migration, seven starter variants and four stages
  of credential switching and restoration for 1.3.3 and development.
- The separate Beta.4 macOS drill passed an injected preflight failure,
  upgrade and rollback. Both archived platform sets for 1.3.2 and 1.3.3
  passed static download checks and full inventory checks. Linux execution
  of the current development version remains unverified.
- The [Chinese walkthrough](QUICKSTART.zh-CN.md) ran in a temporary home.
  All six local smoke checks passed. Five generated files had private
  permissions, and the restored starter matched the original byte for
  byte. Four software-decoded QR profiles paired successfully. This
  does not test an independent user, a camera or a second device.
- `./scripts/check.sh` finished in 533 seconds across the four groups.
  Product, rustls, H3 and the isolated candidate reported 853, 153, 365
  and 14 passes respectively. The 1,385 passes include repeat tests in
  different builds. There were 20 ignored entries, including repeats of manual or
  installed-package tests. The separate warm `quick` run took about
  two seconds and ran 118 tests plus an SDK example. The two checks
  have different coverage. No remote CI was requested.
- After the stop, the one-hour controls were checked separately with
  parameter tests, formatting and Clippy. The release-mode test runner
  rejected 841 s for the fixed matrix, 3,361 s for the automatic run and
  1,181 s per mixed route before starting any client or server.

## Replay cache cost

```sh
cargo test --release --locked -p maverick-tests --test replay_cost \
  replay_shard_cost -- --ignored --exact --nocapture
```

This measures only the post-authentication replay cache. One credential
shares one shard with a 120-second window and 16,384-entry limit. The test
advances a synthetic clock by one second per burst. It checks occupancy at
every step and records lock wait and insertion time during the last 30
of 150 bursts. The JSON arrays contain mean, median and p95 nanoseconds.
The table reports medians across five runs of the old and new code.

| Workers | Inserts per burst | Median insert before / after (ns) | Median lock wait before / after (ns) |
|---:|---:|---:|---:|
| 1 | 1 | 417 / 375 | 42 / 42 |
| 1 | 16 | 792 / 125 | 41 / 41 |
| 1 | 64 | 2541 / 125 | 41 / 41 |
| 1 | 128 | 5083 / 84 | 41 / 41 |
| 4 | 128 | 6459 / 125 | 20291 / 792 |

The original implementation traversed the shard on each insert. The new
one skips that traversal when the cutoff is unchanged. The first insertion
of each new second still pays for cleanup. At 128 inserts in one worker,
the first insert median was 22.2 µs before and 20.8 µs after. The window,
per-credential limits, per-shard limits and duplicate checks are unchanged.
Small differences at low rates can reflect timer granularity. These bursts
do not measure real arrival rates, TLS or complete connection latency.

## Independent SDK consumer

A separate Cargo workspace used the source of
[`connector_loopback`](../crates/maverick-sdk/examples/connector_loopback.rs)
as its application. Its only direct Maverick dependency was the SDK path.
It had its own lockfile, with all dependency versions drawn from the source
lockfile. Seven offline runs completed TCP and UDP transfers, including a
reply after upload shutdown and multiple UDP replies. Each observed one
TCP flow with reply and one persistent UDP session before shutdown.

| Build | Cases |
|---|---|
| No default features | H2 with reliable UDP |
| Browser TLS | H2 with reliable UDP |
| Full H3 | H2 with reliable UDP, fixed H3 with each policy, automatic with each policy |

This checks that the example works with a separate dependency graph. It
does not demonstrate integration into a third-party product. The long-lived
contract is limited to the [connector surface](INTEGRATION.md#connector-compatibility-boundary).

### Starting both listeners on one port

The automatic SDK example exited before completing a full check on
`7773240`. The captured summary lacked the error text, so the cause of that
particular exit is unknown. In isolation 240 starts passed. With 64
loopback UDP sockets held on OS-assigned ports, two of 600 automatic
starts reported address-in-use before any TCP or UDP admission. All
150 interleaved fixed H3 runs passed. The OS can choose a TCP port
already occupied on UDP.

With the bounded [port-zero behavior](../CONFIG.md#transport), all
600 automatic and 150 fixed H3 runs passed under the same load. A
deterministic test occupies the first UDP port. Separate checks cover
the four-attempt limit, immediate failure on permission errors and
release of TCP after an explicit UDP port conflict.

## Timeout checks

One accepted local TCP request gets one remote setup deadline. In a test
with 100 ms total and 65 ms already spent, target admission expired at
100–102 ms on the paused clock. With a shared H2 connection deliberately
stalled after transport setup, SOCKS, HTTP CONNECT and the connector
each reported `handshake_timeout`. HTTP returned 504. A separate silent
TLS service produced `proxy_timeout`. Authentication rejection, TLS pin
failure and flow limits have separate categories.

For an established, inactive flow, the idle timer no longer looks like
a successful H2 relay. A local CLI process and the SDK each recorded
one TCP admission, one local idle timeout, no reply and no open failure.
The H3 relay tests also check the typed timeout after progress stops.
