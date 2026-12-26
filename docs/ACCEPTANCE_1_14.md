# Maverick 1.14.0 acceptance record

[Stable CLI downloads](https://github.com/ilhaformosa/maverick/releases/tag/v1.14.0) · [Release notes](releases/v1.14.0.md) · [Download manifest](releases/v1.14.0.manifest) · [Installation guide](STABLE_START_HERE.txt)

**What changed.** A cancelled open can release its slot sooner.
Local UDP refusals are distinct from remote failures. Busy Mac H3
connections distribute downloads more evenly. The same comparisons
also show slower replies and lower throughput in some conditions.
Linux application sockets can still overflow. Review the
[native results](#native-package-results), [relay and credential checks](#transport-integration-and-handoff)
and [remaining limits](#scope-and-remaining-decisions).

This record covers the two native CLI packages, the matching Rust
sources and the separate local Menu work. The CLI remains experimental.
The test results below distinguish an observed reply, a correct end
and successful recovery. A passing job alone cannot establish all three.

## Release identity

| Item | Reviewed input |
|---|---|
| [Qualification PR #259](https://github.com/ilhaformosa/maverick/pull/259) | [`2dfc5f56ec5b914e1b5991dbddecc6ad5f97253f`](https://github.com/ilhaformosa/maverick/commit/2dfc5f56ec5b914e1b5991dbddecc6ad5f97253f) |
| [PR checks](https://github.com/ilhaformosa/maverick/actions/runs/51964645085) | First attempt |
| [Reviewed main](https://github.com/ilhaformosa/maverick/actions/runs/51966985772) | [`64a1f5b51a0acbf2308069c209b0857559842fbc`](https://github.com/ilhaformosa/maverick/commit/64a1f5b51a0acbf2308069c209b0857559842fbc) |
| [Publication](https://github.com/ilhaformosa/maverick/actions/runs/51969486799) | Annotated tag `v1.14.0`, object `77dbbaa66cdff90c861e854165e4123ae5fe925d` |

Both revisions have the reviewed tree. The first main run qualified
two platform archives, their two checksum files and two CycloneDX
inventories. The publication job reused those artifacts. The immutable,
non-prerelease entry was Latest at verification. Each public download
matched the corresponding main file byte for byte. The verified GitHub
statement binds the tag object and the six file digests. Each asset was
also verified individually. The single-commit approval was retired.
The unsigned [manifest](releases/v1.14.0.manifest) is in the follow-up
checkout. It requires an independently trusted copy. This check does
not establish a reproducible build or independent build provenance.

| Platform | CLI SHA-256 | Components | Dependency edges |
|---|---|---:|---:|
| Apple Silicon | `c17ad1c745093720bd9b98fe0a0073f5b94fbe1bba873d28cbab263e733eeb81` | 178 | 412 |
| Linux x86-64 | `1262e1411800046bd7cb19a03da4979f77ecc8317279db14f674c85222290ab8` | 180 | 413 |

After accounting for the local package version increase, neither
inventory changed its component set, recorded dependency edges or
the reviewed component license, scope and hash fields from 1.13.0.
The dependency policy ran locally with cached data. Before publication
the release job refreshed RustSec at `bc59f0e1a3b483937cc168f612e1fee83e0216ec` and checked the
five locks (workspace, upstream fixture, candidate fixture, fuzz and
consumer, with 295, 197, 63, 64, 185 dependencies respectively). Both targets and
65 negative inventory cases were checked.

Rust, Swift and Actions analyses were reviewed at the actual PR and
merged revisions. No open finding appeared on either checked ref.
The final main inventory also had no open dependency or secret alert.
Regular Swift archive coverage was 32/41 paths. Analysis results,
open alerts and source coverage are different measures. This review
is not a security audit.

## How the evidence was counted

The baseline inventory checked both platforms' downloads for 1.12.0
and 1.13.0 against their manifests and separately recorded the hashes
of the extracted executables. A review of 60 earlier native jobs
covered 1,968 startup windows. Local studies
identified the input and comparison executable by digest. Original
errors, initial attempts, stopped comparisons and raw samples were
preserved separately from disposable build output. These are local
measurements and hosted jobs. No independent network, other device,
production configuration or personal credentials were used.

[Repaired summaries](https://github.com/ilhaformosa/maverick/pull/251)
separate a fixed case with no requested recovery check from a missing
observation or a failed probe. Replaying four native jobs from the
earlier release gives **270** recovery windows, compared with 258 in
the old summary. Another 22 fixed cases had no separate probe. Each
four-client case can have four independent results. There were 300
recovery results across the 270 windows. The earlier release
record retains the correction. The later
[socket coverage change](https://github.com/ilhaformosa/maverick/pull/257)
was checked against 20 prior jobs with 1,350 recovery windows, 1,500
results and 80 additional receive-capacity controls.

* A complete revision includes 84 Linux and 51 Mac recovery windows,
  93 and 57 results respectively. Seven Linux and four Mac fixed
  windows have no extra recovery probe. Linux has eight additional
  receiver controls. A passing later probe cannot recover an earlier
  missing packet.
* Track numbered application messages, transport loss reports, queue
  rejections and socket drops separately. A shared socket counts once
  within its observation. A missing reading stays unknown. Check both
  planned and actual send times against the same threshold. An on-time
  send and a reply within the busy interval are separate questions.
* For a sustained run with constant payload, a separate flow test checks
  direction, sequence and offset at the same 16-flow, 64 KiB shape
  on H2, H3 and automatic selection. A successful payload comparison,
  a clean end, retained service and successful fresh work each answer
  different questions. An old build without completion counters does
  not receive credit for an unobserved end.

The [local measurement guide](LOCAL_VALIDATION.md) describes the controls.
Only one locally intensive activity ran at a time during comparisons.
Samples include process CPU, write timing, program identity and host
observations. No competing product build was scheduled. Other host
activity was not under experimental control. Temperature and memory
checks at the boundaries cannot exclude interference within a short
transfer. A same-program change above 5% in speed or 10% in CPU, a
supply mismatch above 0.5%, a different short count or a poorly
matched send pattern precludes fine attribution. Correctness failures
remain relevant regardless of machine load.

## Native package results

Each platform exercised 25 prior releases with 30 installation,
interoperability, upgrade and restore cases per release. The six
selected SDK and CLI regression tests passed on both platforms
on both revisions. The two Mac runs each passed 49 Menu tests. The
following table covers the standard windows with recovery probes.
Separate receive-capacity controls are below the table. A late reply
here took over 100 ms from actual send. It still arrived.

| Job | Installed | UDP sent | Missing | Late | Recovery results | H2 download | H2 upload | H2 duplex |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| [Linux PR](https://github.com/ilhaformosa/maverick/actions/runs/51964645085/job/160665570735) | 750 | 1,263,000 | 0 | 0 | 93 | -3.59% | -2.56% | -1.76% |
| [Mac PR](https://github.com/ilhaformosa/maverick/actions/runs/51964645085/job/160665570758) | 750 | 747,000 | 0 | 58 | 57 | +6.43% | -14.77% | -15.90% |
| [Mac main](https://github.com/ilhaformosa/maverick/actions/runs/51966985772/job/160673005570) | 750 | 747,000 | 0 | 6,202 | 57 | +19.66% | +17.07% | +19.01% |
| [Linux main](https://github.com/ilhaformosa/maverick/actions/runs/51966985772/job/160673005586) | 750 | 1,263,000 | 335 | 0 | 93 | -0.35% | -2.44% | +0.13% |

H2 changes compare the two program medians within each job using
all 12 rounds per position across both four-position blocks. All
profiles with default workers had the expected clean endings. Treat
these rates as observations at the measured input order. Review the
[same-program controls](#h2-launch-order-throughput-and-fixed-costs)
before attributing the change to implementation.

The direct Mac comparison below uses the two qualification tasks.
The additional trials vary how the application drains its socket
between blocks. Within each block, the same new program and the same
reader layout run in both positions. Short completions count elapsed
time from actual request start. The busy interval lasts 1.4 seconds.

| Mac program | Windows | All short replies within interval | Median download gap | Within 5% | Within 2% | Short p99 | Over 100 ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| 1.13.0 | 12 | 12 | 17.68% | 0 | 0 | 62.08 ms | 1 |
| 1.14.0 | 12 | 12 | 3.46% | 9 | 2 | 96.33 ms | 3 |
| 1.14.0 reader controls | 24 | 23 | 3.08% | 20 | 7 | 117.46 ms | 15 |

The two jobs show the same improvement in distribution seen in the
[earlier trials](#shared-h3-traffic-and-delivery). They also give
reasons for caution. In **all six** matched four-position blocks the
new program moved less data. Median changes were −4.165% in total rate,
−1.77% in the weakest download, −8.88% in the weakest upload and
+3.84% in combined proxy CPU per GiB. On #258 the total rate had
risen in five of six blocks, with medians of +7.20% for rate and
−8.28% for CPU per GiB. In the #259 reader controls the
median absolute changes between positions within the same layout
were 14.94% in rate and 9.09% in CPU per GiB. These separate trials
measure variation within a layout.
The change in distribution is repeatable. The cost in rate and
response time remains uncertain. A slower short request still counts
if its data eventually arrived.

Across the standard Mac windows both builds had late replies. In one
shared window on main without a forced pause, the new build had
1,818 UDP replies above 100 ms from actual send. Of these, 37
crossed that threshold on the way out, 79 on the return and 1,702
only in combination. The longest gap between short request completions
was 411 ms. Only 16 of 32 finished inside the busy interval.
A different window with eight forced
60 ms pauses and the older program had 3,832 late UDP replies. Keep
these observations separate from each other and from the direct
comparison above. Recovery passed in each case. Neither the
successful probes nor zero missing messages establish timely service
under pressure.

The Linux jobs reported different default application receive
capacities of 1 MiB on the PR and 208 KiB on main. The 335 missing
replies on main had reached the local write. All 15 affected shared
application socket counters were available and their drops matched
the missing messages. Across the 16 additional controls on both jobs,
one shared 208 KiB socket lost another eight replies on the PR. Its
drop count was eight. No gap appeared at 1 MiB or with sixteen
application sockets. These controls identify a limit at the receiving
application. They do not guarantee delivery at either size.

## Transport, integration and handoff

### What the regression tests establish

| Change | What was checked | Boundary |
|---|---|---|
| [TCP lifetime](https://github.com/ilhaformosa/maverick/pull/254) | An H2 reset during resolution frees the only user slot and allows another request. When the local OS reports a socket error during a SOCKS5 or HTTP CONNECT open, the pending operation is cancelled. Rejected SOCKS requests receive one failure reply. | A local half-close can precede a valid response. Eager bytes and the reply must survive. A reset that the OS has yet to report still depends on the existing deadline. |
| Relay completion | H2 and H3 distinguish one-direction FIN, full close, error and premature carrier EOF. Cases include blocked writes, a partially submitted reply and stalled progress during rate limits. WebSocket relay writes have an idle bound. | Receiving bytes or closing a local socket alone does not prove successful relay completion. Compatibility carriers retain their own framing. |
| [UDP and DNS](https://github.com/ilhaformosa/maverick/pull/255) | Legacy UDP control closure during a silent open releases the slot. Interrupted writes cannot append another frame. DNS reply and trailer waits share the deadline. Native and H2 UDP target timeouts after proxy setup reach the CLI report. | A local enqueue is separate from transmission, target receipt and application reply. Immediate shutdown can discard queued packets. |
| Automatic selection | Reuse and a replacement both went silent. The HTTP request ended with 504 within the shared budget. A new request used H2 during cooldown. A later request used H3. Separate checks cover simultaneous SOCKS and HTTP requests and retention of an existing flow. | No migration of an established flow, replay of a failed request, switch after authentication failure or change to the default preference. |
| SDK | WebSocket profiles reject UDP locally. Strict native calls also reject fixed H2 before counting a remote operation. Tests include no connection and reuse of the slot, cancellation of queued sends, interrupted storage and an independent consumer. The example distinguishes local I/O from connection errors. | Ordinary serialized client settings redact secrets. For recovery preserve metadata and protect every referenced credential, including items shared with older revisions. A failed second write can leave a first item to reconcile. |
| [Private handoff](https://github.com/ilhaformosa/maverick/pull/256) | Complete handoffs check the remote endpoint, nonzero remote port and certificate name before writing. A local port of zero remains valid. Optional HTTP CONNECT survives the private generated pair. The CLI reports assigned loopback listeners even at quiet log levels. | The optional listener defaults off. A portable link omits the listener. A successful offline check cannot establish live access. |
| Credential retirement | Two successive rotations and rollback with a retained binary check both retired records. The manual procedure promotes the verified replacement and removes obsolete rotation state before starting again. | An already authenticated session may survive a change on disk. Stop the old service to end it. Rolling back the executable must preserve revocation. |

A separate loopback check on the #258 product used one available
legacy UDP slot, a byte-forwarding endpoint and synthetic data. It
held the setup reply, then either restarted the server behind the
same address, let the wait expire, or closed the local control.
From the attempted send to the next probe the harness measured
169, 1,907 and 2 ms respectively. The restart measurement includes
an explicit 140 ms settling delay. Cancellation included reopening the
local control. Each case delivered the pre-fault echo and both new
messages from the same client. The held message never reappeared. Both restart and expiry
recorded one open failure. A deliberate cancellation recorded none.
Recovery time on another system may differ.

The [integration guide](INTEGRATION.md) covers queue semantics, recovery,
and independent builds. The upgrade exercise uses the previous sample
application's source with the current manifest and lock. It cannot speak
for a downstream application's own dependency lock.

### Generated credentials

`gen-user --output` writes a new private record without echoing the
credential. Checks cover an occupied destination and an incomplete write.
Existing scripts can still explicitly request a generated credential on
standard output by using `gen-user` without a filename. That output is
sensitive. Prefer a fresh file in a protected directory. Saved records,
backups and saved Menu revisions may contain plaintext credentials.

The first public gate for #256 blocked on CodeQL alert 65 for the new
location of the standard-output path. The review matched this particular
flow to the operator-requested output previously reviewed in alert 15.
Alert 65 was individually marked **won't fix**. This is an accepted
exposure risk if the operator records the terminal. It is not a general
exception for logging. Only the failed gate was retried, with the same
commit. The release checks retain the scanner and alert policy.

## Independent client

The final candidate first reproduced two errors with tests added to
the previous implementation. A fixed H2 call to the strict native API
returned `Other` and counted one remote failure before opening a
connection. WebSocket session setup returned `Config`, suggesting a
policy that is invalid for that carrier. The fix selects eligible native
routes before recording remote outcomes. Unsupported calls now return
`Unsupported`. For an eligible profile the missing-policy result is
still `Config`. A real certificate pin failure counts once.

The tests use a single available flow slot. Repeated local rejections on
H2, reliable H2 and WebSocket made no contact with the paired TCP and
UDP listeners. The tests check the connector snapshot and subsequent
closed state. A separate native control retained its live session and
reported local capacity on the next attempt. These checks preserve
strict native behavior even when an automatic profile allows reliable
traffic.

The separate Rust client was built for minimal H2, browser H2 and H3.
The H3 build covered native-only, both automatic policies and permitted
fallback. Each snapshot used the independent lock and six route and
policy combinations. The pre-publication snapshot used the qualified
commit. The post-publication snapshot used the verified tag. Hosted
qualification included the older example's source with the current
manifest and lock, and the current client with both server builds.
This evidence applies to these source combinations. Third-party locks
and arbitrary stored credentials still need separate checks.

## Local Menu and recovery

[Menu changes](https://github.com/ilhaformosa/maverick/pull/252),
[layout follow-up](https://github.com/ilhaformosa/maverick/pull/253)
and [interrupted import](https://github.com/ilhaformosa/maverick/pull/256)
cover the independent app. Version 1.4.0 is a local build. A CLI release
does not install the app or change an existing helper.

* A failed one-time launch followed by a different review requires a new
  confirmation. A free-port retry can retain the same reviewed candidate.
  Cancelling a different link after a failed trial restores the warning
  for the selected session. The latter regression failed before the fix.
* A read failure on first opening the port editor remains visible after
  cancellation. File and pasted-link input can be switched back and
  rechecked. The guide distinguishes checking, running and observing a
  reply on the selected listener. A report export freezes one reading
  and identifies an earlier session. A stopped Activity view no longer
  requests periodic refreshes.
* Tests cover inaccessible current and scheduled credentials, a retained
  older revision, an interrupted copy or move, local-port reuse, child
  loss and final listener release. These are synthetic cases. No real
  credential was read or migrated. A stable signing identity, access
  after an upgrade and recovery with the previous build must be verified
  before real Keychain migration can be considered.

The first change had 29 distinct interaction scenarios. The follow-up
had 30 mapped scenarios within 49 passing tests on main at `35f920f`.
These include model and service checks. They are not 30 independent
user sessions. Two initial attempts to launch a hidden test host were
rejected. Using a nonactivating accessory host let the existing model
and views run offscreen. At a proposed 615 by 480 points, the new split
view asked for 505 points of height with version metadata and 674 when
it was unavailable. Constraining the version label kept the measured
window at 610 by 450 through resize and restoration. The tests also
exercise a long version label and large text. Keyboard shortcuts and
accessibility descriptions were reviewed. Offscreen geometry cannot
verify system chrome, actual focus order or VoiceOver announcements.

### Isolated sessions

The UI study used the same verified 1.13.0 CLI and synthetic profiles.
Two series covered 12 and 8 sessions, 40 local SOCKS5 and HTTP CONNECT
connections and 3,240 echoes. No idle traffic from the client was
observed. Both listeners and the test processes were released. These
measurements preceded the subsequent warning and Activity changes.

| Median of four sessions per position in the second series | Earlier source | Revised layout |
|---|---:|---:|
| Enter the test host, ms | 324.7 | 329.1 |
| Review, ms | 26.7 | 26.7 |
| Start, ms | 54.0 | 58.6 |
| First SOCKS reply, ms | 15.0 | 17.2 |
| First HTTP reply, ms | 2.5 | 1.7 |
| Stop, ms | 48.5 | 47.8 |
| Idle app CPU, % of a core | 0.289 | 0.292 |
| Idle helper CPU, % of a core | 0.032 | 0.031 |
| App interrupt wakeups per second | 2.46 | 2.54 |
| Active app CPU, % of a core | 0.290 | 0.272 |

Order was reversed in paired blocks. The same app in both positions
had idle CPU medians of 0.236% and 0.285%. This variation is too large
to assign small changes to the UI. No large persistent cost appeared
in the short sample. These were local, ordered requests and a hidden
host. They do not predict real launch times, energy use over a day,
independent usability or system sleep and wake behavior.

## Shared H3 traffic and delivery

A download comparison uses the last quarter of streams by opening
order against the first quarter. The tables report the median absolute
difference. A smaller value can hide slower middle streams. The study
therefore tracked the weakest stream, total useful data, upload rate,
CPU and short replies as well. A window with 1,000 messages per target
is a single shared load event, not 16,000 independent experiments.

### Decision on the Mac changes

In 504 archived hosted Mac windows the last quarter was slower in
every one. The signed median was −16.95%. In a separate local archive
all 656 comparable mixed windows outside the fixed controls favored
the first quarter. The median was −16.28%, or −17.36% among 120
same-program windows. In 144 new hosted windows
using the very same 1.13.0 executable in both positions, 143 had the
same sign. The median was −16.16%. This direction was far more stable
than absolute throughput. The [ordering and capacity study](H3_RECOVERY.md#which-streams-wait-on-a-busy-mac-connection)
records opening order, independent task starts, stream count, direction,
missing legs and tradeoffs for the alternatives.

* With 16 mixed streams in 12 local pairs, the median absolute gap
  fell from 12.94% to 1.58%. The weakest download improved by 5.75%,
  below the 10% goal. The median changes of −0.21% in aggregate throughput
  and +0.25% in CPU per GiB were inside same-program variation. The slowest
  one-way result was inconsistent. No general throughput benefit follows.
* In 36 joint startup pairs the gap fell from 11.63% to 1.30%. All
  revised windows were within 5%. Short request p99 moved from 61.55
  to 58.54 ms. None in either position crossed 100 ms from actual send.
  This does not demonstrate the target reductions in slow requests.
* In separate cold-start comparisons a 208 KiB request still missed
  552 messages at the input. An initial 320 KiB request brought 2,441
  such gaps to zero in 16 pairs and 712 to zero in the combined series.
  A separate check of the actual [#258](https://github.com/ilhaformosa/maverick/pull/258)
  commit also found 712 to zero in four pairs, and a gap of 11.85%
  to 1.09% in four fairness pairs. These are repeated forced stalls.
  Their counts must not be added to estimate a normal loss rate.
* The four-client gap remains unresolved. Seven messages between client
  submission and server receipt were missing on the revised build,
  five on the earlier build in a separate trial. Synchronized and
  staggered follow-ups found no gap in 16 windows. No duplicate, wrong-target
  or payload check failed. UDP can arrive out of order. The much longer 205 and 297 ms
  pauses deliberately reached both independent admission limits.
  All 17,427 refusals matched the slot or byte counter. These limits,
  authentication and default carrier selection remain in force.

### Hosted follow-up

The two Mac tasks on #258 provided six four-position blocks of direct
comparisons with 1.13.0. Each side contributed 12 windows, with 32 short
requests per window. The median gap fell from 18.40% to 3.51%, and
seven revised windows were within 5%. Only two blocks completed all
short requests inside every busy interval. Pooled p99 **rose** from
105.78 to 120.38 ms, even though the median of six paired changes was
−13.46%. There were seven requests above 100 ms in each position.
Four in each spent the longest time in setup and three waiting for the
first reply. In additional blocks with the same program and reader
layout in both positions, median absolute variation in short request
p99 was 39%. The selected change addresses service order and input
reserve. The data
do not establish a consistent interactive latency improvement.

One of the additional shared application controls on the Mac PR received
15,497 of 16,000 replies. All 16,000 reached the target and were handed
to the local socket. The maximum interval between replies per target
ranged from 116.6 to 120.9 ms. A system-wide receive-full counter rose by
503. A host-wide count cannot identify the exact socket or explain the
scheduler delay. Linux controls on the two revisions lost 64 replies
on one shared 208 KiB application socket per affected window. The
affected socket counts summed to 64. One 1 MiB socket or sixteen sockets
had no gap. See the [receiver guide](INTEGRATION.md#receiving-many-udp-replies).

## H2 launch order, throughput and fixed costs

The two 1.13.0 qualification jobs had reported Mac download changes of
−16.09% and −25.05%. On six subsequent hosted tasks using **identical**
executables in both positions, 12 four-position blocks of 64 MiB
downloads varied from −37.14% to +55.30%. The median absolute movement
was 14.51% on macOS and 2.61% on Linux. Nine Mac blocks exceeded 5%.
These observations bound our confidence in a short measurement on that
host. They cannot explain every outlier or exclude a platform-specific
regression.

### Matched 64 MiB sequences

Local tests used the verified 1.12.0 and 1.13.0 downloads and an optimized
development build of the product tree in [#258](https://github.com/ilhaformosa/maverick/pull/258).
The first identity guard stopped before collecting samples because a
test build had replaced the executable at the same output path. A
separate verified copy of the intended build provided the input. Each
sequence had 16 fresh pairs of processes, a 64 KiB two-way warm-up,
then three rounds of download, upload and duplex on each connection.
Half the profiles ran the upload first. Blocks used both program orders.
The local evidence is distinct from the downloadable 1.14.0 binaries.

| Change in medians | Download | Upload | Duplex | Initial download before upload | Downloads after a large upload |
|---|---:|---:|---:|---:|---:|
| Identical program in each block | −1.14% | −1.05% | +0.96% | −1.97% | −1.16% |
| 1.13.0 vs 1.12.0 | −1.79% | −2.19% | +0.28% | −5.37% | −0.79% |
| Development vs 1.13.0 | +1.55% | +0.74% | +0.32% | +6.70% | +1.17% |

All 96 profiles completed. Each of the 80 with end counters reported
83 clean endings. 1.12.0 lacks those counters. The historical comparison
was 20.74 to 20.37 Gbit/s. The development comparison was 20.39 to
20.71 Gbit/s. Typical absolute movement in the eight same-program blocks
was 2.03%. Neither aggregate difference establishes a performance change.
The first-download subset is small and sensitive to launch position.

In each of six series after a cooling pause, the first launch also
occupied the download-first position. Its first download had a median
of 10.08 Gbit/s across those six launches. The median of the other
download-first launches of the **same executable** within each series
was 21.10 Gbit/s across the six reference values. In comparisons with
all seven other download-first launches in each series, CPU per GiB
rose by a median 34%, Unix system calls by 75% and context switches by
542%. The first observation stays in the results. Cooling, process
order and host behavior were not independent variables.

A temporary counter build then ran 64 more profiles, alternating normal
and suppressed server receive-window increases. All 32 normal profiles
grew once. The count of bytes read from TCP targets at that point
included the 64 KiB warm-up and, only when download ran first, the
entire initial 64 MiB download. Both held-window series still showed
the slow first launch. Window growth changes the internal state between
rounds. It does not explain the common position effect. The counter build
and its switch are excluded from the product. There is no evidence here
to justify larger windows, a throughput claim or a transport rewrite.

### File I/O and first use

The first series compared the same 1.13.0 program with itself, 1.13.0
with 1.12.0 and a release-profile development build with 1.13.0.
Each comparison used fresh processes, both orders, 256 KiB, 4 MiB and
64 MiB, upload and download, memory and files. Each launch measured a
first transfer, immediate reuse, reuse after a 2 MiB primer and a
request after 500 ms idle. The primed phase used 3 to 32 requests.
The unit of comparison was the process launch or block, never the
number of bytes or requests within one reused connection.

There were 144 initial launches and 2,880 transfers. Only 25 of the 48
conditions had a same-program median difference within 5%. Six signals
in five conditions warranted two more blocks each. These 120 launches
used both orders and all three comparisons. Across the 264 launches the
median change across the 48 conditions was +1.15% for the development
build. Eighteen conditions still had more than 5% same-program movement.
None of the six signals had a longer total in every adjacent comparison.
That limits attribution. It cannot rule out small effects.

| First two series, median ms | In memory | File transfer with setup | Source reads | Writes | Sync | Including preparation and readback |
|---|---:|---:|---:|---:|---:|---:|
| 256 KiB down | 1.21 | 6.04 | 0.02 | 0.06 | 4.71 | 6.25 |
| 256 KiB up | 1.08 | 6.15 | 0.02 | 0.07 | 4.71 | 6.52 |
| 4 MiB down | 2.20 | 11.25 | 0.24 | 0.62 | 5.04 | 11.78 |
| 4 MiB up | 2.15 | 11.27 | 0.24 | 0.63 | 5.06 | 11.79 |
| 64 MiB down | 27.68 | 33.10 | 5.06 | 11.44 | 6.11 | 39.50 |
| 64 MiB up | 27.47 | 32.70 | 5.05 | 11.26 | 6.13 | 38.91 |

The table pools individual transfers only to show where time can go.
Repeated conditions and the primed series carry more weight. It is
unsuitable for a version comparison. The last column includes measured
preparation and readback for each transfer. Source fixture creation
and launching the programs are separate. File work can overlap network
work. The columns cannot be added or subtracted to isolate proxy time.
The longest observed file totals with setup were 23.93, 28.19 and
80.96 ms respectively. All three were on 1.13.0 after idle. This series
did not reproduce the earlier 836.51 ms sync. File durability and
readback checks remain enabled.

In the 256 KiB first upload to memory, all six adjacent comparisons had
a longer transfer component and higher driver CPU. The median difference
in the transfer component was 0.116 ms. This was selected after inspecting
many conditions. In two further blocks (16 launches and 560 transfers),
only one of four comparisons had a longer transfer component. Total time
rose in one of four while the same-program total rose in all four.
Across all ten pairs, the median difference in the total was +0.049 ms
for the development build and +0.086 ms for the same-program control.
This small signal did not hold up. The study retained all 280 launches
and 5,864 transfers including the unfavorable results.

### Pacing and proxy cost

Each uninstrumented test ran 16 bidirectional flows for 30 seconds,
followed by 15 seconds idle, an active client exit and fresh opens.
One comparison used the identical published 1.13.0 program in both
positions, one compared 1.13.0 with 1.12.0, and one compared the
development build with 1.13.0. The 16 KiB controls omit the historical
comparison to keep the same time limit. Each cell uses four launches
in alternating order. The CPU time below is the sum of both proxy
processes over the transfer interval. Driver CPU is separate.

| Write schedule | Trials | Writes | Active milliseconds | Peak writes in a millisecond | Proxy CPU, ms | Driver CPU, ms | Unix calls | Context switches |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Together, 64 KiB | 12 | 9,600 | 1,081 | 32 | 2,785 | 1,864 | 63,860 | 12,115 |
| Staggered, 64 KiB | 12 | 9,600 | 5,646 | 3 | 4,745 | 2,515 | 100,382 | 40,712 |
| Together, 16 KiB | 8 | 38,400 | 3,516 | 32 | 5,301 | 3,555 | 169,485 | 41,400 |

All 32 cases supplied 600 MiB and 120 short requests. Same-program
proxy CPU movement across the two positions was −4.19% with 64 KiB
writes together and −0.68% staggered. Against 1.12.0 the 1.13.0 results
were +8.47% and +3.48%. Driver CPU moved +7.91% and +2.91% in those
comparisons. Against 1.13.0, the development build moved +3.48% and
−15.82%. The corresponding driver changes were +2.81% and −15.34%.
At 16 KiB the development comparison showed +5.71% proxy CPU and
+5.01% driver CPU. Adjacent proxy changes had opposite signs (−0.09%
and +11.44%). For both 64 KiB schedules the proxy and driver CPU correlation was
0.997 within each schedule across all 12 trials. A common change in
host scheduling could affect both. No causal direction follows.

All 32 trials released active flows on exit. Across the three shapes,
from the baseline reading to the first in-load snapshot, combined CPU
medians were 7.3 to 9.7 ms. Over the 15-second idle check the medians
were 4.1 to 4.3 ms. From the snapshot before client exit to recorded
drain took about 97 ms and the restart plus eight new flows about 61 ms.
These intervals include observation and process control. They cannot
resolve small differences in relay shutdown time.

Four separate instrumented trials with the same executable, in opposite
orders, counted successful TCP reads in the relays and polls at the H2
read budget. These counters include opening and recovery, including a
server shared across the restart. The separate restart client is omitted.
With 64 KiB writes, the median successful relay read count went from
10,416 together to 10,753 staggered. The corresponding count of pending
reads below HTTP/2 went from 12,710 to 30,036. A poll is not necessarily
a system call. This evidence points to the cost of scheduling more
frequent work and waiting again. More batching inside the proxy could
delay short replies. There is no measured basis for adding a delay,
changing the default schedule or claiming the low-rate CPU goal.

## Sustained load and recovery

The independent [manual load procedure](DEVELOPMENT.md) ran on
`fcceae9` after the Mac scheduling change and **before** the final SDK
classification change and version update. A release-mode Cargo integration
test used the default features plus H3. The driver and both child
programs were matched to the active files. This is a development run.
The downloadable programs have separate native checks.

| Route | Seconds | Delivered MiB | Short requests | Transfer CPU ms per MiB | Exit to drain, s | Restart and eight fresh flows, s |
|---|---:|---:|---:|---:|---:|---:|
| H3 | 720 | 14,400 | 2,880 | 8.33 | 10.005 | 1.106 |
| Automatic | 600 | 11,997.625 | 2,400 | 9.80 | 0.111 | 1.075 |
| H2 | 360 | 7,200 | 1,440 | 6.19 | 0.098 | 0.061 |

Sixteen concurrent bidirectional transfers shared each setup. With
a separate 100 ms timer per sender, a delayed tick can reduce the
amount offered before the deadline. The automatic run supplied
2.375 MiB less than the nominal 12,000 MiB. The receivers matched
the actual writes. No sampled server packet queue drop was recorded.
Transfer CPU is combined client and server time during the active
interval, including concurrent short work. Different durations and
timing prohibit ranking transports on these three numbers.

Each route kept one flow active at exit. Fixed H3 and H2 deliberately
killed the client. The 10.005 second H3 observation is consistent with
the test configuration's 10-second idle timeout and the earlier
10.004 second observation. The run cannot distinguish two timers set
to the same value. Automatic mode requested an orderly stop. It had
2,430 H3 admissions, no H2 admissions and 2,424 flows with replies.
Six probes included deliberate disruption, one final cancellation
and no recorded failure following a reply. This healthy path is
separate from the silent-replacement check. After each exit the server
reported zero active connections, flows and pending admissions.

The 180-second mixed exercise for each route sent ten numbered UDP
messages per burst, 100 bursts per second. H3 and automatic selection
used native datagrams. H2 used the reliable carrier. For every route,
all 180,000 messages matched at local receipt, queue admission, target
receipt, target reply, local handoff and the receiving application.
There were no queue refusals. Each route had 1,453 actual TCP replies
and 1,453 clean endings, including twelve replies in six application
bursts per route. These checks cover 540,000 UDP messages and 4,359
TCP replies. They do not contradict the much shorter, more heavily
contended experiments above.

All three repetitions of the four congestion, path-change, restart and
suspension scenarios passed. Each mode showed two application flows
before the 120-second idle period and four cumulative flows after
reconnecting. The 56 in-load snapshots showed no memory pressure change
or swaps. The script took 43m48s including the optimized build. The
overall run took 43m55s including preparation, process and artifact
checks. The first process lookup expected a different Cargo directory
layout. Matching the actual parent and both children resolved the
executable identity without repeating the run.

## Delivery and cost

The table includes preparation, local checks, the protected checks on
each available revision and review. #259 also includes the release
workflow and verification of published files. The manifest and the
expanded matrix are a separate post-publication change. The original
qualification compared with 25 prior releases. Future jobs include the
new pin, bringing the count to 26 releases and 780 installation cases
on each platform.

| Change | Main | Product PR and main | Elapsed | Spare |
|---|---|---|---:|---:|
| [First proposal #250](https://github.com/ilhaformosa/maverick/pull/250) | Closed | [17m19s failed](https://github.com/ilhaformosa/maverick/actions/runs/51912658147) | 33m45s | 26m15s |
| [Evidence and isolation #251](https://github.com/ilhaformosa/maverick/pull/251) | [`a610ddb`](https://github.com/ilhaformosa/maverick/commit/a610ddb2d5f61131cf6e14c42710aa1ed598bbf1) | [17m02s](https://github.com/ilhaformosa/maverick/actions/runs/51915494170) / [18m22s](https://github.com/ilhaformosa/maverick/actions/runs/51917315461) | 43m47s | 16m13s |
| [Menu review #252](https://github.com/ilhaformosa/maverick/pull/252) | [`0b540c2`](https://github.com/ilhaformosa/maverick/commit/0b540c2bcc2570b163c5c12625b1ffceb8b790a9) | [17m24s](https://github.com/ilhaformosa/maverick/actions/runs/51919616819) / [18m55s](https://github.com/ilhaformosa/maverick/actions/runs/51921538704) | 41m00s | 19m00s |
| [Layout #253](https://github.com/ilhaformosa/maverick/pull/253) | [`fd8d4b8`](https://github.com/ilhaformosa/maverick/commit/fd8d4b88db0d9d15b995dda7a18c3c7eb206f07f) | [16m55s](https://github.com/ilhaformosa/maverick/actions/runs/51922847378) / [18m07s](https://github.com/ilhaformosa/maverick/actions/runs/51924719300) | 49m15s | 10m45s |
| [TCP completion #254](https://github.com/ilhaformosa/maverick/pull/254) | [`3a8c431`](https://github.com/ilhaformosa/maverick/commit/3a8c4315203fab4497b396ab76e3f914bcd69635) | [17m40s](https://github.com/ilhaformosa/maverick/actions/runs/51926545041) / [18m33s](https://github.com/ilhaformosa/maverick/actions/runs/51928578256) | 54m49s | 5m11s |
| [UDP, DNS and SDK #255](https://github.com/ilhaformosa/maverick/pull/255) | [`0cf38b5`](https://github.com/ilhaformosa/maverick/commit/0cf38b5f52798368b0d25cf53bee73280f98ee20) | [18m20s](https://github.com/ilhaformosa/maverick/actions/runs/51929563402) / [17m12s](https://github.com/ilhaformosa/maverick/actions/runs/51931639321) | 46m45s | 13m15s |
| [Handoff #256](https://github.com/ilhaformosa/maverick/pull/256) | [`35f920f`](https://github.com/ilhaformosa/maverick/commit/35f920fa6f575adf730c3216de81c54e08a604e0) | [23m09s after retry](https://github.com/ilhaformosa/maverick/actions/runs/51932434158) / [19m34s](https://github.com/ilhaformosa/maverick/actions/runs/51935061993) | 51m19s | 8m41s |
| [Socket coverage #257](https://github.com/ilhaformosa/maverick/pull/257) | [`c373a02`](https://github.com/ilhaformosa/maverick/commit/c373a027900b019c65420bb7225cf806dbbc917a) | [17m34s](https://github.com/ilhaformosa/maverick/actions/runs/51936200701) / [18m40s](https://github.com/ilhaformosa/maverick/actions/runs/51938135022) | 49m17s | 10m43s |
| [Mac H3 #258](https://github.com/ilhaformosa/maverick/pull/258) | [`fcceae9`](https://github.com/ilhaformosa/maverick/commit/fcceae970d45390e8aa543b1f96e23fc0706b369) | [17m06s](https://github.com/ilhaformosa/maverick/actions/runs/51951780660) / [17m09s](https://github.com/ilhaformosa/maverick/actions/runs/51953935610) | 49m08s | 10m52s |
| [Local refusal and release #259](https://github.com/ilhaformosa/maverick/pull/259) | [`64a1f5b`](https://github.com/ilhaformosa/maverick/commit/64a1f5b51a0acbf2308069c209b0857559842fbc) | [18m40s](https://github.com/ilhaformosa/maverick/actions/runs/51964645085) / [19m12s](https://github.com/ilhaformosa/maverick/actions/runs/51966985772) | 53m22s | 6m38s |

### Delivery work and first failures

The [first delivery proposal](https://github.com/ilhaformosa/maverick/pull/250)
closed without a merge. Its initial cold, single-job local check stopped
during lint after 384 seconds. That time and exit 143 remain in its
budget. The separate product and delivery groups completed. In the
[first hosted attempt](https://github.com/ilhaformosa/maverick/actions/runs/51912658147)
Linux completed 750 cases. On macOS the upgraded direct H3 server in the
1.6.2 comparison failed to start because the address was in use. Only
510 cases were complete. The holder of the address was unknown. There
was no retry or credit for the missing cases.

[The landed change](https://github.com/ilhaformosa/maverick/pull/251)
keeps live historical tests separate, preserves simultaneous reservations
where needed and records the failed phase. The four Mac H3 suites now
run together in the other native Mac task. Both product CI and release
qualification require them in that job. Independent local product and
offline delivery groups join before the isolated candidate checks.
The historical versions, live rollback, real timeouts, upstream and
candidate checks, separate consumer, SBOM and scans remain required.

A local archive control read a complete header once and extracted the
fields from those bytes. In the paired sample the Mac archive check
fell from 1,782 to 1,278 ms and the Linux archive check from 3,090 to
2,623 ms. Both ran on the Mac. These savings apply to that check only.
Validation still checks the individual bytes, limits and negative cases.
Shared compiler output was reused only between compatible builds.
The executable identity check in the H2 study illustrates why a file
at the expected path alone cannot identify a tested program.

### Swift coverage

Two separate comparisons of regular and expanded extraction on hosted
Mac runners used the same 27 rules and returned zero results per run.
The first [comparison](https://github.com/ilhaformosa/maverick/actions/runs/51921585030)
covered 32 of 41 paths in 783 seconds and 41 of 41 in 890 seconds.
The [follow-up](https://github.com/ilhaformosa/maverick/actions/runs/51940391331)
at `c373a02` took 760 and 1,010 seconds. The expanded pass includes
test and helper sources. These studies did not upload a replacement
analysis or change the regular scanning policy. Path coverage does
not guarantee that every behavior was checked.

### Failed checks before delivery

The elapsed figures include failed local runs and the successful checks
that followed. The retained first failures show different problems.

* Script lint caught redundant arithmetic expansion in #251. The offline
  rehearsal, coverage fixtures and product checks ran with the correction.
* Two hidden host launches stopped before rendering for the layout study.
  Their status is retained separately from the rendered measurements.
* For #254 two assertions initially inspected a task join error instead
  of the relay error. A fixture kept a response handle open until
  timeout. Releasing it allowed the reset to be checked. Lint also found
  an unnecessary mutable binding. A nested temporary path produced an
  empty patch file list in the isolated candidate check. Independent
  temporary placement produced the expected paths. The original checks,
  negative cases and deadlines remained in force.
* For #255 the WebSocket fixture first selected an incompatible TLS
  mode. A non-listening port then timed out before the expected refusal.
  The corrected test used the existing shorter server target deadline.
  Another test read the first SOCKS byte before the report updated.
  It now checks the complete rejection and EOF before reading the
  report. The server slot was also checked while the client and
  blocked resolver were still alive.
* The pre-fix Menu test in #256 reproduced a warning attached to the
  wrong session. Its hosted scanning gate and the action taken are
  described under [generated credentials](#generated-credentials).
* Temporary study guards retained the interrupted ordering comparison
  and the unexpected CLI digest before the H2 study. Neither event
  contributed a passing traffic sample.
* On #259 both pre-fix SDK assertions failed before the correction.
  A local query used incompatible output options. The first tag
  command failed during local reference parsing. After confirming
  there was no remote tag, the explicit reference succeeded. There
  was one publication run. The elapsed time includes both errors,
  the public download checks and the tagged consumer.

### Where delivery time went

We measured from the first local preparation through the hosted PR,
main and review, including failed attempts. The comparison uses eight
merged changes before version qualification. #250 is counted separately
because it did not deliver a main revision. The previous seven include
a release and its later baseline update. A second comparison excludes
both on the earlier side. Workload and local build conditions changed.

| Median | Previous seven, #243–249 | Previous five, #243–247 | Current eight, #251–258 |
|---|---:|---:|---:|
| Complete elapsed | 49m12s | 44m50s | 49m11.5s |
| To initial push | 10m48s | 7m18s | 9m43s |
| Push through review | 37m43s | 37m35s | 38m14s |
| One product workflow | 17m36.5s | 17m20s | 17m53.5s |
| Swift analysis creation | 16m45.5s | 16m36.5s | 17m45s |
| Product job time per pair | 95m39s | 95m39s | 100m46.5s |
| First-pass workflows | 14/14 | 10/10 | 15/16 |

Job time sums parallel execution. It is neither elapsed time nor a
charge estimate. Analysis creation can precede API visibility. In the
16 new runs Swift was the last analysis each time. In nine, it arrived
after both native artifact jobs. Median time to native completion was
16m41s for Linux and 15m50s for the Mac. Median time inside the final
analysis check was 18s. Earlier completion of only the Linux job
would have saved no time in the median run if every other completion
time held. Speeding up one parallel job can shift the wait to another.

The slowest current change took 54m49s, leaving 5m11s. The goals of
45 minutes overall, 36 minutes after push, 17 minutes per workflow,
eight spare minutes on every change, 97% first-pass success and a 10%
worker reduction were **not reached** in this sample. Even excluding
release work, the medians do not show a cost reduction. The archive
microbenchmark does not justify a claim about whole-workflow speed.
Keep the one-hour limit, preserve complete coverage and inspect
phase and scan timings before changing the split again.

## Scope and remaining decisions

This is evidence for an experimental per-application proxy, its Rust API
and one local Mac app. The public files contain only the CLI and its
supporting material. The release check does not establish independent
reproducible builds, security of all deployments, anonymity, or results
on other networks. A stable local data path does not imply fast
recovery under every fault. Credentials retained for rollback need
the same protection as active ones, and retired credentials stay
retired across rollback.

Keep the default transport, origin and certificate checks, connection
limits and best-effort datagram semantics. Do not enlarge every queue
or delay every reply to address one endpoint condition. Revisit the
four-client first messages and delayed short exchanges when a control
can separate process scheduling from a measured handoff. An unobserved
socket remains unknown. Retain the direct, shared and delayed-reader
cases, including the less favorable results.

For a future public Mac app, first establish a stable identity,
cross-build access, revocation-safe upgrade and rollback. Keep the local
client usable without a migration. Keyboard focus, actual screen-reader
use, independent onboarding, long background use, sleep, roaming and
real deployment remain open. Keep consumer compatibility tied to the
documented Rust surface. Other bindings, system routing, remote control
and platform expansion need their own product decisions.
