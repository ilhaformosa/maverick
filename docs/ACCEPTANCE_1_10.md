# Maverick 1.10.0 acceptance record

[Release notes](releases/v1.10.0.md) · [Download checks](DEPLOYMENT.md#check-downloaded-files-before-extraction) · [Mac setup](../apps/macos/README.md) · [Operator guide](OPERATOR.md) · [SDK](INTEGRATION.md)

Maverick remains experimental. Stable describes the distribution channel.
All test proxy traffic stayed on loopback. The
desktop application has a separate local release. No system network
settings, live service accounts or existing user profiles were used.

## What was delivered

The [reviewed change](https://github.com/ilhaformosa/maverick/pull/211)
and [merged revision](https://github.com/ilhaformosa/maverick/commit/a68e509288d6057a68e869c5dbb3573e6ce70048)
passed the product and code scanning checks. The
[main run](https://github.com/ilhaformosa/maverick/actions/runs/50884063266)
qualified native Apple Silicon macOS and x86-64 Linux packages.
The executables, licenses, version and first-use guides in each
[PR archive](https://github.com/ilhaformosa/maverick/actions/runs/50880254564)
matched their main counterparts byte for byte. Source metadata tracks
the actual commit in each archive.

Each platform passed 630 interoperability, installation, upgrade and
restore cases across 21 previous Stable releases. Qualification also
covered the older preview rollback, the independent client with both
servers, stalled H2 readers, shared H3 and credential transitions.

The [tag workflow](https://github.com/ilhaformosa/maverick/actions/runs/50888311061)
refreshed [RustSec](https://github.com/RustSec/advisory-db/commit/068bac9e95e91bee1954a626d600301380d8cbe2),
checked five lockfiles and repeated the inventory gates. The two
CycloneDX inventories contain 178 and 180 components respectively,
excluding the executable. Comparison with 1.9.0 found no external
component, license, hash or dependency edge changes. The one-commit
approval was removed after publication.

All six [downloaded files](https://github.com/ilhaformosa/maverick/releases/tag/v1.10.0)
matched the qualified files byte for byte. Each file passed
`gh release verify-asset`. The verified release statement, annotated tag and [unsigned manifest](releases/v1.10.0.manifest)
agreed. This establishes release membership. Independent build
provenance remains [a separate decision](STABLE_RELEASE_TOOLING.md#build-provenance-review).
Adding 1.10.0 to the retained matrix brings it to 22 versions and 660
cases per platform for the next check.

## User tasks

| Question | Result and evidence |
|---|---|
| Is the program ready? | `doctor` and the full Mac client checked 19 steps. Each transport exercised a rejected login, SOCKS5 TCP, a standalone UDP session, SOCKS5 UDP, HTTP CONNECT and shutdown. H2 also checked the local DNS relay. |
| Can I trust an updated profile? | Four direct paths had eight local trust cases each. Separate protected H2 tests checked inner roots and pins. [Route-specific behavior](../CONFIG.md#which-issuers-are-trusted) stays explicit in the review. Credentials are compared without returning their values. |
| Did the app use the proxy? | The client distinguishes listening, early local refusals, remote admission and first replies. Check the actual request in the application too. The proxy cannot identify which application sent it or certify how that app resolved a name. |
| Can I recover? | An earlier reply remains discoverable after two later start failures. Index repair, explicit re-registration and retry preserve private copies. A reply in history confers no authority to restore an old key. |
| Can I give out replacement access? | The offline operator workflow checked certificate files, the pair and the boundaries of an overlap. [Four service lifetimes](LOCAL_VALIDATION.md#operator-checks-in-development) exercised TCP and UDP before rotation, during overlap, after retirement and after restoration. |
| Can I integrate without internal modules? | The standalone application uses only the public SDK for Maverick types. Tests cover capacity exhaustion, cancellation, half-close, UDP boundaries, shutdown and later refusal. |

### Mac app and upgrade

The native suite ran 19 tests with the packaged CLI. The
[desktop checks](LOCAL_VALIDATION.md#desktop-recovery-and-credential-experiment)
include an interrupted save and a portable revision change that
must preserve the installed file. An unlisted copy once pushed the
header beyond the window. The fixed warning passed a hosted layout
test and a separate smaller dashboard trial with larger default text.
Recovery names and ordinary renames have independent drafts.

A development app with the candidate core rejected a credential from a
different QR export. Replacing just that file enabled a correct review.
On another profile an occupied port led to an explicit temporary start.
The next start used the original port and reported the conflict again.
A new automatic-port revision preserved the original. Both sessions
returned curl requests over SOCKS5 and HTTP CONNECT plus three UDP
replies. The revised QR profile also returned curl and UDP traffic.
Restoring the old QR selection left the proxy stopped and preserved
the newer revision's last reply. All seven TCP addresses and the
server UDP address could be rebound after shutdown.

The final 1.1.0 ZIP was built locally with the downloaded Apple Silicon
executable. Its extracted app matched the packaged program and core,
source record and guide. Both copies passed local signature
verification.
The 1.0.0 app and its ZIP were left untouched. In an isolated library,
the upgrade preserved three profiles and the selected item. The new
app opened stopped and started it with one shortcut.

The installed app passed all 19 local checks, rejected a malformed
credential and accepted a generated handoff with a relative CA.
An independent curl request and three UDP payloads returned via SOCKS5.
An invalid local greeting and an unreachable destination produced
distinct activity entries. Updating the credential and adding HTTP
CONNECT required explicit confirmation. The new revision returned
both curl requests and three UDP replies. Both paths used H3, with
native UDP. The Proxy menu stopped the client.

Restoring the still-authorized original left the proxy stopped.
The last reply still identified the newer revision. Restart warned
about the changed port. A SOCKS5 curl request and three datagrams
returned while the window was closed. Reopening kept both processes,
the same port and fresh timestamps. Quitting stopped the core. All
seven TCP listener addresses and the server UDP address could be
reused. The previous app opened a separate copy of the updated library
with five entries and the expected selection. All client files matched.
The rollback app remained stopped throughout this check.

A visible idle session ran for 30 seconds per version with the same
generated profile. Each GUI used 0.11 CPU seconds and each core 0.01.
Combined resident memory ended near 132 and 134 MiB respectively, up
about 2.5 MiB. One short pair cannot establish long-term resource use.

Credentials remain in owner-only plaintext files. The
[memory store and private pipe](LOCAL_VALIDATION.md#private-credential-handoff)
were test fixtures. No production credential migration or real Keychain
operation took place. The app uses an ad hoc signature. The public assets
contain no notarized Mac app.

The accessibility tree exposed all 19 results, action labels and status
times. Live VoiceOver speech and clicking a crowded system status area
were not tested. The shared menu commands were tested inside the app.

### Independent application

An application outside the source archive used the v1.10.0 tag, its
own dependency lock and the public SDK. The 12 cases covered minimal H2,
browser H2, explicit H3, both automatic UDP policies and an eligible
fallback against the downloaded 1.9.0 and 1.10.0 servers. A second
exercise kept the 1.9.0 application source unchanged. It ran those 12
cases on 1.9.0 and repeated them after moving to the 1.10.0 SDK. Offline
resolution changed just five Maverick packages. Its lock then matched
the new example lock byte for byte. All 36 cases passed. This checks one
documented integration, with no claim about third-party adoption.

## Sustained load and recovery

The local release-mode driver used the reviewed source before merge.
Run `./scripts/check.sh load` on an otherwise idle host to reproduce
the [workload](LOCAL_VALIDATION.md#one-hour-validation-limit).
A single clock included compilation, the following three sustained
segments, three mixed-traffic segments, 12 recovery cases, idle
reconnection and cleanup. The script took 2,535 seconds. Review and
process checks brought the total to 2,574 seconds. All 15 tests passed.

| Mode | Sustained seconds | Short flows | Client and server CPU ms/MiB | Peak sampled combined RSS MiB | Mixed UDP sent / returned |
|---|---:|---:|---:|---:|---:|
| H3 | 720 | 2,880 | 10.46 | 45.25 | 180,000 / 180,000 |
| Automatic | 600 | 2,400 | 9.97 | 49.91 | 180,000 / 180,000 |
| H2 | 360 | 1,440 | 6.62 | 36.59 | 180,000 / 180,000 |

Each mixed phase lasted 180 seconds. The target also received all
540,000 messages. These records showed no queue drops. The system-wide
full-socket counter increased by 171 during this exercise. Other
applications share that counter. No swapping, increase in denied network
allocations or thermal warning was observed at the boundaries. No test
process remained. These observations do not isolate background CPU cost
or predict how the system will behave on another host.

### Delivery under pressure

Keep [older missing datagrams](LOCAL_VALIDATION.md#shared-h3-delivery-and-recovery)
separate from slow replies. Count verified exchanges on both sides of
the actual send boundary and retain scheduling evidence. Each new shared
test uses one outer connection and 16 targets, then verifies fresh TCP and
UDP replies on that connection.

The ten successful workflows for changes 207–211 contained 440
shared trials across both native platforms, comparing both roles.
All 7,040,000 messages received replies. Of those, 23,084 took over
100 ms after the actual send. The first two changes used the earlier
collection format. The table covers changes 209–211 with post-load
checks on the original connection. The two timing columns measure the
same replies from the actual and intended send times. They overlap.

| Server | Trials | Replies / sent | Over 100 ms from send | Over 100 ms from plan | Short TCP completed in window |
|---|---:|---:|---:|---:|---:|
| Unpaused | 72 | 1,152,000 / 1,152,000 | 3,047 | 4,303 | 2,286 / 2,304 |
| Requested pauses of 10–60 ms | 192 | 3,072,000 / 3,072,000 | 8,258 | 8,697 | 6,065 / 6,144 |

All 14 handoff counts matched across the 264 trials. No client or
server queue rejection or recorded transport loss occurred in this
sample. In the 88 release qualification trials alone, all
384,000 unpaused replies returned within 100 ms of actual send.
All 1,546 late replies occurred during tests with requested pauses.
Each of the 264 trials verified fresh TCP and UDP payloads afterwards.

For the
[largest unpaused burst](https://github.com/ilhaformosa/maverick/actions/runs/50870882903/job/157017455303),
the 1.9.0 program recorded 2,652 late replies from send and 3,220 from
plan. Of the first group, 534 had most delay on upload, 20 on return
and 2,098 had combined delays. Only 15 of 32 short requests finished
in the window. All 32 finished eventually. A [60 ms pause trial](https://github.com/ilhaformosa/maverick/actions/runs/50866892327/job/157003424461)
with the candidate produced 4,749 late replies and a 505 ms gap between
short request completions. These measurements show delay clustering.
They do not establish a common cause for the earlier losses. No retry,
fallback or scheduling policy changed.

### Checking H3 upload results

Each 64 MiB comparison used two balanced blocks. Each program ran
four times, with three uploads per run. The table compares the median
of the four run medians against 1.9.0 except for the identical control.

| Apple Silicon check | H3 upload rate change |
|---|---:|
| Local source build | -0.21% |
| [PR package](https://github.com/ilhaformosa/maverick/actions/runs/50880254564/job/157049854699) on its build host | -22.81% |
| Same PR program on the local host | -9.71% |
| Same PR program in both local slots | +2.42% |
| [Main package](https://github.com/ilhaformosa/maverick/actions/runs/50884063266/job/157063015048) on its build host | -6.40% |

Both PR blocks were slower on the local machine (-10.7% and -7.2%).
Their combined upload CPU costs rose by 10.8% and 5.7%. The two
Mac blocks on main diverged (+22.8% and -29.8%). The check on main
also saw a 17.5% higher H2 download rate. Comparing different hosted
machines cannot establish the size of a version effect.
On Linux the [PR run](https://github.com/ilhaformosa/maverick/actions/runs/50880254564/job/157049854681)
measured -4.02% and [main](https://github.com/ilhaformosa/maverick/actions/runs/50884063266/job/157063015062)
measured +2.20% on H3 upload. The delivery checks passed on both.

A targeted local comparison used the verified PR program and the
published 1.9.0 program. Four balanced blocks of 1 GiB uploads measured
+5.09%, -13.78%, +2.15% and +1.25%. The paired change was -1.61%
with a nominal 95% interval from -14.66% to +13.44%. Combined CPU cost
per GiB changed by +1.32%. The same PR program in both positions
measured +6.58% over another four blocks. Background load and variation
in the direct reference limit inference. The 64 MiB result deserves
attention if it recurs. These checks cannot establish a sustained
throughput change or equivalence. No transport setting changed.

### Checking a possible H2 regression

The local installation check against 1.9.0 showed a 6.05% lower
64 MiB download median on one Apple Silicon comparison. A separate
check used two balanced blocks with identical 1.9.0 programs and two
with 1.9.0 and the candidate. Each block used both programs twice.
Every transfer verified its payload. No buffers or defaults were tuned.

| H2 task | Same 1.9.0 program in both slots | Candidate vs 1.9.0 |
|---|---:|---:|
| 1 GiB download | -3.02% | +0.63% |
| 4 GiB download | -5.64% | +1.24% |
| 1 GiB upload | -1.88% | -1.49% |
| Duplex | -0.80% | -0.26% |

The 4 GiB rate medians were 20.36 and 20.61 Gbit/s. All four rate
changes fell within the respective repeat gaps. The copy reference
varied by 17–21% and background programs remained active. Two blocks
give no confidence interval. The larger downloads did not reproduce
the initial slowdown. The 64 MiB observation remains in the record.
The [earlier throughput and low-rate CPU limits](TRANSPORT_COSTS.md)
remain open. No version-wide speedup is claimed.

## Development cost

The warm local quick checks for the operator and SDK changes took 7
and 4 seconds. Their full checks took 401 and 349 seconds. The release
version change required recompilation. The quick check took 22 seconds
and the full groups took 438 seconds (191 product, 35 rustls, 112 H3,
86 alternate backend and 14 Mac). The earlier 11 and 619 second
measurements remain in the [timing record](LOCAL_VALIDATION.md#timing-and-review).
The 10-second quick and 600-second full targets depend on build state.

The following figures cover the five product changes through release
qualification. Workflow duration runs from GitHub creation through
completion for each successful revision. The last column starts at the
first push and ends after checking the merged revision, its scans and
the package results. It includes the failed attempt on change 210.

| Change | PR run in seconds | Main run in seconds | Total seconds |
|---|---:|---:|---:|
| [Client and trust](https://github.com/ilhaformosa/maverick/pull/207) | [1,616](https://github.com/ilhaformosa/maverick/actions/runs/50837688545) | [1,437](https://github.com/ilhaformosa/maverick/actions/runs/50843167094) | 3,144 |
| [Mac app](https://github.com/ilhaformosa/maverick/pull/208) | [1,420](https://github.com/ilhaformosa/maverick/actions/runs/50848222031) | [1,226](https://github.com/ilhaformosa/maverick/actions/runs/50852934808) | 2,753 |
| [Operator and H3](https://github.com/ilhaformosa/maverick/pull/209) | [1,094](https://github.com/ilhaformosa/maverick/actions/runs/50857319590) | [1,181](https://github.com/ilhaformosa/maverick/actions/runs/50860849028) | 2,330 |
| [SDK and workflow](https://github.com/ilhaformosa/maverick/pull/210) | [1,226](https://github.com/ilhaformosa/maverick/actions/runs/50866892327) | [1,387](https://github.com/ilhaformosa/maverick/actions/runs/50870882903) | 3,367 |
| [Release](https://github.com/ilhaformosa/maverick/pull/211) | [1,181](https://github.com/ilhaformosa/maverick/actions/runs/50880254564) | [1,270](https://github.com/ilhaformosa/maverick/actions/runs/50884063266) | 2,564 |

The workflow median was 20 min 48 s. Three of ten took at most
20 minutes. The total median was 45 min 53 s. Two of five finished
within 45 minutes. The longest took 56 min 7 s including correction
and review. Both median goals remain open. The historical package
and operating checks cost a median 327 s on Mac and 385.5 s on Linux.
Upstream H3 checks took 259 and 201.5 s respectively. Dependency
restoration took 85 and 69.5 s. These are overlapping job components,
so the sum does not measure elapsed workflow time.

The [first run of change 210](https://github.com/ilhaformosa/maverick/actions/runs/50864671334)
failed on both native jobs. The two jq versions grouped a binding
differently after a boolean condition. The fix moved the binding before
that condition. The corrected check accepted recorded samples and rejected a
damaged sample under both 1.7.1 and 1.8.1. CI now checks the fixtures
before the expensive Mac build and early in the Linux harness. The
failed Mac attempt produced 22 additional shared trials. All 352,000
replies arrived, 97 after 100 ms. These are outside the paired table.
No failure was cleared by retrying an identical revision.

## After publication

[Change 212](https://github.com/ilhaformosa/maverick/pull/212)
added the published 1.10.0 baseline. Its PR checks passed 660
installation and recovery cases per platform. Both executables matched
the respective 1.10.0 downloads byte for byte. On Mac the median 64 MiB
H2 download rates differed by 20.45% between slots even with identical
programs. This illustrates the variation on a shared host.

Keep these later [Mac measurements](https://github.com/ilhaformosa/maverick/actions/runs/50892571436/job/157092489058)
separate from release qualification.

- With requested 20 ms pauses, all 16,000 messages reached their targets.
  The server sent 16,000 replies. The client received 15,920 and the
  server reported 80 lost datagrams. The receive-buffer counter for the
  whole host rose by 15. Neither endpoint reported a full application
  queue. All short requests finished in time. Both recovery probes passed.
- In an unpaused four-client test, 3,999 of 4,000 messages reached the
  targets and returned. The first client reported 1,000 datagrams sent.
  The server received 999 from it. The client transport recorded 11
  losses. Only one application message was missing.
- A [Linux throughput control](https://github.com/ilhaformosa/maverick/actions/runs/50892571436/job/157092489054)
  recorded two server socket drops with a single worker on each side.
  The default configuration showed none.
- A local control with the downloaded Mac program in both positions
  returned all 352,000 shared messages and all 8,000 in the four-client
  windows. The hosted losses remain unexplained.

The [merged check](https://github.com/ilhaformosa/maverick/actions/runs/50896506911)
completed the Linux matrix, the variant builds and all three code
analyses. The Mac H3 step stayed active for over 26 minutes before the
stop request. The remaining Mac steps in 11 earlier successful runs
took at least 621 seconds. Less time remained in the combined one-hour
budget. The workflow was cancelled. The Mac job had no downloadable
log, so its last command and the reason it stopped advancing are unknown.
The earlier PR and original release results remain separate from this
incomplete run. See the [H3 checks](DEVELOPMENT.md#diagnosing-a-stalled-h3-check).

## What remains unknown

Independent users, independent devices, real networks, long-running
field behavior and hardware power transitions remain unverified.
The local drills provide no evidence of product adoption. Keep explicit
application routing, current authentication, H2, H3 and automatic policy.
Use the [decision criteria](../ROADMAP.md#what-would-justify-more-work)
before making a wider change.
