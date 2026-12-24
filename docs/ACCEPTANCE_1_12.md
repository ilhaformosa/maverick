# Maverick 1.12.0 acceptance

This record covers the [experimental CLI release](https://github.com/ilhaformosa/maverick/releases/tag/v1.12.0)
for Apple Silicon macOS and x86_64 Linux. The [release notes](releases/v1.12.0.md)
and [installation guide](STABLE_START_HERE.txt) describe the user-facing
changes. Application exercises used generated accounts and loopback
services. The local Menu build has a separate identity and distribution.

## What the release checks established

* The two 1.12.0 qualification jobs on each platform used the same
  executable bytes as their respective downloads. For each platform
  and version, eight matched windows on a shared local SOCKS5 input
  sent a total of 128,000 messages. The 1.11.0 and 1.12.0 programs
  missed 1,561 and 33 replies on macOS, respectively. On Linux the
  corresponding counts were 765 and zero. This comparison uses only
  the qualification PR and main, with fixed and automatic H3.
* The remaining 33 were missing before the Mac proxy read the messages.
  The host receive-overflow counter increased by 33. In a different
  configuration with separate local sockets the first short TCP request
  took 799 ms from its planned start. All 16,000 UDP replies arrived
  in that window, including 7,473 that took over 100 ms. The worst delays require further investigation.
* The local client distinguishes the two TCP listeners. Saving a local
  port preference does not create a credential copy. Explicit full
  saves still contain plaintext. Native Keychain storage remains off.

### Reading this record

| Question | Evidence |
|---|---|
| Which files can I verify? | [Release identity](#release-identity), [Mac build](#macos-application) |
| Did a request reach the chosen proxy? | [Listener checks](#tracking-a-request-in-a-second-application) |
| What survives a failed update? | [Profile recovery](#profile-updates-and-temporary-access), [credentials](#credential-lifecycle) |
| Can I use the same handoff? | [Operator and SDK](#operator-and-sdk) |
| Which H3 losses remain? | [Delivery and recovery](#h3-delivery-and-recovery), [Mac latency](#a-delayed-automatic-connection-on-macos), [application socket](#what-happened-after-the-linux-client-sent-a-reply), [multiple clients](#four-clients-under-load) |
| Did file transfer or CPU cost change? | [Controlled comparisons](#focused-transport-comparison), [mixed load](#sustained-load-interruption-and-cleanup) |
| What did CI cover? | [Delivery](#delivery-and-ci-stability), [Swift sources](#swift-extraction-and-archive-coverage) |

Evidence spans the implementation changes and release qualification.
Where a rehearsal used a development revision or substitute store,
its results apply only to that exercise.

## Release identity

The [reviewed change](https://github.com/ilhaformosa/maverick/pull/232)
and [merged revision](https://github.com/ilhaformosa/maverick/commit/e9438d54533076cc4e5f3cc10650f9b5a3c5b809)
passed all required checks. Both revisions had successful Rust, Swift
and Actions analyses with no open code scanning alerts at review.
The [main run](https://github.com/ilhaformosa/maverick/actions/runs/51562585367)
qualified both platforms on the first attempt. Executable bytes, license,
version and packaged guide matched their PR counterparts. Source records
identify the revision of each archive.

Each native job completed 690 installation, interoperability, upgrade
and recovery checks against 23 previous Stable releases. Each job also
retained the rollback rehearsal. The synthetic packaging tests ran separately.
The [publication workflow](https://github.com/ilhaformosa/maverick/actions/runs/51566168540)
selected the two qualified outputs and published the six CLI files.
When checked, the release was immutable, Stable and Latest. Each
download matched its main output and passed individual verification
against GitHub's release statement. The statement identified the
annotated tag object and all six digests. See the [download manifest](releases/v1.12.0.manifest)
and [trust limits](../SECURITY.md#download-verification). These checks
do not establish independent reproducibility of the builds.

The one-commit approval was removed and verified absent. After main
verification, final qualification, tagging, publication, download checks
and cleanup took 173 seconds within the original validation budget.

Advisory checks covered the five maintained lockfiles. The native
CycloneDX inventories recorded 178 components and 412 dependency edges
on macOS and 180 components and 413 edges on Linux. Normalizing only
Maverick package versions left the components, hashes and dependency
edges unchanged against the preceding build. The local inventory and
negative tests ran at the reviewed PR commit.

## macOS application

[Build identification](https://github.com/ilhaformosa/maverick/pull/223)
separates Menu version, build number, channel, source revision and signing
method from the embedded program's version, revision and digest. A
development package and a delivery package identify their different
origins. The delivery builder requires a clean checkout. A package
rehearsal uses a separate identifier. The prior local build remains
available.

The native job used the verified CLI as a test input for a package
rehearsal. It checked the extracted ZIP, embedded program, license,
icon and bundle signature. The verifier rejected mismatched channel,
revision and program inputs. It also rejected a modified core version
and changes to a sealed license. Delivery builds using a published CLI
have additional checks for the source description, tag and packaged
guide. These are separate from the test-input rehearsal.

An interactive launch of an extracted rehearsal build revealed an
unwanted line-break hyphen in a digest. The corrected About window
keeps identifiers on one line and shows version and source information
before the first import.

An ad hoc signature can support a local integrity check. It does not
establish a trusted developer identity or durable Keychain access. Menu
is a separate local build. No Apple account, signing credential,
notarization or public Mac distribution was used.

### Tracking a request in a second application

An isolated rehearsal of the Menu from [the listener change](https://github.com/ilhaformosa/maverick/pull/224)
used a generated client and a local server. The environment had its own
application support directory. A separate check of the directory resolved
by Foundation preceded launch. The synthetic application sent distinct
bytes both ways through OS-assigned SOCKS5 and HTTP CONNECT listeners.
The following observations used the running menu application.

| Exercise | Observation |
|---|---|
| Request sent only to the other listener | Both choices continued waiting for a new local request and reported the other activity separately. |
| HTTP reply in the final part of the 45 s interval | The completed check included the new local reply. Switching the listener reset the result. |
| End early | The result was cleared and the guide identified the early end. |
| Older connection delivers after a newer request fails | The newer request to an unavailable destination timed out in the test application. The guide reported failure before and after the older reply and in its final reading. |
| Suspend only the test core for 9.5 s | Address controls disappeared. The guide marked the interruption, disabled a new check and restored the controls with the next fresh status. The interrupted result stayed interrupted. |
| Connections lasting 140 s each | The core kept both working. After 90 s without a new first reply, the overview and Proxy menu still showed the remaining active TCP connection. |
| Both listeners active together | A new HTTP reply and other-listener activity appeared independently. |
| Final counters | SOCKS5 counted five requests, four first replies and one open failure. HTTP CONNECT counted five requests and five first replies. The totals matched all ten attempts with no active relays after completion. |

The window was closed during active traffic. A separate observer counted
on-screen windows for the test process without activating it. All 38
observations over 74 s returned zero. A new HTTP exchange succeeded in
the background and the child process remained the same. Bringing the
application forward showed a fresh reading. Normal stop then quit left
no managed process or saved profile. A handoff or an observed first
reply does not establish which app read the data or validate remote DNS.


### Profile updates and temporary access

The interactive rehearsal for [profile preferences](https://github.com/ilhaformosa/maverick/pull/225)
used a local development build with the same product sources as the
submitted change. The first build and an initial sheet-only change
both stalled during import. Samples showed AppKit searching for the next
keyboard view while disabling a button. Keeping one set of actions on
the parent view resolved both mouse and keyboard reproduction cases.
The layout tests by themselves had passed before the fix.

A synthetic peer held the original local SOCKS5 port throughout. The
busy-port error retained the review and offered a retry. Temporary ports
then worked for both SOCKS5 and HTTP CONNECT. While active there were
zero saved profiles and zero credential files. After stop the app
reported that nothing was saved. Replacing a malformed file cleared its
error without starting a new import.

- Explicit save installed one private credential file. Selecting Ports
  Only, quitting and relaunching preserved its exact bytes and count.
  One Command-Return started the profile. Both listeners relayed bytes.
- A new fixed H3 revision compared its addresses with the local choices
  actually in effect. The changed transport and trust policy appeared
  independently. A new full save retained the first file unchanged.
- Before a local reply the trial could not be preferred. After replies
  on both paths, promotion required a second confirmation. Restoring
  revision 1 rechecked it without starting it. Startup showed both
  changed addresses. Its own local preference still worked. Both
  credential files remained byte-identical through the switch.
- After a verified exchange on an open SOCKS5 stream, forced termination
  of the test app closed the stream. The observer found the child gone
  after 16 ms. Both listeners closed. This is one observation. An
  interrupted review directory contained only a byte-identical copy of
  the synthetic public CA.
- A separate malformed index allowed only a temporary session. Both
  protocols worked. Quitting from the live session left the original
  invalid index unchanged, no extra files in the library, no credential
  document, no pending review and no surviving managed process.

A Swift test recorded client file lookups during ordinary browsing,
one-time use, explicit rechecking of a missing file and an update to
the selected revision. Separate tests covered full saves.

## Credential lifecycle

Each of four independent Swift test hosts read a different stage of
a synthetic library. The parent kept a test store in memory. The private
review frame supplied the original handoff. The stored metadata had two
references and no credential values. Separate loopback services each
accepted only one account.

| Stage | Required result |
|---|---|
| Save | Separate the active and scheduled material, read both back and persist the settings, references and public CA. |
| Restart | Launch with the active material on the existing private channel. A failed second write must leave both original entries intact. Complete an explicit new revision. |
| Update | Block wrong settings, a denied read and a missing entry. Reject retirement using the wrong references. Launch with the scheduled material. Retire only the new revision. |
| Roll back | Reopen the original and verify the retained slot values. Stop the client. Retire the test revision and check for an empty store. |

The three launches required actual TCP and UDP replies from the target.
After each pair of flows the two servers had to report cumulative
authentication counts of (2, 0), (2, 2) and (4, 2). The HTTP CONNECT
counters showed no new TCP reply. A connection to the wrong peer or
a fallback to the wrong credential would fail this test.

The in-memory parent survives all four host exits. This proves the
replacement protocol under the tested interruptions. A durable store,
a changed code signature and a real user upgrade have different
failure modes. The test never enables new protected saves or migrates
existing credentials.

### Which identity survives a rebuild?

Two locally signed package rehearsals of Menu 1.3.0 used the same
bundle identifier, different application code and byte-identical
helpers. Both passed strict local code signature verification.
Inspecting the [designated requirement](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements/)
showed an implicit requirement bound to the code hash in both builds.
The helper requirement stayed the same. The outer app requirement
changed. Neither build had a provisioning profile or a Keychain access
group. This check inspected only the test programs. It cannot identify
the cause of a particular Keychain denial.

For new storage, prefer the [data protection keychain](https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains)
and verify the signed app's actual authorized access group. A dedicated
local signing identity would still leave the provisioning question open.
The first trial should use a separately authorized test identity, fresh
synthetic items and a deliberately excluded reader. Test installation,
a changed build, reinstallation, rollback, refusal, a missing item,
a partial update and recovery after interruption. The app should
resolve credentials. Its helper should receive only the needed private
startup frame. Distribution signing, notarization and migration each
need a separate decision. See the [identity options](LOCAL_VALIDATION.md#choosing-an-application-identity).

No real Keychain item was created or migrated for this release.
New native storage remains disabled.

## Operator and SDK

The [operator checks](OPERATOR.md) separate preparation, replacement
of the running service and the first verified connections. The
routine exercise kept one live stream open while preparing an emergency
replacement. Bytes still flowed in both directions. Stopping the old
service closed both ends. Separate checks rotated credentials and the
TLS identity together. An old certificate pin and a rejected account
were distinguished by the actual failure category.

In the [shared-account exercise](OPERATOR.md#recover-a-shared-credential),
two current accounts and one earlier credential shared a secret.
Preparing a single replacement from the complete file correctly
failed. The staged recovery preserved the original and unrelated
limits, replaced both affected accounts and removed the exposed
previous slot. Only the final combined service file was started.
Its live counters and separate clients confirmed rejection for all
three old handoffs. Both replacements and the unaffected account
exchanged TCP and UDP data. Offline acceptance alone would not have
established the change.

The [independent consumer](INTEGRATION.md#verify-from-a-separate-application)
exercised a minimal build, browser H2 and a build with H3 enabled.
Each server had to cover all six requested build and policy combinations.
A repeated pair could not substitute for a missing one. The current
consumer interrupted a synthetic save before either write, after one
and after both writes but before publishing the metadata. Only the
staged references were retired. The earlier selection could still
open a session. This is an in-memory store with explicit error cases.

A detached copy of the reviewed release candidate and a 1.11.0
application source build against the new SDK each ran all six cases
against two servers. The latter exercise kept the older application
logic. It checks source compatibility within the tested interface.

### One portable handoff on three clients

An isolated development rehearsal used one H2 pair generated by
`prepare-pair`. The sender explicitly allowed the v2 starter port
and resolved the public CA beside the source file. The verified
1.11.0 CLI imported the result. Staging the restored file with an
OS-assigned SOCKS5 port recovered the original client settings and
matching issuer. The original handoff bytes remained intact.

The CLI and standalone SDK client each used this handoff with the
same local service. Both exchanged TCP and UDP data. The Mac
rehearsal imported the matching link and separate credential. The
review button remained disabled until the required public CA file
was selected. Review showed browser H2 trust with the additional CA,
a pin, reliable UDP and the configured SOCKS5 port of 1080. We selected
**Use Once** and **Use automatic ports this time** before starting.

A separate process verified four bidirectional TCP exchanges, a
half-close and three distinct UDP replies through the actual temporary
listener. The app reported a TCP reply and three local UDP sends.
Command-Return stopped the session. No profile or credential document
was installed. After quitting, the test library contained no files,
the temporary listener had closed and the managed process had exited.

## H3 delivery and recovery

The [local study](H3_RECOVERY.md) separates the macOS input limit
from the per-target queue and later losses. We retained the original
hosted checks as a separate reference. On each of 22 reviewed revisions
the two native jobs compared their own build with 1.11.0. These are
observations across different changes and runner allocations. A row
marked current includes the development builds leading up to this
release. No throughput or loss threshold can override an integrity
failure.

### Original shared workload

Each window uses 16 distinct local associations and one H3 connection.
A late message arrived more than 100 ms after the actual local send.
The TCP gap is the longest interval from the first planned short
request to its completion or between successive completions, in
milliseconds. Stops include eight requested server pauses
of 10, 20, 40 or 60 ms per window.

| Host, condition, build | Windows | Sent | Missing | Windows with loss | Late | Windows with delays | Median gap | Largest gap |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Mac normal 1.11.0 | 66 | 1,056,000 | 0 | 0 | 1,479 | 4 | 81.36 | 408.18 |
| Mac normal current | 66 | 1,056,000 | 0 | 0 | 25 | 1 | 65.96 | 183.84 |
| Mac stops 1.11.0 | 176 | 2,816,000 | 393 | 1 | 35,045 | 33 | 98.97 | 839.1 |
| Mac stops current | 176 | 2,816,000 | 0 | 0 | 22,177 | 40 | 93.13 | 334.28 |
| Linux normal 1.11.0 | 66 | 1,056,000 | 0 | 0 | 0 | 0 | 7.58 | 14.42 |
| Linux normal current | 66 | 1,056,000 | 0 | 0 | 0 | 0 | 7.69 | 16.33 |
| Linux stops 1.11.0 | 176 | 2,816,000 | 0 | 0 | 724 | 6 | 44.32 | 99.37 |
| Linux stops current | 176 | 2,816,000 | 0 | 0 | 1,134 | 4 | 43.67 | 99.43 |

All 4,224,000 sends without forced stops in this workload received a
reply. Targets here use separate associations, so the Mac
allowance for shared input is inactive. A burst on one host can affect
many replies. The number of windows with the issue matters alongside
the message count. The 393 missing replies with stops came from
one 1.11.0 Mac window with requested 60 ms pauses. They were counted
as sent by the server and absent at client receipt. The recorded server
loss count was also 393. No application queue reported an overflow in
that window.

### Timing and the measurement process

We examined the original unpaused workload by window. A TCP gap is
long here when it exceeds 100 ms. Outside means at least one of the
32 short requests was not wholly inside the window. Initial counts
use the first consecutive run of late replies beginning at sequence
zero for each target. Top two is the sum for the two windows with the
most late replies. Counts in the last three columns are messages.

| Host | Windows | Late UDP | Long gap | Both | Outside | Late messages | Initial | Top two |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Mac | 132 | 5 | 36 | 4 | 9 | 1,504 | 110 | 1,373 |
| Linux | 132 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |

The [Mac window with the most late replies](https://github.com/ilhaformosa/maverick/actions/runs/51515353585/job/159206343162)
used the older role. It had 1,004 late replies, none in initial
runs, and a 245.95 ms TCP gap. Across all unpaused Mac windows
7.3% of late replies belonged to initial runs. The earlier
[2,608-reply incident](https://github.com/ilhaformosa/maverick/actions/runs/51466350375/job/159044678126)
had 97.4% in initial runs in a single window. Those denominators differ.

In execution order, the six Mac positions contributed
425, 0, 1,054, 0, 25 and 0 late replies. The updated program occupied
positions 2, 4 and 5 in every job. Position and program are confounded
in this historical workload. The reversed-order trials with retained
sessions below supply a different control. A reduction of 50% in severe
delays or 30% in maximum TCP interruption has not been demonstrated.

For the same unpaused windows, median cumulative CPU milliseconds
include workload setup and completion. The last column counts windows
in which the driver used more CPU than either endpoint alone.

| Host | Driver | Client | Server | Driver above both |
|---|---:|---:|---:|---:|
| Mac | 1,142.8 | 969.4 | 975.7 | 132/132 |
| Linux | 1,200.0 | 1,600.0 | 1,670.0 | 0/132 |

When a pause was requested, the driver signalled only its test server.
Delay measures time from the planned stop to completion of the stop
signal call. Interval runs from that point through the resume signal
call. These observations include scheduling and signalling overhead.
Neither timestamp reads the server's internal state. Each cell shows
median / p95 / maximum in milliseconds across the requested pauses.

| Host | Requested | Pauses | Delay | Interval |
|---|---:|---:|---|---|
| Mac | 10 | 704 | 1.00 / 4.60 / 30.77 | 12.00 / 13.98 / 86.25 |
| Mac | 20 | 704 | 1.14 / 5.47 / 22.66 | 22.09 / 24.24 / 75.24 |
| Mac | 40 | 704 | 1.03 / 6.89 / 27.15 | 42.09 / 43.95 / 59.47 |
| Mac | 60 | 704 | 1.17 / 5.90 / 15.69 | 62.05 / 63.70 / 87.42 |
| Linux | 10 | 704 | 0.79 / 1.78 / 4.79 | 11.54 / 11.96 / 14.02 |
| Linux | 20 | 704 | 0.84 / 1.80 / 4.91 | 21.32 / 21.93 / 23.45 |
| Linux | 40 | 704 | 0.84 / 1.79 / 3.91 | 41.29 / 41.93 / 42.81 |
| Linux | 60 | 704 | 0.86 / 2.06 / 4.77 | 61.42 / 61.96 / 64.24 |

### Work already in progress

Starting with the retained-session change, 544 further hosted windows
verified an existing TCP stream and 8,704 original UDP targets. They
also required verified new TCP and UDP traffic after pressure. The
processes had to report one H3 connection, matching admissions and no
replacement. First replies use the nominal load end as the origin.
For UDP each window contributes its last of 16 original replies.
Fresh work ends after both exchanges. Values are median / p95 / maximum
in milliseconds. In-load counts only the midpoint checks completed
inside the window.

| Platform | Windows | In-load | UDP targets | Original TCP | Original UDP | Fresh work |
|---|---:|---:|---:|---|---|---|
| Mac | 120 | 120 | 1,920 | 6.49 / 19.09 / 35.15 | 6.63 / 17.75 / 30.2 | 31.63 / 51.3 / 62.86 |
| Linux | 424 | 424 | 6,784 | 2.38 / 7.3 / 11.08 | 3.04 / 5.04 / 6.7 | 10.84 / 16.48 / 19.22 |

| Platform | Start after pressure (ms) | Change in two-way rate (%) | Driver CPU above each endpoint |
|---|---|---|---:|
| Mac | 123.42 / 1086.7 / 1144.11 | +9.16 (-66.15 to +197.90) | 109/120 |
| Linux | 173.77 / 1050.07 / 1084.55 | +19.98 (-19.34 to +58.76) | 0/424 |

The second two-way transfer starts after recovery, including the
numbered reply cutoff if needed. Start times again use median / p95 /
maximum. Change is the median of the within-window changes from the
first transfer, with the observed range. Each direction carries 4 MiB
of verified data. Connection setup time is separate. This short transfer
tests progress on the existing connection. Sustained recovery speed
can differ. The driver comparison uses the measured pressure and
recovery interval, excluding both two-way reference transfers.

### A delayed automatic connection on macOS

The retained-session exercise also runs automatic mode with **16
separate local associations**, one destination per association. Each
window used one outer H3 connection. The input reserve requires at least
eight simultaneous destinations on one association. It was inactive
in these windows. Each cell below lists both runs in execution order
for its role. Late counts use actual send times. First setup covers
the first short TCP request, including creation of the local target,
SOCKS5 negotiation and target acceptance. Gap is the longest interval
between short completions, including the initial wait. Times are in ms.
A is the earlier CLI and B is the build from that revision.

| Job | Late A | Late B | First setup A | First setup B | Gap A | Gap B |
|---|---|---|---|---|---|---|
| [#228 head](https://github.com/ilhaformosa/maverick/actions/runs/51520674562/job/159223588857) | 0 / 0 | 0 / 0 | 6.9 / 10.6 | 12.2 / 8.1 | 42.0 / 46.4 | 61.8 / 35.1 |
| [#228 main](https://github.com/ilhaformosa/maverick/actions/runs/51523294610/job/159232072354) | 0 / 0 | 0 / 0 | 46.1 / 18.6 | 19.6 / 20.8 | 115.8 / 40.9 | 81.6 / 46.9 |
| [#229 head](https://github.com/ilhaformosa/maverick/actions/runs/51526197427/job/159241503949) | 0 / 0 | 0 / 0 | 14.0 / 21.2 | 115.7 / 16.4 | 137.1 / 138.0 | 159.9 / 79.7 |
| [#229 main](https://github.com/ilhaformosa/maverick/actions/runs/51529207549/job/159251323634) | 0 / 0 | 0 / 0 | 9.1 / 14.5 | 19.5 / 11.2 | 22.6 / 52.3 | 47.1 / 83.7 |
| [#230 head](https://github.com/ilhaformosa/maverick/actions/runs/51532225375/job/159261139780) | 0 / 0 | 0 / 0 | 18.3 / 19.8 | 26.1 / 11.3 | 110.8 / 39.5 | 98.2 / 41.8 |
| [#230 main](https://github.com/ilhaformosa/maverick/actions/runs/51535265658/job/159271082388) | 0 / 0 | 0 / 0 | 14.5 / 10.5 | 16.7 / 28.4 | 55.9 / 70.7 | 81.9 / 67.4 |
| [#231 head](https://github.com/ilhaformosa/maverick/actions/runs/51538353079/job/159281077034) | 789 / 0 | 0 / 0 | 12.5 / 49.1 | 178.2 / 28.9 | 240.2 / 64.6 | 206.1 / 114.5 |
| [#231 main](https://github.com/ilhaformosa/maverick/actions/runs/51541407685/job/159291077237) | 0 / 0 | 0 / 0 | 14.4 / 7.5 | 23.1 / 48.4 | 43.8 / 54.2 | 69.2 / 87.0 |
| [#232 head](https://github.com/ilhaformosa/maverick/actions/runs/51559571152/job/159351275802) | 0 / 0 | 7,473 / 0 | 19.7 / 25.9 | 790.6 / 26.9 | 104.9 / 136.6 | 799.1 / 98.0 |
| [#232 main](https://github.com/ilhaformosa/maverick/actions/runs/51562585367/job/159361357980) | 0 / 0 | 0 / 0 | 21.4 / 28.3 | 35.5 / 15.9 | 101.1 / 88.8 | 83.1 / 76.9 |

In one qualification window the first TCP exchange began 1.314 ms
after its planned start. Setup took 790.555 ms, followed by 6.837 ms to
first byte and 0.391 ms to finish. This accounts for the 799.097 ms gap.
Only 17 of 32 requests completed inside the load, although all 32
eventually returned the expected bytes. The existing stream's midpoint
exchange took 198.218 ms. The largest lag at the driver's 100 ms timer
samples was 10.739 ms. This cannot rule out scheduling delays in the
proxy processes or between samples.

All 16,000 UDP replies arrived. Of the 7,473 over 100 ms, 1,734 were among
the first 250 messages per target. The other 5,739 occurred later.
After the nominal end, the original TCP marker finished in 4.551 ms,
the last of 16 original UDP markers in 12.609 ms and fresh TCP and UDP
in 32.658 ms. No queue overflow or replacement connection was recorded.

All messages arrived in the four 1.12.0 qualification windows for this
case. Only one had late replies. Most of the first TCP wait occurred
during connection setup. The trace cannot isolate
which side or scheduling step was responsible. Recovery does not
erase the interruption. Keep the outlier when reviewing future builds.

### Local follow-up with the qualification program

Before tagging, we used the verified macOS PR executable and the
same driver build options as the hosted jobs. The first 72 windows
used this program in both positions (A/A). The following 72 compared
1.11.0 (Old) with the PR executable (New). All 144 windows met the
admission, retained-session, new-work and timing criteria for
comparison. Six blocks rotated the three cases so each role occupied
all 12 execution positions per case. This took 226 seconds within
the release deadline, without a competing local build. Recorded memory
pressure remained normal with no swap changes. Other host activity
continued. No stops were requested.

| Mode, local inputs | Role | Windows | Sent | Missing | Late | Max first setup (ms) | Max gap (ms) |
|---|---|---:|---:|---:|---:|---:|---:|
| Automatic, separate | A/A | 24 | 384,000 | 0 | 0 | 9.68 | 33.57 |
| Automatic, separate | Old | 12 | 192,000 | 0 | 0 | 8.39 | 21.86 |
| Automatic, separate | New | 12 | 192,000 | 0 | 0 | 8.42 | 30.11 |
| Fixed, shared | A/A | 24 | 384,000 | 0 | 0 | 15.05 | 18.52 |
| Fixed, shared | Old | 12 | 192,000 | 0 | 0 | 9.71 | 17.17 |
| Fixed, shared | New | 12 | 192,000 | 0 | 0 | 7.98 | 22.62 |
| Automatic, shared | A/A | 24 | 384,000 | 0 | 0 | 14.56 | 40.95 |
| Automatic, shared | Old | 12 | 192,000 | 0 | 0 | 9.51 | 15.55 |
| Automatic, shared | New | 12 | 192,000 | 0 | 0 | 8.47 | 19.42 |

All 4,608 short exchanges completed within the load interval. After the nominal window the
slowest observed completions were 6.59 ms for the original stream,
6.48 ms for the original UDP targets and 19.70 ms for new work.
The application received all 2,304,000 numbered replies. None took
more than 100 ms from actual send.

For each case we compared the sums in the two positions per build
within a block. Cells show median signed change for New versus Old /
median absolute change in A/A. Slowest uses the minimum TCP stream
rate per window. CPU includes both proxies through recovery per GiB
of bulk data.

| Mode, local inputs | Rate | Slowest | CPU/GiB | Max gap | First setup |
|---|---:|---:|---:|---:|---:|
| Automatic, separate | +0.33% / 1.04% | +0.03% / 1.35% | -0.30% / 1.19% | +4.66% / 8.44% | +3.10% / 7.39% |
| Fixed, shared | -1.52% / 0.70% | -0.65% / 1.22% | +1.59% / 0.60% | +7.43% / 1.06% | -5.07% / 10.04% |
| Automatic, shared | -1.06% / 0.90% | -0.75% / 0.94% | +1.23% / 0.62% | +6.41% / 11.00% | -3.56% / 8.81% |

The fixed shared case had lower throughput in all six comparisons.
Using the geometric mean of six block ratios and a Student interval
on the logs, the change was −1.19% (95% interval −2.04% to −0.33%).
Its CPU cost rose 1.22% (+0.39% to +2.06%). The minimum stream rate
in the automatic shared case fell 1.25% (−2.46% to −0.03%). These
are possible small costs. The corresponding signed A/A changes
were −0.83%, +0.87% and +0.40%. The measurements used sequential
sessions and many metrics. The intervals do not account for multiple
comparisons. They do not isolate the cost of the buffer adjustment.

We kept the bounded input change for the reproducible improvement
during short stalls. We make no speed claim. The 799 ms interruption
remains unexplained. Its absence in this follow-up does not establish
that it was fixed.

### One local socket for all targets

[Before the Linux change](https://github.com/ilhaformosa/maverick/pull/228),
both programs used the same Linux input allowance. All 16 fixed and
automatic shared-input windows across the PR and main missed messages
(1,381 out of 256,000). Every gap matched the socket drop count at local
intake. The same loss never appears twice in the total. In both jobs
every missing message belonged to a burst with more large packets. The
56 separate-input controls delivered every message.

The following windows use one association for all 16 targets. The
first Mac group covers the [initial increase](https://github.com/ilhaformosa/maverick/pull/228)
and the [Linux change](https://github.com/ilhaformosa/maverick/pull/229).
The second Mac group covers the further increase to 320 KiB through
qualification. These values identify the updated program's maximum
request per input. The 1.11.0 build uses the 128 KiB request.
Linux results begin at its first increase to 208 KiB. Updated and
1.11.0 ran on the same host in both orders. Each fixed or automatic window
required native H3 admission. Loss after intake includes everything
between local receipt and the observing application.

| Platform, route, build | Windows | Sent | Missing | Affected windows | Before intake | After intake | Late |
|---|---:|---:|---:|---:|---:|---:|---:|
| Linux fixed 1.11.0 | 16 | 256,000 | 1,586 | 16 | 1,578 | 8 | 0 |
| Linux fixed updated | 16 | 256,000 | 10 | 2 | 0 | 10 | 0 |
| Linux auto 1.11.0 | 16 | 256,000 | 1,490 | 16 | 1,490 | 0 | 0 |
| Linux auto updated | 16 | 256,000 | 0 | 0 | 0 | 0 | 0 |
| Mac 208 fixed 1.11.0 | 8 | 128,000 | 294 | 4 | 294 | 0 | 0 |
| Mac 208 fixed updated | 8 | 128,000 | 550 | 3 | 550 | 0 | 0 |
| Mac 208 auto 1.11.0 | 8 | 128,000 | 1,401 | 6 | 1,013 | 388 | 206 |
| Mac 208 auto updated | 8 | 128,000 | 137 | 1 | 137 | 0 | 0 |
| Mac 320 fixed 1.11.0 | 12 | 192,000 | 1,634 | 8 | 1,634 | 0 | 0 |
| Mac 320 fixed updated | 12 | 192,000 | 33 | 1 | 33 | 0 | 0 |
| Mac 320 auto 1.11.0 | 12 | 192,000 | 1,519 | 8 | 1,519 | 0 | 0 |
| Mac 320 auto updated | 12 | 192,000 | 0 | 0 | 0 | 0 | 0 |

### What happened after the Linux client sent a reply?

A successful UDP send can still be followed by a drop at the receiving
application. We counted the application's socket once per window,
even when the same counter appeared in all 16 target reports. This
table separates loss before intake, between intake and the local
send, and after that send. Both comparison roles were run again with
the identical updated program. Those controls have separate rows.
The socket size here is the receiving **application's** measured
buffer. It is distinct from the allowance requested by the proxy.

| App bytes | Program | Windows | Sent | Intake loss | Intermediate | App loss | Late |
|---:|---|---:|---:|---:|---:|---:|---:|
| 212,992 | 1.11.0 | 4 | 64,000 | 526 | 0 | 8 | 0 |
| 212,992 | Updated | 4 | 64,000 | 0 | 0 | 10 | 0 |
| 212,992 | Identical updated | 8 | 128,000 | 0 | 0 | 77 | 0 |
| 1,048,576 | 1.11.0 | 28 | 448,000 | 2,542 | 0 | 0 | 0 |
| 1,048,576 | Updated | 28 | 448,000 | 0 | 0 | 0 | 0 |
| 1,048,576 | Identical updated | 56 | 896,000 | 0 | 0 | 0 | 0 |

Across eight Linux jobs the earlier CLI missed 3,068 messages before
intake. Those losses matched the SOCKS5 receive counter. We saw no
loss at that step with the updated CLI in either the paired comparison
or the same-program controls. For each window with loss after local send,
the receiving socket reported the same loss. These windows occurred in
[PR 231](https://github.com/ilhaformosa/maverick/actions/runs/51538353079).
The experiment did not control socket size and scheduling independently.
It cannot attribute those losses to buffer size alone or to a code change.

The next table splits the missing replies by sequence number within
each target, including both intake and receiving application losses.

| Program | First 250 | Remaining 750 |
|---|---:|---:|
| 1.11.0 | 736 | 2,340 |
| Updated | 0 | 10 |
| Identical updated | 13 | 64 |

All shared-input windows used the default worker settings. With
separate inputs Linux delivered every reply across 64 single-worker
and 160 default-worker windows. These controls leave single-worker
delivery through one shared input untested.

### Competing Linux transfers

Each job placed the two roles in both orders for each mode. Compare
their mean values within a job. Rows comparing versions show the median
signed change across comparable jobs. Identical-program rows show the
median absolute difference. Rate divides the combined two-way bytes
by time to the last of 16 stream completions. Slowest uses the
minimum individual rate, with each stream timed to its own completion.
CPU is the combined proxy time including
recovery per GiB of bulk TCP. Gap includes the wait for the first
short completion. UDP p95 uses the worst target in each window.

| Mode | Comparison | Rate | Slowest | CPU/GiB | Gap | UDP p95 |
|---|---|---:|---:|---:|---:|---:|
| Fixed H3 | Updated vs 1.11.0 | -0.35% | +1.32% | +0.50% | -8.05% | +2.34% |
| Fixed H3 | Identical updated | 0.72% | 4.57% | 0.66% | 7.34% | 3.94% |
| Automatic | Updated vs 1.11.0 | -0.34% | +0.13% | +0.79% | -2.05% | -1.77% |
| Automatic | Identical updated | 0.99% | 2.30% | 0.80% | 7.40% | 4.04% |

All shared-input windows met the timing criteria. The streams in a
window share a connection. Results within a job share a host. This
sample cannot guarantee per-client fairness or predict delivery on
another host.

### Four clients under load

The two default-worker exercises represent different traffic. The
fixed-byte exercise sends UDP from one of the four TCP clients. The
fixed-time exercise sends UDP from each client. The two missing
columns refer to the path up to the target and from there back to
the application. Affected counts windows with at least one missing
reply. Worst is the largest missing count in one window.

| Host, senders, build | Windows | Sent | Up | Back | Affected | Worst |
|---|---:|---:|---:|---:|---:|---:|
| Mac One sender 1.11.0 | 22 | 22,000 | 0 | 0 | 0 | 0 |
| Mac One sender updated | 22 | 22,000 | 0 | 0 | 0 | 0 |
| Mac Four senders 1.11.0 | 22 | 88,000 | 0 | 0 | 0 | 0 |
| Mac Four senders updated | 22 | 88,000 | 19 | 0 | 1 | 19 |
| Linux One sender 1.11.0 | 22 | 22,000 | 0 | 0 | 0 | 0 |
| Linux One sender updated | 22 | 22,000 | 0 | 0 | 0 | 0 |
| Linux Four senders 1.11.0 | 22 | 88,000 | 0 | 0 | 0 | 0 |
| Linux Four senders updated | 22 | 88,000 | 0 | 0 | 0 | 0 |

Additional checks of the updated role used constrained Linux worker
counts, or paused one sender with default workers on a single client.
Worker pairs list client then server. The exercises use different loads. These rows remain separate from the version
comparisons.

| Exercise | Workers | Windows | Sent | Missing | Affected |
|---|---|---:|---:|---:|---:|
| Linux Fixed bytes | 1 / 1 | 22 | 22,000 | 0 | 0 |
| Linux Fixed bytes | 1 / 4 | 22 | 22,000 | 0 | 0 |
| Linux Fixed bytes | 4 / 4 | 22 | 22,000 | 0 | 0 |
| Linux Fixed time | 1 / 1 | 22 | 88,000 | 0 | 0 |
| Linux Sender pause | default | 22 | 22,000 | 0 | 0 |
| Mac Sender pause | default | 22 | 22,000 | 0 | 0 |

The 19 missing messages occurred together on the
[profile PR](https://github.com/ilhaformosa/maverick/pull/225),
before the shared-input changes. The client counted them as sent.
The server did not count them as received. This observation cannot
distinguish all the steps between the two counters.

A pressure exercise can finish with missing replies. The [local
investigation](H3_RECOVERY.md#competition-across-four-clients) records alternatives
that lost delivery or reduced the slowest client's rate. We retained
the existing scheduling and best-effort UDP semantics. No user
datagrams are resent automatically to compensate for missing replies.

## Focused transport comparison

The [pre-version main build](https://github.com/ilhaformosa/maverick/commit/118e871638f8cb2461a210a00dad1d57f9d76fbe)
and the published 1.11.0 executable still reported the same version.
Their SHA-256 prefixes were `941b38b5e690165e` and `79529c941fca4fa2` respectively.
We compared these native macOS programs before changing the package
version. The figures below belong to those files. They do not measure
the downloaded 1.12.0 archive.

Each of seven workloads used four blocks comparing the old program
with itself and four comparing the two programs. Each block used
ABBA or BAAB, reversing order within each pair of blocks. The validation
took 37 min 42 s from setup through final review, including 224 test
invocations. All four opaque H3 aliases visited every position. The H2 trials used the ordinary role labels. No parallel
build or other project load test ran. Thermal and memory pressure
remained normal at sample times. No swap change was observed.
Other applications remained active. The local network allocation
failure counter was unavailable. Direct TCP controls varied considerably,
including a 52.8% range in the 64 MiB upload reference session.

Old and new are medians of four block centers. A center uses the
geometric mean of two trials of the same program. Paired change uses
the geometric mean of the four new-to-old ratios. Its approximate 95%
interval uses the four log ratios and a Student t distribution. Small
samples, system drift and many metrics limit the conclusions. A/A
is the signed change when both roles ran the old program. Spread
is the largest of the absolute A/A change, median within-block repeat
gaps and absolute H3 copy effects across both comparisons. CPU totals
combine the client and server. The driver is separate.

| Metric | Old | New | Paired | Interval | A/A | Spread |
|---|---:|---:|---:|---|---:|---:|
| H2 download 4 GiB (Gbps) | 20.508 | 20.456 | -0.15% | -1.31 to +1.03% | +0.37% | 1.73% |
| H2 download 4 GiB (CPU s/GiB) | 0.826 | 0.828 | +0.21% | -0.69 to +1.11% | -0.15% | 1.20% |
| H2 upload 1 GiB (Gbps) | 20.837 | 20.784 | +0.01% | -2.62 to +2.71% | +0.32% | 4.58% |
| H2 upload 1 GiB (CPU s/GiB) | 0.772 | 0.783 | +0.36% | -6.85 to +8.12% | -1.61% | 8.98% |
| H2 duplex 1 GiB each way (aggregate Gbps) | 20.814 | 20.956 | +0.36% | -1.15 to +1.91% | -0.12% | 1.81% |
| H2 duplex 1 GiB each way (CPU s/GiB) | 0.800 | 0.797 | -0.37% | -1.98 to +1.27% | +0.26% | 2.28% |
| H2 file 1 GiB (Gbps) | 21.399 | 21.401 | -2.22% | -9.53 to +5.69% | -0.54% | 4.29% |
| H2 file 1 GiB (CPU s/GiB) | 0.756 | 0.756 | -0.30% | -1.40 to +0.81% | -1.79% | 1.90% |
| H2 256 KiB down, first two (ms) | 16.220 | 15.306 | -3.53% | -10.11 to +3.53% | -1.66% | 11.65% |
| H2 256 KiB down, warm (ms) | 6.216 | 6.239 | +0.01% | -1.82 to +1.87% | -1.06% | 1.67% |
| H2 256 KiB down, after idle (ms) | 13.829 | 13.696 | +7.23% | -48.80 to +124.58% | -9.06% | 49.94% |
| H2 4 MiB up, first two (ms) | 26.836 | 26.617 | +2.04% | -15.44 to +23.13% | +2.37% | 10.69% |
| H2 4 MiB up, warm (ms) | 11.197 | 11.114 | -0.89% | -3.00 to +1.27% | +0.18% | 2.77% |
| H2 4 MiB up, after idle (ms) | 17.558 | 21.165 | +16.55% | -21.77 to +73.65% | -2.90% | 55.13% |
| H2 scheduled files during upload (mean ms) | 20.593 | 19.883 | -1.91% | -12.91 to +10.47% | +0.58% | 7.51% |
| H2 concurrent 512 MiB upload (ms) | 243.317 | 241.873 | -1.02% | -6.34 to +4.60% | -0.98% | 5.04% |
| H2 paced combined (CPU ms/MiB) | 5.439 | 5.414 | +0.88% | -7.75 to +10.31% | +2.01% | 8.18% |
| H2 paced client (CPU ms/MiB) | 2.706 | 2.677 | +0.48% | -8.04 to +9.80% | +2.09% | 7.66% |
| H2 paced server (CPU ms/MiB) | 2.733 | 2.741 | +1.26% | -7.50 to +10.85% | +1.93% | 8.70% |
| H2 paced driver (CPU ms/MiB) | 3.615 | 3.604 | +0.97% | -7.47 to +10.17% | +1.45% | 5.54% |
| H3 64 MiB up, cold (Gbps) | 17.836 | 17.774 | +0.31% | -7.61 to +8.92% | -2.71% | 9.05% |
| H3 64 MiB up, reuse (Gbps) | 17.077 | 16.856 | -0.30% | -4.53 to +4.13% | -1.78% | 5.32% |
| H3 64 MiB up, profile (Gbps) | 16.988 | 17.010 | -0.25% | -2.45 to +2.00% | -0.17% | 1.47% |

Duplex totals include both directions. H3 upload rates measure transfer
time, excluding startup and setup. The profile uses the median of three
repeats. Each overlap trial averages seven smaller files, measured from
their planned starts.

The 1 GiB file measurement includes three transfers per invocation.
One block was 8.83% slower. The other changes were +0.26%, −1.72%
and +1.77%. Data after a 500 ms idle are especially variable. The
4 MiB upload changes were +24.55%, +61.42%, −2.00% and −6.34%.
Keep this as an unresolved observation. Each warm number uses a
median of 32 downloads or 16 uploads per invocation. All seven smaller files overlapped the
512 MiB upload in every trial.

Every paced run completed 600 MiB on 16 streams, 9,600 writes of
64 KiB and 120 short flows over a 30 s load, then verified recovery.
The four combined CPU changes were +8.21%, −1.50%, +2.40% and −5.13%.
No sustained CPU saving was established. We did not find a repeatable
throughput loss above 5%, CPU increase above 10% or short-file
regression with stable controls. The intervals still allow meaningful
changes in some workloads. This evidence does not justify a broader
H2 implementation change.

### How much can the host move a result?

Four earlier jobs per platform used byte-identical 1.11.0 executables
in both positions. Each job had two four-position blocks with reversed
order. For each program invocation take the median of its three 64 MiB
transfers per direction. Compare the two role means within a block.
The table gives the median absolute percentage difference over eight
blocks. CPU uses the combined process cost per GiB.

| Platform | Transport | Download | Upload | Duplex | CPU per GiB |
|---|---|---:|---:|---:|---:|
| macOS | H2 | 6.78% | 13.05% | 19.51% | 7.12% |
| macOS | H3 | 10.95% | 16.46% | 6.40% | 5.23% |
| Linux | H2 | 4.40% | 3.66% | 2.36% | 1.15% |
| Linux | H3 | 3.02% | 3.97% | 2.32% | 2.08% |

These observations come from the [CI scheduling change](https://github.com/ilhaformosa/maverick/pull/222)
and [Menu package change](https://github.com/ilhaformosa/maverick/pull/223).
They describe the spread in this sample. They are not a universal error
bound. Keep the native measurements for investigation and compare
transfer changes with independent local controls.

## Sustained load, interruption and cleanup

A separate [manual load check](LOCAL_VALIDATION.md) exercised the
same pre-version source on a clean checkout using a local optimized
build. The three consecutive loads, concurrent applications, three
sets of four interruption cases, idle period and cleanup took
41 min 56 s in total. All 15 checks passed.
The CPU column adds client and server time per MiB of sustained
traffic. Peak memory is the highest sampled sum of their resident
sizes. The last two columns refer to a separate 180 s mixed window
per mode within the same session.

| Mode | Load (s) | MiB | Short TCP | CPU ms/MiB | Peak MiB | Mixed TCP with reply | Mixed UDP received/sent |
|---|---:|---:|---:|---:|---:|---:|---:|
| H3 | 720 | 14,400 | 2,880 | 8.65 | 47.94 | 1,453 | 180,000/180,000 |
| Automatic | 600 | 12,000 | 2,400 | 9.03 | 46.70 | 1,453 | 180,000/180,000 |
| H2 | 360 | 7,198.4375 | 1,440 | 6.01 | 39.34 | 1,453 | 180,000/180,000 |

Each load kept 16 streams active alongside short requests. H2 started
115,175 writes of 64 KiB, 25 fewer than the nominal 115,200. Its
independent 100 ms timers delay missed ticks. The sender stops on the
common deadline without making up that work. The final 7,548,108,800
bytes received matched actual writes and the content checks passed.
Use the delivered workload as the denominator for CPU cost.

The healthy automatic run admitted 2,430 TCP flows through H3 and none through H2.
It recorded 2,424 with a reply. The six others match an intentional
cancellation, four interrupted targets and one stream held until client
shutdown. Eight new replies followed the interruption drill. The mixed
windows included 36 replies to independent applications. H3 and
automatic mode used native UDP. H2 used its reliable carrier. The
target counts, local sends and actual receiving application all agreed.
No proxy queue overflow was recorded in these checks.

Interruption cases included congestion and recovery, changing path
conditions, a server restart and client suspension with remote idle
expiry. Applications using both local listeners reconnected after
120 seconds of idle in all modes. There was no remaining client
or server process. All 209 host samples showed normal thermal and
memory pressure with no change in swap counters. These short local
checks cannot establish behavior over days or on another device.

## Delivery and CI stability

This sample covers [product workflows](https://github.com/ilhaformosa/maverick/actions/workflows/ci.yml)
511 through 532. All 22 passed on the first attempt, covering both
the PR head and main for all 11 changes. No run failed or was
cancelled. This excludes the separate extraction and publication
workflows. The timing columns use minutes and seconds.

| Change | PR | Main | Push through review | Full validation |
|---|---:|---:|---:|---:|
| [CI order](https://github.com/ilhaformosa/maverick/pull/222) | [17:36](https://github.com/ilhaformosa/maverick/actions/runs/51483530196) | [18:06](https://github.com/ilhaformosa/maverick/actions/runs/51486241244) | 36:55 | 44:28 |
| [Menu packages](https://github.com/ilhaformosa/maverick/pull/223) | [16:08](https://github.com/ilhaformosa/maverick/actions/runs/51489084667) | [15:37](https://github.com/ilhaformosa/maverick/actions/runs/51491613055) | 32:48 | 45:21 |
| [Proxy activity](https://github.com/ilhaformosa/maverick/pull/224) | [18:34](https://github.com/ilhaformosa/maverick/actions/runs/51498432939) | [18:20](https://github.com/ilhaformosa/maverick/actions/runs/51501332896) | 42:14 | 49:35 |
| [Profiles](https://github.com/ilhaformosa/maverick/pull/225) | [19:23](https://github.com/ilhaformosa/maverick/actions/runs/51504644011) | [17:34](https://github.com/ilhaformosa/maverick/actions/runs/51507548573) | 38:17 | 55:48 |
| [Credential recovery](https://github.com/ilhaformosa/maverick/pull/226) | [17:56](https://github.com/ilhaformosa/maverick/actions/runs/51510193090) | [17:16](https://github.com/ilhaformosa/maverick/actions/runs/51512792887) | 36:17 | 50:18 |
| [Swift extraction](https://github.com/ilhaformosa/maverick/pull/227) | [16:54](https://github.com/ilhaformosa/maverick/actions/runs/51515353585) | [17:24](https://github.com/ilhaformosa/maverick/actions/runs/51517942434) | 35:43 | 49:26 |
| [H3 recovery](https://github.com/ilhaformosa/maverick/pull/228) | [17:11](https://github.com/ilhaformosa/maverick/actions/runs/51520674562) | [18:28](https://github.com/ilhaformosa/maverick/actions/runs/51523294610) | 36:58 | 47:30 |
| [Linux UDP input](https://github.com/ilhaformosa/maverick/pull/229) | [19:11](https://github.com/ilhaformosa/maverick/actions/runs/51526197427) | [18:46](https://github.com/ilhaformosa/maverick/actions/runs/51529207549) | 39:26 | 50:10 |
| [Mac UDP input](https://github.com/ilhaformosa/maverick/pull/230) | [18:27](https://github.com/ilhaformosa/maverick/actions/runs/51532225375) | [18:50](https://github.com/ilhaformosa/maverick/actions/runs/51535265658) | 38:51 | 52:17 |
| [Handoff and SDK](https://github.com/ilhaformosa/maverick/pull/231) | [18:49](https://github.com/ilhaformosa/maverick/actions/runs/51538353079) | [17:14](https://github.com/ilhaformosa/maverick/actions/runs/51541407685) | 37:50 | 50:45 |
| [Qualification](https://github.com/ilhaformosa/maverick/pull/232) | [17:15](https://github.com/ilhaformosa/maverick/actions/runs/51559571152) | [20:55](https://github.com/ilhaformosa/maverick/actions/runs/51562585367) | 39:26 | 53:55 |

Workflow times include queueing and run from creation to completion
for the final PR and main revisions. The median was 18:01 and the
slowest was 20:55. Push through review includes earlier attempts
and the manual review of main, its scans and both sets of files. Its
median was 37:50. Full validation starts at local checks and includes
rework, time awaiting the preceding review and any publication work.
The median was 50:10. Independent load and desktop measurements have
their own limits. None of these observations establish a long-term
success rate or isolate runner speed.

[The scheduling change](https://github.com/ilhaformosa/maverick/pull/222)
moved independent upstream validation to the existing parallel jobs.
Two in-memory tests now advance a controlled clock. The original
no-progress limits and real socket checks still apply. The last native
job was macOS in 20 runs and Linux in 2.
Swift was the last analysis recorded in 22 of 22 runs.
In 12 runs the final scan check started before the Swift analysis
was recorded. The largest gap was 147 seconds.
Timestamps estimate arrival. The check must actually retrieve the
matching analyses and inspect findings before it can pass.

### Swift extraction and archive coverage

The [automated analysis](https://github.com/ilhaformosa/maverick/commit/a9dede80780a01f33bd6741f9f734b662eac5128)
included all 31 app sources and the package manifest. It did not
include the five Swift test files or three standalone utilities.
The automatic build took about 785 seconds. The first observed
debug-build line followed the build command by about 459 seconds.
The first observed app compile line followed 264 seconds later.
The build finished 62 seconds after that line. These are log
timestamps and can reflect buffered output.

A [parallel extraction comparison](https://github.com/ilhaformosa/maverick/actions/runs/51520574772)
on the same revision used separate standard macOS 26 hosts of the same
image generation, CodeQL CLI 2.27.7 and Xcode 26.6. Both jobs waited
five seconds to start. The dedicated jobs compiled code without running
the app, tests or credential probes. They kept the databases local to
the runners. Durations are in seconds.

| Manual build | SwiftPM | Utility compilation | Finalize | Entire job | Tracked Swift files in archive |
|---|---:|---:|---:|---:|---:|
| [App](https://github.com/ilhaformosa/maverick/actions/runs/51520574772/job/159223170157) | 682 | — | 64 | 778 | 32/40 |
| [App, tests and tools](https://github.com/ilhaformosa/maverick/actions/runs/51520574772/job/159223170521) | 733 | 146 | 98 | 1,016 | 40/40 |

The utility time includes both native probe builds and the standalone
status map. The app-only log had no distinct build-complete marker, so
the comparison uses command exit time. The expanded build establishes
that all tracked files can be included. File presence alone says little
about conditional branches or query results. Neither trial ran queries
or uploaded an analysis. One pair cannot establish a reduction in full
delivery time. The default security checks are unchanged.

### Failures caught before submission

* Moving the upstream job invalidated the recorded workflow digest.
  The local gate refused the change until the new scope was reviewed
  and its pin updated.
* A Menu package showed a spurious hyphen in a digest. A later wording
  change invalidated a Swift expectation. Live interaction then found
  a keyboard focus loop during file selection. The corresponding
  [Mac rehearsal](#profile-updates-and-temporary-access) records the fix.
* The offline coverage fixtures caught a regular expression that the
  system awk on macOS rejected. A shell check also reported a function
  reachable only through an indirect call. The checker now uses path
  components and the setup steps are explicit. No lint rule was suppressed.
* A locally concurrent credential drill lost a child before readiness.
  The original failure did not identify the listener or the OS error.
  Two loopback exercises had released an assigned port before preparing
  their files. Each now keeps its reservation through preparation and
  adds phase and listener context to startup errors. A handoff still
  separates releasing the reservation from starting the server. The
  drill again checked the same address, including restoration. The
  subsequent pass cannot prove that port reuse caused the first exit.
* The pinned Rust linter also rejected the startup driver's way of
  grouping transfer endpoints. The code now uses typed pairs after
  checking the exact endpoint count. It still verifies both directions.
* The [initial release audit](https://github.com/ilhaformosa/maverick/commit/fafc53073c5f187981014cb79429b07f3a3a6e32)
  stopped on two advisories in `etherparse` 0.21.1. The
  [packet test update](https://github.com/ilhaformosa/maverick/commit/bcc16fc76dfc65ee847de2e91647513f13422711)
  pinned 0.21.2 in the maintained workspace. All 21 targeted packet
  tests passed before and after the change. The same [RustSec snapshot](https://github.com/RustSec/advisory-db/commit/b935532369496f94343cd356147c9516516e0f42)
  then passed on all five maintained locks. See
  [RUSTSEC-2026-0720](https://github.com/RustSec/advisory-db/blob/main/crates/etherparse/RUSTSEC-2026-0720.md)
  and [RUSTSEC-2026-0721](https://github.com/RustSec/advisory-db/blob/main/crates/etherparse/RUSTSEC-2026-0721.md).
  The CLI inventories for 1.11.0 and 1.12.0 on both platforms exclude
  that test dependency. The historical smoltcp comparison records a
  0.20.3 lock by digest. It is not a maintained build input. Reassess
  and update it before reusing the experiment.

Each repair counted against the original validation deadline.

## Limits and recovery

* Stable describes the CLI distribution channel. Maverick remains
  experimental. Neither loopback measurements nor hosted checks are
  evidence of field reliability, anonymity or an independent security
  assessment. No field server, physical path change, independent
  device or multi-day test was used.
* The [local Mac client](../apps/macos/README.md) uses a separate ZIP.
  The application can show the hash of the embedded program. The ZIP
  checksum travels beside the archive. Release verification of the
  CLI does not confer a developer identity on the app.
* Full profile saves use owner-only plaintext files. A temporary
  session still uses the original private handoff. A cancelled preview
  cannot reverse a completed save. An interrupted save may leave an
  unregistered private file. Preserve the old library and review any
  unregistered material privately. An older app may ignore or discard
  new local settings when it rewrites the index.
* The [H3 controls](H3_RECOVERY.md) reproduced specific input losses.
  Multiple clients, delayed scheduling and the final application's
  receive path still matter. There is no guarantee of UDP delivery.
  H2 single-stream speed and low-rate CPU cost remain open questions.
* Independent usability testing and a complete VoiceOver review
  remain outstanding. Protect original configuration files and backups.
  [Roll back](DEPLOYMENT.md) only to compatible software with credentials
  that are still authorized. See the [earlier record](ACCEPTANCE_1_11.md)
  for the previous release.
