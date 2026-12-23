# Maverick 1.11.0 acceptance

[Release](https://github.com/ilhaformosa/maverick/releases/tag/v1.11.0) · [Manifest](releases/v1.11.0.manifest) · [Mac app](../apps/macos/README.md) · [Operator guide](OPERATOR.md) · [SDK](INTEGRATION.md)

Maverick is an experimental privacy proxy. Stable describes distribution.
The six public files cover the command-line program. Menu 1.2.0 is a
separate local Mac build. These checks used generated profiles and
loopback services. They involved no deployment, system networking change
or access to existing user credentials.

## Release identity

The [reviewed change](https://github.com/ilhaformosa/maverick/pull/220)
and [merged revision](https://github.com/ilhaformosa/maverick/commit/77a4b306fad7c65bb88a8a768bd6537353a4ee75)
passed all applicable jobs. Rust, Swift and Actions analyses were
current on both revisions with no open findings at review. The
[main run](https://github.com/ilhaformosa/maverick/actions/runs/51453382798)
qualified Apple Silicon macOS and x86_64 Linux on the first attempt.
On each platform the executable, license, version and guide matched the
PR files. Each native job ran 660 installation, mixed-version, upgrade
and recovery cases across 22 previous Stable releases. Both retained the
Beta.4 rollback and the separate synthetic packaging rehearsal.

The [tag workflow](https://github.com/ilhaformosa/maverick/actions/runs/51456467935)
selected the two packages from that main run. Each of the six downloads
matched the qualified file byte for byte and passed individual verification.
The GitHub release statement, annotated tag and [unsigned manifest](releases/v1.11.0.manifest)
agreed. The release was immutable, Stable and Latest when checked. The
one-commit approval was removed. [Build provenance](STABLE_RELEASE_TOOLING.md#build-provenance-review)
is a separate question.

Advisory checks covered the five project lockfiles. Each CycloneDX
inventory was checked against its target. Relative to the
[previous release](ACCEPTANCE_1_10.md), the 178 components and 412
dependency edges on Mac and the 180 components and 413 edges on Linux
were unchanged after accounting for local versions and source revisions.
The counts exclude the executable. The negative suite checked
61 malformed, inconsistent or changed inputs. The channel list now
includes 1.11.0 in the 23 published baselines, or 690 cases per platform.

## Status, recovery and credentials

The [activity and library changes](https://github.com/ilhaformosa/maverick/pull/215)
distinguish a UDP target reply from a successful local socket send. The
first local send is tracked separately for each association. A later
target reply alone cannot establish a new delivery.
An old report without the added field cannot date the local send.
History keeps TCP and UDP evidence separate. A failed history write
remains eligible for a final save. The app treats unconfirmed updates as
trials and leaves a restored selection stopped.

A temporary loopback setup reproduced disagreement between the Proxy
commands and the window during a stalled status read. Reopening the menu
also showed a cached age. After the [menu fix](https://github.com/ilhaformosa/maverick/pull/219)
the displayed age advanced. With the test child suspended for 15.5
seconds, both surfaces showed unavailable status and removed the old
reply. The affected client stopped with retry guidance. A shorter hold
ended with fresh replies on all three paths. A local listener does not
identify the application or verify its DNS choices.

The [private session change](https://github.com/ilhaformosa/maverick/pull/216)
uses a bounded startup message before ordinary process control.
Review and one-time use keep the checked client in memory. Public CA
files can be staged privately. A v2 text QR exercise rejected the
separate credential file from a different export. The matching file,
temporary ports, SOCKS5 TCP, HTTP CONNECT and UDP including an empty
reply worked. The review directory contained the public certificate
without a client document or profile index. Saving creates a private
plaintext copy. Protect the source and backups too.

The [storage trial](LOCAL_VALIDATION.md#one-time-sessions-and-credential-storage)
covered active and scheduled credentials as separate synthetic items.
The creator, a relaunch and an identical copy read both. A rebuilt
ad hoc app with the same identifier was denied. The native trial stopped
before rollback. The creator removed exactly the two test items and
confirmed both were gone. Locked, incomplete and inconsistent stores
were simulated. No existing item, real migration, system lock, developer
identity or interaction bypass was used. Persistent Keychain saving
remains disabled.

## Operator and SDK

The [replacement drill](https://github.com/ilhaformosa/maverick/pull/218)
kept the routine overlap and retirement exercise. A second exercise used
the previous and current client and server programs in all four pairings.
For each pairing it changed the certificate and credential together,
rejected the original handoff, stale pin and retired credential, and
checked TCP and UDP with the new handoff. Preparing a replacement left
the running service unchanged. A separate account with the same active
or previous secret now blocks that preparation. The original files
remain intact. See [operator recovery](OPERATOR.md#5-replace-exposed-access).

The [independent application](../examples/connector-client/README.md)
uses only the public SDK as its direct Maverick dependency. Minimal H2,
browser H2, fixed H3 and automatic cases used their own locked project.
An SDK UDP reply records target receipt without claiming a SOCKS send.
All 36 cases passed in three groups. Each group ran six cases against
1.10.0 and six against 1.11.0. The first two used the candidate program
with the [candidate source](https://github.com/ilhaformosa/maverick/commit/968687a85facd098b49bc7af3c2f4e825aa3a6db)
and with the 1.10.0 example source on the new SDK. The last used the
published tag and the downloaded Mac program.

## Mac application

The local Menu 1.2.0 build uses the published 1.11.0 program without
modification. The bundle and the extracted ZIP matched, including the
helper, license, source record and guide. Both passed strict signature
checks with ad hoc signing. The final application source includes the
[import sheet](../apps/macos/Sources/MaverickMenu/Views/ImportView.swift)
and refresh changes made during acceptance, after the CLI tag. The Mac
app and ZIP are outside the public assets.

### Installation and recovery

Each launch used a verified, isolated Application Support path.
The 1.1.0 app and its original synthetic library were kept intact.

* Start with a generated client on 1.1.0. Check TCP and UDP, quit and
  give 1.2.0 a separate copy. It preserved the selected profile and
  started stopped. The old reply lacked local delivery evidence and was
  marked unknown. Automatic port changes showed both addresses.
* Review an update enabling HTTP CONNECT. The client required explicit
  confirmation, distinguished trial and preferred copies and kept the
  previous revision intact. Both local TCP entry points and UDP returned
  data. The port-only editor refused an unchanged value. Cancelling a
  restore kept the same selection. The profile manager repeated the
  authorization check. Selecting the original left it stopped. The
  next explicit start showed the new SOCKS5 port and that HTTP was off.
* On a third copy 1.1.0 read both revisions and could start the
  selected profile. It returned fresh data. Rewriting the index dropped
  newer preference and per-protocol history fields. The two client files
  were unchanged. The original and upgraded libraries remained intact.
  Use a matching backup for [rollback](../apps/macos/README.md#install-and-upgrade-a-local-build).

### Findings during packaging

Opening the second file panel sometimes needed the import sheet raised
during accessibility testing. The picker now belongs to its field. The
revised app opened successive pickers for cancellation, a text QR, a
credential, a public certificate and an in-place correction. The update
flow also supported cancel and reselect. These checks did not need a
manual raise. Earlier replies have a dated label until a new reply
arrives in the current run.

A continuing UDP association does not emit another first reply event
as it crosses 90 seconds. The interface now shows the run total.
The first acceptance build returned all 129 datagrams over 128 seconds.
The dashboard, Proxy menu and a new observation after 100 seconds
recognized delivery. A malformed greeting followed by fresh replies
showed mixed outcomes and kept the failure visible. The app's 19 local
practice steps passed. Closing the window was followed by successful
traffic, but accessibility inspection can bring it back. This does not
establish that the window stayed hidden.

The optimized app returned 113 datagrams over 112 seconds. After
90 seconds the earlier TCP evidence had expired and the UDP total
kept increasing. A forced quit during one-time use left one additional
public CA file. The helper exited and the next launch was stopped.
The saved profiles and index were unchanged.

A separate interruption held the helper for over 15 seconds. The
window and Proxy commands showed that the status was unavailable.
Exporting a summary during recovery initially hid the confirmation
behind the timeout. The final ZIP showed both messages. Two exported
files had mode 0600. Inspection found no profile names, addresses or
credentials. Review the contents before sharing. On a normal stop the
one-time session no longer offered activity or export. The saved
profiles, index and certificates matched the pre-session copies.

The Mac suite passed all 28 tests. The shortcuts for import,
start and stop, update, profile management, local checks and export
were exercised with generated data. The local check returned 19
results. Accessibility inspection covered the window and Proxy commands.
The large-text layout check covered a combined warning and confirmation
at 430 points wide. These checks do not establish whole-window usability
at small sizes, spoken VoiceOver behavior or direct interaction with the
system status item.

### Resource observations

Thirty-two second observations used a stopped-then-started profile
from an independent copy, first with no application traffic, then
33 verified UDP exchanges on one association at one-second intervals.
CPU represents process time as a percentage of one core. Resident
memory is the highest sampled value for the app. Two initial passes
each of Menu 1.1.0 and an early 1.2.0 build ranged from 5.52% to 5.99%
active. They did not establish a version difference.

Process samples included dashboard layout and status item updates.
Controls that only need to know whether a report exists now observe
that transition. The counts, timestamps and activity details still
use the actual observations. Two builds with the same published core
and profile were then run in opposite orders.

| Order | Idle app CPU | Active app CPU | Active helper CPU | Peak app MiB |
|---|---:|---:|---:|---:|
| Original observation behavior | 0.56% | 6.32% | 0.09% | 133.55 |
| Revised | 0.56% | 1.42% | 0.09% | 132.22 |
| Revised, ZIP | 0.56% | 1.42% | 0.09% | 131.86 |
| Original observation behavior, ZIP | 0.59% | 6.66% | 0.09% | 133.44 |

The paired active CPU changes were −77.5% and −78.7%. These short
observations used a visible dashboard on one shared Mac. The final ZIP
after the feedback change measured 0.52% idle and 1.36% active in a
separate check. The results provide no battery-life estimate, sustained
background guarantee or evidence of faster transport.

## Sustained load and recovery

The [local load check](DEVELOPMENT.md) ran on the merged
[preparation tree](https://github.com/ilhaformosa/maverick/commit/2852088e6133a17e29af6fb5339fe2570df540ec)
before the version change. It used a local optimized build. The entire
run, from preparation through cleanup, took 42 min 36 s.
There were 16 paced streams, 64 KiB blocks and four short connections
per second. Combined CPU time includes the client and server. This is
a functional endurance sample on a shared host.

| Route | Seconds | MiB | Short flows | CPU ms/MiB | Mixed TCP replies | Mixed UDP sent | At target | At app |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| H3 | 720 | 14,400 | 2,880 | 6.89 | 1,453 | 180,000 | 180,000 | 180,000 |
| Automatic | 600 | 11,999.1875 | 2,400 | 6.91 | 1,453 | 180,000 | 180,000 | 180,000 |
| H2 | 360 | 7,200 | 1,440 | 5.15 | 1,453 | 180,000 | 180,000 | 180,000 |

Each route had an additional 180 seconds of simultaneous application
traffic. The observed queues reported no overflow. Every byte actually written
on the long flows was received. Independent 100 ms timers can delay a
write past the deadline, so the automatic run started 191,987 of the
nominal 192,000 blocks. All sustained flows drained. H2 kept one pooled connection
immediately after drain and none at the 15-second idle sample. On
client exit the connection, flow and admission gauges returned to zero
for all three routes. Each restarted client returned fresh data.

Three cycles exercised congestion, path changes, a server restart and
an interrupted client. During simulated outages each cycle recorded
six dropped packets. After forwarding resumed, both held bytes arrived
within 114, 124 and 107 ms respectively. The 15 congestion transfers each verified a
1 MiB payload. SOCKS5 and HTTP CONNECT returned fresh replies
before and after 120 seconds of idle time on all three routes.
The source tree matched before and after the check. Background work
continued on the Mac. No throughput ranking is inferred.

## H3 delivery and transfer costs

A completed connection check establishes recovery. It cannot establish
that every UDP message arrived during load. The [matched controls](LOCAL_VALIDATION.md#matched-h3-delivery-controls)
retain the synchronized burst and vary the short-request owner, sender
timing, batch size, traffic direction and interruption offset. Four
independent clients expose separate local counts. The server reports a
single total. Compare the [previous gaps](ACCEPTANCE_1_10.md#after-publication)
with these observations.

| Observed gap | Last confirmed handoff |
|---|---|
| 80 replies in an earlier Mac run | The server submitted all replies. The client counted 80 fewer received DATAGRAMs. Eight targets missed ten consecutive replies each. |
| One and twenty missing requests in earlier four-client runs | The missing requests never reached their targets. The single loss was between client and server transport counts. The older twenty-message record has less detail. |
| [Eight in one paused Mac trial](https://github.com/ilhaformosa/maverick/actions/runs/51425398267/job/158904558931) | The 1.10.0 client received the local requests and rejected eight before enqueueing them. |
| [Thirty in a four-client Mac trial](https://github.com/ilhaformosa/maverick/actions/runs/51429637036/job/158919009428) | Client 1 sent the first 30. The server transport counted 30 fewer. No application queue overflow was recorded. |
| [Seventeen during Linux catch-up](https://github.com/ilhaformosa/maverick/actions/runs/51434041294/job/158934450499) | The server sent 1,000 to a local test endpoint. The endpoint received 983. Neither proxy reported socket drops. A host counter rose by 17, with no per-endpoint reading for this run. |

A [different Mac run](https://github.com/ilhaformosa/maverick/actions/runs/51429559656/job/158918944768)
returned all 16,000 messages in a window with eight requested 60 ms
pauses. Of those replies, 9,786 took over 100 ms from actual send.
Only 10 of 32 short TCP requests finished inside the load window. The
longest completion gap was 729 ms. The original pool recovered. The
worst latency and actual missing replies occurred in different trials.

### Local controls

Each full local comparison ran 24 conditions in both program orders,
96 windows and 864,000 UDP requests. Each returned all 2,816 short
requests in time and verified fresh TCP and UDP traffic on all 252
original pools. All received replies in these local runs arrived within 100 ms of actual send.

| Programs and traffic generator | Missing replies |
|---|---|
| Identical 1.10.0 release programs, optimized driver | 0 |
| Identical 1.10.0 release programs, debug driver | 10 |
| 1.10.0 and the [private-session change](https://github.com/ilhaformosa/maverick/pull/216), debug driver | 20, in two bursts on the changed side |
| Local instrumented copy, debug driver | 5 |

The two ten-message gaps on the changed side occurred without concurrent
short requests. Missing messages were seen on multiple clients across
the studies. Staggering reduced the one-millisecond burst without a
consistent reduction in the longest completion gap. The same-program
runs had 204 and 270 client DATAGRAMs marked lost. Those counts differ
from actual missing replies. See [RFC 9221 section 5.2](https://www.rfc-editor.org/rfc/rfc9221.html#section-5.2).

In the instrumented matrix all 3,590,386 macOS batch calls returned
the full requested count. That measures submission only. A follow-up
isolated four simultaneous clients. Each trial set rotated idle and
loaded request owners, included runs without short requests and tested
pacing at one or ten datagrams per burst. Only the first 32 UDP packets
carrying DATAGRAMs per client were correlated across the test processes.

* In one set, all 32 missing messages belonged to 22 packets observed
  at a server socket, admitted to the appropriate queue and passed to the
  transport. The transport returned success without counting those DATAGRAMs.
* A second observer saw 19 missing messages. Four were outside the normal
  receive window. Fifteen had neither that indication nor a duplicate
  indication. The probes cannot establish why those fifteen were skipped
  or explain unobserved earlier runs. These observers were kept out of
  the product and its dependencies.

### Why the socket selection experiment was rejected

A Mac experiment kept the connected sending socket associated with one
peer during concurrent connections. The original primary socket served
the other clients. Two comparisons without packet observers used the
same source, toolchain, four-client driver and load. They reversed the
program assignments. Each program saw 96 windows and 384,000 messages.

| Metric | Existing selection | Limited switching |
|---|---:|---:|
| Actual missing requests | 4 in one burst | 0 |
| Client DATAGRAMs marked lost | 446 | 0 |
| Median peak server queue per pass | 65 and 65 | 21 and 21 |

Paired geometric changes were −2.68% in aggregate rate, −6.21% for
the slowest client's rate and +0.76% in combined CPU per GiB. The
slowest client lost ground in both orders. A smaller 48-window trial
also drained each already-read receive batch before checking both
sockets again. Aggregate rate was still 1.65% lower, the slowest rate
4.19% lower and the longest short-request gap 9.13% higher. Both sides
returned every message in that smaller trial. The missing events were
too sparse to establish a durable improvement at these costs. Neither
change shipped. No buffer increase, automatic retry of user messages,
transport selection change or relaxation of packet acceptance was used.

### Upload investigation

The [size comparison](LOCAL_VALIDATION.md#comparing-h3-by-size-and-connection-age) verified uploads, downloads
and simultaneous transfers at 8, 32, 64, 128 and 256 MiB, with fresh
and reused connections. A separate sequence repeated the historical
64 MiB order after a 64 KiB warm-up. Establishment time was measured
separately. Each program occupied two hidden slots per block. Direct
controls ran between blocks. Slow samples were retained.

| 64 MiB upload in historical order | Blocks | Paired rate change | 95% interval |
|---|---:|---:|---:|
| 1.9.0 to 1.10.0, initial check | 4 | −1.54% | −6.49% to +3.66% |
| 1.9.0 to 1.10.0 | 12 | +0.63% | −0.45% to +1.71% |
| 1.10.0 to the private-session build | 12 | +0.88% | −0.23% to +2.00% |

Each 12-block comparison checked 1,872 transfers totaling 219 GiB.
The last comparison measured −0.52% combined CPU per transfer, with
an interval of −1.43% to +0.39%. Thermal and memory-pressure readings
stayed normal, but background CPU use and direct controls varied.
The measurements do not resolve a small version difference.

A targeted 12-block order control kept the same pair and driver. For
fresh 8 MiB uploads at the first two case positions, 12 of 16 transfers
on each program took more than 8 ms. At the last position neither
program had a transfer above that threshold in eight attempts. Execution
order affected this comparison. The data do not identify a specific
host mechanism or support rewriting the transport.

### Native qualification and earlier changes

These are the 16-target trials from the 14 [workflows below](#development-and-delivery-time). They
include both executable positions. The late column uses actual send
time. Short requests counted outside a window could still finish later.
Each trial checked fresh TCP and UDP data on the original pool.

| Platform | Requested pause | Trials | Sent | Missing | Over 100 ms | Short requests outside window | Longest completion gap |
|---|---|---:|---:|---:|---:|---:|---:|
| Linux | None | 84 | 1,344,000 | 0 | 0 | 0 | 17.5 ms |
| Linux | 10 to 60 ms | 224 | 3,584,000 | 0 | 4,640 | 0 | 108.6 ms |
| macOS | None | 84 | 1,344,000 | 0 | 4,163 | 19 | 445.8 ms |
| macOS | 10 to 60 ms | 224 | 3,584,000 | 8 | 70,081 | 424 | 729.1 ms |

The release PR and main jobs on Linux saw 0 missing replies in 704,000 sends, with 550 over 100 ms.
The release PR and main jobs on macOS saw 0 missing replies in 704,000 sends, with 10,229 over 100 ms.

The unpaused check counts actual missing replies separately from
late replies. Severe delays were intermittent. The data do not establish
a 50% reduction in late replies or a 30% reduction in the longest short
request gap. Recovery succeeded even when the original window had losses.

The longest unpaused completion gap, [446 ms](https://github.com/ilhaformosa/maverick/actions/runs/51425495743/job/158905015846),
occurred on Mac. All 16,000 replies returned. Of those, 2,854 arrived
over 100 ms from actual send, with another 58 over the threshold only
from planned send. The driver recorded a 107 ms gap. That observation
alone cannot separate driver scheduling from delays elsewhere in the path.

On Linux the [restricted throughput run](https://github.com/ilhaformosa/maverick/actions/runs/51421533778/job/158891262622)
and a [second run](https://github.com/ilhaformosa/maverick/actions/runs/51443785565/job/158967757653)
recorded two and three server socket drops. Both used one worker per
process. No application queue overflow occurred in those profiles. The
other worker combinations recorded no socket drops. Eight additional
restricted four-client windows returned all 32,000 messages. Earlier
throughput counters measure packets at the socket and cannot establish
the number of missing application replies.

The [Linux test counters](LOCAL_VALIDATION.md#matched-h3-delivery-controls)
now distinguish the application's socket from the target's socket when
a message is missing. The native checks tested the lookup on two live
sockets and verified isolation from other windows. The release comparisons
saw no missing messages at those endpoints, so they did not reproduce
the earlier 17-message incident.

## Development and delivery time

The clock for a workflow runs from creation through completion, including
queueing. The final column measures the first push through review of the
merged main run, scans and qualified files. Local checks and later tag
publication are separate from that column. All times are in seconds.

| Change | Pull request | Main | Push to verification |
|---|---:|---:|---:|
| [Delivery checks](https://github.com/ilhaformosa/maverick/pull/214) | [1,097](https://github.com/ilhaformosa/maverick/actions/runs/51415627512) | [1,051](https://github.com/ilhaformosa/maverick/actions/runs/51419351417) | 2,235 |
| [Mac status and recovery](https://github.com/ilhaformosa/maverick/pull/215) | [1,154](https://github.com/ilhaformosa/maverick/actions/runs/51421533778) | [1,203](https://github.com/ilhaformosa/maverick/actions/runs/51425398267) | 2,431 |
| [One-time profiles](https://github.com/ilhaformosa/maverick/pull/216) | [1,092](https://github.com/ilhaformosa/maverick/actions/runs/51425495743) | [1,111](https://github.com/ilhaformosa/maverick/actions/runs/51429559656) | 2,371 |
| [H3 controls](https://github.com/ilhaformosa/maverick/pull/217) | [1,353](https://github.com/ilhaformosa/maverick/actions/runs/51429637036) | [1,096](https://github.com/ilhaformosa/maverick/actions/runs/51434041294) | 2,586 |
| [Operator and SDK](https://github.com/ilhaformosa/maverick/pull/218) | [1,058](https://github.com/ilhaformosa/maverick/actions/runs/51434902039) | [1,121](https://github.com/ilhaformosa/maverick/actions/runs/51438365407) | 2,252 |
| [Menu and endpoints](https://github.com/ilhaformosa/maverick/pull/219) | [1,152](https://github.com/ilhaformosa/maverick/actions/runs/51440085999) | [1,124](https://github.com/ilhaformosa/maverick/actions/runs/51443785565) | 2,368 |
| [Qualification](https://github.com/ilhaformosa/maverick/pull/220) | [1,152](https://github.com/ilhaformosa/maverick/actions/runs/51449757632) | [1,000](https://github.com/ilhaformosa/maverick/actions/runs/51453382798) | 2,217 |

Thirteen of fourteen product workflows passed on the first attempt. The median
was 18 min 36 s and the slowest took 22 min 33 s.
The median from push through verification was 39 min 28 s.
The [previous comparable sample](ACCEPTANCE_1_10.md#development-cost)
measured 20 min 48 s and 45 min 53 s respectively. Seven deliveries
cannot establish a long-term success rate. These runs used different
hosted machines. No extra runs were requested for the timing study.

The Linux variants job checks the publication fixtures. Both the
public gate and the tag workflow require the step to succeed. Within
one installation trial, the silent UDP fallback runs alongside the
other routes. Baselines still run sequentially and performance trials
have a separate interval. The following medians are seconds per job.
Each route reports its own elapsed time. Overlapping columns cannot be
added to obtain wall time.

| Platform | All installations | Offline checks | Startup | Exchanges | Shutdown |
|---|---:|---:|---:|---:|---:|
| Linux | 126.5 | 18.4 | 15.6 | 142.2 | 4.3 |
| macOS | 120.0 | 23.8 | 15.6 | 127.7 | 3.5 |

A warm local quick check took 7 seconds. The complete client change
checks took 447 seconds, including other feature sets, native integration,
release fixtures and the Mac suite. During operator work the local harness detected
historical source copies in two private diagnostic directories. The
original evidence was kept and the verified copies moved into build
storage. An index change during the isolated backend check also stopped
that check. It passed with a quiet checkout. Both failures counted
against the original time limit for that delivery. The [development guide](DEVELOPMENT.md#reviewing-elapsed-time-and-failures)
describes classification and time accounting.

The [initial gate for the release PR](https://github.com/ilhaformosa/maverick/actions/runs/51449757632/job/158998755651)
ran at 22:26:12 UTC. The [Swift analysis](https://github.com/ilhaformosa/maverick/actions/runs/51449751641/job/158987946551)
was recorded at 22:27:00. The gate correctly refused incomplete evidence.
After verifying all three analyses and the alert inventory, only the
[final gate](https://github.com/ilhaformosa/maverick/actions/runs/51449757632/job/158999656280)
ran again. Native job times and steps were unchanged. The PR time includes
that delay. The release used a separate first-attempt main run.

Subsequent product checks can wait up to twelve 10-second intervals for
missing analyses. The reference is checked again on each poll. Completed
failures and unavailable evidence still stop the check. The separate
tag workflow uses the immediate check. The synthetic packaging rehearsal
now builds its independent inventory fixtures during compilation. Both
processes must succeed before native verification. These changes follow
the release and are outside the timing table.

## Remaining limits

* The [previous measurements](ACCEPTANCE_1_10.md) still apply to their
  own programs and conditions. No new H2 peak rate, low-rate CPU saving
  or short-transfer improvement is claimed. Default H2 and H3 policy,
  trust checks and worker limits are unchanged.
* A successful local send cannot prove an application read the reply.
  First replies from different flows cannot be matched by the newest
  timestamps alone. Missing UDP messages and long delays remain possible.
  For the next gap, keep the endpoint, transport, queue and timing records
  together. A host-wide counter alone cannot locate a missing datagram.
* Saved profiles and their backups remain sensitive. The storage trial
  cannot establish access after a future rebuild. Developer signing,
  notarization and public desktop distribution were outside this work.
* Independent users, separate devices, real networks, sleep, roaming
  and extended operation remain unverified. See the
  [criteria for further work](../ROADMAP.md#what-would-justify-more-work).
