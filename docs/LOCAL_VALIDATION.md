# Local measurement and recovery

These checks exercise loopback only. No system proxy, DNS, interface,
routing, VPN, firewall or network service changes are needed. Use a release
build for measurements. Tests create temporary credentials and certificates,
bind loopback on OS-assigned ports, and verify the payload at the endpoints.
Keep raw output private. The observations below are development evidence,
not a field qualification or a promise about Internet performance.

## What the local checks cover

The mixed application run on current source verifies normal TCP relay
completion after checking the payloads. A successful local send or the
presence of a reply alone does not prove an orderly end. Keep the
intentional termination probes in the sustained run separate.

See the [1.16.0 acceptance record](ACCEPTANCE_1_16.md) for the release
and [H3 recovery measurements](H3_RECOVERY.md) for the controlled tests.
Compare the [1.15.0](ACCEPTANCE_1_15.md), [1.14.0](ACCEPTANCE_1_14.md), [1.13.0](ACCEPTANCE_1_13.md), [1.12.0](ACCEPTANCE_1_12.md) and [1.11.0](ACCEPTANCE_1_11.md) baselines.
For 1.10.0 see the [published packages](#published-1100-packages) and
[acceptance record](ACCEPTANCE_1_10.md). For the individual checks, see
[SDK and workflow checks](#sdk-and-workflow-checks),
[shared H3](#shared-h3-delivery-and-recovery), [operator recovery](#operator-checks-in-development),
[the desktop client](#desktop-recovery-and-credential-experiment) or
[trust and local listeners](#local-trust-and-listener-checks).

For 1.9.0 see [first use, profile recovery, SDK integration and Mac checks](#first-use-recovery-and-independent-clients-in-190)
and [published packages](#published-190-packages).
For 1.8.0 see [transfer costs and limits](TRANSPORT_COSTS.md),
[H2 credit sharing](TRANSPORT_1_8.md#direct-h2-receive-credit),
[published packages](#published-180-packages),
[scheduled requests](#scheduled-short-requests) and
[network buffer accounting](#diagnosing-socket-memory-pressure).
For 1.7.0 see [listener and queue checks](#macos-h3-server-in-170),
[published packages](#published-170-packages) and the
[workload comparisons](TRANSPORT_1_7.md).
For 1.6.2 see [macOS H3 uploads](#macos-h3-uploads-in-162),
[installed packages](#published-162-packages) and the
[release measurements](TRANSPORT_1_6.md#stable-162).
For 1.6.1 see [native UDP delivery](#native-udp-reply-delivery-in-161),
[installed programs](#published-161-packages) and the
[workload results](TRANSPORT_1_6.md#stable-161).
For 1.6.0 see [transport efficiency](#transport-efficiency-in-160) and the
[transport report](TRANSPORT_1_6.md).
For 1.5.0 see [transport efficiency](#transport-efficiency-in-150) and the
[transport report](TRANSPORT_1_5.md). For 1.4.0 see [measurements](#stable-140-measurements)
and [local acceptance](#stable-140-acceptance). The new settings replace
earlier experimental choices. Historical results below keep their tested
versions and original limits.

For 1.4.0-beta.1, start with the [preview transport results](#preview-transport-results)
and [preview acceptance](#preview-acceptance). The [matched file test](#matched-file-transfers)
and [combined local check](#combined-local-acceptance) explain the method.
The earlier study ended with runtime `18b1b685bddc86cb2979f6c009647152fa757a37`.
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

## SDK and workflow checks

A detached source check used the [1.9.0 tag](https://github.com/ilhaformosa/maverick/tree/v1.9.0)
and the verified Mac CLI from that release. After moving the application
outside the exported tree, only the SDK path in its manifest changed.
The three builds used the original consumer lock and a fresh build directory.
All six carrier and policy cases passed. The upgraded example also completed
twelve cases against both the released and development CLI servers, including
one-slot capacity, task cancellation, TCP half-close, empty and maximum UDP
payloads and rejection after shutdown.

The GUI runtime test sends an invalid local greeting. It checks a refusal
and zero remote opens, then verifies that a restart clears the evidence.
The profile test uses a memory store. It records a successful first write
followed by a failed second write, denies reads, checks both surviving
revisions, and removes just the unused entry. No native credential is read
or written. Private profile errors no longer interpolate the account or
service name in the SDK's own context.

The configuration fixture combines the strict numeric rules with duplicate
and unknown fields. A local run of 1,024 synthetic inputs on the pinned
nightly checked the detailed and private reader against the same expected
outcomes. Portable import tests also cover encoded duplicates. No parser,
wire format, cryptographic policy or product dependency change was needed.

### Timing and review

Local quick and full checks varied by build cache. The operator change
used 7 s and 401 s respectively. The SDK change used 4 s and 349 s
before updating the shell fixture scheduler. These totals include all five
applicable full groups on Apple Silicon. An earlier development pass took
11 s and 619 s. Test a changed group before extrapolating from a warm run.

In [a Linux package job](https://github.com/ilhaformosa/maverick/actions/runs/50843167094/job/156920566260)
the 630 installation checks spent about 107 s in the automatic H2-only
exchange with intentionally silent UDP. Keep that behavior. The
[following Mac job](https://github.com/ilhaformosa/maverick/actions/runs/50848222031/job/156938179827)
restored dependencies in 60 s after the earlier 182 s migration run.
Different machines and cache contents limit direct comparison. The
[package checks](STABLE_RELEASE_TOOLING.md#reviewing-package-jobs) now overlap
the silent wait with other functional routes. The isolated synthetic release
fixtures run in bounded batches. A forced failure verifies propagation
and that the last peer has finished before cleanup.

## Shared H3 delivery and recovery

The native package comparison records the two old failure patterns
separately. An unpaused 16,000-message sample [missed two before client
receipt](https://github.com/ilhaformosa/maverick/actions/runs/50747837825/job/156597726379).
A [60 ms suspension sample](https://github.com/ilhaformosa/maverick/actions/runs/50744440855/job/156586981923)
had 324 fewer datagrams at the server and another 576 missing on the
return path. The finished QUIC loss counters matched each direction.
Two counter replays check these differences and distinguish a local
queue refusal. Neither replay explains the host conditions.

Across the [next pull request](https://github.com/ilhaformosa/maverick/actions/runs/50837688545)
and [merged run](https://github.com/ilhaformosa/maverick/actions/runs/50843167094),
88 trials on two platforms delivered all 1,408,000 replies. All 3,178
replies later than 100 ms from send occurred in paused trials. Unpaused
trials completed all 32 short TCP requests within the load window.
The minimum during intentional pauses was 22. Some host memory counters
were unavailable. These older samples precede the new recovery exchange.

### Matched H3 delivery controls

Retain the installed synchronized bursts and all 22 shared windows.
Each independent client now also has to finish a fresh TCP and UDP
exchange on its original pool. At the top level `delivery.counts` covers
14 handoffs. Each independent `samples[].delivery.counts` covers the ten
that can be attributed to that client. The four server counters are
aggregate. Raw CLI counters include one successful recovery exchange per
pool. The delivery counts subtract it once per handoff and never subtract
loss. The transport counters record DATAGRAM frames marked lost by the
sender. A later reply can still arrive. Use verified application payloads
to count actual missing replies. See [RFC 9221 §5.2](https://www.rfc-editor.org/rfc/rfc9221.html#section-5.2).
Keep the extra Linux single-worker trial separate from default runs.

After a missing reply, the Linux test can report `endpoint_socket_drops`
for the matching target and application sockets. Both counters cover
the lifetime of those test sockets. A null field means the exchange
completed, the platform has no such reading or either lookup failed.
The count does not identify individual messages. Compare it with the
last observed handoff. A host-wide receive overflow alone cannot
identify the affected socket. Reading counters after a missed deadline
can add work to the driver tail.

Timed windows, including four independent clients, record the reported
receive limits of the synthetic application and echo target in each
`samples[].udp.app_buffer_bytes` and `target_buffer_bytes`. They are read
after the numbered exchanges, before closing the sockets. These figures
do not measure the proxy input or the space left in any receive queue.

The installed comparison emits an **H3 recovery and endpoint observations**
summary for the current platform. To replay one saved native job, run
`jq -c -f scripts/summarize-h3.jq job.json` on its original `os`, `profile`,
`pressure`, `window`, `catchup`, `shared` and `startup` fields. Each job is
independent. A fixed-byte window has no separate recovery check. Timed
and sender-pause windows store one TCP and UDP pair under each
`samples[].recovery`, even for a single client. Shared windows use
`recovery`. Startup windows require `sample.fresh.result` after load
and a retained stream that recovers. Missing checks stay unknown.
Each window counts an affected application socket once. Unavailable or
conflicting readings leave the socket total null. Keep those losses in
the application totals. Client queue counts are UDP messages and server
queue counts are QUIC packets. Compare the two separately.

Numbered sends must complete in the first 1,400 ms. Replies before
1,400 ms count as `in_load`, replies from 1,400 ms to just before
2,400 ms count as `in_tail`, and missing replies count as `unanswered`.
This partition is separate from the 100 ms delays measured from each
send and planned send. An observed read or echo at or beyond the cutoff
invalidates the window. A missing packet alone does not. Older saved
jobs without this partition have `timing_complete: false` even when
all recorded recovery exchanges succeeded.

For a local diagnostic, set `MAVERICK_BASELINE_CLI` and
`MAVERICK_CANDIDATE_CLI` to absolute paths of verified executables. Use
the same binary twice first. Run alone, with default workers and enough
time left in the [overall budget](../STATUS.md).

```sh
cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product bulk::delivery_controls -- --exact --ignored --nocapture --test-threads=1
```

Each of 24 conditions visits both positions in both program orders.
The four-client controls vary the idle and loaded short request owner,
including a case without short requests during load. Compare four
independent connections with four targets on one connection. The shared
16-target controls vary pause duration and phase. Each source keeps
1,000 messages per second in bursts of 1, 5 or 10. Compare actual peak
sends in rolling 1 and 10 ms intervals. Timer coalescing can turn a
staggered plan into another burst. Directional TCP controls still send
one verified block in reverse. Compare byte totals alongside CPU.

Intervals use inclusive, zero-based sequences per target. Each incident
class records its first eight ranges and the longest range, with both
endpoints timed in microseconds from a common origin. The five positions
are plan, actual send, target receipt, target reply and application receipt.
Unknown times stay null. These boundaries include task scheduling time.
CPU covers pressure setup and the tail, ending before recovery. Keep
process, driver, socket and host counts separate. Results without a
reproducible cause warrant investigation, never a change to delivery policy.

### Linux client and server workers

For a selected Linux native job, set `MAVERICK_ROLE_COMPARISON=forward`
or `reverse` on `test-stable-patch-interop.sh` with the latest baseline.
The extra `bulk::role_comparison` uses only the verified candidate for
both roles. The usual installation and recovery matrix runs unchanged.
Leave `TOKIO_WORKER_THREADS` unset on the driver.

Each position starts fresh processes. A uses the normal defaults, S
requests one server worker and C requests one worker per client.
Worker pairs are in client, server order. A null entry leaves that
process at its default, which can differ between fixed H3 and automatic
operation. These are settings, not measurements of active threads.

| Order | First four positions | Last four positions |
|---|---|---|
| `forward` | A S S A | C A A C |
| `reverse` | A C C A | S A A S |

Keep all four workloads separate. `role_four` uses four independent
clients and serial duplex probes on the first one. `role_profile` checks
three rounds of download, upload and duplex at 64 MiB per direction.
Both use fixed H3. `role_fixed` and `role_auto` use one client with 16
streams, 16 UDP targets and 32 echo requests scheduled 35 ms apart.
The automatic case requires H3 on the dual listener.

Compare neighboring pairs within each job and check variation between
A positions. Reserve another job for confirmation. For timed work,
divide CPU time by verified upload plus download bytes. Preserve both
directions, the slowest participant, driver cost, short-request tail,
delivery differences, socket counters and recovery. Startup CPU includes
the first recovery probes. Four-client CPU excludes recovery. Keep slow
and incomplete observations separate from missing evidence. No rate
or CPU threshold controls the result.

The paired Linux jobs in [#264](https://github.com/ilhaformosa/maverick/pull/264)
show why the two roles are separate. One server worker reduced fixed-volume
server CPU per GiB by about 25%, yet four-client throughput fell 26–28%.
The slowest download lost 47–49%. A single client worker cut client CPU
per GiB by 19–20% on fixed mixed traffic and 24–25% with automatic H3.
The median of the per-window p95 values for short requests rose 57–80%
and 33–45% respectively. Each window had just 32 probes. The follow-up
on [#265](https://github.com/ilhaformosa/maverick/pull/265) retained the
same test. Leave the comparison off in routine jobs. The runtime still
honors explicit worker counts.

The Linux `buffer-one` controls use the same numbered traffic to record
peak bytes sent, echoed and read over rolling 1 ms and 10 ms intervals
in `app_driver`. Echoes include the equivalent SOCKS header for comparison.
The longest gap between reads includes counts of bytes sent and echoed
during the gap. These observations cannot time a proxy write or establish
when a reply reached the socket. Compare local handoffs with actual
reads and the affected socket's own drop count before assigning loss.

### Isolating target startup on a warm H3 connection

The [manual startup controls](../crates/maverick-cli/tests/support/startup.rs)
complement the installed pressure checks. They keep the 1.4 s load
window, 16 targets, and 1,000 numbered UDP messages per target. After
100 ms, each target gets ten messages every 10 ms. Application send,
target echo and application receive use separate tasks. The default
also drives 16 unlimited two-way TCP streams. All clients and servers
use local fixtures. Run alone with default workers. Start with the
**same verified program** in both positions and keep the original
[total budget](#one-hour-validation-limit), including preparation,
comparison and cleanup.

Both `MAVERICK_BASELINE_CLI` and `MAVERICK_CANDIDATE_CLI` require absolute
paths. The driver records whether the executables have identical bytes
and rechecks both digests at the end. Set `MAVERICK_STARTUP_PAIR=same`
for calibration or `different` to require different executables. Without
that option the reported comparison follows the measured digests.
Compare whole windows and batches, never the individual datagrams as
independent trials. For each case and block compare sums in both
positions per executable. Report the signed change and the median
absolute change. With identical binaries, prefer throughput variation
within 2% and CPU within 5%. Treat 2–5% for throughput or 5–10% for CPU
with caution. Greater variation cannot support small performance claims.
Keep single-run extremes, incomplete windows and delivery failures visible.
Use separate comparisons for tail latency and the slowest peer.

The default `compact` set runs `cold,warm,together,staged,one,scheduled,auto`.
Select `all` for all 24 cases or provide a comma-separated subset.

```sh
MAVERICK_STARTUP_PAIR=same MAVERICK_STARTUP_CASES=cold,warm,together,staged MAVERICK_STARTUP_BLOCKS=2 \
  cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product bulk::startup_controls -- --exact --ignored --nocapture --test-threads=1
```

Every block uses both executable orders for every selected case. The
second half reverses case order. Later blocks rotate the first case and
swap the outside program. One block is the default. At most 24 case
blocks (96 windows) fit the selector. The driver caps a window at 20 s
and the matrix at 240 s. Choose fewer cases before starting if needed.
Keep all observations, including failed windows. Require a successful
test, matching `startup_begin` and `startup_complete` counts and every
expected `startup_window` before comparing results. Also require
`startup_complete.comparable` to equal the window count. A nonmonotonic
handoff sequence, a midpoint probe started outside the load window or a
premature recovery probe makes a window ineligible for comparison.
Retain these observations. Installed package checks exercise
`one`, `auto` and `auto-one` in both orders on each platform. Linux also
runs `cold`, `auto`, `fixed-dual`, `auto-fixed`, `fixed-single`,
`auto-single`, `one` and `auto-one` with the same candidate executable
in both positions. Use the last two cases to estimate variation on a
shared input. Checks require recovery and complete observations.
Slow runs do not fail a speed threshold.

#### Opening order on a shared H3 connection

Use a separate invocation of the same driver. With the two verified
program paths set as above, start with identical executables.

```sh
MAVERICK_STARTUP_PAIR=same MAVERICK_STARTUP_BLOCKS=1 \
  MAVERICK_STARTUP_CASES=fair-forward,fair-open,fair-spawn,fair-both \
  MAVERICK_FAIRNESS=16:1400:duplex:udp \
  cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product bulk::startup_controls -- --exact --ignored --nocapture --test-threads=1
```

The shape specifies 4, 8, 16 or 32 TCP streams, 1400–8400 ms,
`up`, `down` or `duplex`, and `udp` or `tcp`. UDP pressure and the
short exchanges use the final 1400 ms. TCP-only pressure still requires
a fresh UDP reply after load. The Mac test writer buffer stays at the
16-stream reference size. Ordinary startup cases keep their original
parameters.

For every unpaced startup stream, compare `up_verified_in_load` at the
target and `down_verified_in_load` at the app with the final `up` and
`down` byte totals. A whole 64 KiB block counts when the next read
begins before the common cutoff, even if the local write half closed
earlier. Subtract to find bytes confirmed during drain. A delayed
reader can undercount in-window service. The sample cannot say when
bytes reached a socket. All blocks and EOF are still checked.
`app_send_buffer_bytes` and `target_send_buffer_bytes` report each test
writer's SO_SNDBUF before load. Missing readings and paced observations
are unknown.

Order each window by `opened`, by `spawned` and by observed start
times. Compare the last quarter to the first on each active direction
using sums of verified bytes. Report total goodput, the slowest flow,
CPU per delivered GiB, drain time, late UDP and short requests together.
`tcp_in_window` distinguishes timely service from eventual recovery.
Opening first and submitting first usually coincide. Reversing either
order alone breaks that link. Reversing both preserves their relative
order. Use `fair-shuffle-open`, `fair-shuffle-spawn` or `fair-shuffle-both`
to permute them reproducibly within a block. Keep the window as the
unit of observation and group results by job.

Use `fair-scheduled`, `fair-scheduled-open` and `fair-scheduled-mixed`
to repeat the forward, reversed opening and dual shuffle cases with
independent short arrivals. Offer 32 exchanges 35 ms apart, starting
150 ms into the final 1400 ms. Keep submission delay separate from
time to admission, first byte and completion. A serial sender can start
fewer requests during the load if a previous request was slow.

#### Receiving applications on Linux

After the normal installed checks the Linux job runs `buffer-one` and
`buffer-many` on identical programs. The former shares one application
socket between 16 destinations and the latter uses 16 sockets. These
eight extra `buffer_window` records stay separate from the historical
matrix. The two positions target 212,992 and 1,048,576 reported bytes
respectively. Linux doubles the requested SO_RCVBUF value and can cap
it. Replay these eight raw log lines separately with
`jq -cenR --arg mode buffers -f scripts/summarize-h3.jq app-buffers.log`.
Each level lists the distinct reported sizes from both windows, including
every application socket. A uniform result is `achieved`, `capped` or
`above` the goal. `mixed` retains all sizes. Compare the actual ranges
within a case only. `identical`, `overlap` or `reversed` cannot establish
the intended lower-versus-higher comparison. Even `distinct` may cover a
smaller range than requested. Missing replies cover the full path. The
drop total counts each affected application socket once per window and
stays unavailable if none were sampled or a reading is missing or
conflicting. The two cases also differ in the number of SOCKS inputs.
These settings apply only to synthetic receiving sockets.
No host limit or proxy configuration changes.

#### Default startup cases

| Case | Change from `cold` |
|---|---|
| `cold` | Each of 16 local SOCKS5 associations has one new UDP target. Only the outer H3 connection is warm. |
| `warm` | Verify a separate round trip to each target before load. Retain each target and socket. |
| `together`, `staged` | Request the same 16 extra round trips during bulk load, all at the start or 5 ms apart. The numbered bursts keep their original deadlines. Check which primers actually finished before those bursts. |
| `one`, `one-warm`, `one-together`, `one-staged` | Share a single local SOCKS5 association across all 16 targets. |
| `scheduled`, `scheduled-warm` | Launch 32 short TCP echoes 35 ms apart, independent of earlier completions. Compare with serial echoes on cold or warm targets. |
| `no-short`, `no-bulk`, `paced` | Omit loaded short echoes, omit bulk streams or pace each direction of each stream at 5 MiB/s. |
| `auto`, `auto-warm`, `auto-one` | Use automatic selection with cold targets, warm targets or one local association. Every admission must still use H3. |
| `fixed-dual`, `auto-fixed` | Use fixed H3 against a dual listener or an automatic client against a fixed H3 listener. |
| `fixed-single`, `auto-single` | Request one Tokio worker in each child process with fixed H3 or automatic selection and a dual listener. Leave the driver unchanged. |
| `pause`, `pause-warm`, `pause-together`, `pause-staged` | Request eight 60 ms pauses of the fixture server, starting at the first numbered burst. |

#### Separate the local sending and receiving applications

For a controlled comparison on a shared local socket select
`one-local,one-reader,one-split`. With `local`, the existing process
owns both tasks. With `reader`, a child reads the replies. With
`split`, two children send and receive independently. All three keep
the SOCKS5 control channel, connected UDP socket, 16 destinations,
server and workload in place. The child modes require Unix. The
helpers belong to the test driver. They transfer timing and CPU
samples over a private stream and exit before recovery is assessed.

Use the `auto-` prefix to exercise automatic H3 on the dual server.
Add `-spread` to stagger the ten-packet bursts by 625 microseconds per
target, retaining the interval and payloads. A delayed sender can still
catch up. Neither `all` nor `compact` includes these additional controls.
Both native package jobs follow the existing retained-path checks
(and the Linux route controls where applicable) with
12 windows on the same candidate using the three automatic cases
below. They run separately from other installed versions.

```sh
MAVERICK_STARTUP_PAIR=same MAVERICK_STARTUP_BLOCKS=1 \
  MAVERICK_STARTUP_CASES=auto-one-local,auto-one-reader,auto-one-split \
  cargo test --locked --release -p maverick-cli --no-default-features \
  --features experimental-h3 --test h3_product -- \
  --exact bulk::startup_controls --ignored --nocapture --test-threads=1
```

Single-socket startup windows with UDP record `app_driver`, including
the standard `one` and `auto-one` cases. Multiple sockets have
independent readers. Combining them would hide gaps on one socket.
Older windows can lack these fields. Examine them together.

- `socks_send_bytes_1ms_10ms` and `socks_read_bytes_1ms_10ms` include
  the SOCKS5 header and exclude recovery probes. `longest_inter_read_gap`
  shows consecutive read times and the application sends and target
  echoes strictly between them. `sends` counts submissions and `echoes`
  counts target replies. `echoes_without_read` counts those replies
  still missing at the application cutoff. `ambiguous_echoes` counts
  echoes whose membership in the interval depends on clock alignment.
  A quiet target can also cause a gap. Compare `short.events_us` on
  the same time axis to check TCP progress during that interval.
- Each entry in `workers` has CPU time and a clock alignment bound.
  Keep it separate from the driver and both proxy processes. Each
  child takes its reference inside a local round trip. Half that
  interval bounds its alignment with the parent during setup. Combine
  the endpoint bounds for a cross-process interval.
- Compare `ambiguous_over_100ms`, `ambiguous_plan_over_100ms` and
  `ambiguous_boundaries` before interpreting timing differences.
  Preserve all delivered, missing and late counts even if clock order
  precludes attribution. A late message is a received message.
- The final `short.local_setup_us` interval includes waiting for the proxy
  and the target. Neither that interval nor a host-wide socket counter
  identifies a single cause.

The first of the 16 `initial_tcp_setup_ms` samples opens the outer
connection. The rest reuse it. These are complete local TCP setup
times including the target. The numbered UDP workload starts later,
so a cold UDP target here always uses a warm outer connection.

Each `udp_after_resume` row corresponds to one `server_pauses` row.
It counts numbered sends still awaiting a reply at resume, the subset
returned before the next stop, and the subset missing at the cutoff.
Outstanding work can include a lost request or a reply in flight.
These counts cannot establish queue occupancy. A message can be
outstanding across multiple pauses. `first_reply_us` includes earlier
requests. `first_new_reply_us` requires a new send after resumption
and ordered timestamps. Both intervals end at the next stop or the
receive cutoff. Missing observations are null.

Read times relative to a common start in microseconds. `timer_lag_us`
measures excess delay at the collector's 100 ms deadlines. The older
`driver_gap_us` measures time between collector events. In timed
pressure runs, each `collector_ticks_us` row gives the scheduled and
observed time of a collector tick in the load interval. The existing
timer can skip missed ticks. These observations cannot establish
scheduling delays inside either proxy process. `server_pauses` records planned
stop, stop signal and resume signal.

Read `short` in startup trials and `short_progress` in timed pressure
trials by request number. Row 1 in all three arrays belongs to request
1, even if another request finishes first.

| Array | Driver observations in order |
|---|---|
| `events_us` | Due time, actual start, connected pair, first response byte, completed exchange |
| `local_setup_us` | Target bound, local TCP connected, greeting received, SOCKS request written, success reply read |
| `payload_us` | Request number, app write start, target read full, target read EOF, target write start, app read full, app read EOF |

The startup echo waits for the whole request and EOF before replying.
Its scheduled variant keeps the original 35 ms spacing. Serial probes
are due on demand after the first one. In the shared pressure workload
and idle reference, both sides independently write 4 KiB. The target
can write before reading. Compare the same workload and driver build
in both positions. Keep `work_cpu_ms` and `cpu_including_recovery_ms`
separate since only the latter includes recovery work.

For each 32-request window, `from_plan` and `from_start` measure through
completion, including the count and fraction over 100 ms. Nearest-rank
p99 here is the maximum. Check `started_in_window` and `in_window`
separately. A late completion still has a row. The first failed
exchange aborts the series. `short_failure` counts collected results
and leaves outstanding or unstarted requests unobserved. A cancelled
window or an older record can lack these fields. Keep them unknown.
The SOCKS acknowledgement bounds admission from above.
`flows_observed_idle_us` records the existing server check after all
flows, including recovery. Neither provides a per-request timestamp
inside the proxy.

`samples[].udp` uses the existing five timestamps. `first_250` covers
sequence numbers 0 through 249. `inversions` counts a target read
before the source send returned and an application read before the
echo send returned. For a reversed sample, retain the payload counts
and the round trip when its two endpoints are ordered. Exclude that
sample from leg percentiles and individual leg attribution. The existing
four-way sum includes unassignable late replies in `combined`. Each
`timing_samples` record gives the usable denominators, inverted samples
and the `unattributed_late` subset. The interval record includes the
original endpoint timestamps for the longest reversed run.
Within each target, `intervals.missing_up` covers numbers absent at the
target. `intervals.missing_after_echo` covers replies sent by the target
but absent at the application. Both report the first eight inclusive
ranges and the longest range, with the total number of ranges. Use the
handoff counts to locate aggregate differences. These counts cannot
attribute an individual missing message to a proxy queue or socket.
`app` indexes the local socket. Multiple targets may report the same
Linux application counter. Count that socket only once. The separate
`socket_drops_by_role` distinguishes client QUIC, client SOCKS, server
QUIC and server target sockets. `live_sockets_by_role` counts matching
Linux sockets at observation. If a role has fewer sockets than expected,
its drop count is null. Per-client `socket_drops.live` records the same
coverage by client. The original client and server totals still sum the
observed sockets only. Extra clients are sampled at their own completion,
so the totals are not a simultaneous snapshot. Older reports lack these
coverage fields. Treat their coverage as unknown.

The `coverage` rows keep the load interval [0, 1,400 ms), the actual
retained probe send and the receive cutoff at 2,400 ms distinct. Each
target must return numbered traffic during load. A tail reply before
a late marker cannot qualify as an in-load reply. The driver checks the
actual sampling time even if an expired receive returns ready. A missing
or expired marker or a sample beyond the cutoff fails the window. Keep
the `startup_failure` target counts and any `startup_failure_end`
terminal counters with the case, order and slot. They are raw evidence.
No unverified probe is subtracted. An aborted window cannot qualify.

The retained TCP stream checks distinct bytes in both directions before
load and schedules two more exchanges for the midpoint and end.
`retained_tcp` records due, actual start and completion. Only
`retained_progress.midpoint` equal to `in_load` proves progress during
load. A `completed_late` sample still measures a request issued in time.
A `started_late` sample missed the in-load opportunity. Retain both.
Each UDP target must see the same source endpoint
and return a new `retained_us` marker on the original association after
returning numbered traffic. At the common end, `fresh` also starts a
new TCP exchange followed by a new UDP exchange. Require exactly one
H3 connection and the expected reuse and admission counts. Only verified
primers and recovery messages are removed from the fourteen handoff
counts. CPU includes the wakeup lead, load, reply tail and recovery.
Record gaps by window, program order and target, including slow samples.
A successful recovery cannot establish delivery of earlier messages.

The installed startup checks also compare two 4 MiB transfers in
each direction. Each transfer opens a fresh TCP stream on the same H3
connection. The first precedes pressure. The second starts only after
the concurrent work, including the reply tail and the first recovery
probes. Each endpoint checks the bytes, order and end of stream.
`duplex_probe` records setup milliseconds and transfer seconds separately,
in that order of trials. `after_load_us` measures how late the second
transfer starts relative to the nominal end of pressure. Compare rates
within a window. A single brief transfer cannot establish steady-state
speed. The two transfers are outside the CPU sampling interval. They
were added after the local experiments in the recovery report. In a
failure summary, a null transfer result means the second transfer was
skipped because an earlier probe failed.

### Reading the new measurements

Each shared run spans 16 independent targets on one outer connection.
After the window, two more streams must return verified TCP and UDP
payloads through the same connection. The raw counters include these
probes (113 reused streams instead of 111). The separate delivery record
removes the one confirmed extra UDP exchange at each successful handoff.
It never discounts a loss. Use the 14 counts to locate missing evidence.

1. Application send, local receipt and acceptance into the client queue.
2. Client QUIC send, server QUIC receive and send to the target.
3. Verified target input, target send and server socket receive.
4. Server QUIC send, client QUIC receive, client relay receipt,
   local socket delivery and verified application reply.

Compare adjacent differences with per-direction loss, queue counts,
local errors where available and Linux per-socket drops. An increase
between stages is retained as inconsistent evidence. Aggregate counters
cannot prove which packet was lost or distinguish every socket boundary.
Host-wide buffer and network memory deltas include unrelated processes.
Unavailable or reset counters stay unknown.

The shell check validates the named handoffs and timing fields. A
test replaced the local queue label while preserving 14 numbers. The
old length check accepted the damaged record. The updated check rejects
it and accepts a fully recorded loss. Round-trip counts and their
breakdown both use whole microseconds. A regression case covers the
last fraction below 100,001 microseconds and the next tick.

Per-source times use the original schedule even if the sender gets
behind. Classify late replies from actual send by the longest leg over
100 ms. Ties and cumulative delays without one dominant leg go in the
combined category. Count separately replies late only against the plan,
requests sent late and missing replies. Short TCP progress records
100 ms completion buckets, start lag, longest gap and the tail after
the load. Loss and timing stay visible. A corrupt payload, missing
record or failed recovery exchange fails validation.

A local control ran the **same verified 1.9.0 Mac executable** in both
positions, four trials per requested pause of 0, 10, 20, 40 and 60 ms.
All 320,000 application replies arrived, none later than 100 ms from
send or plan. All 640 short TCP requests finished within their windows.
Each trial passed both post-load exchanges. The longest gap in short
request completions rose from 13.6 ms at zero pause to 84.9 ms at 60 ms.
Host receive-buffer drops increased by four while the test measured no
gap at any handoff. Network allocation denials and swap activity were
unchanged. No thermal warning was recorded. This control measures local
variability. It provides no basis for changing the transport.

## Operator checks in development

The [operator workflow](OPERATOR.md) used synthetic credentials, a local
issuer and an OS-assigned service address. Holding that address open
during preparation verified that the checks required no bind. A local
HTTP upstream received no connection. Full and rustls builds exercised
certificate, permission, fallback, pairing and window failures. Full
builds also checked a 30-day expiry warning. The checks cover separate
client roots, the private file boundary and unrelated user settings.

A separate native process test prepared a pinned H2 pair. The fixture
enabled loopback targets and local test metrics. It used both clients
for fresh TCP and reliable UDP opens in each of four service lifetimes.
Only the original succeeded before rotation, both succeeded during
overlap, only the replacement succeeded after retirement and only the
original succeeded after restoring the saved pair. A clean stop created
a private summary with numeric counters. An existing file blocked startup
and remained unchanged. These checks install no service and establish
no field connectivity.

## Desktop recovery and credential experiment

The [Mac application](../apps/macos/README.md) checks the delivered CLI
separately from Swift model and user-interface work. The native tests
cover a 1.0 index, a failed save and retry, bad or missing indexes, a
move interrupted before registration, review of unlisted copies, archive,
explicit restoration, application exit and loss of the child process.
One test supplies a synthetic first reply and two later startup failures
to separate selection from recorded use. Never count that fixture as a
live network exchange.

In a separate development run, the window rejected an invalid credential,
imported a private YAML with a relative CA and started an automatic client.
An independent loopback app received real SOCKS5 TCP, HTTP CONNECT and
UDP replies. Activity showed H3 and native UDP. A failed destination and
an invalid local request remained distinguishable. Closing the window
kept forwarding active. Opening the app again preserved the listeners.
Practice, the application guide and the shared Proxy menu were exercised
in the window. A second revision kept a chosen port and received fresh
replies. The QR preview requested its specific CA before credential
validation. Cancel kept the existing selection. Both copies had reply
times and seven used TCP listener addresses were reusable after exit.

An isolated installation of the 1.1.0 development package opened a
three-profile 1.0.0 library stopped. It remembered the original selection,
allowed a different selection and archived and restored a third profile.
The original 1.0.0 app read the updated index in a rollback copy. A separate
damaged copy kept its warning even after all 19 practice steps passed.
Explicit repair retained the damaged bytes, recovered the three entries
from backup, selected none and left Start unavailable. All three client
files remained byte-identical in all three installations. A further
regression test caught a port-only change on a portable profile treating
the installed source as disposable. The test checks preservation on
both cancel and save.

A second desktop exercise used a 60-character profile name, a
207-character certificate name and an unlisted private copy. A warning
increased the split view height to 1,114 points in a 610-point window,
hiding the sidebar entries and Start. A hosted SwiftUI test reproduced
the oversize warning for both a missing index and an unlisted copy.
After limiting the warning's minimum text width, the split view fitted
the original window. A light appearance trial used an enlarged default
font in a 750 by 602 point window. Both the header and the recovery
button remained visible. No desktop preference was changed.

Reviewing a copy and renaming an existing profile exposed a shared draft
name. The two fields now edit independently. Repeating the same steps
saved both intended names without selecting or starting the recovered
copy. The Proxy menu started a session, opened the application guide
and Activity, and stopped the session. An automatic port change on
restart appeared in the window, menu and guide. The command example
used the actual port. All three listener addresses were reusable on
exit. The 19 native tests include a separate pasteboard and two starts.

A 30-second sample of a visible idle development window used 0.17 CPU
seconds in the GUI and 0.04 in the proxy. Resident sizes changed by 16
and 0 KiB respectively. This short local sample cannot establish long-term
energy or memory behavior. Menus share content, but an actual click on
the system status item, VoiceOver speech, hardware sleep and independent
usability remain unverified.

### Private credential handoff

The app still keeps owner-only plaintext. Two isolated test cases cover
a possible future change. An in-memory store uses opaque revision
references and simulates a failed write, an interrupted metadata update,
read denial, recovery through the previous reference and explicit removal
of a separate candidate. A test hands a small generated client to the real
core through a private single-use FIFO (a named pipe). The separate
standard-input control lease stays open after removing the pipe. No
second regular configuration file is required for this handoff.
This experiment keeps the original generated input. It does not implement
a production store or establish safe operation for arbitrary profile sizes.

For a future Keychain integration, keep public certificates and
non-secret settings in the revision and store independent references for
both credential slots. Read each new item back before publishing the
index. Denial or a missing item must stop startup without silently
selecting another identity. Preserve the old library and reconcile
uncommitted entries explicitly. Test the chosen app identity across
builds, upgrades, denial, restore and removal with dedicated test items
before any real migration. The original FIFO trial used no Keychain
items or developer identity.

### One-time sessions and credential storage

The Mac app now receives the reviewed document on an inherited socket
pair. The reviewed client stays in memory until the user starts once,
saves a copy or cancels. A fresh child reads a bounded, versioned frame
before the normal control lease. Tests exercise invalid and partial
frames, a document larger than a pipe buffer, port conflicts, cancellation,
quit, temporary port changes, retrying a save and recovery of an interrupted
private copy. An older on-disk copy still needs protection. A one-time
session does not alter existing profiles or revoke access.

The test-only revision store has separate active and scheduled slots.
Its memory implementation covers denial, a locked store, missing or
inconsistent entries, failed writes and rollback. The Mac checks also
import two synthetic handoffs with different activation times. They
exercise the reviewed frame, store the two slots separately, persist
only the settings, public CA and references, reopen them and require
TCP and UDP through the real bundled-client protocol. The original
and restored handoffs require the first slot. The update requires the
scheduled slot. Two peers each accept only one account. The test checks
each peer's authentication count after each pair of flows. Swapped
settings, missing material and a denied read block opening. Mismatched
references prevent removal. Four separate Swift test hosts exit in turn.
The parent holds the synthetic store in memory between launches. Durable storage
and signed application upgrades need independent native verification.

The optional native probe lives outside the application and Swift
package. Routine checks compile its two modes and run only a separate
offline status test.

Only run `./script/test_keychain.sh --isolated-local-items` with explicit
permission for two new synthetic items and their cleanup. It uses the
local user file keychain, non-synchronizing requests and no interaction.
It reports only stages and outcomes. If cleanup is unconfirmed, retain the
specific original probe and its receipts. Resolve access with the owner
before considering its scoped `--cleanup` operation.

Run `./script/test_keychain.sh --check-status-map` to check the exit codes
offline. This mode builds only the status mapper and synthetic cases.
It has no access path to the probe store. It does not check a real
application identity or establish access after an upgrade.

| Code | Probe outcome |
|---|---|
| 0 | The requested check succeeded. |
| 2 | The launcher rejected its arguments, environment or build comparison. |
| 10 | Interaction was required or unavailable. |
| 11 | Authentication failed. Older probes also used 11 for cancellation and a missing entitlement. |
| 12 | The item was not found. |
| 13 | The request or stored material was invalid. |
| 14 | Another operation failed. |
| 15 | Cleanup was not confirmed. Keep the creator and receipts. |
| 16 | The system reported user cancellation. |
| 17 | A required entitlement was missing. |

The native mode still targets only the file keychain. A future data
protection trial requires separate approval, a stable signed identity
and a verified access group. It must select that store explicitly for
every operation, including cleanup, and stop on refusal without retrying
against another store.

In a local ad hoc signing trial the creator, a relaunch and an identical
copy read both items. A distinct build with the same identifier was
denied. The original code 11 did not identify which of the three
statuses occurred. The probe stopped before rollback. The creator removed both
items and verified their absence. No actual keychain lock, existing
credential, migration or developer identity was involved. The application
still offers one-time use and explicit owner-only plaintext saves. Do not
enable persistent Keychain storage without a stable identity and verified
upgrade, denial, recovery and rollback. See [Apple TN3137](https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains)
and [TN3127](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements/).

### Choosing an application identity

Keep the application build, the code signer and authorization to read a
credential separate. Reusing the bundle identifier alone is insufficient.

| Option | Evidence required before relying on it |
|---|---|
| Current ad hoc build | Verify the exact local bundle and CLI. No durable credential access is assumed. |
| Local signing identity | A dedicated key, continuity and recovery plan, and verified file-keychain access across changed builds. It confers no Apple team membership. |
| Apple Development | With approval, check the signed application identifier, provisioning profile and actual access group. Recheck after reprovisioning. |
| Developer ID | Verify team continuity, entitlements and the upgrade path. Treat distribution and notarization as separate decisions. |

Prefer the [data protection keychain](https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains)
for a new store. Verify [access groups](https://developer.apple.com/documentation/security/sharing-access-to-keychain-items-among-a-collection-of-apps)
and [provisioning](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles)
on the actual app before testing with synthetic items. Never enable a
second backend on failure. Confirm readback, reopening, an independent
build, a rejected reader, rollback, cleanup and recovery of the previous
selection before allowing new protected saves. Migration is separate.

Today the local bundle preserves the verified CLI bytes. If a future
distribution needs a newly signed helper, preserve the original digest,
record the authorized transformation and verify the final helper,
outer bundle and archive separately. Repeat runtime checks with the
actual signed package. Follow Apple's [signing order](https://developer.apple.com/documentation/xcode/creating-distribution-signed-code-for-the-mac).

#### Checklist for a different signer or secure store

The [local builder](../script/build_and_run.sh) verifies the embedded
helper, signs the outer app ad hoc and checks the unpacked ZIP. The
[verifier](../script/verify_macos.sh) requires that signature type, the
expected bundle identifier and channel, both revisions, the core digest
and matching helper bytes. Replacing the signature alone cannot meet this
contract. Leave the existing local checks intact for the local channel.
An App Store build would also need a separate distribution, entitlement
and system interface review.

Use a dedicated, approved test identity and disposable items in a user
login session before considering a new storage option. Plan for renewal,
loss or replacement of the signing key first. Record the product version,
actual code identity, entitlements and store for each row. Never infer
access from an unchanged bundle identifier or a valid signature alone.

| Test | Required result |
|---|---|
| Create and relaunch | Read back both the active and scheduled test values after the original process exits. |
| Rebuild with changed code | A second build under the intended identity reads both values without rewriting them. |
| Upgrade and reinstall | Test an upgrade and a clean reinstall separately. Verify the expected access and retention in each. |
| Roll back | The supported older app recovers the original choice. A retired grant is still rejected by the server. |
| Other reader | An independently signed reader without permission cannot read, replace or remove either value. |
| Interrupted or denied access | Preserve the prior choice on missing, locked, denied or unconfirmed writes. Reopen after each interrupted step. |
| Cleanup | A retained revision still works. Remove only unreferenced test items and confirm their absence through the authorized reader. |

A simulated store can test the recovery decisions but cannot prove which
binaries macOS will admit. Any failed or unverified row keeps native saves
off. A passing result would support considering an explicit new save only.

## Local trust and listener checks

Use the full CLI's `h3_product` test with the `trust::` filter. It creates
a different local issuer for each server and runs each client in its own
process. The default case uses the minimal app environment. The other
case supplies the fixture's issuer through a process-local verification
path. Each of four routes has eight checks. They cover explicit, unrelated
and omitted trust files, a changed default, incorrect names and pins, and
expired certificates. Success needs target data on the expected carrier.
Rejection requires the TLS error category, no fallback and no connection
to the target. The separate protected H2 tests cover swapped inner roots,
wrong names and pins. The offline chain tests cover time boundaries.
These checks characterize [trust sources](../CONFIG.md#which-issuers-are-trusted)
without enumerating the machine's public trust anchors.

A 1.9.0 loopback trial with the start of an HTTP request on SOCKS5
received a refusal but left the whole connection report unchanged.
The development tests check that a local failure appears before any
remote open. They also cover capacity, timeouts, invalid HTTP, DNS
admission, a first reply after a failed open, final status and socket
release. The private configuration checks use different working
directories, issuer files and credentials and verify the installed bytes.

For hosted timings, keep the PR and merged revision together. Record the
workflow start, completion, cache hit and restore time, compilation, archive
inspection, installed trial times and cleanup. Compare cold migration
separately from warm runs. The macOS development cache omits debug symbols.
The release build keeps its original options. The historical research
fixture runs on an independent Mac and remains required. Static checks
inspect at most three archives at once before any installation. The
offline client and server checks overlap. Start the server first so it
owns its original port before the OS chooses a client listener address.
Each route, recovery state and pressure run stays separate.

## First use, recovery and independent clients in 1.9.0

These are engineering checks with temporary identities on loopback. The
operator, end user and integrator have different tasks. Use a private
directory for each exercise. Only the trusted program and generated data
belong in a trial. No unattended remote probe, real user data or system
network changes are needed.

| Task | Evidence to require | What remains unknown |
|---|---|---|
| Start with no server | `doctor` must receive TCP and UDP replies and reject a wrong credential on each compiled practice route. Check that the services exit. | Whether an operator's real service is reachable. |
| Accept a prepared client | Review the server and trust material. Save a new private copy. Keep the old file, certificate chain and credential revisions. | Trust in the sender, clock and actual remote identity. |
| Correct a bad import | Reject malformed credentials, unsupported policy, invalid CA material and mismatched link credentials. Check that the old selection still opens. | How an unfamiliar user responds to each explanation. |
| Retry a busy saved port | Keep the original listener occupied. Require a successful offline review, different temporary addresses, unchanged saved settings and a fresh start after resetting them. | Whether the conflict will be present next time. |
| Start and observe | Record bound ports from the program. A new listener has no admission or reply history. Send traffic on a known local path. | The identity and DNS behavior of a particular application. |
| Distinguish traffic from failure | Record an accepted open with no reply, a reply, a later failed open and a new success. Order events by sequence. Keep TCP and UDP separate. | Delivery of the next request. |
| Restore the old profile | Keep the failed revision separate. Stop, select the previous profile, restart and check fresh data. | Unassisted recovery in the field. |
| Finish | Verify stop, restart, pipe EOF, loss of an individual child and termination of the app. Rebind released listener ports. | Sleep, roaming and changing network interfaces. |

For a file review the helper can exit after writing a complete private
frame, before the app reads it. Test the completed response, a missing
byte and an extra byte in that order. Only the completed frame may
pass. For a portable link the app still sends the input and signals its
end before reading. Keep the normal status, version and response checks.

### Reference app observations

The [Mac client](../apps/macos/README.md) uses the same configuration
checks and client executable as the CLI. In local development trials:

* A private client file with a relative test CA was saved and started.
  The initial screen reported listening with no request. A loopback SOCKS5
  connection and HTTP CONNECT delivered a reply after a TCP half-close.
  Three UDP packets, including an empty packet, returned intact.
* The automatic client used H2 when the test server offered H2 and its
  UDP port stayed silent. The observed reliable UDP route, failed H3
  attempt and cooldown skips were distinct. A separate H3 trial showed
  native UDP. A deliberately failed TCP open coexisted with two earlier
  replies. A later successful request updated the latest evidence.
* The first failure exercise timed out at the test caller while waiting
  for refusal. Bounding the test server's target connect time let both
  the caller and the UI observe the same rejection. No product timeout
  or transport selection default changed.
* A reserved local TCP port prevented startup. Choosing fresh ports
  explicitly allowed one session. The original port still conflicted on
  the next ordinary start. Selecting the earlier revision also worked.
  Closing the window left the proxy usable. Quit released its listeners.
  Forcibly ending only the development app also released its child and
  ports. A normal relaunch reopened the app stopped with its selection intact.
* A long status message could push controls outside the window. A failed
  import could leave a warning on the previous profile. Checks now cover
  message layout in both appearances and import cancellation. The tests
  also check typed export, owner-only files and a private pasteboard.
  Review the [manual export limits](../apps/macos/README.md#private-files-and-diagnostics)
  before sharing any summary.

With a prepared local profile, a single keyboard command started the
proxy. In one developer walkthrough, import through confirmation took
about 19 seconds for a YAML file and 57 seconds for a QR, credential
and public CA together. The timings include file selection and operator
review in an already running development build. They exclude download,
verification and configuration preparation.

A development window with a listening H2 child used 1.17 seconds of CPU
in an idle 30-second interval. Polling every second while avoiding layout
updates for unchanged counts and event sequences reduced window CPU to
0.12 seconds in the next interval. After traffic it used 0.14 seconds
in another idle interval. The child used 0.03 seconds in each. Each export
takes the latest observation. Activity shows the sample time and Overview
uses local event times. A later failure and recovery were both visible.
These are short development measurements on one Mac. They cannot predict
a user's battery life, sustained transfer CPU or performance on a network.

This exercise supports using a separate native client process. It shares
the validated command-line implementation without maintaining a Swift
binding for Rust transport internals. The menu app still needs a local
copy of private files and has a separate update lifecycle. A test of
keyboard controls and accessible labels is not an independent assistive
technology review.

### Rust consumer and maintenance cost

The [standalone application](../examples/connector-client/README.md)
uses one public Maverick dependency. The same client source was built
against the 1.8.0 SDK and the updated SDK, then paired with both server
programs. Six cases per pair covered minimal H2, browser TLS, native H3,
two automatic policies and H2 fallback. All 24 combinations passed.
The maximum-payload test required a sufficiently large socket buffer on
the local UDP echo target. That adjustment was confined to the test.

An isolated client-only build experiment removed the embedded server
dependency from a temporary source snapshot. On one Apple Silicon host,
normal and build dependencies including the consumer fell from 123 to
116 for minimal H2 and from 161 to 154 for H3. Two clean release builds
per configuration ran in opposite order with six build jobs. The minimal
program took 27.74 and 27.50 seconds with the current API and 25.73 and
25.65 seconds without the server dependency. Linked size changed from
9,043,472 to 9,040,000 bytes. These measurements do not justify breaking
the embedded server API for existing consumers. Revisit the split if
independent consumers report meaningful build or deployment costs.

### Independent acceptance still needed

A user with a ready profile can import, review, start and stop without
editing YAML. In a future independent walkthrough, time local practice
after verification, the import of an already prepared file and the first
successful application reply separately. Targets are five minutes for
practice, about one minute for import and one action to start a selected
profile. Ask participants to explain scope, diagnose a failure and
restore an earlier profile. Do not count developer timings or automated
successes as independent outcomes.

Prioritize observed setup, recovery and integration failures. A system
tunnel needs demonstrated demand from applications without explicit proxy
support and its own platform validation. A new client platform needs a
concrete use case and maintenance capacity. Field trials would be needed
before changing automatic transport policy based on these local results.

## One-hour validation limit

The [overall budget](../STATUS.md) defaults to one hour, including
builds, setup, every stage, pauses, repeated attempts and cleanup.
An extension for the whole task leaves the limits below unchanged.
[Pass the remaining time](DEVELOPMENT.md#reviewing-elapsed-time-and-failures)
to each command. Never split a workload or reset its clock. The test
timers cannot see time spent outside the test process.

| One workload | Parameter | Largest setting for a fresh test process | Time accounted for |
|---|---|---:|---|
| Automatic endurance | `MAVERICK_SOAK_SECONDS` | 3,360 s | One load period and 240 s for setup, recovery and cleanup |
| Fixed H3 and H2 together | `MAVERICK_SOAK_SECONDS` | 840 s | Three H3 periods, three one-third H2 periods and 240 s for the remaining steps |
| Paired H2 and H3 reference | `MAVERICK_SOAK_SECONDS` | 405 s | Eight samples in alternating order, with 45 s for setup and cleanup per sample. Default 30 s. |
| Mixed applications | `MAVERICK_MIXED_SECONDS` | 1,180 s | Three routes and 60 s for startup, late replies and shutdown |

The two manual endurance tests default to the respective maximum if
the seconds setting is absent. Mixed load defaults to five seconds per
route. Oversized settings fail before listener startup. The delay matrix
also has one overall deadline across all requested delays, transports
and directions. Do not combine the example commands into an extended
campaign. No 24–72 hour work is scheduled.

## Comparing programs on a shared machine

Run [compare-transport.sh](../scripts/compare-transport.sh) once for a
specific question. Supply two verified, immutable CLI paths outside the
build output. The script compiles the release test harness and writes private
trials, host samples and a JSON summary under `runtime-evidence/`. Include
any prior setup in the [total budget](#one-hour-validation-limit) by reducing
`MAVERICK_COMPARE_SECONDS` from its 3,300 second maximum. Leave time for
review and cleanup. For example, with 20 minutes available for measurement,
compare H3 at full speed with eight blocks.

```sh
MAVERICK_COMPARE_SECONDS=1200 ./scripts/compare-transport.sh "$baseline" "$candidate" h3 bulk 8
```

Keep separate Cargo target directories for independent source snapshots.
Reusing a single target directory across copied trees can mix test helpers
from different builds. Record the driver digest and both executable digests
before interpreting a comparison.

Choose one route (`h2`, `h2-rustls`, `h3`, `auto`) and workload.

| Workload | Measurement |
|---|---|
| `bulk` | Three repeats of download, upload and duplex from 8 through 256 MiB. Includes the pool report and process CPU per GiB. |
| `single` | 1 GiB in each direction, 4 GiB download and three source rates. The suffix is the source limit in Mbps, with 0 for uncapped. |
| `file` | Three file downloads with sync and verified readback. `MAVERICK_FILE_MIB` selects 1, 4, 8, 16, 32, 64, 128, 256 (default) or 1024. File reads and writes may overlap. |
| `short` | First stream, reuse, a primed sequence and post-idle resumption for memory or file transfers in either direction. |
| `overlap` | Seven smaller files beside a 512 MiB transfer on the same connection. Compare [start order and file sizes](#small-files-during-a-large-transfer). |
| `requests` | Scheduled echoes under zero, one and four busy streams. Vary [request spacing and direction](#scheduled-short-requests) independently. |
| `paced` | Fixed H2 or H3 with 16 duplex streams, 4 short requests per second and recovery. Use a small number of blocks. Each has four samples of at least 30 seconds plus setup, idle and recovery. |

The paced reference defaults to the original independent timers. Set
`MAVERICK_PACED_SHAPE` to `fixed` for one common schedule or `staggered` to
spread the 16 streams over each period, pairing upload and download.
Use `split` for 32 distinct offsets across those same streams. This
keeps the planned rate while separating the two directions. Inspect
actual starts because the timer can group nearby deadlines.
`clusters` repeats an uneven four-group plan at 0, 1/8, 3/8 and 7/8
of each period. All four fixed plans accept `MAVERICK_PACED_KIB` of
4, 16, 64 or 128. They catch up only within the original time window.
Compare actual bytes, late ticks, short requests, CPU time per delivered
MiB and RSS. Compare `planned_writes` with `writes` in each trial.
The worst volume error is shown to four decimal places as a percentage.
A missed write and a lost byte are different outcomes. The driver
checks the byte count and contents of the data actually sent.
For each CPU result the summary reports the two processes together
(`cpu_`) and separately (`client_cpu_` and `server_cpu_`). The combined
cost is computed for each trial before grouping. Adding the two separate
medians can produce a different number.

Each block runs ABBA or BAAB with both orders represented in every two
blocks. To measure noise alone use the same file twice. Take the median
within each trial, the geometric mean of the two trials of each binary in
one block, then the geometric mean of the paired block ratios
(`paired_change_pct`). Each complete block has equal weight. The two-sided
95% Student interval on log ratios (`paired_interval_95_pct`) needs at
least four blocks. It assumes independent blocks and approximately normal
log changes. Long-lived host drift can make this interval too narrow.
The historical median (`median_change_pct`) and individual changes are
also available. The repeat gap is the larger reading divided by the smaller
one, minus one. The summary flags a median gap over 3% for throughput or
5% for CPU. These are review hints, never thresholds to suppress failures.
Check `paired_within_repeat_gap` before attributing a small change to code.
`change_within_repeat_gap` applies to the historical median.
Look for `block_drift` too. It compares the highest and lowest block
centers of each executable against the same thresholds. The whole
machine can slow down between blocks even with little variation inside
a block. This flag calls for separate analysis of the paired changes.
For paced comparisons, `worst_rate_error_pct` uses the least accurate
individual trial and `rate_mismatch` flags more than 0.5% deviation from
the planned volume. `short_flow_mismatch` flags trials that did not
complete the intended four short requests per second. The generator
stops launching batches at the deadline even if the final interval tick
arrives with the stop timer. Compare like schedules and check timing
separately.

In the raw resource records, `transfer_cpu_ms` covers the paced long
streams, concurrent short requests and their drain, in client, server
and generator order. The original CPU comparison also includes setup,
cancellation and recovery. The automatic soak reports its intentional
fault probes separately. The regular test
`bulk::efficiency::paced_blocks_preserve_flow_direction_and_order`
checks tagged, numbered 64 KiB blocks across 16 duplex flows on H2,
H3 and automatic. After both endpoints see EOF and the server releases
the flows, the test reads the client's own relay counts before sending
SIGTERM. With the current CLI, all 16 replies and graceful completions
must be present both before shutdown and in the stopped report. A
single 45-second deadline covers all three routes. The constant-payload
CPU workload is unchanged.

Keep the complete sample, including interruptions. Compare quiet and busy
periods separately. Review thermal state, memory pressure, swap and disk
activity on macOS or aggregate pressure stalls on Linux where available.
Long trials repeat these observations about every 15 seconds. Input
digests are checked after compilation and after the entire comparison.
The one-second CPU and runnable-task samples are approximate, particularly
for subsecond transfers. Processor placement and other workload activity
remain outside the test's control. Do not rank a change smaller than normal
repeat variation. Preserve any corruption, authentication failures, missing
replies, deadline failures or incomplete cleanup regardless of host state.

### Reading a comparison

The comparison records executable and driver digests. The
`identical_binaries` flag marks a same-program control, even when the
two paths differ. Use this before interpreting a candidate. Check the
raw sample order, each block, the repeat gaps and the host observations
together. `repeat_tier` uses these review bands.

| Measurement | Tight | Review | High variation |
|---|---:|---:|---:|
| Rate or elapsed time | up to 2% | above 2% through 5% | above 5% |
| CPU | up to 5% | above 5% through 10% | above 10% |

The historical `noisy` and `block_drift` flags retain their thresholds.
Use `rate_review` above 0.2% volume error. Over 0.5% or a mismatch in
short requests rules out a fine comparison. A tight repeat gap alone
cannot rule out bias. Never discard failures or subtract a reference
cost from the program's time.

`controls` contains a fixed calculation, memory copy, verified ordinary
TCP forwarding, paced TCP and process CPU before the first block and
after each block. File comparisons also exercise a 64 MiB synced copy.
These short controls reveal drift and can fluctuate individually.
Keep build, lint and any profiling jobs outside the timed work.

For paced transfers the summary keeps actual write counts, occupied
one-millisecond slots, peak starts per slot, receive calls and the
fraction of writes over 5 ms late. The latency arrays give p50, p95 and
p99 as **lower edges** of power-of-two microsecond buckets. The first
bucket covers sub-microsecond events, the last begins at 4,194,304 µs.
Measure write duration separately from lateness at the start of the
write. At 4 KiB a staggered plan has just 391 µs between adjacent streams.
Timer granularity can collapse several intended events into one burst.
A completed byte count alone cannot establish matching schedules.

The generator and endpoints have separate CPU clocks. Each sample reads
these clocks before inspecting descriptors. The end-to-end load divides
the sum of the two proxy times by bytes verified after drain. Interior
windows show both started and received volume. The generator cost
excludes its child processes. File times include sync but exclude
readback. The proxy CPU sample brackets the copy and its verification,
so the two clocks have slightly different boundaries.

### Comparing H2 transfer order

To isolate the effect of a preceding upload, run the opt-in profile
alone, with default workers and absolute paths to verified CLIs. Check
the same program in both roles first. Keep both comparisons and the
build within the [original budget](#one-hour-validation-limit).

```sh
MAVERICK_BASELINE_CLI="$baseline" MAVERICK_CANDIDATE_CLI="$candidate" \
  cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product -- bulk::efficiency::h2_profile_order --exact --ignored --nocapture --test-threads=1
```

Each order has one ABBA and one BAAB block. Check all 16
`native_profile` rows, program digests and host observations.
Each fresh pair warms up with 64 KiB and runs three 64 MiB rounds.
Compare the first download with later ones separately for each
`upload_first` value. A large upload can request more receive credit
without guaranteeing a change. The installed gate still downloads first.

### Comparing H3 by size and connection age

Use `scripts/compare-transport.sh BASELINE CANDIDATE h3 h3-size 4` with
verified CLI paths, default workers and `MAVERICK_COMPARE_SECONDS` set to
the remaining budget after preparation and a cleanup allowance. Four
blocks rotate two aliases per binary through all four positions. Eight
or twelve blocks are alternatives if the same overall budget permits them.
Finish the run before using the private `size-key` to interpret the logs.

Each pass uses a new pair per direction and size. Compare the first
stream with the next on that same connection for 8, 32, 64, 128 and
256 MiB. A separate pair preserves the 64 KiB warm-up and three rounds
of download, upload and duplex at 64 MiB. Inspect `profile_upload_64_gbps`
first. Each complete block supplies one paired observation. Report setup,
verified transfer, proxy CPU and generator CPU separately. Time below
clock resolution disqualifies that CPU metric. Direct transfers and host
samples bracket the blocks. They help detect drift, without correcting
the measured results. Keep all samples. Repeated-binary differences above
5% for rate or 10% for CPU rule out small improvement claims. Review even
2–5% rate and 5–10% CPU variation before making a comparison.

### Comparing transfers after an idle period

Use `short` for one direction at a time. It covers in-memory data and
synced files between 4 KiB and 256 MiB. For example, run the same binary
in both roles to measure variability before comparing two programs.

```sh
MAVERICK_SHORT_IDLE_MS=500 MAVERICK_SHORT_KIND=file-download \
  MAVERICK_SHORT_KIB=65536 MAVERICK_COMPARE_SECONDS=900 \
  ./scripts/compare-transport.sh "$baseline" "$baseline" h2 short 8
```

Select `download`, `upload`, `file-download` or `file-upload`. Set the
size to a power of two in KiB. The defaults are `download` and `65536`.
Each trial prepares the source and fixture, pauses before process startup,
then uses this sequence on one CLI pair.

| Phase | What to compare |
|---|---|
| `first` | First stream including connection setup. CLI startup is recorded separately in `launch_ms`. |
| `reuse` | Another stream on the existing pair. An upload in the first phase may already have changed receive credit. |
| `primed` | A 2 MiB upload followed by 3–32 measured transfers. This exercises the threshold on direct H2. A larger window is never guaranteed. |
| `resume` | A stream after a pause of `MAVERICK_SHORT_IDLE_MS` (default 500, maximum 8,000). |

For H3 and automatic selection, choose 0–500 ms for reuse or
2,500–8,000 ms for a new outer connection in the same process. The H3
client in this fixture retires after one second idle. The server allows
two seconds. The driver checks that the old connection has drained
before timing a reconnect. Keep the two cases separate using
`reconnect_after_idle`. The H2 fixture allows ten seconds of idle time.

The short test checks delivery, final connection count and drain. With
reporting on, it verifies admissions, H3 reuse and TCP completion.
Fault-free short and installed profiles require all relays to end
normally with no outstanding work, even after an application saw EOF.
Missing relay outcomes are unknown on older CLIs and fail the check
from 1.13.0 onward. Set
`MAVERICK_SHORT_REPORT` and `MAVERICK_SHORT_UDP` independently to `true`
or `false`. Both default to `true`. The latter controls whether to set
`udp_policy: allow_reliable` explicitly in the fixture. All transfers in
this test use TCP. Keep settings identical between the two roles.

The per-transfer total is local setup plus data transfer.
`first_including_launch_ms` adds the CLI pair startup in that trial.
Compare `first` and `reuse` individually and as a pair. A change that
moves work to the following transfer may not help the caller. The
`first_pair_total_ms` comparison adds both totals in each trial
before forming a block. It excludes launch and the interval between
copies. The `first_pair_` CPU results add both complete phases. The
client, server and generator are reported separately. Only the client
and server contribute to `first_pair_cpu_ms`.

The raw records contain all individual times and process costs.
File data includes destination sync. Source creation and readback are outside the
transfer time. The source and destination can use the OS cache.
File records separate `read_us`, `write_us` and `sync_us` from
`prepare_us` for the destination and sockets and `readback_us` for
content verification. The last two fall outside the transfer clock.
`batch_cpu_ms` covers the complete phase including open and verification,
in client, server, generator order. Prefer accumulated CPU for the
primed phase. Short trials and the native package profiles also record
`cpu_ms` with total, user and system time for each process. The native
samples group these values by direction, client first and server second.
The macOS driver uses `proc_pidinfo` as a test-only dependency to read
the task counters. The same sample now supplies `task_counts` deltas
for Unix calls, Mach calls and context switches. These count all work
in that process during the interval, including control traffic. They
cannot identify individual socket reads. Missing or decreasing counters
are unavailable. Earlier reports omit them. The driver queries
`hw.tbfrequency` once, outside transfer timing. A separate test compares these readings with the rounded
process listing. Linux uses
process ticks. Manual comparisons and installed CI profiles record cgroup CPU limits,
throttling and aggregate UDP errors on Linux when available. Other
programs can contribute to these host counters.
Short intervals can still be too brief to resolve. If a trial records
zero cumulative CPU time for any measured role in the first pair, or
in three copies of a file smaller than 256 MiB, the summary marks
the CPU metrics `clock_resolution_limited`. It retains observations
and time comparisons and omits CPU ratios. Use more data to compare
processor cost.

### What the gap changed in 1.8.0

A local experiment held the published 1.8.0 binary constant. One
64 MiB download followed a 64 KiB warmup on each fresh pair. Across
eight balanced positions, the first download took 25.5, 26.6 and
26.8 ms at requested gaps of 0, 25 and 100 ms between runs. It took
51.1–53.8 ms at gaps between 250 and 2,000 ms. The second and third
downloads stayed below 30 ms at the median. In a separate six-block
comparison, two seconds of quiet gave 50.0 ms. Including the original
host reference gave 50.0 ms with the file check and 51.3 ms without it.
These are process-to-process observations. The gap excludes startup.

A second driver kept the pair running. It opened the TCP stream before
the pause and recorded progress every MiB. Each row compares 0 and
500 ms of requested idle time using eight balanced blocks. Medians in
the three right columns are in milliseconds.

| 64 MiB operation | First 16 MiB | Last 16 MiB | Total |
|---|---:|---:|---:|
| Direct download | 7.08 → 10.49 | 3.17 → 8.52 | 19.59 → 40.29 |
| H2 download | 8.23 → 30.39 | 7.44 → 7.50 | 29.77 → 60.78 |
| H2 upload | 7.64 → 28.02 | 7.03 → 8.40 | 29.64 → 60.61 |
| Rustls H2 download | 7.29 → 31.42 | 6.88 → 8.02 | 29.34 → 61.64 |
| H3 download | 9.04 → 29.14 | 7.96 → 9.27 | 33.58 → 64.76 |

All eight paired totals increased for each route. Pausing before the
TCP stream was opened gave the same direction. Both timings excluded
setup. A different receiver doing a per-byte check also slowed down
after idle. Its heavier work changed the rates. The table uses the same
block equality check as the ordinary generator. The two runs covered
576 transfers each. Neither run observed paging, non-nominal thermal
state or new system network allocation denials.

At 500 ms the H2 proxies used 100.11 ms of aggregate CPU for the
transfer, up from 57.64. The approximate retired instruction count
rose from 586 to 599 million. This time included both user and kernel
work. The experiment cannot identify a particular CPU core or power
state. Keep cold and warm measurements separate. Do not send artificial
traffic to keep a connection hot.

See the [short transfer comparison](SHORT_TRANSFERS.md) for two
published programs and the endpoint and receive-credit controls.


### Small files during a large transfer

Use the `overlap` workload for the [shared upload comparison](SHORT_TRANSFERS.md#smaller-uploads-beside-a-large-upload).
Choose `MAVERICK_FILE_DIRECTION=upload` (default) or `download`. The
following example uses each file size in each position once. Set the
time limit to what remains in this verification. The driver creates
temporary files and syncs each destination. Allow for roughly 1.1 GiB of
file writes per trial and four trials per block. For a quick functional
check, start with one block.

```sh
MAVERICK_FILE_DIRECTION=upload MAVERICK_COMPARE_SECONDS=600 \
  ./scripts/compare-transport.sh "$baseline" "$candidate" h2 overlap 7
```

Before timing, the driver transfers 2 MiB up and 16 MiB down. It
opens the large stream, waits 25 ms and starts a 512 MiB copy. Seven
smaller copies use new streams on the same connection. Their sizes
are 4, 64 and 256 KiB and 1, 4, 8 and 16 MiB. Their planned starts
are roughly 16, 39, 53, 77, 104, 134 and 150 ms after the large
copy's scheduled start. Both programs see the same order within each
block. The script rotates the sizes one position per block. On macOS
the H3 and automatic fixtures divide the requested 1 MiB TCP sender
budget across the eight competing streams.

The primary `average_from_plan_ms` value uses the arithmetic mean
of the seven small files per trial. It includes start delay, local
setup, file and socket preparation, transfer and destination sync.
A separate readback checks contents and order. The timing records
also retain the individual components and sizes. Inspect `bulk_file_ms`
and `incomplete_overlap` before attributing a difference to competition.
A short transfer counts as overlapping only if it started and completed
readback during the large copy. Every timing stays in the result. The
earlier experimental driver omitted the small preparation interval
from completion times. Use the same driver for both programs.

### Scheduled short requests

Keep the 32 sequential requests in package qualification. For a deeper
comparison, the default schedule sends 400 independent requests per five-second window.
Set `MAVERICK_CANDIDATE_CLI` to the verified executable or omit it to
build and use the current CLI. Run one pair of programs at a time.

```sh
MAVERICK_SINGLE_ROUTES=h2,h2-rustls,h3,auto \
  cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product -- bulk::efficiency::scheduled_requests \
  --exact --ignored --nocapture --test-threads=1
```

For a paired comparison, use the same launch and verification rules as
for bulk traffic. Each block runs four trials with three windows apiece.
The example budget includes the harness build and controls. Deduct
any preparation already performed for the comparison.

```sh
MAVERICK_COMPARE_SECONDS=600 ./scripts/compare-transport.sh "$baseline" "$candidate" h2 requests 4
```

To check whether a new request still starts promptly on a busy download,
change one part of the load at a time. Keep the same settings in every
trial of the comparison.

* `MAVERICK_REQUEST_LOAD=duplex` keeps both directions busy (default).
  With `download`, each bulk stream sends one 64 KiB request, closes
  its write half and continues to receive and verify the download.
  With `upload`, the target sends one 64 KiB block and closes its
  write half while the application continues sending.
* `MAVERICK_REQUEST_TIMING=regular` keeps the original 400 starts 11 ms
  apart (default). `varied` uses 400 uneven starts and `sparse` uses
  120 with a longer gap. Both use fixed, reproducible offsets. Check
  actual starts as well as the plan. With 120 requests, p99 is close
  to the maximum.

```sh
MAVERICK_REQUEST_LOAD=download MAVERICK_REQUEST_TIMING=sparse \
  MAVERICK_COMPARE_SECONDS=600 ./scripts/compare-transport.sh "$baseline" "$candidate" h2 requests 4
```

The [download investigation](TRANSPORT_COSTS.md#waiting-for-sustained-input)
shows why this check matters. Frequent echoes can keep resetting a bulk
policy, hiding the delay paid by an occasional request.

The summary pairs setup time from the actual start and first-byte and
completion times from the planned start for each load and percentile.
Lower latency is better. Compare
upload, download and the sum alongside latency. Check
`slower_share_pct`, the smaller direction as a percentage of all bytes.
In a saturated duplex window, a value near 50% means both directions
made similar progress. For `download` and `upload` one direction
intentionally ends after one block, so the summary omits this share.
With four busy streams, `smallest_to_largest_pct`
compares the least and most bytes delivered across streams, counting
both directions. These measures describe this offered traffic. Applications
with unequal demand need not split the capacity evenly.

The `timing` array preserves actual start and setup times, per-stream
delivery counts and queue drops by trial.
Check `late_start_or_finish` and `queue_drops` before interpreting the
paired changes. A slow trial contributes to the result even if its
last reply arrives outside the window.

The clock starts after warming the connection and opening zero, one or
four bulk streams. Each bulk stream transfers ordered data in both
directions. By default, the first request is due at 250 ms. Subsequent
starts are 11 ms apart, even if earlier replies are still pending. Each new
target echoes 4 KiB after the request side closes. The client verifies
the contents and EOF. The report must account for the warmup, bulk and
short flows on the selected carrier. The healthy automatic fixture uses
H3. A missed time slot stays in the results.

Each timing array shows the median, 95th and 99th percentiles and maximum
in milliseconds. Compare both the planned and actual start clocks for
first byte and completion. Check start delay, the counts started and
completed inside the window, verified bulk bytes through drain and the
queue counters. The per-stream counts list upload then download in bytes.
Verify the number of TCP flows at both ends, one active outer connection
at the end of the load and full H3 reuse on the H3 and automatic routes.
Late starts can hide waiting in an otherwise fast result.
Treat the entire window as one observation when comparing programs.

Native qualification runs a separate H2 sharing check on the candidate.
To run it locally, use the same Cargo command with the test name
`bulk::efficiency::paused_readers`. It covers both H2 profiles in both
directions. Each producer sends 32 MiB of numbered blocks. After both
stop making progress, an existing and a new request must finish before
either reader resumes. Verify content, order, half-close, one open
connection and complete drain. The test reports the amount queued by
the producers. Those counts include TCP buffers outside the proxy.

### Diagnosing native workflow failures

In a review of 43 product runs ending at [the 1.7.0 pin](https://github.com/ilhaformosa/maverick/actions/runs/50452060610),
nine ended in failure. Three more had a failed first attempt followed by
a successful retry. All twelve had a macOS failure. One also had Linux
origin rotation timeouts. The aggregate required check reports downstream
failures too, so count the underlying jobs only once. None of these
failures was a job that never started.

- The [four-client control](https://github.com/ilhaformosa/maverick/actions/runs/50258604695/job/155011547181)
  lost a TCP connection mid-block. Other jobs saw broken pipes or
  early EOF. The total includes teardown. See [endpoint timing](#timing-the-endpoints-and-cleanup).
  A shared upload also saw [zero target receipts](#first-170-native-comparison)
  with all packets submitted on time. Keep TCP integrity and UDP window
  requirements independent of host performance.
- Separate issues involved [reserving the package port](#reserving-the-package-endpoint),
  [path discovery](#path-size-changes-during-discovery), [pause timing](#timing-the-server-interruptions)
  and [rotation timeouts](#interpreting-failed-shared-runner-comparisons).
  Review the failing phase before changing a test. The earlier timeout
  records do not establish a cause. The rustls-only gate now runs the
  end-to-end fixtures in series, retaining the two ten-second rotation
  deadlines and all verification steps.
- Native timed pressure now prepares all numbered datagrams before the
  common start. The short-request driver uses the same clock as bulk
  transfer and UDP. All send, reply, interruption and recovery deadlines
  remain in force. No failed sample gets a replacement.
- The [pin PR](https://github.com/ilhaformosa/maverick/actions/runs/50450331194)
  and main used byte-identical macOS executables. Yet the candidate role
  measured 24.3% and 20.5% slower on 64 MiB H2 downloads, respectively.
  Old profiling assigned both central positions and the reporting
  configuration to one role. Those observations cannot isolate a code
  change. Both latest-version roles now use identical report options,
  verify admissions and alternate ABBA with BAAB on each runner.
  Historical handoff tests retain their version-specific options.

In the first local installation-harness control, the H2 download role
differences were −5.38% and −1.88% by block. Under four-client timed
pressure, one role lost ten consecutive uploads at one client. Its local
input accepted all 1,000, QUIC reported ten lost, and 990 reached the
target and application. There were no application queue drops. Both
roles received every shared reply across all 128 requested interruptions.
This check could not assign the ten missing uploads to a specific socket.

### Diagnosing socket memory pressure

During a separate manual check, 16 bidirectional TCP streams with
unrestricted sender buffers repeatedly lost their H3 connection on macOS.
The failure affected both ends running 1.7.0 as well as mixed development
pairs. One-way controls and shorter writes completed. Both network workers
sampled in `sendmsg_x` while progress stopped. At one observation 10,693
of 10,923 large network clusters were in use. The host's cumulative
count of denied allocations rose. An endpoint can block in the OS even
while process memory, thermal state and paging look normal.

Stop on pressure, retain the error, and check that resources return.
The original generator comparison stopped after the eighth affected
H3 or automatic combination. Additional diagnostic runs included a
manual stop. Neither a different server socket nor single-packet server
sends solved the problem. These observations cannot locate each denied
allocation or establish what went wrong on earlier CI hosts.

Reuse the native pressure helper on macOS. Multiple busy test writers
share 1 MiB per direction in requested local TCP send buffers. This leaves
the actual proxies, transfer sizes, concurrency, deadlines and integrity
checks alone. It can change the offered pace. Compare the new results
only to other runs with that same setup. Across four blocks of both H2
profiles, H3 and automatic, with each old/new client and server pairing,
all 192 bounded scenarios at 1, 4 and 16 flows verified the irregular
payloads in both directions. Sampled system network clusters peaked
at 29.01 MiB with no new denial during these checks and their two controls.

Native package tests log system-wide cluster use and denied allocations
before and after the comparison, including when the test command fails.
A change in the cumulative denied count warrants investigation. Two
snapshots cannot establish peak use. Unknown counters stay unknown.
Preserve the original test status regardless of these observations.
Local paired comparisons also record `network_denied` on macOS. A change
triggers a warning. A constant counter above zero can predate the test.

### Calibrating against the two published programs

The first calibration used the macOS executables extracted from the pinned
1.6.1 and 1.6.2 archives. Four blocks swapped the starting version between
blocks, with a shared randomized route order inside each block. Each block
gave two adjacent version pairs and a repeat of each program. Count a trial
once, using its three-transfer median for the 256 MiB and file cases. Long
streams ran once per trial. All trials stayed in the comparison.

| Workload | 1.6.1 | 1.6.2 | Median paired change | Median same-program gap |
|---|---:|---:|---:|---:|
| H2 4 GiB download | 19.51 | 19.67 | +1.2% | 1.8% |
| H2 rustls 4 GiB download | 20.37 | 19.44 | −4.2% | 2.2% |
| H2 256 MiB file including sync | 20.25 | 19.94 | −0.8% | 6.5% |
| H3 256 MiB download | 14.33 | 14.46 | +0.7% | 1.5% |
| H3 256 MiB upload | 15.45 | 15.62 | +1.5% | 0.5% |
| H3 4 GiB download | 14.26 | 14.41 | +0.3% | 3.2% |
| H3 256 MiB file including sync | 15.19 | 14.99 | −3.5% | 3.6% |

Rates are application Gbit/s. The two version columns are trial medians.
Pair changes are calculated before combining trials, so dividing the
columns gives a different number. The 256 MiB H3 decline in the
[earlier run](TRANSPORT_1_6.md#stable-162) did not repeat. The
rustls long download was lower in seven of eight pairs despite unchanged
H2 logic. Thermal and memory pressure stayed normal at the sampled
boundaries. Other activity varied during the trials. Neither the earlier
decline nor this improvement establishes the effect of the upload setting.

For pressure comparisons, record how many of the 32 short TCP requests
both started and finished under load. Timed UDP uses the scheduled start
of each ten-packet burst, actual send completion, target receipt, echo
submission and application receipt. Report upload and return delay,
consecutive missing sequence numbers and the largest gap between observed
replies. Percentiles of each stage are separate distributions. A missing
reply is counted separately from a late reply. In an identical-program
1.6.2 comparison all 1,000 sender-pause replies arrived within 100 ms
of actual send, but 60 were over 100 ms from their intended send time.

## Reusing build dependencies between releases

The [macOS qualification job](https://github.com/ilhaformosa/maverick/actions/runs/50288013533/job/155110874792)
restored about 5,244 MiB of dependencies and saved another archive of
almost the same size. The packaging guide and Maverick version had
changed since 1.6.0. The two external dependency inventories were
unchanged. A later cache listing contained only the new macOS entry.
It did not explain why the other entries disappeared.

The [Linux job with a cache hit](https://github.com/ilhaformosa/maverick/actions/runs/50288013533/job/155110874925)
took 1,250 seconds including 213 seconds for the H3 step. The
[next PR with a miss](https://github.com/ilhaformosa/maverick/actions/runs/50300885552/job/155154433207)
took 2,355 seconds including 935 seconds for that step. The latter
also tested an additional published baseline. Runner speed varies.

Run `./scripts/inspect-project-cache.sh key` to inspect the dependency
part of the native cache key. It uses tracked Cargo manifests and locks
plus the build script through compilation. The workspace release number,
local Maverick package versions in the locks and the packaging steps
after the build no longer create a new dependency archive. Keep the
platform, compiler and tool checks and locked builds. Remove workspace
outputs before saving. Only successful main jobs save the cache.
A missing cache still requires a full build. A cache hit grants no
release approval.

Replaying the tracked inputs for 1.5.0, 1.6.0 and 1.6.1 produced one
dependency key instead of three. The 1.4.0 input remained distinct.
The [fixture](../scripts/test-inspect-project-cache.sh) checks that a
release-only edit preserves the key and that an external package
version, a feature change or different compiler flags change it.
Review the key if Cargo changes its lockfile format or if compilation
moves past the output directory selection in `scripts/build-pilot.sh`.

The [first main run using the new key](https://github.com/ilhaformosa/maverick/actions/runs/50318630574)
restored the previous caches on both platforms and saved new ones
after verification. The Linux save took 30 seconds for about 2,059 MiB
and the macOS save took 157 seconds for about 5,244 MiB. These are the
costs of writing the new entries. Restoring, building the workspace
and running the checks still take time even on an exact hit.

## Published 1.10.0 packages

The [1.10.0 record](ACCEPTANCE_1_10.md) covers the delivered CLI,
local desktop upgrade, recovery, SDK, sustained load, timing variation
and verification of all six public files. The [main run](https://github.com/ilhaformosa/maverick/actions/runs/50884063266)
used 21 historical versions before [publication](https://github.com/ilhaformosa/maverick/actions/runs/50888311061).
The [manifest](releases/v1.10.0.manifest) adds the 22nd baseline.

## Published 1.9.0 packages

The [first main run](https://github.com/ilhaformosa/maverick/actions/runs/50733242620)
for [`ddaa7fa`](https://github.com/ilhaformosa/maverick/commit/ddaa7fa3744f5e2fcc936f3fb3e29f5b64195e15)
qualified native Apple Silicon macOS and x86-64 Linux archives. The
executables on each target matched the ones reviewed in
[the pull request](https://github.com/ilhaformosa/maverick/pull/204).
Each platform passed 600 interoperability, upgrade and recovery cases
against 20 published releases, plus twelve independent Rust client
cases across two server versions. The Mac job passed nine native app
tests with the packaged CLI. The reference app is built separately.

The [tag run](https://github.com/ilhaformosa/maverick/actions/runs/50737169578)
refreshed the [RustSec database](https://github.com/RustSec/advisory-db/commit/6fe4086e32f60eab01f048dee05c271c9b681994),
audited five lockfiles and ran 61 negative inventory checks before
publication. Each of the six [downloads](https://github.com/ilhaformosa/maverick/releases/tag/v1.9.0)
matched the corresponding main artifact byte for byte. GitHub release
verification and individual asset checks agreed on the annotated tag
and six digests. The [unsigned record](releases/v1.9.0.manifest) also
identifies the underlying commit. Release membership does not establish
how a binary was built. The two locked runtime inventories kept the
external components and dependency edges from 1.8.0.

The local combined check ran for 2,536 seconds including preparation
on the 1.9.0 development build, before a final change to four packaging
and test scripts. The Rust product sources were identical to the tagged
sources. It exercised H3, automatic selection, H2, recovery and idle
connections. All 540,000 mixed-load UDP requests reached the loopback targets
and returned replies.

On the two main runners, the candidate returned
184,000 of 184,000 replies per platform in the default-worker pressure
trials. In the unpaused shared trials, all 48,000 per platform returned
within 100 ms of sending. With deliberate reader pauses, 868 replies
on macOS and 42 on Linux exceeded 100 ms. The observed application
queues recorded no drops. Each 16-target trial used one H3 connection
with 111 reuses. These counts do not guarantee UDP delivery.

### Checking an H2 throughput outlier

The 64 MiB profile compared 1.8.0 with 1.9.0 in balanced order. Each
program ran four times with three downloads per run. On the Mac main
runner the median of run medians fell from 8.56 to 6.65 Gbit/s. On the
Mac pull request runner it moved from 7.72 to 7.60 with the same
executables. The Linux comparisons differed by less than 2% for downloads.

A local replay using the 64 MiB package procedure and the exact Mac
executables measured 19.98 and 20.23 Gbit/s. The client and server
together used 0.832 and 0.817 CPU seconds per GiB across this profile.
A separate local H2 comparison used four alternating blocks of four
runs and a release-mode traffic generator. For 256 MiB downloads, the
paired change was +0.57% (95% interval -3.45% to +4.75%). At the
same size uploads changed by -0.70%. Combined CPU per GiB across all
sizes changed by +0.36%. A two-block comparison of 1.9.0 against itself
showed +1.94% on downloads. Host reference times varied and rates drifted
between blocks even with normal thermal and memory readings. The
observations do not establish a general speed change or explain the
slow runner. Keep the [remaining costs](TRANSPORT_COSTS.md) open.

## Published 1.8.0 packages

The [first Linux run](https://github.com/ilhaformosa/maverick/actions/runs/50550034893/job/155976924956)
stopped in the install matrix. See the [control for the automatic
H2 endpoint](#reserving-the-package-endpoint). After the fixture change,
[PR #197](https://github.com/ilhaformosa/maverick/pull/197) and the
[merged commit](https://github.com/ilhaformosa/maverick/actions/runs/50554779227)
each passed all 570 compatibility, upgrade and recovery cases on each
native platform. The corrected PR and main workflows each succeeded
on the first run. The trees matched. Both revisions had successful
Rust and Actions analyses and zero open code-scanning alerts. The
correction, local checks against all 19 verified historical peers and
the new PR and main review took 3,254 seconds.

After [publication](https://github.com/ilhaformosa/maverick/releases/tag/v1.8.0),
the six files matched the reviewed main artifacts and the
[manifest](releases/v1.8.0.manifest). Both archives and their dependency
inventories passed the full offline check. The packaged macOS guide
covered digest verification, H2 and H3, credential creation, dry run
and recovery in a temporary directory.

The two changed macOS package comparisons passed all 60 cases. The
older peer was 1.7.0 in one comparison. The other used the published
1.8.0 file in both roles. This exercised both H3 upgrade directions,
the starter, credential rollover and all four H2 stalled-reader checks.
The 1.8.0 self-comparison delivered 183,000 and 184,000 UDP replies
in the two roles. The latter also ran the sender pause test. System
network allocation denials did not increase.

### H3 on the native runners

The candidate shared one H3 connection across 16 targets and reused
it 111 times in every shared trial. The first three trials accounted
for 48,000 datagrams without a requested interruption. Each job
received all of them. Eight further trials per job deliberately
paused the server for 10, 20, 40 or 60 ms. The table counts replies more
than 100 ms after actual send across all 11 trials.

| Candidate job | Replies during pause tests | Late replies across all shared trials | Fewest of 32 short requests inside a load window |
|---|---:|---:|---:|
| [Linux PR](https://github.com/ilhaformosa/maverick/actions/runs/50552811983/job/155985538669) | 128,000 / 128,000 | 0 | 32 |
| [macOS PR](https://github.com/ilhaformosa/maverick/actions/runs/50552811983/job/155985538745) | 127,893 / 128,000 | 2,161 | 30 |
| [Linux main](https://github.com/ilhaformosa/maverick/actions/runs/50554779227/job/155991680851) | 128,000 / 128,000 | 0 | 32 |
| [macOS main](https://github.com/ilhaformosa/maverick/actions/runs/50554779227/job/155991680912) | 128,000 / 128,000 | 601 | 23 |

The corrected macOS PR lost 107 of 16,000 uploads in one 60 ms
interruption. The client queue accounted for the missing data. The
target and application both received 15,893. In the earlier macOS job
on the revision with the Linux failure, a 60 ms pause lost 16 replies
after the target received all 16,000. The QUIC counters indicated
outgoing loss in that case. Keep the two outcomes separate. On macOS
the hosted probes reported buffer use but no readable denial count.
The main builds each delivered all 184,000 replies across the shared,
independent-client and sender pause tests with default workers. This
does not guarantee timely or lossless native UDP under load.

### Comparison of the actual executables

Hosted macOS H2 download medians at 64 MiB fell from 10.53 to 8.28
Gbit/s on the corrected PR and from 8.25 to 7.29 on main. The Linux
main comparison went from 10.08 to 10.37 Gbit/s. This warranted a
separate control on a single machine with the qualified macOS executable
and the published 1.7.0 package. Both had the same report settings.
See [the measurements](TRANSPORT_1_8.md#installed-macos-executables).

## macOS H3 server in 1.7.0

On macOS, both configured H3 and dual IPv4 servers can use the
[same-port batch sender](NATIVE_UDP_AND_SELECTION.md#macos-ipv4-server-sockets).
The application prepares at most one extra UDP socket. No network
configuration change is needed. Check ordinary single-client load,
four independent clients and the 16-target shared connection separately.
Check server queue drops and application receipts separately too.

The normal H3 checks include the following regressions on macOS.

- `batch::peer::tests::same_port_remains_exclusive_and_routes_both_peers`
  verifies both reuse flags after preparation. It checks conflicting binds,
  alternates destinations, verifies source addresses and payloads through
  both receive paths, retires the extra sender and rebinds after shutdown.
- `bulk::exiting_peer_during_download_keeps_shared_listener_live`
  reaps a second client after it receives 512 KiB of a continuous download.
  The original client must still make a new bidirectional transfer and
  reach server metrics. This reproduced a listener failure in the first
  development implementation.
- `selection::dual_server_both_carriers_share_user_limit_and_release_listeners`
  exercises the linked server library. Rebuild the test executable when
  that library changes. Selecting an installed CLI alone cannot update it.

For the actual interruption windows and the two timing references, see
[the installed comparison](#transport-efficiency-in-160). In the local
release-configuration comparison the application received 158,764 of
160,000 replies with 1.6.2 and all 160,000 with the 1.7.0 candidate.
These runs leave at least 45 ms between server pauses. Shorter recovery
intervals in the [overload study](TRANSPORT_1_7.md#udp-and-overload)
can still cause loss. Preserve both sets of observations.

The full local checks and [combined acceptance](#combined-local-acceptance)
took 2,928 seconds together. The client and server returned to the
initial descriptor counts after idle on all three routes. Application
receipts matched all 540,000 mixed UDP requests. The 720-second H3,
600-second automatic and 360-second H2 runs used 10.30, 9.71 and 5.51
CPU ms per delivered MiB. Costs rose within each run. The timing of the
independent senders changed too.

The separate [comparison with the 1.6.2 executable](TRANSPORT_1_7.md#workload-comparisons)
took 3,401 seconds total. Across four synchronized blocks H3 saved
12.27% CPU per MiB and H2 changed by −0.01%. With independent timers
neither difference exceeded repeat variation. Do not project savings
onto all long-running sessions. H3 short-request p95 rose in 16 of
24 pairs under the fixed-volume single-client load. Keep the timed
and fixed-volume measurements separate.

### First 1.7.0 native comparison

The [macOS job](https://github.com/ilhaformosa/maverick/actions/runs/50426510605/job/155589377078)
failed in the unpaused 16-target window for both executables. The
first failing source sent all 1,000 requests on time and its target
got none. Waiting for client exit took a further 28 to 60 seconds.
The cause on that host is unknown. The [memory comparison](TRANSPORT_1_7.md#generator-memory)
found that system-wide network buffer use increased substantially
when the test expanded from four to sixteen writers per direction.

The macOS generator now divides the same 1 MiB send-buffer budget per
direction across the test writers. With 16 pairs each writer requests
64 KiB. Keep the original deadlines, traffic and receipt checks. This
does not set a transfer rate or change a proxy socket. On failure, look
for the server's H3 counters before cleanup. The revised local comparison
received 174,982 of 176,000 shared replies with 1.6.2 and all 176,000
with the candidate. Intentionally stalling the generator for 2.72 seconds
still failed the timing check.

The [Linux job](https://github.com/ilhaformosa/maverick/actions/runs/50426510605/job/155589377066)
passed the historical cases. In the shared test with server interruptions,
1,334 of 128,000 replies were missing with the first candidate. Review
both the per-socket counters and the server's packet queue. See the
[scheduler comparison](TRANSPORT_1_7.md#linux-progress)
and [current feedback policy](NATIVE_UDP_AND_SELECTION.md).

### Timing the server interruptions

The [next macOS comparison](https://github.com/ilhaformosa/maverick/actions/runs/50432289975/job/155608562810)
received all 48,000 unpaused shared replies per program. One candidate
window still had 4,616 replies more than 100 ms after sending. The
60 ms interruption test failed the check for eight pauses and recovery
within 1.4 seconds. Starting a utility for every stop and resume can
use up the measured window. A 30 ms delay on each of those commands
reproduced the failure locally.

Unix tests now signal only their own child through the existing locked
`rustix` library. Keep the original time budget and the 45 ms minimum
recovery after each pause. Review `server_stop_lag_us` for delays before
each stop and `server_pauses_us` for the measured signal intervals.
Neither measures how soon the OS schedules the server after resuming.
See the [controlled comparison](TRANSPORT_1_7.md#pause-timing).

### Shared client queues

Both native jobs [passed on the third PR revision](https://github.com/ilhaformosa/maverick/actions/runs/50434652198).
The counts still showed a problem. In one unpaused macOS window
the full client ingress queue rejected 306 of 16,000 requests.
The server queue recorded no drops. The test also recorded 10,570
replies over 100 ms after actual transmission.

Compare the number sent, received locally, queued, received at the
target and delivered to the application. Keep missing and late counts
separate. A loss before the local receive counter cannot be assigned
to a particular macOS socket. The [client scheduling comparison](TRANSPORT_1_7.md#shared-client-queues)
includes separate tests with less execution time for the fixture
processes. Those tests retain the UDP deadlines. They do not measure
the scheduling conditions of the original hosted job.

After the macOS client scheduling change, the full local checks and
manual load shared one 2,849 second budget including setup and cleanup.
All 540,000 mixed UDP replies, 4,359 TCP replies, three recovery cycles
and idle reconnect passed. Each endpoint's descriptor count returned to
its baseline. [Sustained CPU costs](TRANSPORT_1_7.md#sustained-load)
remained above target on all three paths.

### Published 1.7.0 packages

[PR #194](https://github.com/ilhaformosa/maverick/pull/194) and the
[merged main run](https://github.com/ilhaformosa/maverick/actions/runs/50446438107)
each passed 540 compatibility, upgrade and restore cases on each platform.
The reviewed trees matched. The two code analyses and open alerts were
checked on both revisions. The combined PR and main review took 2,696 seconds.

All four native jobs received 176,000 of 176,000 shared candidate replies
with no client or server queue drops. The Linux default and limited
worker tests recorded zero candidate socket drops. On macOS we cannot
attribute system-wide socket drops to one endpoint. Review counts and
delays separately. The main macOS package had 4,088 late shared replies
after actual transmission, including 4,066 in a single window. The
longest measured stop in that window was 86.35 ms for a requested 20 ms.
In a separate four-client window, 38 of 4,000 replies were late. See the
[full comparison](TRANSPORT_1_7.md#package-qualification).

Both hosted macOS jobs also recorded slower H2 downloads at 64 MiB.
We compared the actual main binaries for macOS with the published
1.6.2 programs locally. Four blocks balanced both orders. For 64 MiB
the download change in H2 was smaller than the same-program variation.
For 4 GiB all eight paired H2 and H3 downloads were faster on this host.
Median H2 throughput rose from 19.71 to 20.44 Gbit/s and H3 from 14.64
to 17.29 Gbit/s. A 256 MiB file took H2 to about 58% of direct speed
with an explicit sync and readback verification. These results cannot
establish the cause of the hosted results.

The [tag run](https://github.com/ilhaformosa/maverick/actions/runs/50449358397)
rechecked four locks against RustSec `5d94d31` and reused the exact
qualified archives. The [release](https://github.com/ilhaformosa/maverick/releases/tag/v1.7.0)
is Stable and Latest. All six public files matched byte for byte.
Both offline package checks passed with full dependency verification.
The [unsigned manifest](releases/v1.7.0.manifest) was created after publication.

On Apple Silicon, the two published packages passed 30 paired cases
including upgrade and restore. A second comparison used 1.7.0 on
both sides and passed the same 30 cases. Both comparisons exercised
credential rollover and recovery. Comparing 1.6.2 with 1.7.0 in a shared
connection, the old program received 174,972 of 176,000 replies and
the new one received all 176,000. In the same-version comparison each
side received 176,000 replies. No shared reply in either local comparison
took longer than 100 ms. With 1.7.0 pinned, the next native jobs cover
19 baselines and 570 cases per platform.

## macOS H3 uploads in 1.6.2

The [macOS run after pinning 1.6.1](https://github.com/ilhaformosa/maverick/actions/runs/50307676444/job/155177691910)
lost upload requests 60 through 75 in the fixed four-client test. The
client submitted 1,000 requests and reported 16 lost. Server QUIC,
target and receiving application all counted 984. Neither endpoint
reported drops in the application handoff. All four other default
groups completed with every reply. The Linux run received 8,000 of
8,000. Earlier 1.6.0 loss also produced 984 replies, but all 1,000
had already reached the client's QUIC receiver in that case.

For the [local comparisons](TRANSPORT_1_6.md#udp-feedback),
use the same fixed and timed four-client transfers. Measure end-to-end
receipts, late replies, short TCP requests and QUIC losses separately.
Vary the scheduling of the test processes without changing the network.
For controlled interruptions, pause only the dedicated test server.
Record actual stops separately from the requested durations. Require
the timed senders to finish in the window. Never turn a missed window
into a delivery percentage.

In the fixed test, three other uploaders can continue filling a shared
server socket while the first sends native requests. During controlled
interruptions the test server's own receive queue approached capacity
even at 8 MiB. The host UDP buffer-full counter includes other processes.
In 40 low-priority trials it rose by 7,615 while clients reported
7,607 lost outer packets. Increasing the receive buffer from 2 to 8 MiB
raised median short-request p95 from 85.56 to 139.66 ms across 12 trials
per size. Neither socket nor application queue sizes changed for 1.6.2.

In a separate comparison, reducing the ordinary upload turn from
384 to 320 KiB and preserving the outstanding estimate at expiry
reduced lost outer packets from 2,433 to 40. When a full turn was still
outstanding, the next large write triggered the existing short turn.
All 25,000 application replies arrived in those 13 trials.
This was an instrumented build. The 384 KiB variant also delivered all
25,000 there, then missed 26 in unpaused timed tests with the
instrumentation removed. Under heavy background load the public
1.6.1 control exceeded 40 seconds in a separate speed comparison.
That series ended after ten completed runs and one timeout. The planned
follow-up did not start. The results below use the 1.6.2 product build.
The complete post-pin check, diagnostics and cleanup took 55m45s.

### Acceptance of the 320 KiB client

The product, rustls, H3 and isolated candidate checks passed.
The [driver tests](../crates/maverick-quiche/src/driver.rs) cover late
acknowledgments, missing feedback, short writes, unknown paths and
return to the ordinary turn. The combined run took 2537 seconds.
All 540,000 ordinary UDP replies and 4,359 TCP replies arrived.
The interruption checks recovered in 167 / 110 / 111 ms. Combined CPU was
5.176, 7.007 and 6.666 ms/MiB for H2, H3 and automatic.

In the four-client comparison, we alternated the published 1.6.1
program and the uninstrumented 1.6.2 release build. We kept the test
processes at normal priority and compared uninterrupted transfers
with requested stops of 14, 28 and 42 ms.
Out of 60,000 requests per version, the application received
59,990 with 1.6.1 and 60,000 with 1.6.2. See the
[paired results](TRANSPORT_1_6.md#upload-acceptance) for late
replies, throughput and latency.

The missing requests in 1.6.1 were numbers 430 through 439 in one
fixed-volume trial with 42 ms interruptions. Across all 24 pairs,
the host UDP buffer-full counter rose by 2,982 during the controls
and 143 during candidate runs. Both unpaused short-request medians
were slightly higher in 1.6.2.

Paced H3 produced 100 fewer 64 KiB writes than the nominal schedule.
Automatic mode produced 39 fewer writes. Both sides verified every
byte sent. CPU figures use actual transferred bytes. H2 scheduling
was unchanged. These independent runs cannot establish a reduction
relative to 1.6.1.

### Published 1.6.2 packages

The [first main run](https://github.com/ilhaformosa/maverick/actions/runs/50332409109)
passed 510 compatibility and recovery cases per platform. The
[release workflow](https://github.com/ilhaformosa/maverick/actions/runs/50345917149)
verified the annotated tag, the reviewed main revision and four locks
against RustSec `d1dd20e`. Both inventories retained the components
and dependency edges from 1.6.1. All six files downloaded from the
[release](https://github.com/ilhaformosa/maverick/releases/tag/v1.6.2)
matched the qualified builds byte for byte. The GitHub digests and
release notes matched. The one-commit approval was retired.

The product and release checks include actual transfer volume, resource
release, two orders of the single-file comparison and all four endpoint
combinations. Short results varied with other activity on the host.
Across the two matrices, median H3 upload at 256 MiB fell from 15.35
to 14.15 Gbit/s. At 1 GiB it rose from 14.72 to 14.88. The H2 browser
profile reached 18.27 Gbit/s on a 4 GiB download, 32.9% of direct.
For timings, resource costs, measured regressions and controlled receiver
interruptions, see the [release measurements](TRANSPORT_1_6.md#stable-162).
Both the PR and the merged main jobs for 1.6.2 hit the dependency cache
keys created before the version change. Neither platform saved another
archive on the release commit.

Both platforms passed full offline download verification. On Apple
Silicon, the published 1.6.1 and 1.6.2 pair passed 30 mixed-version
and restore cases. A second pair using 1.6.2 in both positions passed
another 30, including fresh traffic after rollback. Bidirectional
H3 and credential rollover passed. The same-version pressure drill
delivered 7,000 and 8,000 replies, including 1,000 after a sender
gap of 165.99 ms. The timed and catch-up groups reported no replies
over 100 ms. This drill uses the published files for a local subset
of the new 18-release, 540-case matrix. See the [unsigned manifest](releases/v1.6.2.manifest)
and [offline verifier](DEPLOYMENT.md#check-downloaded-files-before-extraction).

## Native UDP reply delivery in 1.6.1

The [1.6.0 restore drill](#160-download-and-restore-drill) showed
16 missing replies. The client QUIC connection received them, but
`h3_datagrams.inbound_datagram_drops` increased by 16. The client
ingress queue and the server application handoff had no drops.
The [comparison and memory tradeoffs](TRANSPORT_1_6.md#udp-replies)
cover this distinct return path.

Run the SDK's `native_udp_slow_reader_keeps_replies_on_its_own_stream`
in the experimental H3 connector suite. Confirm that two different UDP
targets use one connection. Read from one as each pair of replies is
sent. Drain the other after 160 replies, check origin, uniqueness and
completeness, then swap the two roles. The control at the 1.6.0 tag
read only 64 deferred packets before timing out. With the fix each side
finished all 160 both as the active and as the delayed reader. The
separate channel test fills 192 slots, checks refusal and drains them.
Both tests run in the existing product check.

A diagnostic build delayed only application reads after the 401st reply.
Use eight one-client trials per configuration with scheduled sender pauses,
including three trials with no receiver delay and five with an added
0.5 to 3 ms read delay. Keep a fixed 1.4 seconds of bidirectional TCP
pressure. The sender used the same absolute deadlines after its pause.
Check the application counts separately from QUIC and target totals.

| Client reply slots | QUIC received | Dropped at client application handoff | Application received |
|---|---:|---:|---:|
| 64 | 8,000 | 435 | 7,565 |
| 64 with an earlier yield on upload | 8,000 | 408 | 7,592 |
| 96 | 8,000 | 287 | 7,713 |
| 128 | 8,000 | 135 | 7,865 |
| 192 | 8,000 | 0 | 8,000 |

Without forced reader delays, alternate the 1.6.0 package and the
corrected release-mode build. Use eight single-client and four
four-client trials per version. The two applications received 23,999
and 24,000 replies out of 24,000. Median combined peak RSS in the
single-client trials was 27.19 and 27.95 MiB. The largest samples
were 40.92 and 43.19 MiB. Sampled memory cannot bound every possible
queue occupancy. Native datagrams can still be lost.

### Interpreting failed shared-runner comparisons

The [1.6.0 download pin PR](https://github.com/ilhaformosa/maverick/actions/runs/50235786732)
completed 480 historical cases on each platform. The Linux candidate
received 8,000 of 8,000 default pressure replies. In the macOS candidate
position, 7,998 of 8,000 arrived. During the four-client fixed transfer
the client sent 1,000 datagrams and reported two lost in QUIC. The
server received 998 and the application received all 998 replies.
This is distinct from the 16 drops at the client handoff after the
sender pause. Both comparisons used 1.6.0, with no transport change
between the pin PR and the subsequent main run.

The [pin's main check](https://github.com/ilhaformosa/maverick/actions/runs/50238716955)
failed. On Linux, both protected origin rotation tests timed out in the
rustls suite. They had finished within 1.34 seconds in the corresponding
PR job. The timeouts did not identify which step was waiting. On macOS
the first 15 baseline matrices completed. The four-client timed 1.6.0
control then stopped with no UDP reply time recorded for at least one
client. The previous result and this error are about 57.6 seconds apart
in the job log. That includes work outside the 1.4-second load and
one-second reply allowance. The actual send times and target count
were unavailable. Neither failure establishes a cause. There was no
successful retry of this revision within the one-hour budget.

Keep the ten-second rotation deadline. A timeout now names the phase.
For timed UDP, require all sends in the window and at least one reply
on every client before computing any percentiles. The failure includes
the source group, first send, largest send gap, elapsed time and counts
at both endpoints. In the loopback diagnostic, an unresponsive sink
and a window already three seconds old both produced the same empty
sample error before the change. Both still fail. The revised diagnostic
distinguishes 1,000 on-time sends from zero. This reproduces the
ambiguity, without attributing the runner failure to either scenario.

The [installed comparison](../scripts/test-stable-patch-interop.sh)
adds its existing default-worker results to the Actions summary. Inspect
the fixed volume, fixed time and paused sender rows separately. The
target count distinguishes missing uploads from missing replies. Client
handoff drops cover only one part of the return path. Unknown counters
stay unavailable. Pressure results are observations alongside the
required corruption, isolation, admission and ordinary delivery tests.

### 1.6.1 combined local acceptance

This first pass covered the client fix before the later server change.

The product, rustls, H3 and standalone quiche checks passed, including
both regression tests, the product smoke check and the local harness.
The same clock covered setup, all four checks, the full load, focused
diagnostic checks and cleanup in 50 minutes 25 seconds. The
manual load command took 2,532 seconds including its build.

| Mode | MiB plus short requests | CPU ms/MiB, client + server | Peak / idle RSS, MiB | First / middle / last CPU seconds |
|---|---:|---:|---:|---:|
| H3 | 14,400 + 2,880 | 4.36 + 5.30 | 43.95 / 43.75 | 26.38 / 30.30 / 28.62 |
| Automatic | 12,000 + 2,400 | 4.78 + 5.93 | 43.03 / 42.78 | 26.27 / 32.95 / 36.79 |
| H2 | 7,200 + 1,440 | 2.95 + 2.91 | 39.48 / 39.31 | 15.75 / 17.50 / 19.04 |

Each 150-second sample included 600 short requests and about 3,000 MiB.
The middle H2 sample overlaps the others. CPU increased from the first
to last sample by 8.5%, 40% and 20.9% respectively. The 30-second
samples showed more spread-out writes when CPU use was high. This
observation cannot attribute the extra time to a single cause. H2
averaged below the 6.00 target. H3 and automatic remained above 8.00
and 8.50. All 2,430 automatic admissions used H3 including cancellation
and recovery scenarios. Flows drained and idle connections were released.

Each mixed workload ran for 180 seconds. The targets and applications
received all 540,000 datagrams in total, with 4,359 concurrent TCP
replies and no measured ingress, session or server dispatch drops.
H3 and automatic used native UDP and H2 used reliable UDP. Three
one-second interruptions recovered in 119, 210 and 112 ms after the
path was restored. Congestion, changes in path capacity, restart, remote
idle expiry, cleanup and reconnect after 120 seconds idle all passed.

For a paired comparison, use the same release-mode test executable
and switch `MAVERICK_CANDIDATE_CLI` between the verified programs.
Run `soak::paced_h2_reference` and `soak::paced_h3_reference` with
16 duplex flows, one sample per mode per program in each order. The
default is 30 seconds of traffic. Set `MAVERICK_SOAK_SECONDS=180`
for three-minute samples. The timeout reserves 45 seconds per sample
for setup, recovery and cleanup. Include elapsed build time, shorter
comparisons and release checks when applying the one-hour budget.

### Timing the four-client comparison

The [first macOS attempt](https://github.com/ilhaformosa/maverick/actions/runs/50245739653/job/154968882650)
stopped on client four in the timed **1.6.0 control**. The target
validated 48.5 MiB before a partial TCP block. The full pressure
case lasted 59.891 seconds, including setup. Exclude it from delivery
percentages. Both Linux origin rotation cases and the macOS equivalents
passed on this revision.

On local loopback, use four clients and alternate 1.6.0 with the
corrected release-mode build. All four normal scheduling trials per
version delivered 16,000 replies. The four lower-priority trials per
version delivered 13,447 and 15,971. The original client did not
observe 2,036 uploads at its local input. QUIC reported 141 and 29
lost uploads respectively. The client application handoff dropped 376
and zero replies. Scheduling varied. Only the return handoff changed.

Separately suspend the test traffic generator about 450 ms after launch,
leaving its proxies running. With a 220 ms pause, both delivered all 4,000
replies. Both missed the required window with a 2.7-second pause. A
12-second pause exceeded the fixture's ten-second idle limit and
interrupted TCP in both versions. These are intentional negative
controls. They cannot establish what interrupted the GitHub job.

The [targeted PR retry](https://github.com/ilhaformosa/maverick/actions/runs/50245739653/job/154977566166)
completed all 480 compatibility cases and all 8,000 candidate replies,
as did the first Linux job. The [merged macOS run](https://github.com/ilhaformosa/maverick/actions/runs/50252293377/job/154990414543)
again stopped in that same 1.6.0 control. Client three reported a
broken pipe in a case lasting 66.045 seconds. The merged revision
`d47f4ee` did not qualify for publication.

Run the timed pair with four clients before the other heavy traffic.
Keep the baseline first, consecutive execution of both programs, the
150-second comparison deadline, every group and all original data checks.
The job summary shows the longest observed interval in the test task
collecting the transfers. It samples every 100 ms. This can reveal a gap
while the test is waiting. It cannot locate a stall in a particular
proxy or establish a platform failure.

Compare the previous and revised test binaries in alternating order,
using the same 1.6.0 package and local 1.6.1 release-mode executable.
Run the old order, the revised order twice and the old order again.
Both orders delivered 30,000 of 30,000 replies. Mean duration was
21.25 and 21.20 seconds. Median timed four-client TCP throughput was
14.36 and 14.20 Gbit/s. The longest collection interval rounded to
100 ms in each ordinary four-client sample. Pausing the revised test
executable for 2.7 or 12 seconds produced gaps of 2,799 and 12,077 ms.
One client sent only 290 requests in the window in the former test.
The latter stopped with a broken pipe. Both failed as expected.

### Timing the endpoints and cleanup

The [PR with the revised order](https://github.com/ilhaformosa/maverick/actions/runs/50255576547)
delivered all 8,000 default pressure replies and passed 480 historical
cases per platform. The [macOS main check](https://github.com/ilhaformosa/maverick/actions/runs/50258604695/job/155011547181)
again failed on the published 1.6.0 control, this time in the first
heavy comparison. The target on client two verified 108,396,544 bytes
before the connection reset inside the next block. The task collecting
results observed a maximum gap of 108 ms. It reported the failure
11.167 seconds after the load began. The whole call took 66.189
seconds. The 55-second difference also spans setup and cleanup. That
run cannot locate it more precisely. Neither earlier heavy traffic nor
a long pause of the collecting task explains this failure.

Revision `0ef7b52` did not qualify for publication. Linux passed 480
cases and all 8,000 default replies. A separate H3 control with just one
worker per endpoint recorded two server socket drops after the first
64 MiB upload. The dispatch queue reported none. TCP byte checks passed.

The two TCP endpoints of each timed connection now run independently,
using the same start, payload checks and deadline. Use the later
completion time for throughput. On failure, inspect the read or write
position, wait time and the elapsed time before child cleanup. Each
child reports whether it had exited and the time to finish cleanup.
The comparison still runs the paired candidate after a failed control
within its original 150 seconds. Either failure rejects the pair.

With the same programs, the previous and revised test arrangements
each delivered 30,000 of 30,000 default pressure replies. They took
21.24 and 21.28 seconds on average. Median timed four-client throughput
was 13.71 and 13.51 Gbit/s. Separate deliberate control pauses of 2.7
and 12 seconds produced gaps of 2,799 and 12,095 ms. The first missed
the send window and the second failed writing TCP. Cleanup took under
two milliseconds per child in these local cases. Each paired candidate
delivered 4,000 replies. Both complete comparisons failed as required.

### Reserving the package endpoint

The [first macOS run](https://github.com/ilhaformosa/maverick/actions/runs/50263118841/job/155026605525)
stopped at the 1.5.0 automatic native UDP route before the CLI announced
readiness. It did not reach the pressure comparison. The original fixture
selected a TCP port without reserving the matching UDP port. Using the
published 1.5.0 dual server locally, occupying that UDP port resulted in
exit status 1 before readiness. Releasing the socket let the same binary
and configuration start and stop on the same address. This demonstrates
a possible cause. The original job had no exit status or role details.

Reserve the needed sockets before preparing DNS and the rest of the
fixture. Release them immediately before the first launch. Only a UDP
address conflict during reservation permits another choice, with four
attempts in total. Every actual process must still start on its first
attempt and use the same endpoint through upgrades and restore. Both
builds passed the occupied-port test. The native installation drill
also passed all 30 cases with 1.5.0.

The [first 1.8.0 Linux package check](https://github.com/ilhaformosa/maverick/actions/runs/50550034893/job/155976924956)
failed after upgrading both programs from 1.2.7 on the automatic route
to an H2-only origin. SOCKS CONNECT returned status 1 before the TCP
transfer. Only the TCP endpoint was reserved. Automatic selection also
probes the UDP endpoint, even though this server must never speak H3.

In a local control, a silent UDP listener on the chosen port allowed
the client to select H2. An unrelated one-byte reply during the upgraded
phase reproduced the failure after about one second. Reserving the UDP
endpoint again with the other listener still present selected a free
pair of ports and restored success. The failed job did not capture
the peer's response, so the original cause remains unconfirmed.

Keep the H2-only fixture's UDP port bound and silent through all five
installations. The dual and H3 servers still acquire their own UDP
ports at launch. On failure the test now reports route, phase, SOCKS
status and observed automatic TCP choices. The selection policy and
timeouts are unchanged. An unexpected responder must never authorize
a downgrade.

### Server upload delivery

In the [Linux comparison](https://github.com/ilhaformosa/maverick/actions/runs/50263118841/job/155026605587)
the server counted all 1,000 QUIC datagrams after a 166 ms sender gap.
The upload handoff rejected one 1,100-byte datagram. The target and
application received 999 requests and replies. No dispatch, socket or
QUIC eviction counter increased for that group. Separately, the forced
one-worker profile had two server socket drops during upload.

Keep the client fix. Repeat eight one-client trials per server setting,
each with 1.4 seconds of bidirectional TCP and 1,000 numbered datagrams.
Three trials have a paused sender only. Five also delay the server
after it takes datagram 401 for 0.5 to 3 ms in a diagnostic build.
Alternate the settings. Each received all 8,000 at QUIC. The 64-slot
handoff dropped 505, or 448 when the driver yielded after four instead
of 16 extracted datagrams. The 96-, 128- and 192-slot handoffs dropped
355, 154 and zero. All drops occurred with a delayed reader. The median
of the UDP p95 samples rose from 2.53 to 3.74 ms with 192 slots. A lost
reply cannot contribute to the latency sample.

Both endpoints now use the same [channel](../crates/maverick-core/src/h3_channel.rs).
Check that 192 maximum-sized packets fit, a further send is refused,
the other request retains all its slots, and capacity returns after
draining. Each full application queue holds up to 225 KiB of payload
instead of 75 KiB. Outbound queues, QUIC queues and admission rules
remain unchanged. No delay or special scheduling flag is shipped.

### Combined check after both handoff changes

Run all four build checks and the full local load against the same
product source. The load took 2,531 seconds with its release build.
The server diagnostic trials, builds, product smoke, regression and
load tests, guide verification and cleanup took 53 minutes 11 seconds
on one clock. The slow-reader and queue boundary tests passed. The diagnostic controls
were absent from the product executable.

| Mode | Long data, MiB | Short requests | CPU ms/MiB | Peak / idle RSS, MiB |
|---|---:|---:|---:|---:|
| H3 | 14,400 | 2,884 | 10.052 | 43.23 / 43.05 |
| Automatic | 12,000 | 2,404 | 10.055 | 41.91 / 41.78 |
| H2 | 7,200 | 1,440 | 5.728 | 39.47 / 39.20 |

All 2,434 automatic admissions used H3. Every mode drained and released
its connections after idle. The three 180-second mixed tests delivered
540,000 UDP replies and 4,359 simultaneous TCP replies. No ingress,
session or server dispatch drops were reported. Three one-second
outages recovered in 118, 114 and 214 ms. The congestion,
path change, restart, suspension and 120-second idle tests passed.

### Four-client test senders

On [main after #187](https://github.com/ilhaformosa/maverick/actions/runs/50279504493/job/155082009678)
both timed macOS programs returned all 4,000 replies. In the fixed
four-client group, the 1.6.0 control passed. The candidate target for
client index 3 verified 38,928,384 of 67,108,864 upload bytes before
early EOF. The 10,411 ms to failure included 96 ms of setup. Cleanup of
a different client, index 2, took another 10,880 ms. The full trial
took 21,303 ms. There was no complete UDP sample from that group.
Revision `23f71c5` did not qualify. The [Linux job](https://github.com/ilhaformosa/maverick/actions/runs/50279504493/job/155082008977)
passed all 480 cases and returned all 8,000 default pressure replies.
With a manual one-worker override on both endpoints the server socket
drop count rose by two during the first single-stream upload. All
application bytes matched. The dispatch queue recorded no drops.

Use the same two programs in both positions when checking the fixture.
On macOS the four-client tests now set a 256 KiB TCP send buffer on
each of the eight local generators. Both directions write continuously.
Neither the proxy sockets nor the one-client speed tests change. Keep
the same 64 MiB per client per direction for fixed transfers and the
same 1.4-second window, UDP schedule, short requests, payload checks
and deadlines for timed transfers. For shutdown delays of at least a
second, inspect the separate signal, wait and log reader durations.

In [local comparisons](TRANSPORT_1_6.md#pressure-senders) the
median peak of sampled system network buffer use fell from 44.39 to
16.08 MiB for the timed tests. The measurement sums in-use 2, 4 and
16 KiB clusters across the machine. It cannot identify an individual
socket or establish the cause of the remote failure. Keep the old
measurements separate when comparing changes to the test senders.

The unmodified and revised complete comparisons each delivered
30,000 of 30,000 replies in alternating order. Pausing the test
process for 2.7 and 12 seconds still failed the affected comparison.
The shared transfer helper passed 252 uncapped and 84 paced transfers
across direct, plain relay, TLS relay, both H2 variants, H3 and automatic.

### Published 1.6.1 packages

The [final PR](https://github.com/ilhaformosa/maverick/actions/runs/50284683350)
and [first main run](https://github.com/ilhaformosa/maverick/actions/runs/50288013533)
each passed 480 compatibility and recovery cases per platform.
Both returned all 8,000 default pressure replies on each platform
with the candidate, including 1,000 after the sending pause. Review
Linux socket drops separately from dispatch and application counters.
These two runs had no recorded Linux drops in the default or worker
comparisons. The earlier single-worker observation still stands.

Use the verified Apple Silicon programs with the same release-mode
`h3_product` test driver. For the adjacent comparison, alternate the
order of the 1.6.0 and 1.6.1 programs across four complete
`bulk::installed::compare_packages` pairs. Each version must run twice
in the second position to exercise the extra sender pause. Of 30,000
requests per version, 1.6.0 returned 29,995 and 1.6.1 returned 30,000.
All five missing replies had reached client QUIC. The older client's
application handoff dropped them.

Use a separate Cargo target directory for modified diagnostic sources.
Check the compiled test list and the expected driver before using
measurements. A cached diagnostic executable in the
[earlier study](TRANSPORT_1_6.md#pressure-senders) required
rebuilding the original test driver. Keep such starts in the time
budget and out of valid sample counts.

Repeat the [packaged measurements](#published-160-packages) with
1.5.0 and 1.6.1, then compare adjacent versions. Keep the two
orders separate in the raw records. For both paced references set
`MAVERICK_SOAK_SECONDS` to 30 and use 180 for the longer comparison
against 1.5.0. Inspect actual writes, received bytes, short requests and
recovery. Compare process time from baseline to drain with samples
taken during transfer. Do not infer a constant cost per byte from the
first 30 seconds. The [measurements](TRANSPORT_1_6.md#stable-161)
include slower runs, memory and processor tradeoffs.

The [tag workflow](https://github.com/ilhaformosa/maverick/actions/runs/50299517493)
reused the qualified builds from `0e30171`. Both locked inventories
matched the 1.6.0 third-party components and edges. Four locks passed
the refreshed RustSec audit. All six public files matched the original
builds byte for byte and the repository approval was retired.
The [unsigned manifest](releases/v1.6.1.manifest) is stored separately.

Run the full offline verifier against both public archives. On Apple
Silicon the 1.6.0 / 1.6.1 and 1.6.1 / 1.6.1 pairs each passed 30
compatibility and recovery cases and bidirectional H3. Both positions
of the same-version comparison delivered all 7,000 shared replies.
The extra group delivered 1,000 of 1,000 after a 166.01 ms sending
gap, with no recorded handoff, queue or eviction loss. Credential
rollover passed. With identical programs the two 64 MiB H3 download
medians were 12.96 and 14.19 Gbps. Keep this variability in mind when
reviewing short comparisons. The updated native matrix covers 17
published baselines and 510 cases per platform.

## Transport efficiency in 1.6.0

See the [measurements and tradeoffs](TRANSPORT_1_6.md).
The control for local version comparisons is the verified 1.5.0 Apple
Silicon executable. The candidate used the release build settings. Keep
the two runs on the same host. Compare medians within each workload.
Both H2 endpoints limit a continuous read turn to approximately
256 KiB in 1.7.0, up from 192 KiB. This is a local scheduling threshold.
Peer settings are unchanged. Accepted TCP frames can be written together, up to
four without waiting for another frame. Compare short requests under
load as well as large transfers.

The [installed comparison](../crates/maverick-cli/tests/support/installed.rs)
uses the same two executables verified by the upgrade drill. It runs at
each native gate without an extra job. To repeat it with already verified
executables, set `MAVERICK_BASELINE_CLI` and `MAVERICK_CANDIDATE_CLI` to
their respective paths and run

```sh
cargo test --locked --release -p maverick-cli --no-default-features \
  --features experimental-h3 --test h3_product -- \
  bulk::installed::compare_packages --exact --ignored --test-threads=1 --nocapture
```

- `native_profile` measures three transfers per direction. For H2,
  `h2_requests` compares 32 short transactions before and during a separate
  bidirectional stream. Check `completed_in_window` before interpreting
  the loaded 95th percentile. These later transfers are outside the CPU sample.
- `native_pressure` preserves the earlier 512 MiB H3 workload.
  `native_window` adds 1.4 seconds of bidirectional traffic with 1,000
  numbered UDP requests per client. Check the number offered during
  saturation, requests seen at the target, actual replies and delay for
  each client. A reply over 100 ms is counted separately. An unanswered
  request may have failed in either direction. Do not add missing uploads
  to unanswered requests.
- `native_shared` uses 16 bidirectional transfers and 16 numbered UDP
  exchanges to distinct targets through one H3 client. Check for one
  outer connection and 113 reuses across warmup, load, short requests and
  the two recovery exchanges.
  Sum application replies over the 16 samples. The primary transport
  counters already cover all of them.
- To reproduce the receiver interruption separately, use the same command
  with `bulk::installed::compare_shared_uploads` in place of
  `bulk::installed::compare_packages`. It runs both programs in both
  orders without a pause, then with 10, 20, 40 and 60 ms requested pauses.
  Both native gates also run this comparison against the latest verified
  archive. It stops and resumes its own server process eight times per
  interrupted window. Each resume gets at least 45 ms before
  the next stop. Inspect `server_pauses_us` for measured signal intervals.
  Compare delivery, late replies from both clocks and the slowest TCP
  stream against the fastest one. A successful exit checks the workload
  and integrity. Inspect missing or late replies separately.
- Compare the H3 transport counters after the connection closes. Linux
  socket counters distinguish client SOCKS, client QUIC, server QUIC and
  target sockets while those sockets are open. Missing counters are unknown.
  Machine-wide macOS UDP counters can also include unrelated traffic.

Ordinary mixed load requires all replies and no local queue overflow.
Saturation reports a result even if some UDP replies are missing. The
[combined local acceptance](#combined-local-acceptance) includes recovery
and writes an aggregate review alongside the raw evidence. Keep the
[overall budget](../STATUS.md) for each complete validation, including preparation
and cleanup.

### Combined results before the first 1.6.0 merge

The full product, rustls, H3 and quiche candidate checks passed in
13 minutes 17 seconds including the initial ShellCheck finding and the
corrected run. A quoted jq program looked like a shell variable that
would never expand. The summary now reads the program from a quoted
here document. Replay against the earlier evidence reproduced its CPU
and delivery totals.

The release-mode load verified 35,232,153,600 bytes on the long streams
and 6,720 short requests. CPU includes setup, short requests, cancellation
and recovery from the baseline sample to the drained sample, divided by
verified long-flow MiB. Resident memory is the maximum simultaneous sum
across the two processes. The last column compares CPU seconds over the
first and last complete 150-second intervals of the load samples.
Each interval includes 600 new short requests.

| Mode | Seconds | CPU ms/MiB | Peak MiB | Idle MiB | CPU first and last |
|---|---:|---:|---:|---:|---:|
| H3 | 720 | 6.22 | 46.11 | 46.00 | 13.45 → 19.21 |
| Automatic | 600 | 5.37 | 47.97 | 47.83 | 13.48 → 17.74 |
| H2 | 360 | 3.81 | 39.98 | 39.78 | 10.77 → 11.85 |

Automatic used H3 for all 2,430 admissions. Every mode drained, released
the held target on client exit and could reconnect. Descriptor counts
held steady in the active samples after the first 30 seconds. The test
recorded write starts more than 1.5 ms apart as separate groups.
For H3 these grew from about 22 to 73 groups per second across the
two intervals, with similar byte counts. These records help interpret
changes in work per byte. They cannot isolate CPU frequency or background
load. The historical 1.5.0 long run used an earlier candidate. Use
interleaved package comparisons to judge relative changes.

The three 180-second mixed runs delivered 180,000 UDP replies each
and 4,359 TCP replies in total. Ingress and session queue overflows
and server packet queue drops were zero. All three recovery cycles
passed. After the simulated blackout the existing flow delivered the
expected bytes in 117, 124 and 215 ms respectively.
The idle application checks passed before and after 120 seconds.
Build, load, mixed traffic, recovery and cleanup took 42 minutes
28 seconds on a single clock. The one-hour limit applies to the
whole run. These checks exercised loopback only.

### Scheduling pressure on macOS

The [first merge](https://github.com/ilhaformosa/maverick/pull/179)
qualified both archives against 15 earlier releases. A macOS run
stopped with early EOF during the old release's four-client timed
comparison. Local optimized and development harnesses did not reproduce
it. The same macOS check passed on a targeted rerun. No check or traffic
requirement was removed. The initial run and retry together took 41
minutes 37 seconds. The failure remains in the record.

In the [subsequent main check](https://github.com/ilhaformosa/maverick/actions/runs/50173540838),
one macOS client missed 36 of its 1,000 replies. The primary client
received every reply. On Linux the same four-client comparison went
from 3,985 to 4,000 deliveries and 268 to zero server QUIC socket drops.
Always inspect all clients. The timed comparison now includes each
client's UDP and available QUIC totals in `samples[].client`. Missing
fields on an older release are unknown. The application counts and
full byte checks remain mandatory for ordinary traffic.

Lowering the scheduling priority of just the local test processes
exposed more loss. The original three-millisecond fallback allowed
large writes to resume before the busy peer had time to return feedback.
Four interleaved macOS tests delivered 15,940 UDP replies out of 16,000.
All 60 missing requests were counted as lost by the sending QUIC
stack. The server received 15,940 and returned all of them. Both six
and twelve milliseconds delivered all 16,000. Six had the better
single-stream result under lower priority and stayed within one percent
of the original throughput in a separate normal-priority comparison.

With QUIC payloads over 1,500 bytes, large writes on macOS can wait
up to six milliseconds for feedback when no native UDP session competes.
Other platforms keep three. Smaller packets and macOS connections
shared with native UDP use twelve. These limits apply only with a measured
minimum round trip of at most 250 microseconds. ACKs can reopen the
window before the deadline. See [the measurements](TRANSPORT_1_6.md)
for the separate upload, CPU and short-request tradeoffs.

### Client and receiver bursts

The macOS adjustment passed another complete variant, native comparison,
load, recovery and idle check. The ordinary mixed test delivered 540,000
of 540,000 replies. The lower-priority timed single-client test separately
missed 110 of 1,000. The SOCKS per-target queue rejected 64 and the
session queue rejected 46. All 890 submitted to QUIC came back.

In an isolated harness on macOS, retain the ordinary 1,000-message
schedule but pause just before index 400. Allow the sender to catch up
to its original absolute deadlines. Keep the 1.4-second bidirectional
window and verify that every request was sent within it. Use just the
test process and its children at lower scheduling priority. Delays of
155, 90, 155, 185 and 155 ms reproduced the same classes of drops.
In this stress case 4,676 of 5,000 arrived. Once both client queues
transferred all 5,000, the server's QUIC receive queue displaced 55.
This was visible only after comparing the protocol counters with
delivery at the target.

The driver now returns to request handling after an outer packet leaves
at least 16 HTTP datagrams queued. A routed batch retains its encrypted
suffix and returns the original queue allowance only once. A dense
handoff gives application tasks a turn while keeping all request
checks in the existing driver. The SOCKS relay waits before removing
another packet for an already full carrier. Its local queue still has
both limits and SDK callers keep their nonblocking send API.

Alternating delays of 175, 165, 185, 120 and 190 ms delivered 5,000 of
5,000 in the combined development trial. Omitting the client wait gave
4,736. Omitting the scheduling turn after a dense handoff gave 4,993.
The ordinary load and the extra burst tests use different traffic.
Neither demonstrates loss-free delivery for all senders.

Each new native package comparison retains the ordinary fixed-volume
and fixed-duration cases. The additional `native_catchup` record uses
one candidate client. Only the sender pauses for 155 ms at index 400.
Check `max_gap_us`, `sent_in_window`, the client handoff counters and
the final reply count. This adds a case to the existing native check
without a separate workflow or an additional build.

### Local qualification of the second queue revision

The release-mode build for #180 verified 35,232,153,600 long-flow
bytes and 6,728 short requests under the same load settings as the
first 1.6.0 comparison. CPU uses the baseline-to-drain interval. The
last column compares CPU seconds in the first and last complete
150-second windows, each with 600 new short requests.

| Mode | CPU ms/MiB | Peak MiB | Idle MiB | CPU first and last |
|---|---:|---:|---:|---:|
| H2 | 3.59 | 39.70 | 39.55 | 10.39 → 10.98 |
| H3 | 5.62 | 45.41 | 45.30 | 12.03 → 19.58 |
| Automatic | 4.92 | 48.27 | 48.08 | 14.26 → 14.24 |

All 2,430 automatic admissions used H3. For fixed H3 the active write
groups increased from 20.2 to 51.4 per second in those two windows.
The automatic path did not show the same rise. These samples do not
prove that long-lived requests cause the increase.

The unmodified executable delivered 14,000 replies in the ordinary
and lower-priority saturation comparisons. Ten extra single-client
cases delivered 10,000 replies including eight cases with a late sender.
No ingress, session or protocol eviction counter rose. The server recorded
75 waits for output capacity. See the [transport report](TRANSPORT_1_6.md)
for earlier failures and the slower H3 single-stream results under
scheduling pressure.

The combined mixed test delivered all 540,000 replies and counted
4,359 TCP replies. After the simulated outages the original stream
delivered the expected bytes in 113, 113 and 117 ms. Restart, idle
expiry, resource release and reconnection checks passed. The new
catch-up case recorded a 165.95 ms maximum send gap and 1,000 of 1,000
replies. The receive scheduling work used 55 minutes 5 seconds on
one clock, including development comparisons, builds, all variants,
the combined load, the added case and cleanup.

### Separating large TCP transfers from competing UDP in #181

The [second native review](https://github.com/ilhaformosa/maverick/actions/runs/50193114455)
showed the value of measuring every client. On macOS two clients each
reported eight datagrams lost between QUIC endpoints. The server received
3,984 of 4,000 and all 3,984 replies made it back. No internal queue
eviction accounted for the remaining losses. The Linux peer delivered
all 4,000 without observed dispatch or socket drops.

To investigate delayed processing, use a controlled loopback experiment.
Briefly suspend just the fixture's server process while the transfer
continues, ten times starting around 140 ms into each 1.4-second timed
case. Use 95 ms between pause starts. In separate normal and lower
priority runs use 0, 10, 16 and 20 ms as the requested suspension.
Actual scheduling can differ. This is a host scheduling experiment
with isolated processes. It does not measure real packet transit time.

The #181 driver reuses the existing 96 KiB allowance, 24 KiB
resume threshold and 12 ms maximum pause on macOS while native UDP
shares a connection with other requests. The larger macOS budget for
other traffic is 384 KiB, with a six-millisecond maximum pause. This
does not allocate a buffer of that size. Other platforms, path discovery
and the fast-feedback requirement are unchanged. The short setting also
continues to apply at or below 1,500 bytes on all platforms. The local
release configuration delivered 32,000 of 32,000 replies across all
eight scheduling cases compared with 31,918 before the change.

On the [next main run](https://github.com/ilhaformosa/maverick/actions/runs/50196623212/job/154807305181),
the macOS fixed-volume comparison stopped with a connection reset in
the 1.5.0 control using four clients. The failing operation could not
be identified. This build did not qualify for release. Fixed-volume
errors now distinguish TCP per client, short requests and UDP.

Separately, a local lower-priority timed run failed to issue every
request before the load ended. TCP and UDP previously shared a single
task per client. The updated fixture schedules the TCP transfer in its
own task, with the same start, deadline and byte checks. Missing the
deadline still fails the test and now reports the sender, count and
maximum gap. Exclude incomplete runs from delivery rates.

After the change, the fixed-volume and timed cases with normal scheduling
delivered 6,966 of 7,000 on 1.5.0 and 7,000 on the revision. With lower
priority the counts were 6,980 and 7,000. Both additional catch-up cases
delivered 1,000 replies. All 10,000 replies arrived in the separate
single-client comparison with eight delayed sends. The server waited
for capacity 58 times and recorded no internal evictions.

In a separate uncapped H3 comparison using the published 1.5.0 as A and
the revised program as B, run the transfer matrix in A B B A A B order.
Take the median of the nine 256 MiB results for each direction. Compute
CPU per GiB over each full uncapped matrix and take the median of the
three combined endpoint costs per version. Download, upload and duplex
rose from 13.27, 15.33 and 14.17 to 14.74, 15.74 and 15.52 Gbit/s.
CPU fell from 1.191 to 1.059 seconds/GiB. The lower-priority 64 MiB
comparison still showed higher CPU per GiB for H3. See the
[per-case measurements](TRANSPORT_1_6.md) for short-request
regressions and scheduling sensitivity.

### Combined acceptance before merging #181

The revised program used the same workload and recovery tests. Each
row compares the first and last 150-second windows with complete
process samples. Units and sampling boundaries match the #180 table.

| Mode | CPU ms/MiB | Peak MiB | Idle MiB | CPU first and last |
|---|---:|---:|---:|---:|
| H3 | 7.12 | 42.92 | 42.77 | 21.17 → 21.59 |
| Automatic | 7.33 | 44.03 | 44.00 | 19.80 → 22.96 |
| H2 | 4.94 | 40.42 | 40.22 | 13.55 → 15.70 |

The three modes verified 35,232,153,600 bytes and completed 6,728
short requests. All 2,430 automatic admissions used H3. At idle the
original connections had drained and a new client could transfer data.
The same H2 path also ran at 3.59 ms/MiB in the earlier comparison.
Compare the versions within one experiment before attributing a change
to the program. Write groups per second went from 23.6 to 43.1 for H2,
20.7 to 53.6 for automatic and 42.9 to 48.4 for fixed H3.

All three ordinary mixed cases delivered 180,000 UDP replies and
1,453 TCP replies each. Both H3 and automatic recorded a single
outer connection and 1,453 reuses. No ingress, session or dispatch
queue overflow was recorded. The original stream received the next
verified data after 95, 109 and 216 ms following three simulated
outages. Restart, expiry, resource release and 120-second idle
reconnection checks passed. This verification took 53 minutes and
59 seconds including preparation, all variants, the incomplete send
window, corrections and comparisons, load, recovery and cleanup.

### Scheduling for H2 requests alongside a busy file transfer

Seven of the eight paired native H2 comparisons across the first two
1.6.0 pull requests and main builds completed every short request
during the load. In six of those seven the candidate had higher
95th-percentile latency than the published 1.5.0.

Compare three programs with the same fixture and rotate through all
six orders. The control is 1.5.0. The earlier client and server used
128 and 512 KiB read turns. The revised pair uses 192 KiB on each end.
The threshold gives other work a turn when the transport keeps returning
data. One read can cross the threshold. The HTTP/2 settings are unchanged.

| Browser-compatible H2 | 1.5.0 | Earlier | Revised |
|---|---:|---:|---:|
| Median loaded short request p95, ms | 18.56 | 20.61 | 12.18 |
| Concurrent duplex, Gbit/s | 20.58 | 23.68 | 24.51 |
| Lower priority, groups completed within load | 4/4 | 0/4 | 4/4 |
| 256 MiB download, Gbit/s | 18.36 | 19.97 | 20.39 |
| 256 MiB upload, Gbit/s | 19.69 | 21.28 | 20.92 |
| 256 MiB duplex, Gbit/s | 19.44 | 21.51 | 21.46 |
| Uncapped CPU, seconds/GiB | 0.873 | 0.801 | 0.801 |
| One 4 GiB download, Gbit/s | 17.99 | 19.74 | 20.16 |
| File including sync, Gbit/s | 18.71 | 20.57 | 20.90 |

Only the normal-priority short-request and simultaneous duplex
figures use the six-order comparison. For the lower-priority case
change just the two proxy processes. The revised 95th percentile was
56.26 ms against 49.69 ms for 1.5.0. Exclude the earlier incomplete
samples from latency comparisons. Keep them in the completion counts.

The 256 MiB rows are medians of nine separate transfers per direction.
Compute CPU per GiB over each of the three full uncapped matrices and
take the median of their two-process totals. The file row uses nine
transfers per program and includes destination sync. The single 4 GiB
result was 39.8% of direct. In isolated 2 MiB transfers with 20 to
200 ms of simulated round-trip delay, the revised budgets did not
consistently improve throughput. The [transport report](TRANSPORT_1_6.md)
also covers rustls, file variability and the limits of these tests.

### Reply scheduling under contention on macOS

The [first macOS attempt](https://github.com/ilhaformosa/maverick/actions/runs/50205671518/job/154837525560)
for #181 stopped with a broken pipe on the first candidate client in
the four-client fixed-volume H3 comparison. No TCP content or closure
check failed in 56 additional local cases. The targeted
[macOS retry](https://github.com/ilhaformosa/maverick/actions/runs/50205671518/job/154848580831)
and the [Linux check](https://github.com/ilhaformosa/maverick/actions/runs/50205671518/job/154837525525)
passed 450 historical checks each. The candidate received 8,000 of
8,000 default UDP replies on each platform. The cause of the broken
pipe remains unknown. Subsequent benchmark failures include the side,
operation and starting byte offset when available.

In additional lower-priority comparisons, the server sometimes waited
hundreds of milliseconds to enqueue a reply. Compare the volumes sent,
seen at the target, read by the server, sent through QUIC and received
by the application. A queued response can still be outstanding when
the test stops listening one second after its last UDP send.

Compare with and without nine brief pauses of the isolated server
process. Keep all four clients and the original 512 MiB transfer.
For each of seven settings, use two runs each with zero, 22 and 36 ms
requested pauses and vary the order. In these heavily constrained runs,
the previous configuration delivered 2,493 of 6,000 replies. The
combined change delivered 5,980. All 20 missing requests failed to
reach the target. The median of the maximum reply waits fell from
563.59 to 5.05 ms. The median short TCP request p95 increased from
about 1,572 to 1,675 ms.

Without experimental settings the new program delivered 8,000 of
8,000, compared with 7,894 on #181. Two runs used ordinary priority
and six used lower priority. Median TCP p95 went from 193.25 to
134.87 ms. The worst group went from about 470 to 660 ms. See the
[full comparison](TRANSPORT_1_6.md) for the differing operating
conditions, the partial results and outstanding limitations.

### Path size changes during discovery

The [next main check](https://github.com/ilhaformosa/maverick/actions/runs/50211324659/job/154856397683)
ended a 512 KiB TCP transfer early after the path limit changed from
8,192 to 1,350 bytes. This revision did not qualify for release. Fifteen
local attempts with the original four scenarios completed. A separate
controlled comparison reproduced truncation in seven of nine cases by
changing when the smaller limit took effect.

The [regression case](../crates/maverick-cli/tests/support/delayed_path.rs)
starts with a 5,000-byte limit, passes the first packet larger than
1,350 bytes and then lowers the ceiling to 1,350. This isolates the
interval before discovery completes. The older debug program stopped
at 98,304 of 524,288 bytes. A release build of that revision completed
with 352 rejected oversized packets. The revised release build completed
with 86. The relay rejects exploratory probes as well as oversized data.

After two probe timeouts without ACK progress during an unfinished
search with an intermediate size above 1,200 bytes, the driver uses
minimum-sized sends to drain data and makes room for further probes.
An early version triggered on the first timeout and failed the native
UDP capacity and first-datagram checks. Both pass with the revised
condition. The release-mode program passed all nine shrink scenarios,
eight larger transfers with 8 MiB each way and four continuing traffic
checks. On each of the three paths that still allowed 1,350 bytes,
the same connection later carried packets larger than 1,200 bytes in
both directions. The 1,200-byte path did not. No timeout was extended.

### Integrated run after the path repair

We stopped testing the earlier revision when the main check exposed
the path failure. We kept the original start time and repeated the
affected checks on the repaired program. All four product variants,
the path checks, the integrated workload and cleanup took 55 minutes 34 seconds.
A local copy of the load script used 60 seconds per mixed mode instead
of 180 to fit the remaining time. The repository default is unchanged.
The 16-stream tests kept their full length, including four new short
requests per second.

| Mode | Load seconds | CPU ms/MiB | First to last 150 s, change | Peak RSS MiB | UDP returned |
|---|---:|---:|---:|---:|---:|
| H3 | 720 | 10.30 | 14.9% | 43.50 | 60,000 / 60,000 |
| Automatic | 600 | 10.26 | 8.7% | 44.36 | 60,000 / 60,000 |
| H2 | 360 | 6.26 | 8.6% | 39.09 | 60,000 / 60,000 |

Use both proxy processes from baseline to drain for CPU and concurrent
samples for the memory peak. In the last 162 seconds sampled separately
during H3, system time accounted for about 1.74 of the 2.00 ms/MiB
increase between the first and last thirds of that interval. The
instruction count rose about 2.7%. These counters cannot identify
the specific kernel activity or isolate a version effect. Compare the
same packaged programs in alternating order before drawing conclusions.

Automatic used H3 for all admitted TCP flows. No measured queue overflow
occurred in the ordinary runs. All three rounds of recovery passed,
including server restart and client suspension. The three modes also
reconnected after two idle minutes. See the [full measurements](TRANSPORT_1_6.md)
for earlier results, mixed workload counts and limits.

### A late sender at the SOCKS ingress queue

The [Linux check after #182](https://github.com/ilhaformosa/maverick/actions/runs/50222228366/job/154892342198)
passed the 450 historical cases and delivered 7,000 of 7,000 regular
saturation replies. After the extra sender pause, 24 of 1,000 packets
were rejected at the local target queue. The socket had received all
1,000. The admitted session, QUIC, target and receiving application
agreed on the remaining 976. The [macOS check](https://github.com/ilhaformosa/maverick/actions/runs/50222228366/job/154892342285)
delivered all 8,000. Treat these pressure counters separately from the
ordinary mixed check, which requires every reply.

To isolate the failure, keep the same absolute send deadlines and the
same 1.4 seconds of TCP pressure. In a private diagnostic build, delay
the sender once before message 401 and optionally delay the target
worker by 1 to 3 ms after it takes that message. Verify the source,
target and receiver totals and inspect each queue, including the one
between QUIC and the server application. This reproduces a class of
loss on loopback. It does not identify the original scheduling sequence.

| Local target queue | Local ingress drops | Server application drops | Replies / 6,000 |
|---|---:|---:|---:|
| 64 entries and 76,800 bytes | 400 | 0 | 5,600 |
| 128 entries and 76,800 bytes | 144 | 22 | 5,834 |
| 192 entries and 128 KiB | 0 | 107 | 5,893 |

After increasing capacity only at the source, a recovering worker
could overrun the next receiver. An additional 60 comparisons covered
yields, short sleeps, batched reads and larger downstream queues. The
next 40 comparisons included one, two and four workers. The selected
approach delivered 10,000 of 10,000 in its ten cases. It keeps the
64-entry application handoff and yields on a native upload when the
target still has at least 32 pending datagrams. No new sleep, retry,
protocol queue or transport setting is needed.

The [configuration reference](../CONFIG.md#local-connection-report)
lists the packet and byte ceilings. Unit tests fill the native-capable
queues without a reader, check the first refusal and verify order and
capacity recovery. Keep the original H2 startup check for 65 arrivals
behind a held handshake.

In twelve further matched runs without an artificial worker stall, both
the program from #182 and the new release build received 24,000 of
24,000. Each set included 16,000 requests in tests with sender pauses.
The median of the slowest client's UDP p95 per group was 2.43 and
2.59 ms respectively. The [full report](TRANSPORT_1_6.md)
also covers the slower macOS H3 runner results and the alternatives
that failed to improve them consistently.

Following the ingress change, all four product checks and the installed
pair checks passed. The new release build received the 7,000 common
stress replies and all 1,000 after the sender pause. The slowest
client's four-client UDP p95 fell from 11.13 ms on 1.5.0 to 2.03 ms.
Fixed-time TCP throughput rose from 12.13 to 13.75 Gbit/s with four
clients and fell from 14.25 to 12.54 Gbit/s with one.

The UDP change was exercised with the full 180 seconds of mixed load
per mode. All 540,000 replies and 4,359 TCP responses arrived without
observed queue overflow. The checks and cleanup took 15 minutes and
47 seconds. The TCP-only sustained measurements, fault recovery and
idle checks above used the same TCP path before this UDP change.

### Published 1.6.0 packages

[PR #183](https://github.com/ilhaformosa/maverick/actions/runs/50228332624)
and the first [main run](https://github.com/ilhaformosa/maverick/actions/runs/50230742164)
each passed 450 cases against 15 releases on both platforms. Both
revisions received all 8,000 stress replies per platform. In the main
Linux late sender case the maximum send gap was 165.99 ms, close to
166.04 ms in the failed comparison. This time all 1,000 messages reached
the local queue, transport, destination and receiving application.
No Linux socket or server dispatch drops appeared in the released
program's default or explicit worker comparisons. macOS lacks the
corresponding per-socket counts.

For the local comparison, extract only the verified CLI for each version.
Set `MAVERICK_CANDIDATE_CLI` to that executable for the release-mode
`h3_product` tests. Run 1.5.0, 1.6.0, 1.6.0, 1.5.0 on the same host.
Use the two `soak::paced_*` references with 16 bidirectional flows,
then the uncapped transfer matrix, single streams and file transfers.
Compare the actual byte counts and application replies along with the
rates. In the table below speeds are Gbit/s and CPU is seconds per GiB
across both proxy processes in the uncapped matrix. Each direction at
256 MiB uses six samples. The 4 GiB download uses two. Files include
destination sync and can benefit from the OS cache.

| Apple Silicon loopback | Download 256 MiB | Upload | Duplex | Download 4 GiB | File 256 MiB | CPU |
|---|---:|---:|---:|---:|---:|---:|
| Direct, 1.6.0 runs | 49.98 | 48.91 | 53.04 | 52.52 | 31.64 | — |
| H2 browser 1.5.0 | 17.42 | 19.05 | 18.83 | 17.44 | 18.10 | 0.900 |
| H2 browser 1.6.0 | 19.9954 | 20.24 | 21.00 | 19.88 | 20.42 | 0.817 |
| H2 rustls 1.6.0 | 20.72 | 19.56 | 20.72 | 20.51 | 19.25 | 0.809 |
| H3 1.5.0 | 12.89 | 15.01 | 13.88 | 13.12 | 13.85 | 1.185 |
| H3 1.6.0 | 14.59 | 15.63 | 15.38 | 14.68 | 15.64 | 1.064 |
| Automatic 1.6.0 | 14.56 | 15.66 | 15.35 | 14.69 | 15.16 | 1.067 |

The 4 GiB H2 browser download reached 37.9% of direct. Direct file
throughput also varied from 21.47 to 31.64 Gbit/s between groups.
Only three of six 256 MiB H2 browser downloads exceeded 20 Gbit/s.

Each 30-second paced sample transferred 600 MiB plus 120 or 124 short
requests. From the pre-load baseline to drain, H2 CPU fell from 5.78
to 5.10 ms/MiB and H3 CPU from 8.39 to 8.04. Sampled peak RSS rose
from 34.12 to 35.43 MiB for H2 and fell from 43.64 to 41.55 MiB for H3. The longer 28-minute run above
remains the sustained reference. The final change affected UDP only.

On the macOS main runner H3 download fell from 4.64 to 3.77 Gbit/s,
upload fell from 6.64 to 4.16 and CPU rose from 2.53 to 2.69 seconds
per GiB. The same source tree on the PR runner improved download by
5.7%. Under four-client timed pressure on main the slowest UDP p95
fell from 157.45 to 30.79 ms while short TCP p95 rose from 33.15 to
43.11 ms. Neither H2 program finished all short requests within that
runner's busy window. Linux main's H2 programs did, with loaded p95
falling from 16.09 to 11.69 ms. These mixed results and the earlier
interruptions limit what can be inferred from any individual comparison.

### 1.6.0 download and restore drill

Both published packages passed full offline verification. On Apple
Silicon, each local pairing with 1.5.0 and 1.6.0 passed 30 restore and
compatibility cases. In the self-comparison, all four common pressure
groups delivered 7,000 of 7,000 replies on each side. In the extra test
the largest send gap was 165.98 ms. The client queued 1,000 requests,
the target echoed all 1,000 and client QUIC received 1,000 datagrams.
The client's `inbound_datagram_drops` was 16, with 984 delivered to the
local socket and application. No ingress or protocol evictions were
observed. Keep this outcome separate from the green release workflow.

## Transport efficiency in 1.5.0

Use the existing matched matrix for comparisons with 1.4.0. The additional
release-mode diagnostics below test separate questions. Choose the case
that matches the question and keep a single elapsed-time budget for all
work on that measurement, including compilation, repeats and cleanup.

```sh
cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product -- bulk::efficiency::single_streams --exact --ignored --nocapture
```

| Case in `bulk::efficiency` | Input and measured interval |
|---|---|
| `single_streams` | Warm single-target transfers, 1 GiB per direction, 4 GiB download and 128 MiB at 2.5, 5 and 10 Gbit/s. The CPU pair is client then server, seconds per verified GiB. |
| `file_transfer` | Three 256 MiB downloads each for direct, H2 with rustls, browser-compatible H2, H3 and automatic. Include file reads, writes and a destination data sync. Exclude file creation, admission and the second read that verifies every byte. The OS can cache data. |
| `h2_boundaries` | Same 80 MiB across 16 duplex transfers per cell. Vary seven write sizes and compare aligned to staggered send times. CPU excludes the initial connection setup. |
| `connection_memory` | Observe one server over three cycles of adding eight independent H3 clients and then closing them. Check actual connections and take RSS and descriptor samples. Requires `ps` and `lsof`. |

The native installer comparison collects worker overrides independently
for the two ends. The server queue and Linux socket arrays are cumulative
after each download, upload and duplex transfer, repeated three times. The final sample also
includes eight short requests. The Linux socket pair counts kernel drops
on live UDP sockets of all measured clients combined and of the server.
Extra clients are sampled immediately after their own transfers. Their
pooled sockets can expire before the first client's UDP run finishes.
The primary client and server are sampled after the mixed work. A
missing Linux socket counter is a test error. The counter is unavailable
on macOS. QUIC totals cover completed server
drivers. Local dispatch drops and inferred outbound QUIC losses count
different directions. In the mixed pressure test the first client opens
32 short requests before and during independent duplex streams and sends
1,000 numbered UDP requests. The UDP triplet counts sent, target and
reply. The first and last missing upload numbers locate losses in the
burst sequence. Both are null if all uploads arrived. Run this pressure
case on the older package too. Latency includes opening, sending,
verifying and closing 4 KiB per direction. A saturated test can lose
UDP even when TCP contents match.

### Linux kernel queues

In [the second PR run](https://github.com/ilhaformosa/maverick/actions/runs/50076506414),
one worker at each endpoint avoided application queue overflow but still
lost 41 and 86 packets in the client and server kernel sockets. The four-
client transfer returned 990 of 1,000 UDP messages. Two workers on both
sides recorded no kernel or dispatch drops in the single-client comparison
on either of the first two PR builds. The CLI now selects up to two for
dedicated Linux H3. The native controls still exercise one worker, mixed
settings and the host's parallelism. Explicit user settings take precedence.

Linux checks the size of the next packet before generating it. A busy
connection can service incoming datagrams between outgoing bursts of
at most 65,507 bytes and 64 packets. The handshake and shutdown still
flush fully. Neither the kernel socket buffer request nor the local
queue capacity was increased. Use the observed kernel, application and
end-to-end counters together.

### Matched local results for 1.5.0

The two full-feature release builds used the same transfer harness. Three
alternating sweeps rotated four routes. Median goodput below uses nine
256 MiB transfers per direction. CPU is the median sum of the two proxy
processes per GiB across each full uncapped sweep (8 to 256 MiB).
Direct TCP ran at 49.91 and 50.47 Gbit/s for downloads alongside the
old and new builds. The server reported no dispatch drops during these
sweeps. All transfers and end-of-stream checks passed.

| Carrier | Download Gbit/s | Upload Gbit/s | Duplex Gbit/s | CPU seconds/GiB |
|---|---:|---:|---:|---:|
| H2, 1.4.0 | 18.47 | 17.49 | 18.10 | 0.952 |
| H2, 1.5.0 | 18.29 | 19.61 | 19.03 | 0.886 |
| H3, 1.4.0 | 8.84 | 12.21 | 10.14 | 1.699 |
| H3, 1.5.0 | 13.34 | 15.40 | 14.17 | 1.157 |
| Auto, 1.4.0 | 8.85 | 12.08 | 10.27 | 1.691 |
| Auto, 1.5.0 | 13.26 | 15.38 | 14.15 | 1.161 |

On one 4 GiB stream, downloads changed from 17.84 to 17.80 Gbit/s on
H2 and from 8.89 to 13.33 on H3. H2 did not show a consistent download
gain. Median file-backed H2 downloads were lower on the new build in one
matched set. Storage and cache effects vary. Keep file I/O timings separate
from the in-memory goodput measurements.

For constrained datagrams, temporary instrumented builds capped both ends
at 1,350 or 1,200 bytes. At a steady 2.5 Gbit/s source the respective
goodput was 2,492 and 2,266 Mbit/s against 2,499 direct. No test switches
ship. The delayed relay counts injected losses separately from local
dispatch drops. It needs enough send buffer to forward discovery probes.
Only individual test sockets use the larger buffer. All transfers remain
on loopback.

### Sustained traffic in the 1.5.0 acceptance run

These samples come from [the first candidate](https://github.com/ilhaformosa/maverick/commit/4387955fb3fe5e8d9c412a05837ca500625db59b)
before the native queue and sampling follow-up. That correction changed
Linux H3 scheduling and the UDP reply handoff. The revised binary was
checked separately with 1,000 replies each for one and four saturated
clients, plus 10,000 mixed UDP replies per mode, all delivered locally.

The three phases verified 35,232,088,064 long-flow bytes and 6,720 short
requests. CPU is baseline to drain and includes short requests and
recovery. RSS is the largest process sample across all phases of each
route, including restart.

| Route | Seconds | Long MiB | Short | Client / server CPU ms per long MiB | Client / server RSS KiB |
|---|---:|---:|---:|---:|---:|
| H3 | 720 | 14,399.94 | 2,880 | 4.12 / 5.11 | 26,688 / 24,784 |
| Automatic | 600 | 12,000 | 2,400 | 4.49 / 5.50 | 25,552 / 25,904 |
| H2 | 360 | 7,200 | 1,440 | 3.74 / 4.01 | 19,344 / 18,656 |

No dispatch drops occurred. Idle and client-stop checks released flows,
connections and admission. All three restarted clients completed eight
fresh transfers. Immediately after those transfers H2 retained one
pooled connection with its permit.

Six-minute H2 reference runs on the same day used 10.41 ms/MiB for
1.4.0-beta.1, 9.16 for 1.4.0 and 6.48 for a development build with the
new H2 path. The final 1.5.0 sample took 7.75. Server cost alone was
4.01 versus 4.60 on the same-day 1.4.0 control. The earlier 1.4.0
acceptance measured 5.46 for both processes combined. These numbers
do not isolate clock frequency or host effects. The absolute targets of
4.98 for H2 and 8.50 for H3 were missed.

Each three-minute mixed phase saw all 180,000 numbered UDP packets
at the source, ingress queue, target, return path and application.
All three routes returned 1,453 TCP responses apiece. H3 and automatic
each opened one outer H3 connection and reused it for 1,453 further
requests. H2 used the reliable compatibility carrier. Ingress, session
and server dispatch drop counts were zero.

Each of three recovery passes covered changing delay, blackout, bounded
congestion, server restart and client suspension with remote expiry.
Recovery of outstanding bytes after a one-second blackout took 116, 212
and 112 ms. In the separate 24/6/24/6/24 Mbit/s scenario the test relay
intentionally discarded 21 packets and its simulated bottleneck dropped
371 across all three runs. The server's local dispatch queue dropped zero.
New requests succeeded after the old connections were deliberately broken.

After 120 idle seconds, curl and Python completed fresh requests on
all three routes. The load command took 2,505 seconds. The local gates,
fixture correction, resumed checks, load and cleanup shared a 3,012-second
clock. The original macOS failure was in four QUIC relay tests whose
forwarding sockets could not send a full probe. The five cases in that
suite all passed after the fixture correction.

### Native 1.5.0 release measurements

The [first main run for the tag](https://github.com/ilhaformosa/maverick/actions/runs/50088615740)
compared both installed archives against 1.4.0. With the default Linux
H3 settings all nine direction checkpoints showed zero local queue and
kernel drops. In the same job, explicitly setting two workers per side
produced 71 queue drops and no socket drops. Repetition matters.

In the additional saturated duplex workload, the default Linux build
returned 999/1,000 UDP messages with one client and 1,000/1,000 with
four. The one-client case lost request number 100 before it reached
the target. The four-client case returned more replies than the old
build (945), while the dispatch count rose from 146 to 349 and kernel
drops rose from 33 to 77. Both macOS cases delivered every UDP reply.
No field conditions were tested. The [full results](TRANSPORT_1_5.md)
include CPU, throughput, latency and regressions by transfer direction.

## Stable 1.4.0 measurements

The full-feature CLI was built locally in release mode on Apple Silicon
macOS. The control was the 1.4.0-beta.1 source at `a88373a`. The
candidate used the 1.4.0 sources with ThinLTO. A common release-mode
harness checked both binaries. This tests local paths and source builds.
See [native qualification](STABLE_RELEASE_TOOLING.md#stable-140) for
the separate installed-package checks. No real network or separate
device was involved.

### Single flows and CPU

Run the [matched transfer test](#matched-file-transfers) three times,
with three samples for each size, direction and route in each run.
The control used uncapped sweeps. The candidate also ran the original
paced sweeps. These were taken at different times, with the same
harness and rotating route order. The table shows medians for 256 MiB
per direction, excluding setup. CPU is the median sum of both processes
per GiB across the entire uncapped sweep of four sizes and three
directions. No server QUIC queue overflows were recorded in these runs.

| Route | Download Gbit/s, preview → stable | Upload | Duplex total | CPU s/GiB |
|---|---:|---:|---:|---:|
| Direct | 48.15 → 47.82 | 46.77 → 46.34 | 50.18 → 50.34 | — |
| H2 | 13.22 → 15.04 | 13.07 → 13.94 | 13.50 → 14.67 | 1.44 → 1.14 |
| H3 | 2.05 → 7.49 | 2.79 → 10.50 | 2.39 → 8.42 | 6.29 → 1.92 |
| Automatic | 1.98 → 7.50 | 2.93 → 10.36 | 2.52 → 8.76 | 6.28 → 1.92 |

All 576 timed candidate transfers and 24 cold transfers completed and
matched their payloads. Ordinary H2 downloads ranged from 14.52 to
16.00 Gbit/s. H3 ranged from 7.13 to 8.11. H2 met the 15 Gbit/s median
target narrowly. Another nine uncapped observations using the same
candidate bytes gave 15.54 H2 and 7.85 H3. Across the two series, the
18-sample medians were 15.23 and 7.78. The two tests used different
route mixes. Keep the full matrix as the primary result. Neither carrier
was close to 85% of uncapped direct TCP. A separate three-sample control
gave 24.04 for plain forwarding, 16.98 for TLS forwarding and 14.77
for H2 with rustls. The latter used 13.18 on the preview in a separate
nine-sample comparison.

At 8 MiB the H2 upload median rose from 12.47 to 13.34 Gbit/s. H3 rose
from 3.04 to 10.33. Nine new-process samples per route measured the
following setup costs. The first request starts after both listeners
are ready. End-to-end time starts before spawning the server and ends
after a 64 KiB transfer in each direction. The next request has a new
target. Values are independent medians in milliseconds.

| Route | Both ready | First open | Through first transfer | Next open |
|---|---:|---:|---:|---:|
| H2 | 6.19 → 27.96 | 25.59 → 3.25 | 32.32 → 32.00 | 0.62 → 0.59 |
| H2 rustls | 5.95 → 49.59 | 44.75 → 1.84 | 51.22 → 52.25 | 0.62 → 0.60 |
| H3 | 6.08 → 6.33 | 1.72 → 1.80 | 9.05 → 8.55 | 1.24 → 0.55 |
| Automatic | 6.61 → 6.58 | 1.60 → 1.74 | 9.12 → 8.95 | 1.14 → 0.62 |

The first H2 handshake previously included about 22 ms of provider
initialization on the server. Moving this before fixed H2 readiness
mainly moved the wait. Dual mode can serve H3 while H2 initializes.
Keep the startup and post-readiness measurements together.

### Pacing and concurrent requests

Each cell below uses the median of nine 32 MiB downloads. Divide the
route median by direct under the same source write limit. Small readings
above 100% reflect timing noise.

| Source Mbit/s | Direct measured Mbit/s | H2 | H3 | Automatic |
|---:|---:|---:|---:|---:|
| 100 | 99.92 | 99.99% | 100.01% | 100.00% |
| 500 | 498.98 | 100.02% | 99.92% | 99.89% |
| 1,000 | 996.54 | 99.90% | 99.66% | 99.84% |
| 2,500 | 2,479.35 | 99.62% | 99.21% | 99.29% |

The separate cadence control compared 64 KiB writes at 2.5 Gbit/s.
The original timer gave median and 95th percentile direct intervals of
22 and 1,478 microseconds. A dedicated steady source gave 210 and 217.
Groups of sixteen gave 22 and 2,901. H3 achieved 2,483, 2,498 and
2,471 Mbit/s respectively, against 2,482, 2,499 and 2,481 direct.
The same timing instrumentation without pacing measured H3 at 7.42
Gbit/s and direct at 14.05. Instrumentation and size differ from the
main matrix. The new control leaves historical measurements intact.

For healthy H3, each independent TCP target exchanged 4 KiB per direction
in the serial test. Parallel trials used four waves of sixteen targets,
1 MiB each way per target. All requests authenticated. Each trial
recorded zero queue drops and no silent connection replacement.

| Maximum pooled | Serial handshakes / reuses | Serial open median, ms | Parallel handshakes / reuses | Parallel p95 open, ms | Total Gbit/s |
|---:|---:|---:|---:|---:|---:|
| 0 | 50 / 0 | 0.927 | 64 / 0 | 8.32 | 4.44 |
| 1 | 1 / 49 | 0.426 | 1 / 63 | 7.71 | 6.25 |
| 2 | 1 / 49 | 0.440 | 2 / 62 | 8.18 | 6.23 |
| 4 | 1 / 49 | 0.440 | 4 / 60 | 12.84 | 5.88 |

Default to one. Separate trials with 64 fresh TCP flows in waves of
four measured 5.44 / 5.79 / 6.63 Gbit/s for H3 download / upload /
duplex and 6.94 / 7.56 / 10.49 for H2. No server queue overflow occurred.

A focused 30-second comparison earlier in development used 16 concurrent
flows, 600 MiB verified on each route, and 124 versus 120 short requests
at the timer boundary. Through drain, summed process CPU seconds changed
from 9.09 to 3.51 for H3 and 3.17 to 2.44 for H2. Combined resident memory
at drain rose from 45,312 to 48,432 KiB for H3 and 37,184 to 42,240 KiB for
H2. These are snapshots of earlier builds, not peak memory or a byte-for-byte
comparison of identical short-request counts.

### Delay, loss and memory

A local relay delayed each direction. H2 delayed a byte stream. H3 delayed
complete UDP datagrams. Each cell is a single 32 MiB transfer in Mbit/s
excluding admission. The relay does not reproduce a real modem, Internet
routing, TCP kernel loss recovery or a particular link capacity.

| Injected RTT | H2 upload | H2 download | H3 upload | H3 download |
|---|---:|---:|---:|---:|
| 50 ms | 130.2 → 446.6 | 655.9 → 593.3 | 117.3 → 304.1 | 109.1 → 314.7 |
| 100 ms | 70.0 → 258.1 | 346.8 → 352.0 | 63.6 → 177.2 | 62.1 → 177.5 |
| 200 ms | 36.4 → 135.0 | 181.0 → 182.6 | 34.0 → 94.3 | 32.4 → 97.7 |

H2 downloads did not consistently improve. At 100 ms, a development
build reached 200.8 Mbit/s for H3 download. A separate 8 MiB test
dropping every thousandth datagram gave 32.6 → 65.4 Mbit/s upload and
28.6 → 56.2 download. For equal total data in both directions at 100 ms,
one H3 client improved from 86.0 to 101.6 Mbit/s and four independent
clients from 194.5 to 279.5. Sampled server RSS after the single-client
test rose from 17,744 to 27,344 KiB. For four clients the change was
26,768 to 27,136 KiB. There were no local QUIC queue drops in these
delay trials. Longer paths can still be limited by flow control,
congestion and processor time.

### What changed and why

- Packet handling. On the 1,350-byte development path the server stack
  samples showed much more time in OS send and receive calls than in
  individual cipher or memory-copy routines. Sample counts include
  waiting and are not CPU percentages. Use the existing UDP library
  on both native platforms. Collect at most 16 ready receive slots on
  Apple and four on Linux, accounting for Linux coalesced datagrams.
  Group ready sends only when supported, within 65,507 bytes total.
  The 1.4 server yielded under queue pressure and retained up to 128
  packets per connection. See the [current limits](../CONFIG.md#metrics)
  and [1.6.0 comparisons](TRANSPORT_1_6.md) for later changes.
  Zero local queue drops alone cannot establish delivery.
- Path size. Discovery starts conservatively when the socket can
  prevent fragmentation. Cap probes by the peer and at 8,192 bytes.
  Treat a local size error as a lost probe and revalidate after an
  expired QUIC probe timer. Tests include a path shrinking during a
  transfer. A trial using fixed 1,350-byte packets reached 2.19 Gbit/s
  at a 2.49 Gbit/s source, far below fast loopback. Alternate batches
  sometimes fell below 85%. This development control did not use the
  final pool. Native application datagrams remain capped at 1,200 bytes
  and can be smaller. Test first-packet delivery and smaller paths
  separately from bulk TCP.
- Memory. Read directly into TCP frame storage, including the gRPC
  envelope for ordinary H2. Retain per-stream backpressure. Experiments
  with a shared recycling lock, different ownership of QUIC body buffers,
  four queued frames, more initial flow credit and extra server buffering
  gave inconsistent results or additional memory cost. Do not use
  unlimited queues. An active H3 stream can grow from 64 KiB to 16 MiB
  of receive credit. Total connection credit grows from 128 KiB to
  32 MiB. Flow credit is neither a reservation nor a whole-process RSS
  bound. See [QUIC flow control](https://www.rfc-editor.org/rfc/rfc9000.html#section-4.3).
- H2. Use one unshaped TCP read for up to four DATA parts, each allowing
  nine bytes for its HTTP/2 header within a 16 KiB TLS record. Only send
  bytes covered by the existing capacity grant. The shaped path retains
  its prior behavior. The ordinary browser SETTINGS and certificate
  checks are unchanged. For the explicit rustls profile, allow 64 KiB
  DATA and use 4 MiB stream and 8 MiB connection receive windows.
  One Apple Silicon server worker and one for the fixed H2 client
  without inner TLS reduced handoffs. Automatic and fixed H3 clients
  keep two. Explicit worker settings and SDK runtimes take precedence.
- Build. Uncapped comparisons with identical 16 KiB alignment measured
  H2 downloads of 15.10 Gbit/s with the previous build profile and
  15.54 with ThinLTO. Forcing one codegen unit measured 15.32 and
  reduced executable size. Keep ThinLTO for release builds without
  forcing one unit. Linking can take longer. Default development and
  test profiles remain unchanged. A previous 32 KiB split measured
  14.46 in the paced plus uncapped matrix. Smaller parts favor the
  default client. The explicit rustls client was faster with larger
  parts in some trials, but still improved over the preview.

### Reproduction

Use the [transfer setup](#matched-file-transfers) and release-mode
`h3_product` harness. Select a single case at a time, for example

```sh
cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product bulk::connection_reuse -- --ignored --exact --nocapture
```

Use `bulk::startup_and_first_request` for both process launches and warm
opens, `bulk::compare_source_pacing` for a separate 64 MiB timing control,
and `bulk::concurrent_bursts` for concurrent TCP directions. Use
`delayed_path::compare_delayed_paths` with `MAVERICK_DELAY_MIB=32`
and `MAVERICK_RTT_MS=50,100,200` for the delayed single flows. The
[combined acceptance check](#combined-local-acceptance) has a separate
purpose. Include it in the [overall budget](../STATUS.md) when required
for the same validation. Keep the [local limits](#one-hour-validation-limit).

### Installed packages on both platforms

The [qualified main run](https://github.com/ilhaformosa/maverick/actions/runs/49099792428)
used the installed 1.3.3 and 1.4.0 programs on each hosted machine.
Each row used a cold transfer followed by three 64 MiB downloads,
uploads and duplex exchanges. Rates are medians in Gbit/s excluding
setup. CPU adds the two CLI processes across the nine timed exchanges.
The test then ran eight concurrent short exchanges. Each platform
also checked 390 upgrade and recovery cases covering thirteen earlier
stable packages, direct H3 in both mixed directions, credential
rollover and the separate Beta.4 rollback.

| Platform and transport | Download, 1.3.3 → 1.4.0 | Upload | Duplex total | CPU s/GiB |
|---|---:|---:|---:|---:|
| Ubuntu x86_64 H2 | 8.53 → 11.04 | 7.53 → 10.61 | 7.97 → 11.34 | 2.32 → 1.69 |
| Ubuntu x86_64 H3 | 1.20 → 9.91 | 1.15 → 8.47 | 1.59 → 10.29 | 15.59 → 2.17 |
| macOS arm64 H2 | 4.85 → 6.63 | 3.81 → 5.97 | 4.95 → 6.88 | 3.12 → 1.93 |
| macOS arm64 H3 | 0.50 → 4.01 | 0.56 → 4.19 | 0.75 → 4.05 | 16.63 → 2.47 |

These are separate machines from the local 256 MiB study above.
Even with identical source trees, host variation matters. For example,
on macOS the eight H2 exchanges took 17.28 → 22.05 ms in the PR run
and 8.84 → 8.13 ms on main. Treat rates as observations for each pair.

For Linux H3, compare [the PR job](https://github.com/ilhaformosa/maverick/actions/runs/49098107835/job/151029745509)
and [the main job](https://github.com/ilhaformosa/maverick/actions/runs/49099792428/job/151035085434).
Both processes used the same worker override. Queue counts include
the burst and exclude losses before the listening socket.

| Workers per process | Download Gbit/s, PR / main | CPU s/GiB, PR / main | Eight exchanges ms, PR / main | Server queue drops, PR / main |
|---|---:|---:|---:|---:|
| Platform default | 9.30 / 9.91 | 2.16 / 2.17 | 5.39 / 5.98 | 0 / 76 |
| 1 | 11.02 / 11.05 | 1.45 / 1.47 | 4.69 / 4.91 | 0 / 0 |
| 2 | 10.15 / 8.88 | 1.92 / 2.08 | 5.15 / 5.80 | 8 / 0 |
| 4 | 9.53 / 9.53 | 2.15 / 2.13 | 5.54 / 5.65 | 37 / 40 |

Both runs favored one worker for this single-client H3 workload. To try
that on a dedicated pair, set `TOKIO_WORKER_THREADS=1` for each Maverick
process. Remove the override to restore the default. These observations
do not isolate client and server effects or cover many simultaneous
clients. Keep the system's default parallelism for general Linux use.
All TCP bytes arrived even with local packet drops. Native UDP can lose
data under pressure. The separate mixed-load result below covers one
Apple Silicon machine only.

### Stable 1.4.0 acceptance

The [combined check](#combined-local-acceptance) used a locally built
1.4.0 CLI. The three paced phases finished in 1,743 seconds including
startup, cancellation, idle waits, shutdown and restart. All 16 long
flows in each phase verified their data in both directions. Scheduling
at the cutoff determines the final block count. Sent and received byte
counts matched. Across the three phases, 35,229,925,376 long-flow bytes
(33,597.875 MiB) and 6,724 short requests completed.

| Route | Payload seconds | Long MiB | Short requests | Client / server CPU ms per long MiB | Peak sampled client / server RSS, KiB | Idle descriptors, client / server |
|---|---:|---:|---:|---:|---:|---:|
| H3 | 720 | 14,397.9375 | 2,880 | 4.55 / 4.97 | 28,288 / 27,456 | 11 / 11 |
| Automatic | 600 | 11,999.9375 | 2,404 | 5.86 / 6.62 | 27,856 / 26,656 | 11 / 12 |
| H2 | 360 | 7,200 | 1,440 | 2.71 / 2.76 | 21,840 / 21,648 | 11 / 11 |

CPU covers baseline through drain, including short requests. Compared
with the [earlier preview run](#preview-acceptance), the combined cost
fell about 34% for H3 and 21% for automatic. H2 rose from 4.98 to 5.46
ms/MiB, about 9.7%, or roughly one extra percentage point of one core
at this pace. This differs from the short paired development test.
The two endurance runs were on separate occasions. They cannot isolate
the cause of the difference. Peak sampled memory also rose, particularly
for H3. Neither CPU nor RSS improves for every workload.

No server QUIC queue drops were recorded during the paced phases.
Before restart the automatic client admitted 2,434 TCP sessions on
H3 and none on H2. The 2,428 replies include 16 long transfers, 2,404
short requests and eight recovery exchanges. The other six exercise
cancellation, interrupted connections and process exit. Idle and
client-stopped samples showed zero active flows, connections and
pre-authentication reservations for every route. Each restarted client
completed eight fresh transfers. H2 kept one idle connection and its
permit immediately after restart.

Each mixed phase ran for three minutes. The sender, local SOCKS listener,
queue, remote target, return path and receiving application all counted
180,000 UDP messages on each route. Each also had 1,453 TCP replies,
including six curl and six Python requests. The counters matched on
both sides of each carrier. Input and carrier queues reported no drops.

| Mode | First UDP at target, ms | UDP replies at application | New H3 connections / reused requests | Server QUIC queue drops |
|---|---:|---:|---:|---:|
| H3 | 3.99 | 180,000 | 1 / 1,453 | 0 |
| Automatic on H3 | 2.29 | 180,000 | 1 / 1,453 | 0 |
| H2 reliable | 4.42 | 180,000 | — | 0 |

For each H3 mode, one QUIC connection carried its first request and
1,453 further requests. The preview recorded 147 server queue drops
on automatic despite complete UDP replies. This run recorded none.
Deliberately injected losses in the separate recovery phase are excluded
from this comparison. The result is one observation on a single host.

All twelve recovery checks passed across three cycles. After the
one-second two-way blackout, both outstanding bytes arrived on the
original stream 180, 113 and 117 ms after restoration. The other
simulated link alternated between 24 and 6 Mbit/s. Its relay deliberately
discarded 22 packets by sequence and 383 because the simulated 80 ms
queue was full across the three cycles. All transfers matched. The
server packet queue stayed within its limit. Reopening after a server
restart and after a client suspension with remote idle expiry succeeded
in each cycle.

All three routes served the independent local applications before
and after two minutes idle. Each released its idle transport before
new requests. The combined controller finished in 2,507 seconds.
Including the final process audit, elapsed time was 2,510 seconds
(41 min 50 s). No test process remained. The same local CLI bytes
were used for the final transfer measurements and acceptance.
The subsequent package check caught a missing automatic H3 debug
label. The only runtime change after these measurements restored
that label. The local CLI regression now compares the label to the
admitted carrier in the shutdown report. Verified 1.2.0 and 1.3.3
programs each passed all 30 local mixed-version, upgrade and rollback
cases after the fix.
The single-flow and build comparison took 1,531 seconds including
its setup, alternative builds and cleanup. Older interrupted tests
remain partial.

## Preview transport results

The changes in 1.4.0-beta.1 were measured against the preceding
development build `0fd8152`, which already had combined H2 framing and
batched macOS sends. These figures do not compare the preview directly
with the published 1.3.3 package. The [previous study](#the-december-12-transfer-comparison)
covers a different change. The candidate used the runtime at `f92d55b`
before updating the package version. Only the Apple Silicon macOS CLI changes
worker defaults. The bounded SOCKS UDP handoff applies on both OSes.

### Paired measurements

We used the [same file test](#matched-file-transfers) on both release-mode
builds with `MAVERICK_BULK_ROUTES=direct,h2,h3,auto`. The three pairs ran
old/new, new/old and old/new on one machine, with no overlapping proxy
tests. Each speed uses nine observations per build. All 1,152 timed streams
and 48 cold downloads passed payload and EOF checks. Timing starts after
setup. CPU measures both CLI processes across all four uncapped sizes,
using the median of three per-run totals.

| 256 MiB | Download Gbit/s | Upload Gbit/s | Duplex Gbit/s | CPU s/GiB, all sizes |
|---|---:|---:|---:|---:|
| Direct TCP | 48.94 → 48.73 | 47.57 → 47.05 | 51.77 → 51.44 | — |
| H2 | 13.17 → 13.61 | 12.56 → 13.02 | 13.73 → 13.30 | 1.60 → 1.44 |
| H3 | 1.99 → 2.02 | 1.81 → 2.97 | 2.02 → 2.44 | 12.21 → 6.14 |
| Automatic | 1.96 → 2.01 | 1.77 → 2.89 | 2.01 → 2.45 | 12.28 → 6.16 |

The H3 server alone went from 8.39 to 3.47 CPU seconds per GiB
(down 58.6%). H3 upload improved most. At 256 MiB the new H2 and
H3 download medians were 27.9% and 4.1% of direct TCP. The direct
control uses one socket pair. The proxies also do forwarding, encryption
and flow control. The exploratory uncapped 85% goal remains open.

For H3 the three 256 MiB upload medians per run ranged from 1.78 to
1.83 Gbit/s before and 2.69 to 3.16 after. Uncapped H3 server CPU
ranged from 8.29 to 8.42 and from 3.45 to 3.86 s/GiB respectively.
Download rates overlapped. The smaller H2 upload results varied by size.

| Upload, Gbit/s | 8 MiB | 32 MiB | 128 MiB |
|---|---:|---:|---:|
| Direct TCP | 37.77 → 43.68 | 46.49 → 46.24 | 46.22 → 48.12 |
| H2 | 11.86 → 12.68 | 12.66 → 13.16 | 12.98 → 12.73 |
| H3 | 1.99 → 2.97 | 1.87 → 3.05 | 1.83 → 2.94 |

Setup was 35.62 → 37.14 ms on the first H2 download and 0.47 → 0.47 ms
on later uncapped H2 requests. H3 measured 1.78 → 1.63 ms and
1.15 → 1.12 ms. The first request has only three observations per
build. H2 reused its connection for all later requests. Automatic
selection used H3 throughout. Neither file matrix recorded a server
queue drop.

| Preview, 32 MiB download vs direct | 100 Mbit/s | 500 Mbit/s | 1 Gbit/s | 2.5 Gbit/s |
|---|---:|---:|---:|---:|
| H2 | 99.99% | 99.98% | 99.82% | 99.51% |
| H3 | 99.98% | 99.86% | 99.73% | 75.96% |
| Automatic | 99.96% | 99.95% | 99.77% | 80.46% |

These are source write limits, with small timing variation around 100%.
At 2.5 Gbit/s the controls for H3 and automatic were
74.69% and 75.36% of their own direct run. Both preview routes still
missed the 85% target. The three preview H3 run medians at this rate
were 2,096, 1,935 and 1,830 Mbit/s. Variation between runs exceeds the
small change in the pooled median. H2 passed at each rate.

At 100 ms simulated round-trip time, H3 duplex throughput was
63.94 → 60.59 Mbit/s for one connection and 173.69 → 190.25 for four.
Server queue drops across three runs were 0 → 0 and 196 → 0,
respectively. Single-connection throughput was lower. H2 also recorded
a lower pooled 256 MiB duplex median, although it won two of the three
individual run pairs. These short tests establish no uniform speedup.

The 30-second cases `soak::paced_h2_reference` and
`soak::paced_h3_reference` use 16 bidirectional connections, a 64 KiB
write every 100 ms in each direction, plus short requests. CPU covers
both processes from baseline through drain, including short connections
and cancellation. The denominator is verified long-flow MiB. Each value
is the median of three runs at that load.

| Route | Client CPU ms/MiB | Server CPU ms/MiB | Combined ms/MiB | Reduction |
|---|---:|---:|---:|---:|
| H2 | 3.48 → 3.27 | 3.30 → 2.75 | 6.78 → 6.02 | 11.3% |
| H3 | 9.35 → 8.03 | 16.05 → 9.48 | 25.40 → 17.52 | 31.0% |

The total uses the median of sums. Each new run cost less than the
corresponding control. H2 ranges still overlapped (5.65–7.15 versus
4.45–6.17 ms/MiB). H3 ranges were 25.23–28.43 and 15.43–18.73 ms/MiB.
In a separate three-run comparison
the older H2 runtime at `9a69a40` measured 7.18 ms/MiB against 6.58 at
`0fd8152`. The earlier indication of higher CPU after frame changes did
not reproduce consistently. Keep the existing read size.

### Bursts in both directions

```sh
MAVERICK_BURST_FLOWS=4 cargo test --release --locked -p maverick-cli \
  --features experimental-h3 --test h3_product bulk::concurrent_bursts \
  -- --ignored --exact --nocapture
```

The manual test opens 64 fresh TCP flows per direction on H2, then on
H3. Each flow has a separate loopback target and checks 1 MiB in each
active direction. Each wave uses 1, 4 (default), 16 or 32 concurrent
flows. The timer includes setup, contents and EOF. The test waits for
the server to release capacity between directions, outside the timer.
Across three runs at each of 4, 16 and 32, each build checked 3,456
transfers across the two carriers.

| H3 flows per wave | Download Mbit/s | Upload Mbit/s | Duplex Mbit/s | Server CPU s/GiB | Server QUIC queue drops |
|---|---:|---:|---:|---:|---:|
| 4 | 1,753 → 1,950 | 2,111 → 2,553 | 2,060 → 2,369 | 7.84 → 3.68 | 403 → 0 |
| 16 | 1,751 → 1,823 | 1,912 → 2,246 | 2,074 → 2,211 | 8.32 → 3.96 | 721 → 0 |
| 32 | 1,803 → 1,863 | 2,110 → 2,378 | 2,110 → 2,264 | 8.24 → 3.96 | 184 → 0 |

Rates and CPU are medians. Drops are sums across three runs. All 1,308
old drops were in the duplex phase. The TCP data arrived even then
because QUIC streams can retransmit. This counter also sees other QUIC
traffic in mixed workloads. It cannot measure application UDP loss.

The preview keeps the 256-packet server queue and 64-packet processing
limit. The macOS arm64 server now runs its connection tasks on
one Tokio worker. A second client worker helped concurrent
downloads. The CLI respects `TOKIO_WORKER_THREADS`. Linux and SDK hosts
keep their existing runtime choices. In short trials, gathering more
input at once or adding a fairness lock did not consistently help.
A single server worker can limit CPU parallelism. Test representative
server loads before generalizing to other hardware or deployments.

### Where startup datagrams went

The client now separates local per-target saturation from an admitted
carrier's full queue. With the counters added to the original 32-slot
queue, one of three short mixed runs lost sequence numbers 32 through 39
at the local input. The first datagram reached the target at 32.81 ms.
That run received all 2,000 sends locally, counted eight input drops and
zero carrier queue drops. The other two runs had no gap.

The regression test holds the real TLS exchange until 65 one-byte
datagrams have reached the client. This removes the variation in startup
speed. The original queue dropped 33. Increasing its count limit alone
transferred the problem to the H2 writer, which dropped 32. With the
[bounded handoff](../CONFIG.md#local-connection-report), the first 64
arrive in order and the 65th is rejected at input. A separate test checks
the 32 × 65,507 byte H2 budget, its release on dequeue, and closure.
Only that target's sender waits for H2 capacity. Replies and the
idle timer still run.

Four mixed runs of four seconds each delivered all 16,000 H2 replies,
including a run with a 32.87 ms first target receipt. These exercises
do not guarantee delivery when setup takes longer or a later burst
exceeds either limit.

The performance investigation took 3,152 seconds, including
setup, discarded prototypes, comparisons and process cleanup. Raw logs
remain private. The earlier interrupted long runs stayed closed.

## Matched file transfers

```sh
cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product bulk::transfer_matrix -- --ignored --exact --nocapture
```

The default matrix runs direct TCP, plain forwarding, TLS 1.3 forwarding,
H2 with rustls, ordinary H2, H3 and automatic selection. To narrow it,
set `MAVERICK_BULK_ROUTES=h2,h3`. Set `MAVERICK_BULK_UNCAPPED_ONLY=1`
to omit paced downloads. The manual test has a ten-minute inner deadline.
Use the same test executable and point `MAVERICK_CANDIDATE_CLI` at an
absolute path to compare trusted builds. Keep raw evidence private.

- Direct uses one TCP pair. Each forwarding control uses three. The TLS
  control verifies a temporary localhost certificate with rustls and
  disables resumption. `h2-rustls` also uses rustls at both ends.
  Control relays run in the test process. CLI relays run in separate
  processes and also enforce admission, framing and flow control.
- `bulk_cold` times the first 32 MiB download from a fresh client and
  server after listener readiness. `bulk` times subsequent streams.
  Setup includes the local target listener and connection admission.
  Payload time includes data checks, half-close and EOF. The total rate
  includes setup. Duplex rates add both directions.
- Three interleaved sweeps transfer 8, 32, 128 and 256 MiB in each
  direction, then in both directions simultaneously. Each block carries
  its offset and a direction-specific pattern. A separate fresh pair
  downloads 32 MiB three times at each source rate of 100, 500, 1,000 and
  2,500 Mbit/s. These are application write schedules on loopback.
- `bulk_cpu` differences cumulative CPU seconds from `ps` for each CLI
  and divides by verified GiB after the cold transfer. One uncapped pair
  carries 4.96875 GiB. The report and shutdown counters must confirm the
  selected carrier and actual stream reuse. H2 reuses its first connection
  for all 36 subsequent streams in the uncapped test and all 12 in the
  paced test. For 1.4.0, inspect `h3_pool` for H3 and automatic selection.
  Pre-pool H3 releases opened a connection per flow.

A separate historical control uses the locked quiche version, verified TLS
and its own QUIC flow-control caps. One thread alternates both endpoints
for 64 MiB of raw stream data. It passes each encrypted packet either
directly in memory or through local UDP. This deliberately serial control
excludes the H3 codec and proxy. Its rate cannot predict the concurrent
product's ceiling.

```sh
cargo test --locked --release --features proxy \
  --manifest-path crates/maverick-tests/fixtures/quiche-tls-auth/Cargo.toml \
  --test tls_auth raw_stream::verified_quic_stream -- --ignored --exact --nocapture
```

### The December 12 transfer comparison

Development revision `c7f913a` was measured against `9a69a40` (the
`18b1b68` runtime) on macOS arm64. Both used pinned dependencies and
release mode. The same test executable drove both builds. Three pairs
of runs alternated the order of the two builds. Each fixed carrier and
size has nine observations per direction. Other controls, automatic and
source-limited rates have three observations per cell. All 696 timed
streams and 24 cold transfers completed with verified contents and EOF.

| Uncapped download, Gbit/s | 8 MiB | 32 MiB | 128 MiB | 256 MiB |
|---|---:|---:|---:|---:|
| Direct TCP | 45.66 | 43.15 | 48.85 | 50.21 |
| Plain forwarding | 21.73 | 26.01 | 26.86 | 27.15 |
| TLS 1.3 forwarding | 12.29 | 12.03 | 19.65 | 19.69 |
| H2 with rustls | 12.46 | 13.95 | 13.13 | 11.90 |
| H2 before | 11.24 | 11.06 | 11.21 | 11.20 |
| H2 after | 12.73 | 11.64 | 13.57 | 13.30 |
| H3 before | 1.27 | 1.31 | 1.30 | 1.33 |
| H3 after | 2.03 | 2.06 | 2.04 | 2.06 |
| Automatic after, H3 selected | 2.04 | 2.08 | 2.07 | 2.08 |

| 256 MiB each way, Gbit/s | Upload | Duplex sum | Client CPU s/GiB | Server CPU s/GiB | Combined CPU s/GiB |
|---|---:|---:|---:|---:|---:|
| H2 before | 11.20 | 11.58 | 1.016 | 0.849 | 1.864 |
| H2 after | 13.29 | 13.85 | 0.819 | 0.684 | 1.503 |
| H3 before | 1.61 | 1.74 | 5.955 | 10.039 | 15.994 |
| H3 after | 1.81 | 2.09 | 3.691 | 8.159 | 11.850 |

All cells are medians. CPU covers the full uncapped sweep, with the
sum calculated before taking the median. H2 used 19.3% less CPU per
GiB and H3 used 25.9% less. H2's smaller uploads varied. At 8 MiB they
went from 11.58 to 10.93 Gbit/s and at 32 MiB from 11.98 to 11.85.
The larger file rates do not establish an improvement at every size.

H2's median first setup was 24.90 ms and subsequent setup was 0.43 ms.
H3 recorded 1.30 ms and 1.11 ms. Each H2 run confirmed 36 reused streams.
H3 opened new connections. All six fixed H2/H3 pairs had zero server
packet queue drops in the uncapped sweeps. The automatic run recorded
three. These count QUIC datagrams, not lost application bytes.

| Source Mbit/s | Direct Mbit/s | H2 / direct | H3 / direct | Automatic / direct | Local target |
|---|---:|---:|---:|---:|---:|
| 100 | 99.92 | 99.97% | 99.92% | 99.97% | 95% |
| 500 | 498.77 | 100.00% | 99.97% | 99.91% | 95% |
| 1,000 | 996.82 | 99.89% | 99.79% | 99.69% | 90% |
| 2,500 | 2,461.83 | 100.58% | 82.38% | 82.67% | 85% |

Separate scheduling of very short transfers can put a ratio slightly
above 100%. H3 and automatic missed the 2.5 Gbit/s source target.
Uncapped direct TCP remains much faster. The direct control here uses
larger blocks and excludes setup. Use the [six-route study](#choosing-a-path-for-tcp)
for a comparison that includes setup and uses the earlier workload.

### Why these changes

- The H2 sender writes the frame and gRPC envelope into one buffer.
  That alone barely changed speed. A 65,517-byte unpaced read fits both
  headers in four default DATA frames. It beat the 16 and 32 KiB trials.
  A separate read-buffer experiment and a send-capacity shortcut gave
  inconsistent results. Both were dropped.
- A five-second process sample during a download showed frequent UDP
  send calls on the H3 server. The raw QUIC control reached a median
  8.38 Gbit/s in memory and 0.68 Gbit/s over serial UDP. Each transferred
  64 MiB three times. Sampling identifies a costly operation without
  assigning an exact percentage of CPU time to it.
- On macOS, `quinn-udp` 0.5.16 submits up to 32 ready packets together.
  Each datagram stays at or below 1,350 bytes. A short datagram ends a
  batch. The server shares one 42.2 KiB send buffer across connections.
  Each client socket has its own. Linux retains individual sends. No
  first-party unsafe code or second QUIC transport was introduced.
- The macOS client reads up to 20 KiB per unshaped TCP upload and the
  server up to 64 KiB per unpaced download. The server queue overflowed
  3,035 times with symmetric 64 KiB reads in one uncapped trial. A 24 KiB
  upload looked clean initially, then showed 58 drops in a repeat.
  Batched socket receives raised upload speed and also produced bursts
  of queue loss. Removing or delaying the send lock, changing the
  receive turn from 64 to 16 or 128, and pacing each packet did not
  improve the tradeoff. The selected window caps and authentication
  checks are unchanged.

### Bursts after the macOS change

The 2 MiB test below ran once per direction and delay at `c7f913a`.
All 16 transfers completed with no server queue overflow. H3 delays
actual UDP packets, including ACKs. H2 delays bytes between two local
TCP connections. The latter does not reproduce remote TCP congestion
control. The rates must not be used to rank carriers on a WAN.

| Added round trip | H2 upload / download, Mbit/s | H3 upload / download, Mbit/s |
|---|---:|---:|
| 20 ms | 265.95 / 572.82 | 49.90 / 53.36 |
| 50 ms | 113.53 / 238.50 | 24.39 / 29.35 |
| 100 ms | 62.77 / 151.24 | 13.49 / 16.65 |
| 200 ms | 32.00 / 77.09 | 9.08 / 8.73 |

With 100 ms delay, one four-connection duplex trial at `c7f913a`
recorded 68 server queue drops. The follow-up varied build order and
checked for both loss and completion. Rates are medians in Mbit/s.
Duplex sends a total of 16 MiB in each direction across all connections.

| H3 under 100 ms delay | Before | After |
|---|---:|---:|
| 2 MiB upload / download, three trials each | 18.40 / 17.41 | 17.38 / 16.98 |
| 8 MiB upload / download, two trials each | 32.34 / 34.93 | 34.83 / 40.16 |
| Duplex, one connection, three trials | 86.60 | 84.38 |
| Duplex, four connections, three trials | 173.41 | 194.24 |
| Queue drops across the last two rows | 0 / 0 | 4 / 210 |

Every payload arrived intact. A faster median can coincide with more
retransmission. One-connection and smaller delayed transfers did not
consistently improve. The earlier [window study](#choosing-the-final-receive-window)
also saw intermittent overflow at these caps. Yielding the listener
when backlogged still recorded 44 drops in three four-connection trials.
Capping each batch by quiche's send quantum recorded 449. Neither trial
eliminated the loss, and both slowed some cases. The listener remains
non-blocking and bounded. This is a remaining limitation for bursty
traffic, especially native UDP where retransmission is unavailable.

## Combined local acceptance

Use `./scripts/check.sh load` for a new development need. It builds the
current release-mode CLI once and runs the following groups under one
55-minute clock, with five minutes reserved for cleanup and review.
Check the remaining budget before starting. A timeout or interruption leaves partial
evidence under the ignored `runtime-evidence/` tree. A partial group
does not count as a pass. The wrapper expects Cargo, jq, timeout, ps,
lsof, curl and Python 3. The two external applications contact only
numeric loopback endpoints through the test client.

After all groups pass, `summary.json` in the private output directory
shows CPU time from baseline through drain divided by verified long-flow
MiB. This includes the short requests, cancellation and recovery work.
The summary also reports separate client and server CPU seconds and
three interior intervals. Each interval uses the number of bytes that
started at the generator between sample boundaries. Some may still be
in transit. Use these approximate costs to investigate changes over
time, and the full verified byte total for the overall result.
Peak RSS is the largest sampled sum of both processes. Compare the write
groups and late ticks with the time series in `load.log`. The mixed UDP
counts come from the separate application test. No throughput target is
used to decide whether the run passed.

| Group | Work and evidence |
|---|---|
| Setup | Up to five minutes for the release build. The controller selects exactly one test binary. |
| Sustained | 16 bidirectional flows and short connections. H3 gets 12 minutes, automatic 10 and H2 six. Check bytes, cancellation, drain, idle, exit and restart on each path. |
| Mixed | Three minutes each on H3, automatic and H2. Check independent application replies and sequence-numbered UDP uploads and replies at the endpoints. |
| Recovery | Three cycles of bandwidth changes, queueing, packet loss, blackout, server restart and client process suspension. The bottleneck changes between 24 and 6 Mbit/s with an 80 ms queue. During the slower periods it drops every 157th packet by sequence. |
| Idle | Run both real applications on all three routes, wait two minutes, require idle resource release and fetch again. |

The congestion relay uses a shared service clock in both directions.
The outage test keeps the original stream open. The suspension and
restart cases require fresh connections after the old one becomes
unusable. These checks do not exercise hardware sleep or a physical
network change. The [earlier interrupted run](#owner-requested-stop)
remains closed.

For time-dependent logic the regular suites pass explicit Unix times to
the client selector and both server credential lookups. A new credential
becomes selectable at its start time. The old credential is valid through
the preceding second and is rejected at expiry and later. Replay-cache
tests advance the cutoff, repeat it and move time backwards. Paused Tokio
time exercises connection deadlines without changing the machine clock.

To investigate a change in CPU per MiB without repeating the endurance
pass, the ignored `soak::paced_h2_reference` and `soak::paced_h3_reference`
cases each use 16 flows, 64 KiB writes and four short requests per second
for 30 seconds.
Select one build using `MAVERICK_CANDIDATE_CLI`. Count all control and
candidate runs under the original deadline, including the 15-second idle
period and restart after each sample. This check is distinct from the
uncapped bulk transfer measurement.

### Preview acceptance

The [combined check](#combined-local-acceptance) built 1.4.0-beta.1
locally at `effe034`. This separate product check used the versioned CLI
and its default worker counts. It included no comparisons against older builds.
The previous interrupted runs stayed closed.

| Route | Payload seconds | Long MiB | Short requests | Client / server CPU ms per long MiB | Peak sampled client / server RSS, KiB | Idle descriptors, client / server |
|---|---:|---:|---:|---:|---:|---:|
| H3 | 720 | 14,400 | 2,884 | 6.65 / 7.71 | 24,128 / 24,624 | 11 / 11 |
| Automatic | 600 | 12,000 | 2,400 | 7.48 / 8.28 | 23,488 / 26,240 | 11 / 12 |
| H2 | 360 | 7,200 | 1,440 | 2.76 / 2.22 | 20,064 / 18,528 | 11 / 11 |

All long transfers matched at both ends. The paced groups recorded no
server QUIC queue drops. Automatic admitted all 2,430 pre-restart flows
on H3. The 2,424 with replies match the 16 long transfers, 2,400 short
requests and eight recovery transfers. The other six tested cancellation,
interruption and exit. Each route released all active flows, connections
and pre-authentication reservations at idle and on client exit. Each
then completed eight transfers after a restart. H2 retained one pooled
connection just after restart with no active flow.

The mixed check ran three minutes per route using independent local
applications, bulk traffic and sequence-numbered UDP datagrams.
Each row includes six curl and six Python requests in the TCP total.

| Mode | TCP with reply | UDP sent | At target | At application | Input / carrier queue drops | Server QUIC drops |
|---|---:|---:|---:|---:|---:|---:|
| H3 | 1,453 | 180,000 | 180,000 | 180,000 | 0 / 0 | 0 |
| Automatic | 1,453 | 180,000 | 180,000 | 180,000 | 0 / 0 | 147 |
| H2 | 1,453 | 180,000 | 180,000 | 180,000 | 0 / 0 | 0 |

All 540,000 datagrams received an application reply. H2's first packet
reached the target at 30.96 ms. The [previous pass](#sustained-traffic-on-the-changed-runtime)
lost eight at startup. Server queue drops were previously 6,569 on H3
and 7,018 on automatic. Both automatic runs used H3. The remaining
147 drops show that contention is still possible. One mixed run cannot
show a stable loss rate or an inherent difference between the two modes.

Each interruption lasted one second. The original stream delivered the
waiting bytes 123, 120 and 117 ms after forwarding resumed in the three cycles.
The separate congestion relay deliberately dropped 21 packets per cycle
and discarded 390, 291 and 371 at its rate-limited queue. Those counts
are independent of the server queue. Each cycle also verified fresh
connections after server restart and client suspension. Both external
applications reconnected on all three routes after 120 seconds idle.

The combined controller took 2,511 seconds, including the build.
Review and cleanup brought the total to 2,515 seconds. No test
endpoints remained. These are bounded local results. They do not cover
hardware sleep, network transitions or long-term resource stability.

### Sustained traffic on the changed runtime

The following results precede the 1.4.0-beta.1 scheduling and queue changes.
The release-mode CLI built by the acceptance command matched the
transfer-study executable byte for byte. Every long flow verified
both directions. Each route also verified cancellation and eight fresh
transfers after a client restart. Active flows, connections and
pre-authentication permits reached zero after client exit.

| Route | Payload seconds | Long MiB | Short requests | Client / server CPU ms per long MiB | Largest sampled client / server RSS, KiB | Idle descriptors, client / server |
|---|---:|---:|---:|---:|---:|---:|
| H3 | 720 | 14,398 | 2,880 | 9.47 / 16.85 | 26,736 / 27,680 | 11 / 11 |
| Automatic | 600 | 11,998 | 2,400 | 9.49 / 16.72 | 27,952 / 29,008 | 11 / 12 |
| H2 | 360 | 7,200 | 1,440 | 4.02 / 3.67 | 20,752 / 19,504 | 11 / 11 |

The automatic client reported 2,430 H3 and zero H2 admissions before
restart. The 2,424 flows with replies correspond to 16 long flows,
2,400 short requests and eight recovery transfers. The six others were
cancelled, interrupted or deliberately held across exit. None of the
three sustained groups recorded QUIC packet queue drops. Idle and
client-stop samples had no remaining connections. The H2 pool could
keep one connection again after restart.

CPU differences from baseline to drain include the short requests
and recovery, divided only by verified long-flow MiB. Earlier shorter
16-flow runs at `7773240` cost 29.58 ms/MiB on H3 and 6.06 on H2.
Here H3 cost 26.32 and H2 cost 7.69. The H3 difference is about 11%,
smaller than the 25.9% on uncapped transfers. H2 cost more in this
paced comparison across runs of different lengths. RSS observations
are samples and cannot establish peak use or leak freedom.

The mixed stage offered 1,000 UDP requests per second in ten-packet
bursts for three minutes per mode. Each row verified 1,453 TCP replies,
including six curl requests through SOCKS5 and six Python requests
through HTTP CONNECT. Only aggregate counts were recorded.

| Mode | UDP offered | Accepted locally for forwarding | Reached target | Reached application on return | Local queue full | Server QUIC queue drops |
|---|---:|---:|---:|---:|---:|---:|
| H3 | 180,000 | 180,000 | 180,000 | 180,000 | 0 | 6,569 |
| Automatic | 180,000 | 180,000 | 180,000 | 180,000 | 0 | 7,018 |
| H2 | 180,000 | 179,992 | 179,992 | 179,992 | 8 | 0 |

Every accepted H2 message received a reply, but eight could not enter
a local queue. The two-second preflight also saw eight such drops. The
H2 carrier can transport data reliably only after local admission. The
H3 server counter covers all concurrent QUIC traffic. It cannot be
subtracted from the application's UDP count. Native UDP may still lose
packets. The test checks contents and rejects duplicates, but does not
require zero loss under a burst.

A 12-second comparison saw eight H2 upload drops on the changed build
and zero on the earlier build. We then recorded the first target receipt
and the missing upload positions in ten short trials, four per build and
two on an intermediate H2 build. The earlier build showed the same eight
drops in three of four trials. The changed build showed none in these
four. One intermediate trial had the same gap. Every gap covered exactly
zero-based positions 32–39. First target arrival took 33.2–36.4 ms in
those trials and 30.5–31.7 ms in the others. This is consistent with
the 32-message startup queue filling on the fourth ten-packet burst.
Both versions can encounter it. The report combines local queue-full
sites, so this comparison cannot identify the exact discard site.

In the 12-second H3 and automatic samples the changed server dropped
439 and 108 queued QUIC packets, versus 195 and 54 on the control.
All 12,000 UDP messages per route arrived back at the application.
The bounded queue protects memory, with a continuing cost under bursts.

Three recovery cycles exercised changing delay, one second of complete
interruption, a bandwidth-limited path, server restart, suspension of the
client process and fresh connections after expiry. On the same interrupted
connection the waiting bytes arrived 121, 114 and 120 ms after restoration.
In the separate congestion case, the relay deliberately dropped 20, 22
and 21 packets and discarded 111, 241 and 153 more at its queue limit.
Each connection delivered all five 1 MiB blocks in sequence and completed
a final duplex exchange. The server's own packet queue did not overflow
during those congestion checks.

Two paired 30-second H2 checks, in old/new then new/old order, measured
6.03 and 6.67 ms/MiB on the old build and 7.20 and 6.65 on the new one.
The means were 6.35 and 6.93. Treat this as a possible paced CPU cost.
The samples overlap and cannot establish a fixed regression. An
alternative using full 64 KiB reads produced 7.70 and 7.28 ms/MiB
between two 65,517-byte controls of 6.90 and 8.13. The difference was
too inconsistent to justify changing the read size.

The controller completed all groups in 2,498 seconds, including the
build. All three routes released idle connections, then handled both
external clients again after 120 seconds of inactivity. Including
preflight, follow-up comparisons and process cleanup, the local
acceptance pass took 3,196 seconds under the same one-hour allowance.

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
are milliseconds. This historical build reused the underlying H2 TLS
connection and opened one QUIC connection per H3 flow. Both authenticated
every flow.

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

The same command ran five times at `c7f913a`, using the original timer
and verification loop. No other local builds or load tests were scheduled
during these measurements. Compare to the earlier results with care
because the direct control also changed between runs.

| Route | First open | Open p50 | p95 | Reply p50 | p95 | One file | Four files | Paced |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Direct | 0.33 | 0.10 | 0.15 | 0.18 | 0.25 | 21298 | 21427 | 99.52 |
| TLS 1.3 | 2.32 | 0.78 | 1.16 | 1.03 | 1.40 | 7427 | 19327 | 99.17 |
| H2 | 7.15 | 0.52 | 1.12 | 0.76 | 1.55 | 12876 | 14815 | 99.10 |
| H3 | 3.88 | 1.40 | 1.97 | 1.78 | 2.39 | 2192 | 2155 | 99.12 |
| Automatic | 3.11 | 1.34 | 2.19 | 1.67 | 2.67 | 2199 | 2131 | 99.07 |
| Protected H2 | 13.12 | 0.41 | 1.41 | 0.60 | 1.91 | 6832 | 7984 | 99.26 |

For one 8 MiB file H2 reached 60.5% of direct TCP and H3 reached
10.3%. Both cleared their first local absolute speed targets of 12 and
2 Gbit/s. Both remained below the longer-term 85% challenge.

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

The current fixture runs fixed H3, automatic and fixed H2 in that order.
It also uses curl through SOCKS5 and Python through HTTP CONNECT, once
at the start and every 30 seconds thereafter. Each pair adds two replies
to the earlier TCP count.
The test records the time to the first target datagram and the zero-based
first and last upload sequence numbers missing at the target. If several
packets were lost, this range may contain successful uploads too.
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

The fixed test runs three H3 cycles at the full duration each,
followed by three H2 cycles at one third of the specified duration each.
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

The `pacing` rows describe the load generator. Within each cycle,
`writes` counts starts in both directions and `groups` counts runs of
starts separated by no more than 1.5 ms. A larger gap begins another
group. `over_5ms` counts starts more than 5 ms after the requested tick.
Compare differences between samples alongside CPU time, elapsed time
and `short_flows`. These counters help distinguish evenly timed bursts
from the same amount of data spread across many wakeups. They do not
change the timers. Use the verified final byte totals for throughput.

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

At `becb654` the four local groups reported 1,390 passing executions
and 28 ignored entries, including feature combinations. The local Apple
Silicon archive passed both native smoke checks. The quick start and packaged
exercises restored a generated client file byte for byte. The
installed 1.3.3 comparison passed all 30 cases. These checks used a
developer-built package. Independent installation remains open.

The isolated candidate group spent most of its 384 seconds inspecting
the build tree before and after the tests. On the same local tree a
single macOS scan took 162.12 seconds with `stat` and 2.90 seconds with
streamed Perl `lstat`. Both produced the same digest. The check retains
device, inode, user, group, mode, size, modification time, change time
and path. It also checks the registry and product source as before.
Linux retains its existing command. Savings depend on tree size.

At `6149633`, after the transfer and load changes, the local four-group
check took 595 seconds. Product, rustls, H3 and the isolated candidate
reported 854, 153, 366 and 14 passes. The 1,387 passes and 26 ignored
entries include repeated tests across builds. The separate quick check
took 16 seconds for 120 passes and one SDK example. Later review covered
the macOS-only dependency, replay fixtures and link preview. For Linux and
macOS results against the submitted revision see [PR #171](https://github.com/ilhaformosa/maverick/pull/171/checks).

### Earlier local package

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
  passed static download checks and full inventory checks. This local
  study did not execute the Linux binary.
- The [Quick start walkthrough](QUICKSTART.md) ran in a temporary home.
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
  have different coverage. That earlier study ran locally.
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
Those runs used the counter-based fixture from `305490a`. The current
fixture hashes each second and index into a distinct synthetic input
before timing the lock. The occupancy and expiry checks are unchanged.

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
