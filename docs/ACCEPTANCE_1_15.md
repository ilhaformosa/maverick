# Maverick 1.15.0 acceptance record

[Stable CLI downloads](https://github.com/ilhaformosa/maverick/releases/tag/v1.15.0) · [Release notes](releases/v1.15.0.md) · [Download manifest](releases/v1.15.0.manifest) · [Installation guide](STABLE_START_HERE.txt)

This release keeps unsent packets during one idle-session handoff and
returns H2 capacity after a reset during an upstream wait. It also
adds per-run loopback port selection and offline checks for changed
certificates and lost client files. See [recovery](#recovery-in-ordinary-use)
and [operator checks](#handoffs-and-retirement).

**Heavy traffic can still cause delays and missing datagrams.**
The [native results](#native-package-results) count missing messages
separately from new work after load. The [four-client investigation](H3_RECOVERY.md#short-requests-and-four-clients-after-1140)
does not establish a general fix. Maverick remains experimental.

## Release identity

| Record | Revision |
|---|---|
| [Qualification PR #271](https://github.com/ilhaformosa/maverick/pull/271) and [checks](https://github.com/ilhaformosa/maverick/actions/runs/52054677726) | [`9081569cf088b5f3d499340db8dddf704dd72cb8`](https://github.com/ilhaformosa/maverick/commit/9081569cf088b5f3d499340db8dddf704dd72cb8) |
| [Qualified main run](https://github.com/ilhaformosa/maverick/actions/runs/52056472895) | [`b8c1d2ee448d08653c017edd1c097283f2eb282e`](https://github.com/ilhaformosa/maverick/commit/b8c1d2ee448d08653c017edd1c097283f2eb282e) |
| [Publication](https://github.com/ilhaformosa/maverick/actions/runs/52058439724) | Annotated tag `v1.15.0`, object `00f1621f6456f24faa6a0ac17adc548eb2923536` |

The two commits have the same tree. Both product runs passed on
their first attempts. Publication reused the two native archives,
checksum files and CycloneDX inventories from the qualified main run.
All six public downloads matched byte for byte. GitHub's release
statement covered the tag object and the six file digests. Each
individual asset was verified as well. The immutable entry was
Stable and Latest at verification. The one-commit approval was retired.

The unsigned [download manifest](releases/v1.15.0.manifest) was added
after the tag. Use a trusted copy of that checkout. The statement and
the manifest alone cannot establish reproducible builds.

| Platform | Executable SHA-256 | Components | Dependency edges |
| --- | --- | ---: | ---: |
| Apple Silicon | `05e7f4f02db1ab1f98515b2218cf630cba46bdc068aec39d0b8ae81a932c498a` | 178 | 412 |
| Linux x86-64 | `da63717c19007c138703d75ca699d46a7ff296e025013e826fa8f1a23917a268` | 180 | 413 |

The component sets, external versions and dependency edges match
1.14.0 on each target after accounting for local version changes.
The dependency checks covered cached and refreshed advisories and
both platform inventories. The release job refreshed RustSec at
`3efcfee55d810116c8a14adfd04077b56cf006b0`. The workspace lock covered 295
dependencies. The upstream fixture, candidate fixture, fuzz and consumer
locks covered 197, 63, 64 and 185 respectively. The policy check
reported eleven unused allowed licenses and three unused license
exceptions.

Rust, Swift and Actions analysis results were checked at the PR and
the merged commit. Neither ref had an open code alert. No open
dependency or secret alert appeared in the main review. The Swift
archive includes 32/32 required paths and 32/41 Swift paths in
total. The nine other paths were tests or standalone tools. A separate
[expanded Swift check](https://github.com/ilhaformosa/maverick/actions/runs/52024818440)
on the earlier 60aaf0de revision included all 41 paths and found no
results under 27 rules. Its coverage applies to that revision. Neither archive coverage nor
an empty open alert list establishes a complete security audit. Keep the [credential precautions](../SECURITY.md)
for existing terminal output and protect private files.

## Native package results

On both systems and on both revisions, the installations covered all
26 previous Stable releases, with 30 combinations per version. Keep
an original transfer separate from the next one after load. Retained
sessions, fresh connections, release of resources and packet delivery
are also separate observations.

The timed rows include references and development builds, deliberately
paused servers, and same-program controls. Some Linux cases use explicit
worker settings. **Missing** counts original numbered UDP messages
without a reply in the receiving application. **Late** counts replies
over 100 ms after actual send. **Fresh pairs** counts new TCP and UDP
checks. A four-client window has four pairs. The last two columns refer
to short TCP exchanges completed after the load interval and exchanges
taking over 100 ms, respectively. These categories can overlap.

| Job | Installed | Windows | UDP sent | Missing | Late | Fresh pairs | Short TCP | After load | Over 100 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| [Mac PR](https://github.com/ilhaformosa/maverick/actions/runs/52054677726/job/160953646982) | 780 | 51 | 747,000 | 0 | 45 | 57 | 1,632 | 0 | 12 |
| [Linux PR](https://github.com/ilhaformosa/maverick/actions/runs/52054677726/job/160953647044) | 780 | 84 | 1,263,000 | 0 | 0 | 93 | 2,688 | 0 | 0 |
| [Mac main](https://github.com/ilhaformosa/maverick/actions/runs/52056472895/job/160959427593) | 780 | 51 | 747,000 | 0 | 6,758 | 57 | 1,632 | 37 | 32 |
| [Linux main](https://github.com/ilhaformosa/maverick/actions/runs/52056472895/job/160959427607) | 780 | 84 | 1,263,000 | 0 | 0 | 93 | 2,688 | 0 | 0 |

* The PR Mac job had 29 late replies in the four-client candidate
  window and 16 in a reference window with imposed pauses. No
  original was missing. The four-client observation included 16,272
  retransmitted stream bytes. Stream retransmission and missing
  datagrams are different counters.
* In the main Mac job, 6,664 late replies were in windows with
  repeated server pauses. Of these, 6,299 occurred with 1.14.0 and
  365 with the candidate. The other 94 were in a same-program
  automatic H3 window with separate application sending and reading.
* All 37 short TCP completions outside load were in the Mac main
  pause cases. Of these, 21 were on 1.15.0 and 16 on 1.14.0. All
  completed. With 60 ms requested, the longest short exchange was
  435.9 ms in one reference window. In one 1.15.0 window only 19/32
  finished during load and the longest took 243.0 ms. A second
  1.15.0 window had no late UDP replies but eight TCP completions
  after load. Actual pauses vary. One requested 10 ms pause was
  observed at 46.0 ms. These positions cannot establish a speedup.

### Timed work on the released revision

The main jobs include the preceding version as a reference. The
table separates the deliberately paused windows from shared traffic
without a pause. The first delay count refers to UDP. The final
three columns pool individual short TCP exchanges by type of work,
from actual start to completion, in milliseconds. Small samples
can make the 99th percentile equal to the maximum.

| Host | Timed work | Windows | Sent | Missing | UDP late | Fresh | Short TCP | Outside load | P95 ms | P99 ms | Max ms |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Mac | 4 clients | 2 | 8000 | 0 | 0 | 8 | 64 | 0 | 25.697 | 29.832 | 29.832 |
| Mac | 1 client | 2 | 2000 | 0 | 0 | 2 | 64 | 0 | 14.574 | 17.616 | 17.616 |
| Mac | After a delay | 1 | 1000 | 0 | 0 | 1 | 32 | 0 | 12.409 | 13.481 | 13.481 |
| Mac | Shared | 6 | 96000 | 0 | 0 | 6 | 192 | 0 | 54.572 | 103.205 | 111.123 |
| Mac | Paused | 16 | 256000 | 0 | 6664 | 16 | 512 | 37 | 98.155 | 164.282 | 435.948 |
| Mac | Startup | 24 | 384000 | 0 | 94 | 24 | 768 | 0 | 65.569 | 97.472 | 128.323 |
| Linux | 4 clients | 2 | 8000 | 0 | 0 | 8 | 64 | 0 | 8.95 | 9.713 | 9.713 |
| Linux | 1 client | 2 | 2000 | 0 | 0 | 2 | 64 | 0 | 3.142 | 4.3 | 4.3 |
| Linux | 4 clients, set workers | 1 | 4000 | 0 | 0 | 4 | 32 | 0 | 7.376 | 8.307 | 8.307 |
| Linux | After a delay | 1 | 1000 | 0 | 0 | 1 | 32 | 0 | 3.081 | 3.098 | 3.098 |
| Linux | Shared | 6 | 96000 | 0 | 0 | 6 | 192 | 0 | 6.557 | 8.141 | 8.777 |
| Linux | Paused | 16 | 256000 | 0 | 0 | 16 | 512 | 0 | 50.377 | 77.618 | 83.815 |
| Linux | Startup | 56 | 896000 | 0 | 0 | 56 | 1792 | 0 | 7.726 | 8.922 | 14.901 |

### Fixed transfers and receiver limits

The fixed-byte pressure cases have no extra recovery probe. The
numbers below count successful sends, target reads and application
replies. Verify all three. The short-request count is the number
completed during load out of the total issued.

| Job | Fixed windows | UDP sent | At target | At app | Short in load |
| --- | ---: | ---: | ---: | ---: | ---: |
| Mac PR | 4 | 4,000 | 4,000 | 4,000 | 128/128 |
| Linux PR | 7 | 7,000 | 7,000 | 7,000 | 224/224 |
| Mac main | 4 | 4,000 | 4,000 | 4,000 | 128/128 |
| Linux main | 7 | 7,000 | 7,000 | 7,000 | 224/224 |

The separate Linux controls use the same executable at different
application receive capacities. Each column represents 32,000
original messages, over two windows per job. Entries are missing
replies. An affected shared socket counts once per window. Readings
on untouched sockets are not inferred from those on affected ones.

| Job | One 208 KiB | One 1 MiB | 16 × 208 KiB | 16 × 1 MiB | App drops | Fresh pairs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Linux PR | 17 | 0 | 0 | 0 | 17 | 8 |
| Linux main | 1 | 0 | 0 | 0 | 1 | 8 |

In each Linux job a single small shared socket accounted for all
missing replies. Every original had reached the target and had
been sent to the application socket. Its reported drop count matched
the shortfall. All four measured proxy socket-drop counters stayed
at zero in those windows. The larger shared socket and separate
sockets had complete replies. This does not establish that a size
change would fix another application. Keep draining the socket and
measure at the receiving endpoint.

### Fixed-volume profiles

For the default worker settings below, each program and protocol
completed four positions with three transfer samples per position.
Each position verified 768 MiB and ended cleanly. Changes in transfer
rate are relative to the 1.14.0 median of 12 samples in that job.
CPU changes use the four per-position costs per GiB. Keep those
observations separate from the receiving application and fixed
worker studies. A positive CPU change means more computation.

| Job | Protocol | Download | Upload | Duplex | Client CPU/GiB | Server CPU/GiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Mac PR | H2 | +6.47% | +3.96% | -5.86% | +2.39% | +3.20% |
| Mac PR | H3 | +10.58% | -7.62% | -7.19% | -0.69% | -0.02% |
| Linux PR | H2 | +1.35% | +4.33% | +3.29% | +2.13% | -5.41% |
| Linux PR | H3 | +5.02% | -0.90% | +0.54% | -2.99% | +1.43% |
| Mac main | H2 | -10.98% | -0.76% | +0.53% | +8.40% | +8.21% |
| Mac main | H3 | -2.80% | -3.50% | +0.90% | +5.70% | +4.77% |
| Linux main | H2 | +0.57% | +10.33% | -2.06% | +0.79% | +4.14% |
| Linux main | H3 | +0.94% | -2.81% | +3.25% | -0.53% | +0.00% |

The H3 upload median was lower in both jobs on both platforms.
Retain that observation. The preceding development jobs had
[+36.49%](https://github.com/ilhaformosa/maverick/actions/runs/52045887335/job/160925647409)
and [−24.07%](https://github.com/ilhaformosa/maverick/actions/runs/52047618136/job/160930945728)
for Mac H3 upload. The two release-source Mac jobs also disagreed
on H2 download. No worker-count, flow-credit or stream-order
experiment was adopted.

The jobs share hosted resources. Launch order and conditions during
a run can change the numbers. These results do not establish a general
speed gain. See [controls and interpretation](LOCAL_VALIDATION.md).

## Sustained load and recovery

The full local load check ran once on [42d5e5f3](https://github.com/ilhaformosa/maverick/commit/42d5e5f3d93bf2208df6540e494deed582e78798)
before the release version change. The release qualification retained
the product and load-test sources. This was a fresh optimized
development build. It used the pre-release workspace version string
1.14.0. The published packages were checked separately on their native
hosts. The load command took 2,595 seconds including compilation.

| Configuration | Seconds | MiB received | Short requests | Write starts over 5 ms late | CPU ms/MiB | Peak resident MiB |
|---|---:|---:|---:|---:|---:|---:|
| H3 | 720 | 14,398.0625 | 2,880 | 271/230,369 | 5.75 | 48.91 |
| Automatic | 600 | 12,000 | 2,400 | 81/192,000 | 6.14 | 48.03 |
| H2 | 360 | 7,200 | 1,440 | 129/115,200 | 5.15 | 39.72 |

Each exercised 16 long transfers with 64 KiB blocks. Receivers got
all bytes written. H3 offered 31 fewer blocks than a nominal 20 MiB/s
for the full interval. The late count above refers to generator timing.
CPU includes the client and server between the initial and drained
observations. Peak memory is the maximum sampled sum for both
processes. No other heavy job was scheduled alongside this test.
Observed memory pressure stayed normal. A single run on a shared
host cannot establish a speed or energy change.

In automatic mode all 2,430 admissions used H3. The 2,424 flows with
replies and six fault probes were accounted for separately. There
was one cancellation and no recorded failure after a reply. An
orderly close by itself does not confirm a reply. For each route,
active flows, connections and pending authentication all reached
zero after stopping the client. Fresh work succeeded on restart.

Each route also carried 180 seconds of concurrent traffic. The
application received all 180,000 numbered UDP replies and 1,453 TCP
replies per route. The latter included 12 from separate curl and
Python processes using local test targets. Both H3 cases used native
UDP. H2 used compatible reliable delivery. No measured queue overflow.
These results apply to the paced workload. They do not replace the
burst observations.

Three rounds covered congestion, path changes, server restart and
client suspension with remote idle expiry. Separate SOCKS5 and HTTP
CONNECT application requests were repeated successfully on every
route after 120 seconds idle.

## Workflow changes and failures

The [Linux job assignment](https://github.com/ilhaformosa/maverick/pull/261)
moved four groups of H3 checks to the job with more headroom. Each
group still runs once per system. The local check runs release
fixtures alongside other checks and waits for both results. A failed
product check now stops before those fixtures start.

A reused test executable had also tried to read files from an earlier
checkout. The tests now use the active Cargo package directory. The
same binaries rejected missing fixtures and passed with the expected
inputs in a different checkout.

An [earlier Linux run](https://github.com/ilhaformosa/maverick/actions/runs/52012135052)
failed to observe the expected busy HTTP port in a readiness test.
The rustls check now runs its seven GUI readiness cases in sequence.
The revised job passed. The earlier failure point is unknown. A
separate local H2 rotation exercise failed to report readiness on its
first start. Its unchanged test group passed on the next attempt. The
cause remains unknown.

An [earlier run](https://github.com/ilhaformosa/maverick/actions/runs/52045024111)
of the consumer change failed inside the release fixtures. The first
message lacked the failing assertion. A new diagnostic reports only
source line numbers. The original failure remains unexplained.
The revised checks passed without changing the assertions. The two
qualification runs for 1.15.0 required no retry. Including review and
cleanup, release qualification took 47 minutes and 17 seconds. The
[separate supply-chain job](https://github.com/ilhaformosa/maverick/actions/runs/52054677737)
checked both target graphs and 65 rejection cases.

The independent example ran against both the candidate and the
previous published server on each native host. The 1.14.0 application
source also built with the new SDK and ran against the candidate.
It retains the earlier application's narrower coverage. The exact
main revision and the annotated tag were each exported into a fresh
local application using the locked dependencies. Both covered three
builds, six route and policy combinations per server, two sets of
seven restoration states and checks for mismatched records. The
servers for those local application checks were a development build
of 1.15.0 and the published 1.14.0 program.

## Recovery in ordinary use

[Two changes to resource lifetime](https://github.com/ilhaformosa/maverick/pull/262)
cover different paths.

* A SOCKS5 association can outlive its session with an individual
  UDP destination. The old H2 client lost a numbered request while
  waiting for that destination to close. The replacement hands off
  unsent messages in the same bounded queue. A cut session counted
  two discards. The exercise kept another destination active, checked
  the original control association and verified new replies. H3 and
  automatic selection were checked after a confirmed drain. These
  cases do not establish the behavior of every UDP path.
* With a single slot available, a cancelled DNS, one-shot UDP or legacy
  UDP request could retain it past an 800 ms observation. In the local
  checks the replacement released it within 0.4 ms after cancellation.
  The same connection accepted another request. A normal half-close
  could still get its reply. A late response to the previous request
  could not confirm the new one. These observations are not time limits
  on a remote server.

The [listener observations](https://github.com/ilhaformosa/maverick/pull/263)
preserve the automatic choice for an admission or failure on the
corresponding request. A [silent or invalid local handshake](https://github.com/ilhaformosa/maverick/pull/267)
can predate observation and end during a successful new request. Do
not attach it to the new request number. Authentication and certificate
failure still stop the attempt. A new request after an interruption
does not repair or replay the earlier one.

## Handoffs and retirement

Use [the operator guide](OPERATOR.md) to check a certificate at the
planned change time and review each known client. The
[updated commands](https://github.com/ilhaformosa/maverick/pull/266)
allow an offline check for a lost client's authorization. Compare the
proposed service configuration with the one that actually granted
access. The comparison requires exactly one removal, preserving
other accounts and their policies. It cannot enumerate unknown
credentials, close existing sessions or apply an update.

In isolated checks the service refused retired material, accepted
the unaffected account and accepted newly issued access. Returning
to an earlier executable with the safe authorization file kept the
retirement in force. Never roll back to a revoked grant. Offline
examples also exercised the two-stage replacement of a shared value
and refused to reuse an existing rotation directory. A change of
leaf certificate invalidated both pinned test handoffs.

A separate local exercise used ordinary, per-run loopback addresses.
It received 276 replies in three process trials. The saved profile
was unchanged and ten sockets could be reused. Check the addresses
printed at startup before configuring the intended application.

## Independent client

The [separately locked Rust example](../examples/connector-client/README.md)
uses the public SDK. Its caller cancels a TCP relay, replaces it
on the same connector, keeps a UDP session through a delayed reply
and checks the distinction between local capacity and a closed pool.
An accepted send is not proof the target received anything. The last
queued datagram has no acknowledgement and can be discarded.

The [consumer change](https://github.com/ilhaformosa/maverick/pull/270)
also tests seven saved states of two synthetic credentials. Another
process reads the recorded selection and references after the writer
exits. Test values come from a mock backend. Denying either selected
credential must preserve the operation. The exercise rejects an
inconsistent selection and protects references still in use. Each
successful recovery obtains new TCP and UDP replies. This does not
exercise the system Keychain, real secrets or failure of physical media.

The [short example](INTEGRATION.md#check-a-single-udp-echo) was also
built directly from the guide and used with local H2, H3 and automatic
servers. Each case accepted a correct reply, rejected wrong content,
reported a silent target and received a new reply. The first test
incorrectly assumed every server connection would disappear within
eight seconds of program exit. On fixed and automatic H3, a follow-up
showed zero active flows but a connection still counted toward the
server limit for about twenty seconds. Leaving the host runtime running
after connector close allowed retirement within a quarter of a second
in those two observations. Check flows and connections separately.

## Local Mac app

Menu 1.5.0 remains a separate local build. It distinguishes the next
start, a trial, the preferred revision and historical copies.
[Repair and restore](../apps/macos/README.md#back-up-and-restore-the-complete-library)
use a separate private backup. A fresh reply required an explicit
start. A damaged index or unregistered copy could be restored with
the matching profile and certificate. Missing credentials and missing
certificates blocked use. An index alone does not recover a private
profile. An earlier client still failed against a service that had
retired its access.

With isolated homes, hidden windows and the published 1.14.0 helper,
a real countdown covered a new request on the intended listener,
older connections, the other listener and a stale process report.
A shortcut could not start an unconfirmed update. Cancelling discarded
the proposed change. Sixty stops in a separate repeated-operation
comparison left no helper process. Listening ports were reusable.
Explicitly exported summaries can outlive a one-time session.

The first main check for [the earlier UI change](https://github.com/ilhaformosa/maverick/pull/263)
failed on a saved-port retry. A local test reproduced a failed
review when a helper had already written the response and exited.
[The correction](https://github.com/ilhaformosa/maverick/pull/265)
accepts a complete response and still rejects an incomplete one.
The earlier hosted ordering is unknown.

A private test build removed the two known batched socket imports.
Three of 32 library cases failed. With the same 64 MiB volumes, H3
download speed fell 11.8% and 14.5% in opposite orders. Combined CPU
per byte rose 14.8% and 17.2%. The ordinary build still uses those
calls. This observation cannot establish future platform support or
distribution eligibility. Real VoiceOver navigation, visible keyboard
focus, full device sleep, isolated user installation and cross-build
access to system credentials remain unverified.

## Performance limits

See [interactive traffic and initial datagrams](H3_RECOVERY.md#short-requests-and-four-clients-after-1140).
There is no change to the default H3 scheduling or Linux worker
placement from these comparisons.

* On Linux a lower server worker count reduced some fixed-load CPU
  measurements but four-client throughput fell in all four comparisons
  by 16.0–28.5%. Reducing client workers also increased some short waits.
  [More frequent event checks](https://github.com/ilhaformosa/maverick/pull/268)
  did not consistently resolve them. In a [separate automatic-mode comparison](https://github.com/ilhaformosa/maverick/pull/269)
  setting two client workers changed client CPU per GiB by −0.36% and
  aggregate rate by −3.93% with four clients. The same executable in both
  positions varied by up to 8.17% in rate. The silent H3 test used H2
  compatibility and obtained fresh replies. Neither research PR was merged.
* On the Mac, 132 H2 process trials included file data with a sync,
  idle use, paced traffic and recovery. In a 4 MiB file upload after
  500 ms idle, the four paired differences rose by 11.2% at the median.
  The same executable in both positions varied more. Keep the
  observation without attributing a general regression.

## Limits on use

Maverick remains an experimental, per-application privacy proxy. Stable
identifies the release channel. These checks do not establish anonymity,
production readiness, reliability across networks or independent devices,
performance on different CPU classes, support for future operating
systems or continuous operation over multiple days. Use the intended
application to confirm a fresh reply. Retain matching private backups
and keep revoked access retired during rollback.
