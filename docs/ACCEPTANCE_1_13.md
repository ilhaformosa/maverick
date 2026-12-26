# Maverick 1.13.0 acceptance

The [Stable release](https://github.com/ilhaformosa/maverick/releases/tag/v1.13.0)
contains the experimental CLI for Apple Silicon macOS and x86-64 Linux.
See the [release notes](releases/v1.13.0.md) for upgrade advice and
[the guide](STABLE_START_HERE.txt) for the packaged commands. The local
Mac application remains separate.

| Question | Evidence |
|---|---|
| Which downloads were checked? | [Release identity](#release-identity) |
| Can a transfer fail after a reply? | [Transfer completion](#transfer-completion) |
| What happens after a failed update? | [Local Mac client](#local-mac-client) |
| Can the old program use the replacement configuration? | [Replacement and rollback](#replacement-and-rollback) |
| What was checked outside the workspace? | [Independent client](#independent-client) |
| When can UDP still lose a reply? | [UDP delivery and recovery](#udp-delivery-and-recovery) |
| What did the packaged programs do? | [Native package results](#native-package-results) |
| Is there a speed change? | [Local transport comparison](#local-transport-comparison) |
| Did traffic continue after interruption? | [Sustained load and recovery](#sustained-load-and-recovery) |
| What do the failed checks mean? | [Verification and delivery](#verification-and-delivery) |

Results from a local machine, a hosted runner and deliberate delays
answer different questions. All product sessions used synthetic credentials and local endpoints. Each comparison identifies its own baseline.

## Release identity

The [reviewed change](https://github.com/ilhaformosa/maverick/pull/248) and
[main revision](https://github.com/ilhaformosa/maverick/commit/d345c27c4199abf5bb8544a570a0befe60a4dc64)
have the same Git tree. The [PR](https://github.com/ilhaformosa/maverick/actions/runs/51719016443)
and [main](https://github.com/ilhaformosa/maverick/actions/runs/51721433623) checks passed on their first attempts.
Review found successful Rust, Swift and Actions analyses on the exact
revisions and no open code scanning alerts for those references.

Each native job covered 24 earlier Stable releases. Six routes and five
installation, exchange, upgrade or restore states per baseline gave
720 cases per platform. Separate rehearsals checked the candidate and
Beta.4 rollback. The Mac job ran 42 application tests with the verified
helper and checked saving, opening, updating and rolling back a revision.
The hosted app tests used temporary private data. No app was published.

Executable, guide, license and version bytes matched between PR and main.
Archive provenance identifies their respective commits. Dependency review
covered all five lockfiles and the 65 rejection cases for the inventory
tools. The Mac inventory has 178 components and 412 dependency edges.
The Linux inventory has 180 and 413. The normalized runtime component
hashes and edges match the integrated build after allowing for the version
of Maverick itself. The [publication workflow](https://github.com/ilhaformosa/maverick/actions/runs/51723866800)
refreshed the advisory check and verified both native outputs again.

GitHub reported an immutable, Stable and Latest release when checked.
All six public files matched the main outputs byte for byte. Verification
of the signed GitHub release statement and each asset confirmed the
[annotated tag](https://github.com/ilhaformosa/maverick/releases/tag/v1.13.0) and all six digests.
The tag object is `6a63607d32a2ab9ca03b59eb83a6f9a3553e543f`.
The [manifest](releases/v1.13.0.manifest) records the commit and unsigned
download hashes. See [what verification covers](../SECURITY.md#download-verification).
These checks do not demonstrate an independent reproducible build.
The first individual verification command for the Mac inventory exited
with status 1. The error detail was unavailable. The signed statement
already covered all six matching digests. Repeating only the missing
individual check against the same file succeeded. There was no second
release, download or change to the file.
The single-commit approval was removed and verified absent.

Full release qualification through cleanup took 53 minutes and
50 seconds. That includes about 255 seconds from the last native
artifact review through the remaining checks, publication and cleanup.
The additional installed baseline is checked in the follow-up change.
The protected qualification run could only use earlier releases.

## Transfer completion

[The H2 fix](https://github.com/ilhaformosa/maverick/pull/235) rejects a
response ending at a complete frame boundary without the TCP end signal.
Before the fix a test observed a successful relay on this path. The
regression covers a bare body end, a success status alone and an error
status. It checks the prefix already delivered and a new stream on the
same connection. WebSocket closures have the same requirement for a
protocol end. A valid early peer that ends the flow but omits a later
status remains compatible.

The [outcome checks](https://github.com/ilhaformosa/maverick/pull/238)
also caught two successful closes after failed final writes and a
blocked write that exceeded its deadline. Tests cover half-close in
both orders, cancellation, idle expiry, explicit reset and late errors.
An error after an initial reply increments the corresponding count only
on that relay. A successful request on the other local listener cannot
resolve a previous failure here.

An SDK caller still needs the result of the relay. A reader of a
client report should distinguish admission, a first reply and
`tcp.relay_ends`. Missing data from an old helper remains unknown.
No per-destination list or reply body is included. Verify the expected
file length or digest at the application. The tests do not identify a past
user transfer affected by this defect.

## Local Mac client

The release contains no desktop app. The earlier local Menu 1.3.1
includes its own 1.12.0 helper. The newer behavior below applies to
source builds with matching helpers. Keep an independent, compatible
profile backup with each app. Explicitly saving a full profile writes
a private file containing plaintext credentials.

[Recovery checks](https://github.com/ilhaformosa/maverick/pull/239)
distinguish a missing or damaged list from an access failure. A restored
readable index and its backup remained byte-identical on **Check Again**.
Files reappearing before repair, save, launch or a late history write
could previously be missed. Repair keeps the damaged file and clears
the selection. Registering an unlisted copy requires a decision after
private review. A previous reply cannot authorize a revoked credential.

The [guide and helper changes](https://github.com/ilhaformosa/maverick/pull/241)
were exercised with twelve loopback journeys. They covered a first
launch, 19 local checks, one-time use, explicit save, menu commands,
HTTP CONNECT, simultaneous inputs, occupied ports, failed updates,
the earlier authorized revision, a stalled helper, hidden operation,
quit and restart. The guide followed a selected HTTP listener.
Separate tests distinguish a reply on an older connection from a new
request during a check.
A driver waiting six seconds initially missed a failure that needed
the product's ten-second timeout. The corrected observer retained that
attempt and recorded both refusals.

The private homes were checked before launch. A forced exit of one
test instance released both listeners. The interrupted workspace had
a public certificate and no new plaintext client file. Separately,
synthetic credential workers exercised missing write acknowledgement,
cleanup failure, restart, replacement and rollback. No real credentials
were read or migrated. Native Keychain storage remains disabled. The
test build checks the probe's result mapping without establishing an
identity for cross-build Keychain access.

The app command menu, keyboard operations, light and dark windows and
hidden traffic were exercised. Narrow-content and larger-text checks
used layouts in the test suite. A direct physical status item click,
manual window resizing and a full VoiceOver session remain unverified.

A separate check of the updated guide used the source in
[the Mac intake change](https://github.com/ilhaformosa/maverick/pull/247)
and the previously verified H2 helper. The Swift files were identical.
On starting the 45-second observation, the guide moved the selected
listener's result into view. With HTTP CONNECT selected, a target
refusal followed by a SOCKS5 reply still showed the HTTP failure.
The full cause, listener distinction and retry action were visible
without scrolling. **Check Again** cleared the previous result.
After a new reply on HTTP, the final reading asked for confirmation
in the configured app. Both ports were released on stop.

### Activity and resource use

Direct process completion replaces repeated liveness checks. The last
status still has to be consumed before a clean stop. The original
app exercise exposed a lost diagnosis after two consecutive failures.
[Retaining the report](https://github.com/ilhaformosa/maverick/pull/242)
does not let a past trial become preferred after a failed recheck.

The two local builds each used their own bundled helper. Eight
same-build observations preceded 32 measured scenes. All 6,400
exchanges and 22,282,240 bytes checked out. All 16 paired observations
showed fewer wakeups with the newer code. Idle medians for app plus
helper went from 12.62 to 4.10 per second with the window visible and
11.93 to 4.29 hidden. The corresponding idle CPU observations for the
newer app and helper were about 0.24% and 0.25% of one logical
processor. Three of four active hidden pairs used more CPU.
All main scenes overlapped outside compilation. Thirty had at least
50% average host load, and wakeup variation for identical programs
reached 58.25%. The observations support keeping the simpler event
handling. They cannot establish a fixed speed, energy or CPU benefit.

## Replacement and rollback

[The handoff checks](https://github.com/ilhaformosa/maverick/pull/242)
reproduced a matching pair of unusable certificate files that passed
export and import with the earlier CLI. The offline client check
already rejected them. All three checks now require usable certificate
material. A rejected pair produced no new client file, key or link.
A valid file still needs a private review of the operator's identity
and a real authenticated request. A portable starter has no HTTP
listener. The [client guide](CLIENT_SETUP.md) explains how to choose
a configuration with one.

[Retirement checks](OPERATOR.md#recover-a-shared-credential) include
current and scheduled client secrets and server references across
accounts, including disabled entries and previously accepted values.
Passing this read-only check cannot close a live session. The staged
[service-account check](DEPLOYMENT.md#check-an-upgrade-before-stopping-the-service)
runs in the intended working directory. A rollback uses the authorized
configuration with the previous executable. Restoring a retired
credential would invalidate the result.

During an initial rotation test one server counted a disconnect when
the client rejected its pin. A server may have created the H3 channel
before the client checked the identity. The corrected test retains the
failure. It distinguishes an unauthenticated disconnect from a rejected
application login, requires no successful session or traffic at the
target and checks that no fallback reached H2. A revoked credential
with the right pin must instead reach the application rejection check.

### An automatic client during credential replacement

The [integrated build](https://github.com/ilhaformosa/maverick/commit/53b08888f9dbdbce98850e1fa7fc1c3cd0fdb3fb)
preceded the release version change. The app's embedded program matched
the Mac CLI from the reviewed main job. The local exercise used two
generations of the CLI, an independent SDK program and a private Menu
build. Each ran ten cases with synthetic input. The automatic profile
also enabled an HTTP CONNECT listener explicitly. Blocked preflight
left the working service process in place. A fresh H3 exchange with
the original profile still passed before replacement.

| Service and configuration | Client | Result |
|---|---|---|
| Original | Original | H3 replies |
| New identity and credential | Both old, or only the old pin | Secure connection failed |
| New identity and credential | Correct pin, revoked credential | Session setup rejected |
| New identity and credential | Both new | H3 replies |
| Previous executable with the safe new files | Same four cases | Same rejections and H3 success |
| H2 only with the safe files | Both new | H2 and reliable UDP replies |

Denied combinations delivered no application request to the test
destinations. One extra attempt with the old pin coincided with three
authentication rate-limit events after repeated negative controls.
The same session was tested after the normal window expired. The new
attempt had no limit events and failed at the identity check. No service
limit was adjusted. The two CLI generations and Menu exercised both TCP
listeners and UDP. The SDK used the direct connector.

Menu showed that the pin and credentials had changed. A saved trial
retained both revisions. When a SOCKS5 request failed, an HTTP CONNECT
reply kept **Make Preferred** disabled. A new SOCKS5 reply enabled it.
An unreadable trial then failed port review, recheck and launch. Cancelling
review kept the warning and the earlier session. Restoring its files and
checking offline did not restore eligibility. **Check Again** recovered
both revisions from an accessible index without writing either index
file or starting the proxy. A fresh reply allowed a separate confirmation.

One automation timeout was followed by a disabled **Open** button in
the system file picker. Cancelling and relaunching the isolated app
restored selection with the saved profile stopped. The cause is unknown.
An extra temporary TCP-only profile correctly reported unavailable UDP.
There were twelve verified stops across the two launches. Checks of
the private home found one plaintext copy per deliberately saved
credential and no additional copies from temporary use. These observations
cannot rule out OS caches or establish behavior on a different computer.

## Independent client

The [application example](../examples/connector-client/README.md)
uses the public SDK. A pairing means one feature set, carrier and UDP
policy with one server version. Three feature sets cover six combinations
per server. Each full comparison checks all twelve pairings against the
candidate and 1.12.0. Older application source built with the current SDK
answers a different question from current source using a previous server.

The [upgrade tests](https://github.com/ilhaformosa/maverick/pull/243)
exercised overlapping traffic on the same pool, cancelling one request,
reusing its slot and recognizing a delayed UDP reply. They checked a
closed pool and classified errors without logging application input.
The integration checks distinguish mandatory channel binding with
current H3 settings from the retired configuration switch. A negative
dependency check rejects an application importing an internal crate
under another name.

Five recovery cases ran the example in fresh processes. Each received
synthetic secret-store state and a selected configuration over private
input. The checks cover an applied write whose caller saw an error,
failures before storage completed, a change in the selected metadata
and interrupted cleanup. They retain unresolved references and require
fresh H2 and reliable UDP traffic. The example simulates storage. It
does not establish durability through power loss, Keychain access or
a long-term binary interface.

The release check used the reviewed commit and the public tag separately
with both server programs. The native jobs checked the current application
and the Linux variants job built the earlier published source against
the current SDK. No additional platform or SDK binding is implied.

## UDP delivery and recovery

[Controlled local comparisons](H3_RECOVERY.md) preceded integration.
The delivery checks use unique payloads and recovery traffic. Counts
belong to separate studies. Summing all the traffic would hide the
difference between deliberate rejections and unrequested losses.

| Question | Observation | Decision |
|---|---|---|
| Did the sending and receiving programs matter? | With the published program in both positions, 1,024,000 messages arrived across 64 control windows. Delaying the application reader by 115 ms led to 4,574 missing messages after the local send. | Keep a separate receive process as a control. A successful socket send cannot prove that an app read it. |
| Can a shared local input absorb more traffic on macOS? | With 16 targets and a 50 ms client stop, the 320 KiB request missed 8,839 messages out of 512,000. The 768 KiB request missed none in that comparison. | This first comparison led to a separate late-burst check. The OS may cap a request. |
| What happens while automatic selection can still fall back to reliable UDP? | With 250 small or mixed offers per target the old queue rejected 26,912 of 116,000. The revised queue admitted all. One saturated receiving app still missed 124 after a local send. | Keep the byte cap. Allow up to 256 waiting datagrams per target. |
| Could a native-only target fill its opening queue? | A measured delay left a gap from 192 through 220. With 36,912 offers the original limits rejected 6,960, increasing just the slot count rejected 1,432, and the revised limits rejected zero. | Limit the native-only queue to 256 messages and 150 KiB of payload. The transport's inbound queue stays at 192. |

The native-only comparison included 256 trials after checking a
single-target CPU exception. All 1,108 new markers arrived. The
initial 24.30% increase did not remain consistent. Identical-program
controls varied by up to 26.87%, and only one of twenty paired blocks
was free from observed interference. There is no reliable CPU estimate
for that difference. Retain the explicit buffer cost and the
[complete interpretation](H3_RECOVERY.md#when-a-native-target-opens-late).

A native-only first datagram above 1,200 bytes cannot claim a target
slot. The boundary checks include 1,199, 1,200 and 1,201 bytes, a
smaller session limit, a subsequent valid packet and larger reliable
payloads. Malformed and oversized packets from another sender no
longer count against a bound association. An invalid first message
cannot bind it to the wrong source.

The [previous 799 ms observation](ACCEPTANCE_1_12.md#a-delayed-automatic-connection-on-macos)
has no confirmed cause. In a different local study a 643.218 ms
exchange spent 619.974 ms waiting after the SOCKS request. A
diagnostic build tracked 1,536 more exchanges without reproducing
the long wait. The installed checks now record local setup steps for
every short request and compare a reader and a separate sender and
reader with the ordinary test process. A delivery gap can arise before
intake, on the transport or after a successful send. Missing packets
have no round-trip time. Late replies and losses are separate counts.

### A separate return-path limit

In one early [Mac window](https://github.com/ilhaformosa/maverick/actions/runs/51678676672/job/159748566797)
243 messages were missing before intake and 234 between intake and
queueing. Of the 15,523 target replies sent by the server, 1,690 were
missing by the time the client received the rest. Those gaps call for
different checks.

[The return-path study](H3_RECOVERY.md#return-traffic-on-a-busy-mac-connection)
separated the outer connection from the SOCKS input. At 16 active requests
including native UDP, a Mac client can make a single request for an extra
512 KiB of receive space. In the paired comparison the original and
revised clients each received 1,792,000 offers. Missing replies fell
from 585 to zero. All missing replies in those pairs occurred with
deliberate holds. There was no meaningful reduction in late replies
overall. During one kind of combined hold the median paired change in
the 95th percentile time of short requests was **+2.180 ms**. Keep
this potential cost visible. All 792 windows, including controls and
other limits, completed new TCP and UDP exchanges on their original
connections. The measurements cannot guarantee delivery on a different
host.

### A late input burst

Two same-program Mac controls missed 13 and 280 messages after the
initial part of a transfer. The gaps preceded proxy intake. In a
[late-burst comparison](H3_RECOVERY.md#when-a-shared-input-stalls-during-transfer)
one shared input served 16 targets. When the client stopped for about
92 ms, the first revised allowance of 768 KiB missed 14,408 of 768,000
messages across three schedules. With 1 MiB the same schedules had zero
missing. The 896 KiB alternative still missed 4,484 in its own comparison.
Including two deliberately heavier stalls left 13,597 missing out of
2,048,000 across eight conditions with 1 MiB. Every missing message was
accounted for before local intake. Replies over 100 ms did not decrease.

The primary and follow-up comparisons completed 704 windows with fresh
TCP and UDP exchanges on the original connection. In the three matching
stops the median paired difference in sampled peak client memory was
+0.508 MiB. Kernel socket use is separate. With a sender delay and a
late client stop together, the slowest TCP stream was 4.86% slower in
the combined comparison. Even the identical-program results changed
substantially with order and host pressure. Treat this as a possible
cost. The larger request applies only to a busy native-capable Mac
SOCKS5 association. See the [limits and behavior on refusal](NATIVE_UDP_AND_SELECTION.md).

### A gap after the proxy sent a reply

The [Mac PR job](https://github.com/ilhaformosa/maverick/actions/runs/51707358610/job/159843017445)
for the 1 MiB change missed 56 before local intake with the earlier
release and none on the new program. In the corresponding
[main job](https://github.com/ilhaformosa/maverick/actions/runs/51709733433/job/159850890888)
two automatic windows had 26 and 17 replies missing after the local
send. The latter used the new program in both positions. Each window
had 16,000 sends, 16,000 target receipts, 16,000 client transport
receipts and 16,000 successful sends to the local app. It read 15,974
and 15,983 replies respectively. Both recovered.

Host UDP receive overflows rose by 26 and 17. There was no matching
per-socket counter on this Mac to assign a cause. The local application's
socket and the proxy intake socket serve opposite directions. More
intake space alone cannot recover those replies. No loss has been
removed from the application totals.

### A receiving application can still lose replies

A [Linux run with the revised intake](https://github.com/ilhaformosa/maverick/actions/runs/51685280188/job/159770309876)
missed 632 replies in 18 startup windows, including the earlier binary
and same-program controls. In every affected window the proxy recorded
all of its local sends. The receiving application's own socket counted
exactly the missing replies. The proxy's four socket counters showed
no drops. Each window shared one application socket among 16 targets.
Count that socket once, even if several target records include it.
The affected socket had a reported 212,992-byte receive limit.
A separate reader or sender alone did not prevent the gaps.

Keep these replies in the end-to-end loss totals. A program receiving
bursts should keep the socket drained and check its own counters.
Do not infer a particular socket's behavior from the whole-machine
counter alone. No host-wide setting changed.

### Four independent clients on one Mac server

Four earlier hosted windows lost 60 requests between the client
transport and the server transport. Individual examples are in the
[client and relay](https://github.com/ilhaformosa/maverick/actions/runs/51652951232/job/159663335080)
and [subsequent control](https://github.com/ilhaformosa/maverick/actions/runs/51684294534/job/159767059184)
jobs. Neither the proxy queues nor the host-wide receive overflow
count showed a corresponding increase in those windows.

On a separate local Mac, the optimized driver delivered all 640,000
messages in 160 windows. A driver using the CI test build with the
same optimized programs missed three out of 384,000 across 96 windows.
All three were on one of the four clients in a same-program control.
That window counted 36 client transport datagrams as lost. A transport
loss indication alone can overstate missing messages at the receiving
application. It cannot locate a specific socket.

Two private server experiments used the same four-client workload.
One finished the current receive batch before checking both inputs.
The other kept the selected peer for at least one millisecond before
switching the connected batch sender. Other peers used the ordinary
path meanwhile. In direct paired comparisons the original program
also delivered every message, leaving no demonstrated delivery benefit.
The second proposal reduced the slowest client's speed by 6.49% at the
median with the CI-style driver and 3.27% with the optimized one. Host
interference affected 232 of 256 windows. All four clients recovered in
each window. Neither proposal entered the release. The remaining
client-to-server gaps warrant attention if they recur.

### What happens when an existing connection falls silent?

[The automatic recovery test](https://github.com/ilhaformosa/maverick/pull/245)
observed a previously working H3 connection and a replacement that
both stopped responding while H2 remained available. One SOCKS5 and
one HTTP CONNECT request timed out. Neither reached its destination.
A separate new request could use H2.

| Event | Observed time |
|---|---:|
| Both failures reported with a 2,500 ms connection budget | 2,505 ms |
| New H2 exchange by itself | 1,035 ms |
| From initial request to first successful new H2 exchange | 3,541 ms |
| Explicit wait through the temporary avoidance period | 30,101 ms |
| New HTTP CONNECT exchange over restored H3 | 21.104 ms |

The client used H2 for two UDP targets during avoidance and native
H3 for two after recovery. Each got one reply. The test preserved
the failed opens, checked for unintended contact with the failed
destination and did not replay either request. Other controls cover
target refusal, the wrong identity or credential, a protocol error,
a restarted server and a suspended client. These are local timings
with a deliberately silent path. They do not set a recovery deadline
for other applications or justify changing transport selection.

## Native package results

The package runs on the PR ([Mac](https://github.com/ilhaformosa/maverick/actions/runs/51719016443/job/159880989507), [Linux](https://github.com/ilhaformosa/maverick/actions/runs/51719016443/job/159880989644))
and on main ([Mac](https://github.com/ilhaformosa/maverick/actions/runs/51721433623/job/159888882555), [Linux](https://github.com/ilhaformosa/maverick/actions/runs/51721433623/job/159888882553))
used the same executable bytes per role on each platform.
The role rows have matched workloads. Separate controls put the same
new program in both positions or changed the application processes.
Extra workloads include deliberate catch-up traffic and Linux-specific
checks. Do not combine these rows to estimate a version effect.

| Platform | Role | Runs | Offered | Missing | Over 100 ms | Timed offers |
|---|---|---:|---:|---:|---:|---:|
| Mac | 1.12.0 | 42 | 558,000 | 245 | 1,605 | 554,000 |
| Mac | 1.13.0 | 42 | 558,000 | 1,107 | 21,128 | 554,000 |
| Mac | 1.13.0 controls | 24 | 384,000 | 0 | 3,577 | 384,000 |
| Mac | 1.13.0 extra | 2 | 2,000 | 0 | 0 | 2,000 |
| Linux | 1.12.0 | 42 | 558,000 | 0 | 16 | 554,000 |
| Linux | 1.13.0 | 42 | 558,000 | 0 | 0 | 554,000 |
| Linux | 1.13.0 controls | 88 | 1,408,000 | 0 | 0 | 1,408,000 |
| Linux | 1.13.0 extra | 10 | 16,000 | 0 | 0 | 10,000 |

The target and receiving application are distinct checkpoints.
The application missed 1,352 messages across three windows.
Of the replies that arrived, 26,326 were over 100 ms after the actual
send and 27,464 were over 100 ms from the intended schedule.
A missing message has no observed return time. Fixed-byte pressure
runs with 22,000 offers lack these delay counts.
All 270 windows with a separate recovery check passed. They verified
300 fresh TCP and UDP pairs, including four pairs in each of ten
four-client windows. The 22 fixed-byte windows have no separate check.
The original total of 258 omitted eight single-client timed windows and
four sender-pause windows whose records were under `samples[0].recovery`.
This correction uses the original observations and leaves delivery and
delay counts unchanged.
The longest recorded short request in the Mac startup comparisons
took 260.910 ms. On Linux it was 20.949 ms.

On the Mac without deliberate server pauses, the paired workloads
each offered 302,000 messages. A 1.12.0 automatic startup window
missed 217 before the proxy read them and 28 on the return path.
One 1.13.0 window with four independent clients missed ten between
client and server transport. Three clients received 1,000 replies
each. The fourth received 990. All four completed fresh TCP and UDP
exchanges. The client transport counted ten losses. The proxy queues
and machine-wide receive overflow count did not increase. This
observation resembles the earlier four-client symptom and remains
unresolved. There was no gap in the corresponding Linux tests.

The remaining 1,097 missing replies occurred together in one Mac
pause test. The matched 1.13.0 Mac rows had more missing and late
messages overall than the 1.12.0 rows. Smaller gaps in some controlled
local tests do not establish lower total loss in a hosted run.

### A delayed Mac window during qualification

The [Mac PR job](https://github.com/ilhaformosa/maverick/actions/runs/51719016443/job/159880989507)
requested eight 40 ms service pauses in each of four windows.
One 1.13.0 window missed 1,097 of 16,000 replies. Its actual pauses
lasted 40.253 to 51.217 ms. The other 1.13.0 window and both
1.12.0 windows at the same setting in that job had no gaps.

| Observation in that window | Messages | Difference from previous |
|---|---:|---:|
| Sent by application | 16,000 | |
| Read by proxy | 15,137 | 863 |
| Queued for targets | 15,103 | 34 |
| Reached targets and sent back by the server | 15,103 | 0 |
| Received by client transport | 14,903 | 200 |
| Delivered to and read by the application | 14,903 | 0 |

Fifteen of the 16 targets missed requests. Long missing sequences
overlapped around message 500 on several targets. The sender reached
305 messages in 1 ms and 702 in 10 ms. Host receive overflows increased
by 876. This cannot identify the affected socket or explain all gaps.
The client reported 34 rejections before its target workers and zero
session queue drops. The server reported 200 lost transport datagrams.
The two counts match separate gaps. The input queue counter cannot
distinguish its packet limit from its payload byte limit.

Of the replies that arrived, 14,801 took more than 100 ms. Seven of
32 short requests finished inside the load window. All finished
eventually. It took 706.458 ms from the first scheduled start to
the first completion. This is distinct from a
single slow handshake. Recovery used the same outer connection.
A fresh TCP request took 3.698 ms and a UDP exchange took 0.976 ms.
This recovery left the missing replies and the delay visible.

In the [corresponding main check](https://github.com/ilhaformosa/maverick/actions/runs/51721433623/job/159888882555),
the four 40 ms windows each received 16,000 replies with no delay
over 100 ms. All short requests finished within their windows.
Peak sends per 10 ms were 320 in each. The settings matched but the
actual schedules differed. The PR result remains part of the totals.
One event does not resolve which workload changes or limits would
reliably prevent it.

### Transfer rates in the hosted checks

Each job used both programs in both orders. The following values are
percentage differences between the two within-job medians, relative
to 1.12.0. Negative numbers indicate lower rates or lower CPU cost.
The two commits produced identical executables for each platform.

| Platform and measure | PR | Main |
|---|---:|---:|
| Mac H2 download | −16.09% | −25.05% |
| Mac H2 upload | +21.02% | +1.66% |
| Mac H2 simultaneous transfer | +17.08% | −18.18% |
| Mac H3 upload | +2.99% | −17.31% |
| Mac H3, shared, no pause, slowest stream | +22.01% | −32.30% |
| Mac H3, shared, 40 ms pauses, overall rate | −41.57% | −13.03% |
| Mac H3, shared, 40 ms pauses, slowest stream | −40.66% | −15.87% |
| Mac H3, shared, 40 ms pauses, CPU per GiB | +76.18% | +12.86% |
| Linux H2 download | +1.97% | +0.34% |
| Linux H2 upload | +5.32% | +1.31% |
| Linux H3 upload | +1.01% | +0.31% |
| Linux H3, four clients, slowest stream | −0.56% | −3.68% |

The Mac download and repeated-pause results warrant attention. In the
previous [intake change](https://github.com/ilhaformosa/maverick/pull/247),
Mac H2 downloads changed by −5.01% and −11.89%. In the change before
that, they changed by +27.17% and +17.63%. The two UDP socket changes
do not apply to an H2 download. For the release comparison the median
of the larger same-program download spreads in each job was 69.80%
on the Mac. The spread compares the fastest and slowest observations
in each role. The loss and delay in the pause test are real. The
available comparisons cannot separate a repeatable code effect from
differences in scheduling. There is no demonstrated general speedup
or guarantee against regression. All 64 transfer profiles recorded
zero proxy queue drops. No available socket counter showed a drop
in those profiles. They are separate from the UDP tests above.

## Local transport comparison

The two Mac executables came from the 1.12.0 release and the
[integrated build](https://github.com/ilhaformosa/maverick/actions/runs/51692419214).
The latter predates the version change. A control used the same 1.12.0
program in both positions before each comparison. Each block used both
positions twice and the next reversed the order. All four blocks per
comparison and all 224 trials were retained.

| Observation | Same program | Integrated vs 1.12.0 | Paired interval |
|---|---:|---:|---:|
| H2 4 GiB download rate | −1.16% | −1.15% | −12.89 to +12.16% |
| H2 1 GiB upload rate | +1.48% | −2.18% | −10.70 to +7.16% |
| H2 simultaneous transfer rate | +1.09% | −0.02% | −8.30 to +9.00% |
| H2 1 GiB file download rate | −21.83% | +13.81% | −43.64 to +129.83% |
| 256 KiB download after 500 ms idle, time | +51.44% | −6.46% | −43.79 to +55.66% |
| 4 MiB upload after 500 ms idle, time | +0.80% | +4.49% | −40.07 to +82.19% |
| Small files during a 512 MiB upload, time from plan | −10.50% | −14.98% | −53.14 to +54.26% |
| H2 client and server CPU per MiB at a fixed rate | −0.31% | −0.22% | −19.52 to +23.71% |
| H3 64 MiB upload rate on a reused connection | −13.96% | +25.35% | −9.06 to +72.79% |

The table uses the comparison script's paired changes and 95% intervals.
A positive rate means faster transfer. A positive time or CPU change
means higher cost. Changes are paired within blocks and need not equal
the ratio of two overall medians. With four blocks, a single pause
can shift an estimate substantially. These are descriptive intervals.

The changes in the four 4 MiB upload blocks after idle were +13.75%,
−36.84%, +41.60% and +17.20%. Earlier short-file concerns remain open.
The two fixed-rate comparisons each transferred 9,600 MiB and completed
1,920 short requests. All 32 trials passed recovery and delivered
the bytes offered. The application generator's CPU was measured
separately. Its paired change was +0.40%. The largest repeat gap for
combined proxy CPU was 32.89%.

Of 1,732 environment samples, 1,307 observed compilation. Some fell
between trials. Every comparison had at least one overlapping sample.
Reported temperature and memory pressure were normal. Swap counts
did not change. The network memory denial counter was unavailable.
These results establish transfer and recovery under the measured
conditions. They cannot establish a stable speedup or slowdown.

## Sustained load and recovery

A clean, optimized local Mac build of the
[integrated source](https://github.com/ilhaformosa/maverick/commit/ab8a5461f754d31ba78e228525edb58319069fe6)
ran [the load check](../scripts/check-local-load.sh) in 42
minutes and 48 seconds including build, observation, review and cleanup.
The later release preparation did not change Rust or Swift sources.
Each route had 16 concurrent long transfers, 64 KiB blocks and four
short requests per second. The offered blocks reflect actual timer
starts. The receiver checked 35,227,631,616 long-transfer
bytes in all. Each count matched what was sent. There were 69 fewer
starts than nominal and 1,338 writes started over 5 ms late.

| Route | Seconds | Nominal blocks | Started | Short flows | CPU ms/MiB | Peak MiB | Mixed TCP replies | Mixed UDP replies |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| H3 | 720 | 230,400 | 230,370 | 2,880 | 5.22 | 52.75 | 1,453 | 180,000 |
| Automatic | 600 | 192,000 | 191,962 | 2,400 | 5.36 | 49.50 | 1,453 | 180,000 |
| H2 | 360 | 115,200 | 115,199 | 1,440 | 2.92 | 39.17 | 1,453 | 180,000 |

CPU includes both proxy processes through draining, divided by long-flow
MiB. The generator is separate. Peak memory sums the two processes at
each sample. Those numbers apply to the sustained portion only. Each
route also ran a separate 180-second mixed exercise with independent
applications. The two TCP listeners handled 4,359 flows
with a reply, including 36 from external client processes.
All 540,000 numbered UDP messages reached the target and returned to
the application. Recorded proxy queue drops were zero. Automatic mode
used H3. Fixed H2 used reliable UDP.

Before the automatic client's planned shutdown it had admitted 2,430
TCP connections. The 16 long flows, 2,400 short flows and eight fresh
exchanges accounted for all 2,424 flows with replies. A cancellation,
four interrupted uploads and the connection held open on exit were
one-way checks. They had no reply to count.

The check included three rounds of congestion relief, a changed path,
a server restart and a paused client with an expired peer. All passed.
Each route also passed idle and reconnect checks. No second Maverick
load ran on this host. 114 of 208 samples observed other compilation,
and 67 showed other work using at least half the host CPU.
Thermal state and memory pressure were normal, with no observed swap
activity. The host UDP overflow count changed by 167. That counter
covers all programs and also rose during the TCP exercise. The network memory denial count was unavailable.
These observations do not establish delivery during longer stalls.

## Verification and delivery

The [local check](DEVELOPMENT.md) joins the product and offline suites
before the isolated backend examines the source and build tree.
Interrupted manual load checks retain completed stages and indicate
which evidence is missing. The release fixtures count each of the
five lockfiles and stop at a failed, omitted or duplicated audit.

An installation experiment kept all 720 checks per platform and
preserved the wait for a real H3 timeout on an H2-only service.
A sequential Mac run took 281.212 seconds and the paired one 222.727.
The latter also had a warmer build tree. Hosted timings below include
queueing, cold variation, blocked jobs and time waiting for code scans.

Two hosted failures mattered to this release.

* [The first run on main](https://github.com/ilhaformosa/maverick/pull/236)
  encountered a busy address during a Linux 1.6.0 dual-service restart.
  Only the failed work and its dependent gate ran again. The
  [follow-up](https://github.com/ilhaformosa/maverick/pull/237) reserved
  the original local ports during offline installation and review.
  Linux keeps one live installation at a time. macOS retains the
  two-version schedule. A small gap is still necessary while handing a
  port to a real program. The competing socket was never identified.
* [A later check](https://github.com/ilhaformosa/maverick/actions/runs/51652951232)
  stopped in the Mac inventory rejection tests after the package
  exchanges. The log did not say which assertion failed. A local replay
  passed, but that could not qualify the failed revision. The
  [test update](https://github.com/ilhaformosa/maverick/pull/240)
  moves each intentional mutation to a known comparison boundary,
  records a safe location for a failed assertion and refuses an
  unsuccessful source status query. It preserves all 65 negative
  checks. The exact cause of the earlier failure remains unknown.

Neither revision served as the release candidate. The published
revision passed its own first run on main.

### Keeping automatic fallback isolated

While adding 1.13.0 to the installed baselines, a local TLS test received
a SOCKS refusal with status 1. The original observation lacked the route
and cause. Its H2-only test server held a TCP port but left the same UDP
port available. With no competing peer all five combinations passed.
An independent test H3 server with a different identity on that UDP port
reproduced the same refusal in automatic mode. The four fixed cases
still passed. An identity error must stop fallback. This experiment
shows one way to reproduce the symptom. It does not identify a process
in the original failure.

The two automatic TLS checks now reserve the matching UDP port without
replying. Both must observe an actual probe, including the case where
the subsequent H2 handshake must be refused. A shared fixture holds
the companion port before any client exchange. Only a bind conflict
during setup can lead to another port selection. The test never retries
a rejected connection. These changes affect the tests after publication.
The CLI and the tag are unchanged.

### Swift coverage

[An independent query comparison](https://github.com/ilhaformosa/maverick/actions/runs/51665468926)
on the same source and toolchain ran all 27 default Swift rules. The
app build covered 32 of 41 Swift paths in 785 seconds. The expanded
build covered all 41 in 944 seconds. Both reported zero results.
The latter also compiled test and utility code, including the optional
credential probe. The comparison uploaded no analysis and accessed
no native credentials. Each release check still requires
successful Rust, Swift and Actions analyses on the actual revision.

A [second comparison](https://github.com/ilhaformosa/maverick/actions/runs/51694655608)
followed changes in seven Swift files. On the integrated source all
27 rules returned zero results in both jobs. The app scope covered
32 of 41 paths in 772 seconds. The expanded check covered all 41 in
1,131 seconds. It took 166 additional seconds in SwiftPM, another
164 seconds to build the utilities and credential probe, and more
time to finalize the database and run the queries. This confirms the
extra coverage but does not establish a faster default. Both comparisons
were read-only for the security dashboard. A zero result count cannot
rule out undetected problems.

### Scheduled dependency check

An [earlier daily check](https://github.com/ilhaformosa/maverick/actions/runs/51499752454)
caught the `etherparse` advisory. The [fix](https://github.com/ilhaformosa/maverick/actions/runs/51559571185)
moved the test dependency to 0.21.2 before 1.12.0. The
[next regular run](https://github.com/ilhaformosa/maverick/actions/runs/51716373659)
passed on its first attempt, as did the
[1.13.0 qualification PR](https://github.com/ilhaformosa/maverick/actions/runs/51719016260).
Both ran inventory and failure checks for both platforms. Before the
tag was pushed, the repository reported no open code scanning, dependency
or secret scanning alerts. This is a point-in-time observation.

### Delivery time

Use elapsed time through review and cleanup, including the original
failed checks, the one hosted job retry and time left idle while a local
study needed exclusive access. Each delivery includes both the PR and
main. The full sample also includes the release and its publication
checks. The completed routine group starts at PR 237 and excludes
publication and the unsuccessful main review at PR 238. The
groups overlap. They are descriptive, without adjustments for runner
speed or differences in the scope of each change.

| Sample | Deliveries | First-attempt workflows | Product CI | Push through review | Full elapsed | Longest |
|---|---:|---:|---:|---:|---:|---:|
| Previous baseline | 13 | 26/26 | 17m 53s | 37m 29s | 49m 59s | 55m 48s |
| All work through publication | 14 | 26/28 | 18m 29s | 38m 30s | 48m 28s | 58m 45s |
| Completed routine work after restart fix | 10 | 20/20 | 18m 06s | 38m 00s | 44m 13s | 52m 18s |
| First five in that group | 5 | 10/10 | 18m 34s | 39m 00s | 43m 36s | 52m 18s |
| Last five before release | 5 | 10/10 | 17m 20s | 37m 35s | 44m 50s | 49m 16s |
| Revised Linux schedule including publication | 6 | 12/12 | 17m 32s | 37m 39s | 47m 01s | 53m 50s |

Times are medians rounded to the nearest second, except the longest
full elapsed time. A workflow is counted as a first-attempt success
only when it passed without a rerun. A failed main check is included
in the full sample as time to close the investigation. It is
not a successful delivery. Summing worker time counts overlapping
jobs separately, including replaced work. Product CI used a median
of 47m 56s of worker time per workflow, compared with
45m 04s before. This is not a billing estimate.

[Moving the Linux harness](https://github.com/ilhaformosa/maverick/pull/243)
kept all required native and compatibility checks. The existing
variants runner now verifies the harness, publication fixtures and
previous application source. The public gate and the release path
both check these results. Swift was the last security result in
all 28 workflows. In six cases the analysis timestamp followed the
start of the final scan check. On the release revision the check waited
87 seconds before it could confirm the results. An analysis timestamp
alone does not show when results first became readable.

In PRs 243 through 247, the median for installed compatibility work
on the Mac went from 5m 40s in the previous baseline to
5m 18s. On Linux it went from 6m 15s to
8m 49s. The Linux checks keep one live installation at a time
after the restart conflict. Eleven previous deliveries covered 23 releases.
The last two and all five recent deliveries covered 24. Three of those
five finished within 45 minutes, compared with one of 13 in the previous
baseline. The recent group reached the 45-minute target for a full
delivery. It missed both a 16-minute product CI median
and a 35-minute median from push through review. The full sample
still includes slower work and failures.

## Limits and recovery

Use the matching guide and a private, compatible backup. Preserve earlier
files only while authorized. If access was exposed, follow the
[replacement procedure](OPERATOR.md#5-replace-exposed-access) even when
returning to an older executable. Confirm a fresh request in the intended
application after [checking the handoff](CLIENT_SETUP.md#check-the-client-and-start).

The tests exercise local traffic on a single host at a time. They cannot
establish real-network performance, multi-device interoperability,
production deployment, independent usability or long-term reliability.
The one-hour limit applied separately to each verification, including
preparation, repeated attempts, review and cleanup. The measurements do
not constitute a security audit or an anonymity guarantee.
