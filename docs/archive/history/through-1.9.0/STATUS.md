> Historical snapshot from [the checkout after 1.9.0](https://github.com/ilhaformosa/maverick/tree/2f133f8ba6e79b5ff46a9b443f3e2eaf1f88b9e8).
> For current instructions use the [project home](../../../../README.md), [status](../../../../STATUS.md) and [next steps](../../../../ROADMAP.md).

# Maverick Status

Date: 2026-12-21

This is the current product-state record. [ROADMAP.md](ROADMAP.md) gives the
next deliverables. Git, pull requests, Actions and release records retain
historical evidence; a result applies to its tested revision and workload.

**Temporary validation limit, effective 2026-12-12.** Routine endurance
work has one hour in total. Every verification task must finish within
one hour, including all its stages, repeated attempts and cleanup.
Count elapsed time and shorten or stop work as needed. Do not reset
the clock by splitting or restarting tasks. This remains in force until
the owner explicitly changes it. Runs over two hours can be reconsidered
only when an independent device and real-network conditions exist.
No 24–72 hour tests are scheduled.

## Maverick 1.9.0

The [1.9.0 changes](../../../../docs/releases/v1.9.0.md) pair the CLI and SDK
without changing the wire format, runtime configuration version or
automatic selection policy. See the [task checks and their limits](../../../../docs/LOCAL_VALIDATION.md#first-use-recovery-and-independent-clients-in-190).
[Maverick 1.9.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.9.0)
is Stable and Latest. The [qualified run](https://github.com/ilhaformosa/maverick/actions/runs/50733242620)
for `ddaa7fa` passed 600 compatibility, upgrade and recovery cases
per platform against 20 published releases. The [tag workflow](https://github.com/ilhaformosa/maverick/actions/runs/50737169578)
rechecked publication and dependencies. All six files matched the reviewed
main artifacts and the GitHub release statement. The one-commit approval
was retired. See the [unsigned manifest](../../../../docs/releases/v1.9.0.manifest)
and [download checks](../../../../docs/LOCAL_VALIDATION.md#published-190-packages).
With 1.9.0 pinned, the matrix contains 21 releases and 630 cases per platform.
Retain the 1.8.0 downloads and original profile files for recovery.

### Client observations

Maverick 1.9.0 covers the explicit local proxy and Rust
connector. The [SDK](../../../../docs/INTEGRATION.md#observations-in-190)
shares finished H3 statistics with the listener and exposes ordered
observations. Local runtime diagnostics distinguish startup errors and
report actual bound ports. A parent can [inspect its own CLI child](../../../../CONFIG.md#read-status-from-a-child-process)
and stop it by closing the pipe. This does not establish field
connectivity.

The release also includes [first use and rollback](../../../../docs/CLIENT_SETUP.md)
and independent SDK credential revisions. A trusted checkout can
[verify the GitHub release proof](../../../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction).
These checks do not establish independent user acceptance or field rollback.

## Standalone Rust integration

The [independent consumer](../../../../examples/connector-client/README.md) builds
with its own lock and only one direct Maverick dependency. Local checks
covered both SDK revisions and both CLI servers, including cancellation,
flow-slot reuse and automatic H2 fallback. The client-only experiment
removed seven packages but saved little space in the linked program.
Retain existing embedded server support. External adoption and real
network behavior remain unverified.

## Local macOS reference client

The [SwiftUI app](../../../../apps/macos/README.md) is built locally for Apple Silicon.
It uses the full CLI over a private pipe. It can import private YAML or a
portable v2 handoff, keep separate revisions and start stopped after relaunch.
It exposes actual local listeners and received traffic. An explicit one-time
port retry leaves stored settings alone. The menu stays active when the
window closes. Quitting or losing the parent closes the private proxy.

Local trials covered real CLI traffic over loopback, including native H3,
automatic H2 fallback, target failure and recovery. The Mac job checks the
app against the packaged core. Public app distribution, independent users,
device transitions and field connectivity remain outside this evidence.

## Transfer costs after 1.8.0

[Local comparisons](../../../../docs/TRANSPORT_COSTS.md) support keeping the 1.8.0
transport. One client change improved parallel downloads by 5–7%
but raised p95 completion time 31.5% for occasional requests beside
one download. Replaying a changing input schedule in reverse also
reversed the CPU trend. Sustained CLI CPU savings and a fix for the
[first short upload](../../../../docs/SHORT_TRANSFERS.md#how-extra-credit-affects-a-first-upload)
remain open. The [SDK measurements](../../../../docs/TRANSPORT_COSTS.md#caller-owned-io)
apply to callers able to avoid a local TCP bridge.
[Small concurrent uploads](../../../../docs/SHORT_TRANSFERS.md#smaller-uploads-beside-a-large-upload)
also cost more time on some saturated schedules. The effect did not
persist with a 10 Gbit/s source limit in this comparison.

The [comparison tools](../../../../docs/LOCAL_VALIDATION.md#scheduled-short-requests)
now separate request timing from bulk direction. They can also stagger
upload and download independently, measure the first two files together
and retain timing when the process clock cannot resolve CPU cost.
The [combined local check](../../../../docs/TRANSPORT_COSTS.md#combined-local-check)
covered all three routes, mixed applications and recovery.
No protocol, default or production code has changed.

## Comparing short transfers

[Local calibration](../../../../docs/LOCAL_VALIDATION.md#comparing-transfers-after-an-idle-period)
separates first use, reuse, transfers after an upload and recovery after
idle time. The [published package comparison](../../../../docs/SHORT_TRANSFERS.md)
found additional work during the first 32 MiB upload with 1.8.0. The
64 MiB download slowdown did not repeat consistently. The comparison
tools record separate user and system CPU times on both native targets.
These measurements leave the transport and its defaults unchanged.

## Maverick 1.8.0

[Maverick 1.8.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.8.0)
was published as Stable. The [first main run](https://github.com/ilhaformosa/maverick/actions/runs/50554779227)
for `93b6028` passed 570 compatibility, upgrade and recovery cases
per platform against 19 previous releases. The [tag run](https://github.com/ilhaformosa/maverick/actions/runs/50559517710)
checked four lockfiles against RustSec `c5d0516`. All six downloads matched
the reviewed artifacts byte for byte. The one-commit approval has been
retired. See the [unsigned manifest](../../../../docs/releases/v1.8.0.manifest),
[offline verifier](../../../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction)
and [download checks](../../../../docs/LOCAL_VALIDATION.md#published-180-packages).
With 1.8.0 pinned, the matrix covered 20 releases and 600 cases per platform.

The [1.8.0 release](../../../../docs/releases/v1.8.0.md) changes how much data a
direct H2 peer can have in flight. The server makes additional credit
available to admitted bulk uploads within a shared budget. Two stalled
destinations leave room for another request. Three can still exhaust
the connection. See [measurements and tradeoffs](../../../../docs/TRANSPORT_1_8.md)
and the [transport path](../../../../docs/TRANSPORT_ARCHITECTURE.md#h2-flow-control).

Current 1.7.0 profiles need no changes. Browser-reference H2 settings,
authentication, automatic selection, supported SDK calls and the
number of outer connections are unchanged. The [combined loopback
check](../../../../docs/TRANSPORT_1_8.md#combined-local-acceptance) passed in 2,982
seconds. All 44,800 scheduled requests in the release-build comparison
completed inside their windows. The [installed executables](../../../../docs/TRANSPORT_1_8.md#installed-macos-executables)
showed no clear change in uncapped 4 GiB transfers or paced CPU cost.
A slowdown at 64 MiB did not reproduce consistently. Shared H3 lost
datagrams in a forced interruption on macOS during PR testing.
Independent devices, real networks and field recovery remain untested.

## Transport comparison

The [measurement guide](../../../../docs/LOCAL_VALIDATION.md#reading-a-comparison)
covers independent host references, paired launch order, delivery timing
and separate CPU observations for the generator and both proxies.
[Native job review](../../../../docs/LOCAL_VALIDATION.md#diagnosing-native-workflow-failures)
records incomplete trials and a same-program difference on hosted macOS.
The package profile uses the same reporting and admission checks on both
sides. Only the latest published peer runs this performance comparison.

## Maverick 1.7.0

[Maverick 1.7.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.7.0)
was published as Stable and Latest. The [first main run](https://github.com/ilhaformosa/maverick/actions/runs/50446438107)
for `775bf32` passed 540 compatibility, upgrade and restore cases
per platform against 18 previous releases. The [tag run](https://github.com/ilhaformosa/maverick/actions/runs/50449358397)
checked four lockfiles against RustSec `5d94d31`. Both platform
inventories retain the external components and dependencies from 1.6.2.
The six downloads matched the reviewed main artifacts byte for byte.
The one-commit approval has been retired. See the [unsigned manifest](../../../../docs/releases/v1.7.0.manifest),
[offline verifier](../../../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction)
and [download and restore checks](../../../../docs/LOCAL_VALIDATION.md#published-170-packages).
With 1.7.0 pinned, the matrix covered 19 releases and 570 cases per platform.

The [1.7.0 release](../../../../docs/releases/v1.7.0.md) reduces H2 fragment
copies and reports a truncated response as an error. H3 avoids a full
TCP payload copy on unshaped sends. The macOS client checks delayed
acknowledgments while serving multiple uploads on one connection.
Both macOS endpoints limit large writes during a sudden increase in
latency alongside recent native UDP. The macOS IPv4 H3 server can use
[a second UDP socket](../../../../docs/NATIVE_UDP_AND_SELECTION.md#macos-ipv4-server-sockets)
on the original port, with temporary reuse during startup.
When a macOS client falls behind, an admitted native UDP upload can
take a turn before large stream writes. Repeated interruptions can
still cause late or missing replies.
Linux H3 endpoints also check for progress within a shared transfer
and can defer new datagram batches while acknowledgments are stalled.
See the [measurements and limits](../../../../docs/TRANSPORT_1_7.md) and
[experimental adapter migration](../../../../docs/INTEGRATION.md#low-level-h3-adapters).
Automatic selection, the wire protocol and the supported SDK calls
are unchanged. Maverick remains experimental. Independent devices,
field networks, hardware sleep and multi-day use remain unverified.

Local product checks, sustained load, all 540,000 mixed UDP exchanges,
three recovery passes and idle reconnect passed in 2,928 seconds before
the native comparison. The [revised client](../../../../docs/TRANSPORT_1_7.md#sustained-load)
passed the combined checks in 2,849 seconds. The
[paired comparison](../../../../docs/TRANSPORT_1_7.md#workload-comparisons)
took 3,401 seconds including setup and cleanup. H3 improved most on
macOS. H2 file throughput remains below the direct-speed target.
Synchronized H3 saved CPU time. The sustained runs exceeded the CPU
targets and some short requests took longer. Extreme receiver stalls
can still lose native datagrams.

## Maverick 1.6.2

[Maverick 1.6.2](https://github.com/ilhaformosa/maverick/releases/tag/v1.6.2)
was published as Stable and Latest. The [first main run](https://github.com/ilhaformosa/maverick/actions/runs/50332409109)
for `cf41691` passed 510 compatibility, upgrade and restore cases
per platform against 17 releases. The [tag run](https://github.com/ilhaformosa/maverick/actions/runs/50345917149)
audited four locks against RustSec `d1dd20e`. Both platforms retained
the third-party components and dependency relationships from 1.6.1.
All six downloads matched the qualified files byte for byte. The
single-commit approval has been retired. Use the [unsigned manifest](../../../../docs/releases/v1.6.2.manifest)
and [offline verifier](../../../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction).
Pinning 1.6.2 brought the matrix to 18 baselines and 540 cases per platform.

The [macOS H3 client](../../../../docs/releases/v1.6.2.md) now limits bursts on
very fast paths when uploads outpace acknowledgments. The Linux
client and server scheduling are unchanged. In the [local comparison](../../../../docs/TRANSPORT_1_6.md#upload-acceptance)
the application received 59,990 of 60,000 replies with 1.6.1 and all
60,000 with 1.6.2. Short requests took slightly longer without
interruptions. See the [release results](../../../../docs/TRANSPORT_1_6.md#stable-162)
and [download drill](../../../../docs/LOCAL_VALIDATION.md#published-162-packages).
Native UDP is still best effort. Maverick remains experimental.

## Maverick 1.6.1

[Maverick 1.6.1](https://github.com/ilhaformosa/maverick/releases/tag/v1.6.1)
was published as Stable and Latest. The [first main run](https://github.com/ilhaformosa/maverick/actions/runs/50288013533)
for `0e30171` passed 480 compatibility, upgrade and restore cases
per platform against 16 releases. The [tag run](https://github.com/ilhaformosa/maverick/actions/runs/50299517493)
audited four locks against RustSec `d1dd20e`. Both platforms retained
the third-party components and dependency relationships from 1.6.0.
All six downloads matched the qualified files byte for byte. The
single-commit approval has been retired. Use the [unsigned manifest](../../../../docs/releases/v1.6.1.manifest)
with the [offline verifier](../../../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction).
This brought the matrix to 17 baselines and 510 cases per platform.

The [patch](../../../../docs/releases/v1.6.1.md) addresses both the
[client reply loss](../../../../docs/LOCAL_VALIDATION.md#160-download-and-restore-drill)
and a [server upload loss](../../../../docs/LOCAL_VALIDATION.md#server-upload-delivery).
Both H3 endpoints can hold one burst of 192 native datagrams per
admitted request. Each full application handoff can hold 225 KiB of
payload, up from 75 KiB. Send queues and the QUIC library retain their
previous limits. Authentication, user isolation, carrier policy and
best-effort delivery are unchanged.

The [SDK regression test](../../../../crates/maverick-sdk/tests/connector.rs)
holds replies for one target while another continues on the same
connection. The 1.6.0 control stalled after 64 deferred replies. Both
targets completed 160 deferred and 160 immediate replies each with
the change. See the [measurements](../../../../docs/TRANSPORT_1_6.md#udp-replies).
With [both fixes](../../../../docs/LOCAL_VALIDATION.md#combined-check-after-both-handoff-changes),
all 540,000 ordinary UDP replies arrived. Low-rate CPU was 5.728
ms/MiB for H2, 10.052 for H3 and 10.055 for automatic.

The [release comparison](../../../../docs/TRANSPORT_1_6.md#stable-161)
delivered all 30,000 native replies with 1.6.1 and 29,995 with 1.6.0.
Some H3 transfers and low-rate CPU measurements regressed. See the
[download drill](../../../../docs/LOCAL_VALIDATION.md#published-161-packages)
and the per-workload results before choosing a transport.

The [1.6.0 pin run](../../../../docs/LOCAL_VALIDATION.md#interpreting-failed-shared-runner-comparisons)
had Linux rotation timeouts and a macOS pressure failure. Subsequent
macOS [timed comparisons](../../../../docs/LOCAL_VALIDATION.md#timing-the-four-client-comparison)
of the control and a [fixed-volume candidate transfer](../../../../docs/LOCAL_VALIDATION.md#four-client-test-senders)
also stopped early. Revisions `d47f4ee`, `0ef7b52` and `23f71c5` did
not qualify. The tests now separate endpoint and cleanup timing and
bound memory in the macOS test writers. Both programs must complete
with all deadlines and content checks intact. The original cause of
the interruptions remains uncertain.

## Maverick 1.6.0

[Maverick 1.6.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.6.0)
was published as Stable and Latest from `6790307`. The first
[main run](https://github.com/ilhaformosa/maverick/actions/runs/50230742164)
passed 450 checks against 15 historical releases per platform. The
[tag run](https://github.com/ilhaformosa/maverick/actions/runs/50234830189)
checked four locks against RustSec `79da0be`. The six public files
matched the original builds byte for byte. Both inventories retained
the third-party components and dependency relationships in 1.5.0.
The one-commit approval was retired. Use the
[unsigned manifest](../../../../docs/releases/v1.6.0.manifest) with the
[offline verifier](../../../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction).
This brought the matrix to 16 baselines and 480 cases per platform.

The [transport report](../../../../docs/TRANSPORT_1_6.md) and
[validation record](../../../../docs/LOCAL_VALIDATION.md#transport-efficiency-in-160)
include the interrupted comparisons, recovery tests and measured limits.
The H3 driver now recovers when a path shrinks during packet size
discovery. SOCKS handles larger bursts per target when H3 is available.
Neither automatic selection nor per-request authentication changed.

- All 540,000 ordinary mixed replies were received. Both native release
  checks delivered all 8,000 stress replies, including the late sender.
  No Linux socket or dispatch drops were observed in those tests.
  macOS lacks comparable per-socket counters.
- During the post-release macOS restore drill, all 7,000 common
  replies arrived. In the extra sender-pause case the client received
  all 1,000 QUIC datagrams but dropped 16 at the inbound application
  queue. Only 984 reached the application. This is a separate return
  path issue from the earlier local ingress loss.
- On local loopback with published binaries, browser-compatible H2
  downloaded 4 GiB at 19.88 Gbit/s, 37.9% of direct. Its 256 MiB
  file transfer including sync reached 20.42 Gbit/s. H3 downloaded
  at 14.59 Gbit/s locally but was slower on the macOS main runner.
- Short comparisons put low-rate CPU 11.8% lower for H2 and 4.2%
  lower for H3. The longer run still exceeded both targets.
  The separate earlier four-client interruptions remain unexplained.

Maverick remains experimental. Independent devices, real networks and
multi-day operation remain unverified. No deployment or changes to host
network settings are authorized. The long-term product phase is on hold.

## Maverick 1.5.0

[1.5.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.5.0)
was published as Stable and Latest from `a80a672`. The
[qualified main run](https://github.com/ilhaformosa/maverick/actions/runs/50088615740)
passed all 420 historical cases on each platform. The
[tag run](https://github.com/ilhaformosa/maverick/actions/runs/50093202547)
verified all four locks at RustSec `79da0be`. The six public files matched
the original builds byte for byte. The locked runtime inventories retained
the same third-party components and dependencies as 1.4.0. The one-commit
approval was retired. Use the [unsigned manifest](../../../../docs/releases/v1.5.0.manifest)
with the [offline verifier](../../../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction).

See the [workload review](../../../../docs/TRANSPORT_1_5.md) and
[local measurements](../../../../docs/LOCAL_VALIDATION.md#transport-efficiency-in-150).
H3 bulk speed and H2 upload improved locally. H2 download changed little.
Both sustained low-rate CPU targets remain unmet. The dedicated Linux
H3 CLI uses up to two workers, with explicit settings taking precedence.
Default Linux bulk checks reported zero kernel and dispatch drops. Mixed
saturation still overflowed both queues and one of 1,000 UDP requests
failed to reach the target in the one-client release trial. The four-client
release trial delivered all replies on both platforms. The normal three-
minute mixed runs delivered all 540,000 replies before the native follow-up.

Maverick is experimental. Real networks, separate devices and multi-day
endurance are outside routine qualification. The release does not authorize
deployment or host network changes. Phase five remains on hold.

## Maverick 1.4.0

[1.4.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.4.0)
was published as Stable and Latest from `8a84fae` under the
[stable policy](../../../../docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md#stable-release-policy).
The [qualified main run](https://github.com/ilhaformosa/maverick/actions/runs/49099792428)
passed 390 historical cases per platform, including mixed roles, upgrades
and rollback. The [tag run](https://github.com/ilhaformosa/maverick/actions/runs/49102850749)
checked all four locks at RustSec `9af89d8`. Each of the six downloads
matched the qualified bytes. Both inventories matched the tagged runtime
graphs. The [unsigned manifest](../../../../docs/releases/v1.4.0.manifest) records
the exact digests for [offline verification](../../../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction).
The one-commit approval was retired after publication.

Maverick remains experimental. Field tests, independent installations
and multi-day endurance are outside routine qualification. These limits
alone do not require a prerelease. No deployment or host network changes
are authorized.

H3 multiplexes separately authenticated TCP and native UDP requests,
including different targets. The default reuses one connection per client
profile with compatible peers. The optional [pool limit](../../../../CONFIG.md#transport)
supports 0, 1, 2 and 4. Each target retains its own admission and stream
lifetime. Connection loss can interrupt all its requests. Automatic
selection still prefers H3 for new sessions and does not migrate traffic.
H3 now batches UDP sends and receives on the supported platforms, probes
path capacity and allows active receive windows to grow to 16 MiB per
stream and 32 MiB total. The 1.4 server queue held at most 128 packets
per connection. H2 reduces record fragmentation and data copies.

Local 256 MiB download medians were 15.04 Gbit/s for H2 and 7.49
for H3. H3 and automatic reached over 99% of direct with a 2.5 Gbit/s
source. The mixed pass received 540,000 of 540,000 UDP replies with
zero server packet queue drops. Uncapped direct TCP was still much
faster. Memory increased in some cases, and paced H2 CPU in the
sustained check was higher than in the earlier preview run.
The separate [Linux package comparison](../../../../docs/LOCAL_VALIDATION.md#installed-packages-on-both-platforms)
recorded server queue drops at saturation. A one-worker override on
both ends helped one dedicated pair. General Linux defaults are unchanged.

See [local measurements and scope](../../../../docs/LOCAL_VALIDATION.md#stable-140-measurements),
[transport decisions](../../../../docs/CORE_TRANSPORT_1_4.md) and
[Quick start](../../../../docs/QUICKSTART.md). The required [scanning review](../../../../SECURITY.md#code-scanning-review)
checks both the commit analyzed and outstanding findings. The tag
workflow also checks the main inventory before publication.

## Historical 1.4.0-beta.1 preview

The [preview](../../../../docs/releases/v1.4.0-beta.1.md) retained 1.3.3 as Latest
at the time. Its original results and scope follow.
[Package verification](../../../../docs/DEPLOYMENT.md#check-the-140-beta1-preview) and
[Quick start](../../../../docs/QUICKSTART.md).

[Preview results](../../../../docs/LOCAL_VALIDATION.md#preview-transport-results)
compare the preceding development runtime with the new one on Apple
Silicon macOS. The CLI uses one server worker and two client workers
unless configured explicitly. Linux and SDK applications retain their
runtime choices. H3 server CPU per uncapped GiB fell 58.6%. H2 and H3
used 11.3% and 31.0% less CPU at the same paced concurrency. In the
duplex burst tests H3 server queue drops fell from 1,308 to zero. H3 and
automatic still fell below 85% of direct at a 2.5 Gbit/s source rate.
The uncapped gap also remains.

The [startup regression](../../../../docs/LOCAL_VALIDATION.md#where-startup-datagrams-went)
reproduced the missing H2 datagrams at the local per-target queue. The
preview keeps its payload budget while admitting up to 64 small packets.
Reliable SOCKS sessions wait for H2 send capacity. The local report shows
which of the two queues was full. A successful enqueue cannot guarantee
application delivery.

The [preview acceptance](../../../../docs/LOCAL_VALIDATION.md#preview-acceptance)
verified 33,600 MiB on the long connections and 6,724 short requests.
The mixed applications received 540,000 of 540,000 UDP replies. The
automatic route still counted 147 server QUIC queue drops. The three
recovery cycles, idle reconnects and resource release checks passed.
These results cover loopback on one machine.

### Earlier development measurements

The [matched transfer study](../../../../docs/LOCAL_VALIDATION.md#matched-file-transfers)
compares the earlier runtime with `c7f913a`. H2 now builds the frame and
gRPC envelope in one buffer. H3 avoids copying the connection identifier
on established routes and reads HTTP bodies into bounded frame storage.
macOS can send several ready QUIC packets together. Packet and receive
window limits stay unchanged. Linux keeps its existing UDP send path.
The local results favor fixed H2 for repeated TCP work. Automatic mode
still tries H3 first and native UDP still needs H3.

The earlier [combined local pass](../../../../docs/LOCAL_VALIDATION.md#sustained-traffic-on-the-changed-runtime)
completed all modes, mixed TCP/UDP, three fault cycles and idle reconnection.
The applications received 539,992 of 540,000 UDP replies. Eight requests
were discarded by a local queue on the H2 path. H3 delivered all application
replies here but its server packet queues still overflowed in mixed traffic.

The earlier runtime `18b1b68` passed all four groups at `389d577`.
The subsequent duration guards were checked separately.
All eight earlier validation groups stopped at the owner's request.
Existing results were retained. The
longest run had already reached about 2 hours 45 minutes. The unfinished
cycles do not qualify as passes. [Local results](../../../../docs/LOCAL_RESULTS.md)
and [measurements and stop record](../../../../docs/LOCAL_VALIDATION.md#owner-requested-stop).

That development CLI compared matched direct and SOCKS workloads. The smoke
test checks that the server rejected a client hello. The QUIC receive window
can grow to 2 MiB per stream and 4 MiB per connection. Initial credit is
unchanged. See the [window comparison](../../../../docs/LOCAL_VALIDATION.md#choosing-the-final-receive-window).
The server can hold up to 256 QUIC packets per connection and processes
up to 64 per turn. Its optional
[local metrics](../../../../CONFIG.md#metrics) count queue overflow.
Opt-in H2 and H3 TCP uploads collect frames until the batch fills,
the first frame's deadline arrives, or the application
closes its upload. Shaping stays off by default.

The server skips redundant replay-cache scans at the same expiry cutoff.
Timestamp, duplicate and capacity checks still run for every admission.

The dual listener can select another OS-assigned port if its first TCP
port is occupied on UDP. Explicit ports still fail on a conflict.

The client applies one deadline through TCP target admission. Server DNS
lookup and target TCP connect share a timeout. Local preflight rejects
SDK-only packet runtime requests. The packet adapter rejects explicit UDP
policies before starting. The CLI can explain privacy boundaries and write
an optional local report. The SDK exposes admission and reply counts
separately from startup. [Diagnostics](../../../../CONFIG.md#local-connection-report).
The [connector compatibility boundary](../../../../docs/INTEGRATION.md#connector-compatibility-boundary)
covers the Rust calls used to open, observe and close TCP and UDP sessions.
Closed connectors and full local flow slots have distinct error categories.
TCP timeouts distinguish transport setup, tunnel handshake, target admission
and local relay inactivity. SDK callers should handle the new typed
[idle timeout](../../../../docs/INTEGRATION.md#configure-and-own-the-connector) on established flows.

Shorter version 1 templates retain the previous settings in seven generated
cases. [Portable handoff](../../../../CONFIG.md#portable-client-handoff) supports automatic,
fixed H2, fixed H3 and protected H2 starters. It uses a secret-free link
or QR and a separately transferred matching credential. Local CLI tests
use imported configurations for TCP and UDP. On this host the four QR
variants also passed software decoding, import and offline pairing.
No physical scanner or device transfer was tested.

The [legacy v1 link preview](../../../../CONFIG.md#profile-uri-v1-sharing-and-parser-boundary)
now hides the credential ID and certificate pin along with the secret.
The endpoint and paths remain visible to the operator. Imports preserve
the supplied values.

The development checkout can [verify the three downloads for one platform](../../../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction)
against the local Git tag and a separately retained manifest for 1.3.2
or 1.3.3. Both platforms passed full inventory and static archive checks.
The manifests are unsigned. The disposable-key signature trial on 1.3.3
does not authorize or sign a release.

[Local evidence and limits](../../../../docs/LOCAL_VALIDATION.md). The preview remains
experimental. Hardware sleep, actual network transitions, real-network
performance and field recovery remain unverified.

## Maverick 1.3.3

Client `key-inventory` distinguishes the outer TLS pin and protected H2
origin pin. The Serde family moves from the withdrawn 1.0.229 to 1.0.230.
Linux qualification follows the latest Ubuntu LTS. [Usage and rollback](../../../../docs/releases/v1.3.3.md).

## Maverick 1.3.2

The CLI can verify a protected H2 origin's public chain at a planned
cutover or rollback time. The live handshake uses the actual clock.
[Usage and rollback](../../../../docs/releases/v1.3.2.md).

## Maverick 1.3.1

The 1.3.1 CLI upgrades serde_json to 1.0.157 for RUSTSEC-2026-0649 and
RUSTSEC-2026-0650. Both 1.3.0 packages included 1.0.154. The TLS updates include
Rustls 0.23.48 and Boring, boring-sys and tokio-boring 5.6.1. Rustls prioritizes hybrid exchange with AWS-LC and
reorders its classical groups. The Boring update fixes async write shutdown
across polls.

`check-pair` now reports both endpoints' configured key-exchange policies.
Existing 1.3.0 YAML can be used for the upgrade. Restore each saved 1.3.0
executable and its YAML together for rollback. [Release notes](../../../../docs/releases/v1.3.1.md)
and [acceptance criteria and sources](ROADMAP.md#offline-development-after-130).

## Maverick 1.3.0

The 1.3.0 CLI adds per-connection TLS diagnostics and optional strict
hybrid key exchange. Existing YAML selects the compatibility default.
Use the 1.2.8 executable with its saved YAML when rolling back. SDK
consumers that construct every field of either advanced configuration
struct must add `tls_key_exchange` when updating their Git pin.
[Release notes](../../../../docs/releases/v1.3.0.md) and
[SDK migration](../../../../docs/INTEGRATION.md#rust-source-compatibility-with-the-130-cli).

## Development after 1.2.8

The development client reports the actual TLS key exchange for each
transport handshake. Client and server configurations can require a fresh
hybrid exchange. Classical peers remain usable under the default policy.
The candidate includes an offline release-signature trial and loopback
evidence for private ML-DSA-65 origin certificates. The public release is
1.2.8. Production signing and real-network qualification remain open.
[Configuration](../../../../CONFIG.md#hybrid-tls-key-exchange) and
[verification scope](ROADMAP.md#post-quantum-migration-after-128).

## Maverick 1.2.8

The 1.2.8 CLI packages use Rustls 0.23.47 and validate encoded profile
links before text or QR output. Both native candidates passed the 16 KiB
boundary checks and transferred fresh TCP and UDP data after restoring
the public 1.2.7 programs and private YAML. The field qualification remains
deferred. [Release notes](../../../../docs/releases/v1.2.8.md) and
[native package results](ROADMAP.md#128-native-package-qualification).

## Development after 1.2.7

At `ac7efa3`, the workspace and maintained H3 fixture use Rustls 0.23.47.
The upstream TLS 1.3 correction applies to servers that accept early data.
Maverick's H2 server uses a zero early-data allowance, now checked through
its production configuration builder. The public release at that point was 1.2.7.
[Upstream release notes](https://github.com/rustls/rustls/releases/tag/v/0.23.47).

Before emitting a profile link or QR code, the development CLI checks that
the v1 reader accepts the encoded link. A configuration outside the link
limits produces a fixed instruction to use YAML. Native recovery CI now
includes the published 1.2.7 archives and keeps the older 1.2.6 reader for
profile migration. [Qualification results](ROADMAP.md#offline-maintenance-after-127).

## Maverick 1.2.7

[Stable 1.2.7](https://github.com/ilhaformosa/maverick/releases/tag/v1.2.7)
was published from `83a09cd`. The Apple Silicon macOS and Linux x86_64
inventories each contain pin-project-lite 0.2.19. After publication, all
six downloads matched the SHA-256 digests of the files from the tagged
commit's native qualification. The workspace and H3 fixture passed their
dependency checks. [Native results](ROADMAP.md#127-native-package-qualification)
and [publication run](https://github.com/ilhaformosa/maverick/actions/runs/47029068118).

Standard links exported by 1.2.6 work with 1.2.7. Users with older
noncanonical links can re-export them with 1.2.6. The package evidence
covers loopback transfer and recovery on both platforms. Real-network
interoperability and the 72-hour field soak remain unverified.
[Migration instructions](../../../../CONFIG.md#importing-links-created-before-the-canonical-v1-reader).

## CLI compile-time features and local certificates

At `e1a6fbc`, the release CLI's ordinary dependency graph contains 153
third-party package versions on macOS and 155 on Linux x86_64. Each graph
dropped `time-macros`, `tracing-attributes`, `ring` and `getrandom 0.2.17`.
Runtime date parsing and logging remain enabled.
`user-smoke` and `bench-local` generate fresh certificates with AWS-LC.

The metadata-based SBOMs list 173 and 175 third-party versions, the same
totals as before this round. They dropped `tracing-attributes` and added
`untrusted 0.7.1` alongside 0.9.0. The CLI's ordinary graph uses only
0.9.0. The workspace lockfile contains 285 external versions. The public
release at that point was 1.2.6. [Native package comparison](ROADMAP.md#cli-compile-time-features-and-local-certificates)
and [merged-source qualification](https://github.com/ilhaformosa/maverick/actions/runs/47009594393).

## Canonical v1 profile links

At `78df987`, the development CLI imports the literal `profile/v1`
location and rejects dot segments and embedded raw control characters.
Help and fixed diagnostics direct affected users to re-export with 1.2.6.
Form encoding, Unicode, field limits, secret omission and private file
creation are covered by the link comparison and package tests.

The 53-input comparison changed seven admission decisions: four dot-segment
paths and three inputs with embedded controls. Two malformed command-line
inputs triggered new credential warnings. All 21 samples writable by 1.2.6
could be re-exported and imported with identical private YAML. Each native
candidate inventory lost 25 third-party package versions against `bf4a7e7`,
and 30 against published 1.2.6. The workspace lock now contains 285
third-party package versions, down from 309. The public CLI at that point was
1.2.6. [Package results](ROADMAP.md#canonical-v1-profile-links) and
[migration guide](../../../../CONFIG.md#importing-links-created-before-the-canonical-v1-reader).

## Runtime dependency reduction after 1.2.6

At `3b35606`, the CLI uses the upstream strict Brotli decoder with
its standard allocator. The client and H3 fixture use the encoder for
tests. The relay and TUN paths use `futures-util` and the standard
library's `poll_fn`. Each native candidate inventory omits five packages
present in public 1.2.6: `brotli`, `futures`, `futures-channel`,
`futures-executor` and `futures-io`. Both inventories retain
`brotli-decompressor`, `futures-util` and `url`, with no new package
versions. The workspace lockfile contains 309 third-party package versions,
down from 313. [Native verification](ROADMAP.md#runtime-dependency-reduction-after-126).

Public 1.2.6 and the Apple Silicon development archive at `cf1ce41`
gave identical results for 53 profile link samples and eight command-line
credential warning probes. The comparison covered preview, file output,
private file permissions, overwrite refusal and re-export of accepted
files. Two local parser experiments were assessed separately:

- The compatibility-oriented reader agreed with all 53 accept/reject
  decisions. One rejected relative input had a different error message.
- A reader requiring the literal v1 path also rejected seven formerly
  accepted inputs: four dot-segment paths and three inputs with embedded
  tabs or carriage returns.
- Both experiments added warnings for two malformed command-line inputs.
  All 21 samples that public 1.2.6 could write to private YAML could be
  re-exported by 1.2.6 and imported by either experiment with identical
  YAML contents and mode 0600.

This comparison informed the canonical v1 reader described above.

## Dependency maintenance after 1.2.6

The December 2 advisory check identified Snow 0.10.0 in the workspace
lock at `78aa299`. Development now requires Snow 0.10.3 for core tests
and opt-in Noise. This includes the upstream handshake-state fix. The
workspace, maintained H3 fixture and fuzz dependency checks passed after
the upgrade. None of the four other tracked lockfiles contains Snow.
[RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2026-0626.html)
and [upstream patch notes](https://github.com/mcginty/snow/releases/tag/v0.10.3).

Snow 0.10.3 supports Dalek 5.1. Its built-in X25519 provider stores its
private key in an ordinary array. Maverick retains its existing provider
to erase that key on drop and propagate random-source errors. The checked-in
handshake and transport bytes retain their original Snow 0.10.0 provenance.

Both public 1.2.6 CLI inventories exclude Snow. Users who build the optional
Noise feature from source can take the patched dependency from main.
1.2.6 was the public CLI release during this maintenance. The native recovery gate pins
the 1.2.6 archives alongside all earlier Stable releases. On Apple Silicon,
the development package at `6fdc421` passed all 30 loopback cases with
public 1.2.6, including fresh transfers after restoring both programs and
private YAML. All 15 focused Noise tests passed. The generated macOS and
Linux inventories matched all 207 and 209 public components respectively,
including every dependency edge.
[Maintenance plan and acceptance](ROADMAP.md#dependency-maintenance-after-126).

Separately, the two historical comparison locks retain their original
inputs. The quiche P1 lock passed the advisory check. Its unpublished
fixture manifest lacks a license field when checked against the product
license policy. The archived smoltcp lock still flags etherparse 0.20.3
and heapless 0.9.3. Reassess these inputs before reusing the experiments.

## Maverick 1.2.6

The Apple Silicon macOS and Linux x86_64 CLI packages carry h2 0.4.21
and bytes 1.12.2. Both target inventories exclude Snow and
curve25519-dalek. Each native candidate exchanged TCP and UDP traffic
with published 1.2.5 in both mixed directions and after upgrading both
roles. Restoring the saved 1.2.5 programs and private YAML restored
working transfers on all six routes. Independent source review of the 25
files changed from public 1.2.5 to `f03d08f` found no release blocker.
Real-network compatibility and the 72-hour field soak remain unverified.
[Native qualification](ROADMAP.md#126-native-package-qualification) and
[release notes](../../../../docs/releases/v1.2.6.md).

## Dependency maintenance after 1.2.5

The [November 30 audit](https://github.com/ilhaformosa/maverick/actions/runs/46347167980)
found curve25519-dalek 4.1.3 under Snow 0.10.0. Only the workspace lockfile
contained it. Maverick uses Snow for core tests and opt-in Noise. Both
published 1.2.5 CLI inventories exclude Snow and Dalek. For 4.1.3 the
advisory concerns a nightly x86_64 AVX-512 backend. [RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2026-0620.html).

The development build uses the published Snow 0.10.0 crate and
curve25519-dalek 5.1.0 from crates.io. For tests and opt-in Noise only,
a private adapter supplies Snow's X25519 operations from patched Dalek.
Snow's ring resolver supplies randomness, SHA-256 and ChaCha20-Poly1305.
All 15 focused Noise tests passed, including the original transcript,
frame transport and randomness failure. The workspace, fixture and fuzz
audits and the dependency policy passed. Both crates retain registry
identities for subsequent advisory checks.

Development also updates h2 to 0.4.21 and bytes to 1.12.2 across their
active lockfiles. The upstream fixes include receive-window credit handling
and buffer ordering. Thirteen focused H2 relay tests passed. Both package
jobs include published 1.2.5 alongside the five previous Stable releases.
[h2 release](https://github.com/hyperium/h2/releases/tag/v0.4.21)
and [bytes release](https://github.com/tokio-rs/bytes/releases/tag/v1.12.2).

1.2.5 remained the public release during dependency maintenance. The two
transport updates entered the 1.2.6 release.

## Maverick 1.2.5

The packaged CLI can check private configuration mode bits and TCP listener
overlap before either role restarts. Both native platforms passed the
packaged checks, corrected client and server restarts, mixed transfers with
1.2.4, upgrade and restoration of the saved programs and private YAML.
Independent source review of the 25 files changed from 1.2.4 to `3685992`
found no release-blocking issue. Third-party records in all five Cargo
lockfiles match 1.2.4. [Native qualification](ROADMAP.md#125-native-package-qualification)
and [release notes](../../../../docs/releases/v1.2.5.md). Real-network use and the
72-hour soak remain unverified.

## Development after 1.2.4

`check-config --check-local` checks the default Unix file-mode rule and
overlapping TCP listeners in one client or server YAML before restart. The
check can run while the current service owns its port. The deployment guide
covers correcting a refused file or listener setting and checking the next
startup. [CLI reference](../../../../CONFIG.md#check-local-cli-startup-settings-before-restarting).

On Apple Silicon, the installation archive built at `2aa215d` passed all
25 configuration checks. Its CLI rejected each staged startup error. After
correction it started twice on the same SOCKS port and answered a SOCKS
greeting each time. The same archive passed 30/30 TCP/UDP cases with the
published 1.2.4 archive, including restoration. Both executables passed
the separate four-phase credential rollover. The native CI matrix now
checks all five published Stable baselines.

The additional preflight is included in 1.2.5. Operators running
1.2.4 can restrict YAML permissions and compare the enabled TCP listeners
before restarting. The wire protocol and dependency lockfiles are unchanged.

## Maverick 1.2.4

1.2.4 delivers the file and clipboard import preview fix. Existing 1.2.3
private YAML works with the new executable. Both supported native platforms
passed the packaged profile checks, credential rollover, mixed-version
transfers, upgrade and restoration. [Native qualification](ROADMAP.md#124-native-package-qualification)
and [release notes](../../../../docs/releases/v1.2.4.md).

Independent source review covered the 28 files changed between published
1.2.3 and candidate `207b500` and found no release-blocking issue.
Third-party records in all five Cargo lockfiles match 1.2.3. The local
dependency inventory and the [candidate supply-chain checks](https://github.com/ilhaformosa/maverick/actions/runs/45907972921)
passed. Qualification covers offline and loopback behavior. Field use and
the 72-hour soak remain unverified.

## Development after 1.2.3

The published 1.2.3 CLI reported `would_write: true` when previewing a
secret-free URI with an output file, then rejected the real import.
Development now validates both the profile and destination for that preview.
Tests exercise stdin, new and occupied paths, file permissions and a simulated
clipboard through preview, failed import and successful write.
[Profile handoff](../../../../CONFIG.md#profile-uri-v1-sharing-and-parser-boundary).

The [routine credential rollover](../../../../docs/DEPLOYMENT.md#rotate-and-restore-a-user-credential)
passed with the public Apple Silicon 1.2.3 executable. Fresh fixed-H2 TCP and
UDP sessions agreed with eight offline verdicts across original, overlap,
retired and restored configurations. Each denied client caused authentication
rejections and neither target received a request. The restored private files
matched their saved bytes.

The two native package jobs now use a single pinned list for 1.2.0 through
1.2.3. Each baseline exercises six routes and five upgrade/restore phases.
The latest baseline adds a separate credential rollover with the published
and development executables. The CLI configuration handoff suite runs once
on the candidate. The two-archive command accepts previously downloaded
files for offline use. On Apple Silicon, the archive built at `bfa94d9`
passed all 22 packaged CLI handoff tests and 30/30 cases with the public
1.2.3 archive. Both executables passed the four-phase rollover. [Native package gate](../../../../scripts/test-stable-patch-interop.sh).

## Maverick 1.2.3

1.2.3 packages the offline server TLS file check, protected H2 origin-chain
verification, client/server pair comparison and scheduled credential rehearsal.
The archived CLI and mixed-version upgrade and restore results are recorded
in the [native package qualification](ROADMAP.md#123-native-package-qualification).
See the [release notes and commands](../../../../docs/releases/v1.2.3.md) for operator use.
Field operation and the 72-hour soak remain unverified.

## Development rotation and upgrade checks

The [staged origin check](../../../../CONFIG.md#check-a-protected-h2-origin-certificate-before-switching-clients)
applies the protected H2 client's live certificate verifier to a public PEM
chain offline. The rotation regression compared the file verdict with fresh
TCP and UDP opens at five points: original, stale pin, updated pin, reverse
mismatch and restoration. Matching pairs transferred traffic. Both mismatch
cases stopped at inner TLS verification before either target received data.

[`check-pair --at`](../../../../CONFIG.md#compare-a-client-and-server-configuration-offline)
rehearses the client's credential switch and the server's acceptance window
at one supplied instant. The CLI regression uses a fixed calendar, checks
the beginning and end of overlap, evaluates an explicit UTC offset and checks
an unswitched client at expiry. Only slot names and verdicts are reported.

Both native package jobs now include published 1.2.2 alongside the two earlier
stable baselines. Each baseline receives 30 loopback cases. The archive check
pins the published digest and source commit, and checks the candidate against
the build commit even when both binaries report the same version. The drill
compares the installed programs and private YAML with their backups before
testing the restored transfers. The native Apple Silicon archive built at
`0a61e0f` passed all 30 cases against the published 1.2.2 archive at `04049de`.
[Package drill](../../../../scripts/test-stable-patch-interop.sh) and
[native PR checks](https://github.com/ilhaformosa/maverick/pull/140/checks).

## Maverick 1.2.2 dependency repair

The November 23 [scheduled check](https://github.com/ilhaformosa/maverick/actions/runs/45105983365)
reported [RUSTSEC-2026-0592](https://rustsec.org/advisories/RUSTSEC-2026-0592.html)
in `url` 2.5.8. The CLI uses this crate for profile URI parsing and export.
Neither affected origin accessor has a direct call in Maverick. Both published
1.2.1 runtime SBOMs list 2.5.8. The 1.2.2 workspace lock selects
2.5.9 and its required `form_urlencoded` 1.2.3. The other tracked locks
contain no copy of `url`. The local dependency inventory and CLI URI tests
passed with the updated lock. The [1.2.2 release record](ROADMAP.md#122-dependency-patch) links the native package evidence.

The [November 24 PR check](https://github.com/ilhaformosa/maverick/actions/runs/45414593876)
also found [RUSTSEC-2026-0596](https://rustsec.org/advisories/RUSTSEC-2026-0596.html)
in `etherparse` 0.21.0. The development workspace now pins 0.21.1 for the
in-memory TUN packet tests. The repository tests use the strict parser.
Both published 1.2.2 runtime inventories omit this crate, so this test
dependency update requires no replacement installation package. The historical
smoltcp comparison still records 0.20.3 in its hash-pinned experiment inputs.

## Development server TLS file check

`check-config --kind server --check-tls` loads the staged certificate chain
and private key through the TLS backends the configuration selects. It runs
offline, including while the service owns its listening ports. The
[command reference](../../../../CONFIG.md#check-server-certificate-files-before-restarting)
describes which properties it checks and what the operator still needs to verify.

On Apple Silicon, server and client configurations generated by the released
1.2.1 CLI were exercised on fixed H2, fixed H3, dual and origin-protected H2
routes. The plain checks in 1.2.1 and development accepted the YAML with a
mismatched key. The development file check rejected the staged pair. With
the matching key restored, it passed before startup and while the service
was running. The released client then checked TCP upload, download and EOF,
plus four independent UDP replies on each route. The CLI regression also
covers missing and malformed files, H2-only builds and private-safe output.

## Offline client and server configuration comparison

The development CLI offers [`check-pair`](../../../../CONFIG.md#compare-a-client-and-server-configuration-offline).
On Apple Silicon, the published 1.2.1 CLI generated fixed H2, fixed H3,
automatic/dual and origin-protected H2 configurations. The check accepted all
four original pairs and their loopback copies. Both YAML files stayed
byte-identical after each check. With the released client and development server,
each staged pair transferred 8,193 bytes to the target and 6,145 bytes back,
observed EOF in both directions and received four independent UDP replies.

CLI regressions cover a disabled user, a different secret, credential rotation
and expiry, incompatible carriers, a native-UDP client with an H2-only server,
and a protected client with protection disabled at the origin. Parse errors and
mismatch reports omit private configuration values.

## Maverick 1.2.1

[Maverick 1.2.1](https://github.com/ilhaformosa/maverick/releases/tag/v1.2.1)
packages offline configuration explanation and opt-in SOCKS UDP session
diagnostics at `e9c3673`. The final macOS and Linux x86_64 archives passed
all 30 interoperability, upgrade and rollback cases per platform against
1.2.0. On macOS a manual upgrade or rollback stages the executable in a
fresh file before replacing the live path. Field testing is deferred.
[Qualification record](ROADMAP.md#121-package-qualification) and
[release notes](../../../../docs/releases/v1.2.1.md).

## Protected H2 origin certificate rotation and rollback

On Apple Silicon, the optimized CLI at `3e02cef` completed the
[operator procedure](../../../../docs/DEPLOYMENT.md#rotate-the-origin-certificate-for-a-protected-h2-intermediary)
over loopback. Two distinct origin leaves and keys shared a trusted CA and
hostname. The terminating H2 intermediary, outer trust and controlled TCP
and UDP targets stayed fixed. Each phase used a fresh client process.
The CLI's `pin-cert` output matched an independent SHA-256 calculation on
each public leaf. Only the inner origin pin changed in the updated client.

| Origin certificate | Client pin | Observed result |
|---|---|---|
| Original | Original | Verified TCP bytes and EOF in both directions, plus two independent reliable UDP replies. |
| Replacement | Original | Both opens failed inner TLS verification. The origin admitted no Maverick session and neither target received a request. |
| Replacement | Replacement | Fresh TCP and UDP transfers passed through the same intermediary. |
| Restored original | Replacement | Both opens again failed before target access. |
| Restored original | Restored original | Both transfers passed after restoring the certificate, key and client/server configurations from backup and checking their original bytes and private permissions. |

The [regression](../../../../crates/maverick-tests/tests/support/origin_rotation.rs)
also checks the specific certificate-verifier rejection. It passed on both
[Linux x86_64](https://github.com/ilhaformosa/maverick/actions/runs/44810713890/job/136546322898)
and [Apple Silicon macOS](https://github.com/ilhaformosa/maverick/actions/runs/44810713890/job/136546322800).
The documented backups and a coordinated restart restored service in this
routine renewal. Zero-downtime rotation and provider interoperability remain
unverified.

## Direct H2 and H3 on short TCP requests

An optimized Apple Silicon CLI at `3e02cef` ran four paired blocks on
loopback. Each carrier served 128 sequential SOCKS TCP connections per block.
The application uploaded 1 KiB and closed its write side. The target checked
the bytes and EOF, then sent 1 KiB back. The application checked the reply
and EOF. All 1,024 transfers passed. The two processes started fresh for each
block and carrier. The target, executable, credentials and origin identity
were the same. The order was H2/H3, H3/H2, H3/H2, H2/H3.

| Per 128 fresh TCP connections | Fixed H2 | Direct H3 |
|---|---:|---:|
| Proxy sessions admitted per block | 128 | 128 |
| Underlying connections carrying them | 1 | 128 |
| Median block elapsed time (range), ms | 116 (102–132) | 166 (144–173) |
| Median client + server CPU time (range), ms | 75 (70–80) | 160 (140–170) |
| Median time per block spent opening the 128 SOCKS connections, ms | 82 | 127 |

Elapsed time includes the first open and excludes process startup and shutdown.
CPU comes from the two proxy processes at 10 ms resolution. H2 reported one
connection created at pool shutdown. H3 reported 128 authenticated sessions
under the [one-request-per-QUIC-connection contract](../../../../docs/INTEGRATION.md#carrier-and-trust).
The first complete request was faster over H3 in every pair. H2 completed each
whole block sooner as subsequent opens reused its connection. Time to the
SOCKS success reply includes local negotiation, authentication and target
admission, so it does not isolate the cost of a TLS or QUIC handshake.

A second control sent 128 numbered 1 KiB request/reply pairs to the same type
of loopback target. The target replied to each complete request immediately.
The application either opened a fresh TCP connection per pair or kept one
connection open for all 128. Each of the four cases occupied each run position
once. All 2,048 exchanges matched in both directions and every flow closed
cleanly. Each cell gives median elapsed / combined proxy CPU time in ms per
block, including the first open.

| Application behavior | Fixed H2 | Direct H3 |
|---|---:|---:|
| 128 fresh TCP connections | 120.4 / 80 | 188.6 / 165 |
| 1 TCP connection carrying 128 exchanges | 44.5 / 40 | 28.7 / 25 |

Applications that already reuse a TCP connection can amortize admission with
the current CLI. Reusing a QUIC connection across *independent* TCP flows
would change the H3 client/server contract. The measurements identify a
workload for a future design review if an application depends on many fresh
flows. They give no estimate of the gain from an unimplemented pool or of
performance on a public network.

## Development — observing CLI SOCKS UDP sessions

`maverick client --diagnose-udp` reports the configured carriers for a SOCKS UDP
open, the carrier returned by remote admission and the first target datagram
the proxy client receives. Each open gets a process-local number. A refused open
has an unknown carrier; an admitted session can end with no reply observed.
An empty datagram counts as a reply. See [the CLI fields and example](../../../../CONFIG.md#observe-socks-udp-sessions).

The focused CLI loopback test exercises healthy automatic H3, eligible H2
fallback, native-only failure, pin rejection, two concurrent fixed targets
with different reply histories, and legacy H2. It checks the diagnostic events
against controlled target and SOCKS socket observations and also exercises
the ordinary CLI with diagnostics disabled. On Apple Silicon the complete
`scripts/check.sh all` passed, as did the same diagnostic regression using
the optimized H3-enabled CLI. To repeat the focused check, run
`cargo test --locked -p maverick-cli --features experimental-h3 --test h3_product cli_diagnose_udp_observes_admission_and_target_replies`.

## Local 1.2.0 interoperability and rollback

On 2026-11-21 the published 1.2.0 CLI from `4ff4130` and an optimized native
H2/H3 build of `599d02a` passed all 30 loopback cases on both Apple Silicon
macOS and Linux x86_64. Both versions report package version 1.2.0.
The release archive digest, its
`SOURCE.txt` revision and the distinct executable digests identified the
inputs. The proxy runtime and dependency lock are identical between revisions.

Each row passed with five client/server pairs in isolated installation
directories: published/published, development/published, published/development,
development/development, then restored published/published. Every pair ran
the ordinary CLI processes. A SOCKS5 client and a controlled target compared
TCP bytes and EOF in both directions. One UDP association carried two uploads
and four independent replies with the same target-facing source port.

| Configuration | Result in all five phases |
|---|---|
| Fixed H2, reliable UDP | TCP and reliable UDP passed. |
| Fixed H3, native-required UDP | TCP and native UDP passed. |
| Auto, reliable UDP allowed, dual server | Each phase recorded H3 selection for TCP and zero pooled H2 connections through client shutdown. Reliable UDP would have needed an H2 pool connection. macOS checked those counters in a separate pass and Linux checked them within the matrix. |
| Auto, native-required UDP, dual server | TCP selected H3 and native UDP passed. |
| Auto, reliable UDP allowed, H2-only server | TCP selected H2 and reliable UDP passed. |
| Origin-protected H2 | TCP and reliable UDP passed through a loopback intermediary terminating outer TLS and forwarding H2 over separately verified TLS to the origin. |

Before upgrading, the drill backed up each role's executable and working
private YAML generated with 1.2.0 and adapted to loopback. Each upgraded
role installed the development binary and a config with a different flow
limit. After both upgraded roles transferred data, both processes stopped.
The drill restored the saved binary and YAML to both installation locations,
checked byte identity and config permissions, restarted on the original
server endpoint, and repeated the transfers for every route.

The [native Ubuntu 24.04 job](https://github.com/ilhaformosa/maverick/actions/runs/44796735752/job/136498106065)
passed on its first attempt. It checked the native Rust host, built the exact
development revision with the locked dependencies and verified the downloaded
Linux release archive against its published SHA-256. The test processes ran
as an unprivileged user in a Linux network namespace whose only interface was
loopback. The log records both executable digests and all 30 transfer results,
including the six restored pairs. The [workflow and test revision](https://github.com/ilhaformosa/maverick/commit/cff339d3a2c88e6545805d75b95c4ef6a87a9621)
preserves the method. Qualification of a future versioned package and rollback
of a real deployment remain open.

## Post-1.2.0 development — offline configuration explanation

The development CLI adds `check-config --explain` for client and server v1
YAML. It describes the configured route, UDP behavior and compiled transports
using fixed text, with remote connectivity marked unverified. Plain
`check-config` retains its original output. The published 1.2.0 packages
predate this option. See [configuration examples](../../../../CONFIG.md#validation).

On Apple Silicon, the published Beta.4 and 1.2.0 CLIs each generated a fresh
pair offline. The development CLI explained the Beta.4 pair as direct H2
(legacy UDP on the client), and the 1.2.0 pair as automatic H3/H2 with
`allow_reliable` on the client and dual H2/H3 on the server. All four files
were byte-for-byte unchanged after the checks.
The default, rustls-only and H3-enabled CLI builds each passed the 16
configuration handoff tests. The local product harness and H3-enabled CLI
Clippy checks passed on Apple Silicon.

The [active roadmap](ROADMAP.md#offline-rotation-and-current-release-qualification) assumes a prolonged
period without field access. Local and CI evidence will guide maintenance
and development; real-network and deployment results remain open.

## 1.2.0 release decision — 2026-11-19

The owner authorized fixing confirmed defects and publishing 1.2.0 as Stable
and Latest after independent review and automated qualification. For this
release only, the owner deferred field installation, real-network route and
rollback exercises, ordinary application use and the 72-hour soak until after
publication. These items have no field result. Future field work remains an
owner decision. Maverick remains experimental, with no production-readiness claim.

The 1.2.0 source promotes [RC.7](../../../../docs/releases/v1.2.0-rc.7.md) at
`43817c2fb15c37c3aecaecf33fc89e8c25a6649d`. The runtime and dependency
locks come from [the independently reviewed RC.7 repairs](https://github.com/ilhaformosa/maverick/pull/125).
The first main build encountered a Linux port conflict during a TLS test.
The log identifies the case, but not the failing bind or port owner.
[The test fixture repair](https://github.com/ilhaformosa/maverick/pull/127)
keeps the relay listener until its exact-port check. Assertions and deadlines
are preserved. That PR and the resulting main candidate have the same tree.
[Original failure](https://github.com/ilhaformosa/maverick/actions/runs/44535083852/job/135598319106).

The local product suite passed 796 tests with three historical cases ignored.
The complete local product, rustls, H3 and retained quiche gates passed on the
runtime repairs. The amended TLS fixture also passed with both TLS profiles.
Both candidate platforms completed their native package, dependency inventory
and Beta.4 rollback checks. [Candidate PR checks](https://github.com/ilhaformosa/maverick/actions/runs/44536488686)
and [merged candidate qualification](https://github.com/ilhaformosa/maverick/actions/runs/44540314035).

The promotion changes the package version and release records. The source
includes the RC.7 repairs and the updated optional TUN dependency. The
publication workflow takes the final Linux and macOS packages from the
successful run on the tagged Stable commit and rechecks all six files.
The [1.2.0 release](https://github.com/ilhaformosa/maverick/releases/tag/v1.2.0)
identifies the published builds. The [release note](../../../../docs/releases/v1.2.0.md)
describes the fixes and field limitations. Older records describe the release
decisions and evidence at their respective dates.

## Test port conflicts — investigation closed 2026-11-18

- **Confirmed Linux failure.** On the first CI run of `main` at `7f5f33d`,
  the SDK no-downgrade test started an H3 peer on an OS-assigned UDP port.
  Its TCP listener on the same port number failed with `EADDRINUSE` (error 98)
  while preparing the wrong-hostname case, before its security assertions ran.
  UDP and TCP have separate port allocations. The log identifies the failed
  bind and leaves the TCP port owner unknown. The failed jobs passed on a
  second run of the same commit. [Original Linux job](https://github.com/ilhaformosa/maverick/actions/runs/44190832071/job/134419583177)
- **Earlier macOS evidence.** The original November 17 log records the same
  SDK test and `Address already in use` (error 48). It gives neither the bind
  operation nor the fault case. A later controlled macOS run occupied the TCP
  port on purpose and reproduced the Linux failure at the same line. The
  specific cause of the original macOS event remains unknown. The earlier RC.5
  post-shutdown bind failures also retain their separate, unconfirmed diagnosis.
  [November 17 verification record](../../../../docs/HANDSHAKE_UDP_EXPERIMENTS.md#verification-and-reproduction)
- **Repairs and verification.** Six tests now hold both sockets before
  exercising the behavior under test. The original SDK fix was followed by
  one more SDK test, three CLI tests and one client H3 transport test. Only
  an occupied companion socket permits another OS-assigned port, up to four
  candidates. The fixture stops the unused server first. Each case then runs
  once with its original assertions and deadlines. Shutdown and restart checks
  still require the exact endpoint. The review found no further case in the
  `maverick-tests` integration tests. [SDK fix #121](https://github.com/ilhaformosa/maverick/pull/121) · [SDK and CLI follow-up #122](https://github.com/ilhaformosa/maverick/pull/122) · [H3 follow-up #123](https://github.com/ilhaformosa/maverick/pull/123)

Controlled loopback collisions exercised the fixes. The final local H3 gate
and workspace harness passed (786 workspace tests passed, three historical
cases ignored). All three fix PRs and their merged revisions passed applicable
CI on the first run, including 7/7 PR checks and 6/6 main checks for #123 at
`3290466`. [Main product CI](https://github.com/ilhaformosa/maverick/actions/runs/44324352442) · [Main code scanning](https://github.com/ilhaformosa/maverick/actions/runs/44324352086)

## Before RC.6 field acceptance

The field candidate remains the published RC.6 at `9adc014`. Through
`main` at `3290466`, later changes cover documentation, test experiments,
fixtures and checks. Product runtime and SDK behavior remain as qualified for
RC.6. There is no known protocol, SDK or release-tooling development prerequisite
within the agreed scope. [RC.6 checkpoint](#rc6-checkpoint--2026-11-16)

1. **Agree the trial and authorize it.** Identify the owner-controlled fresh
   Linux x86_64 origin, separate Apple Silicon test Mac, controlled H2
   intermediary and operator. Choose the intended applications (including
   UDP), access networks, duration, traffic and spending caps, and stop/cleanup
   conditions. Record explicit approval before provisioning or deployment.
2. **Verify the files and prepare recovery.** Independently verify both
   native RC.6 release archives, their checksums, dependency inventories and
   `SOURCE.txt` revision. Pin any SDK caller to that revision. Prepare matched
   binary/configuration backups for both platforms and the fixed Beta.4
   direct-H2 rollback pair. [Deployment guide](../../../../docs/DEPLOYMENT.md#select-and-verify-the-build)
3. **Prepare the authorized environment and observations.** Verify host
   preparation before starting the service. Prepare private credentials,
   certificates and an independently verified origin pin. Arrange a controlled
   target and clients that can record the actual carrier and verify data at
   both ends. Use application-level proxy settings on the test device and
   preserve the development Mac's network and Surge settings.

Field testing, deployment and Stable publication remain deferred. Once
authorized, the field sequence begins with short route, fault and real rollback
checks, followed by ordinary use and the 72-hour soak. Stable promotion
requires a subsequent review of the final files and a separate publication
decision. [Field acceptance plan](ROADMAP.md#proposed-field-acceptance--discussion-only)

## UDP Handshake-Candidate Coverage — 2026-11-17

The owner authorized committing the completed research and continuing concrete
improvements. The next local test change closes its documented UDP gap: 24
reliable H2 sessions and 16 native H3 sessions pass focused checks through the
existing record/layout candidates, including empty/maximum packets, oversized
upload rejection, independent replies, stable source ports, close/cancellation
and resource release. Native-required H3 retains ordinary handshake-loss
recovery without replaying application packets. See the
[UDP experiment record](../../../../docs/HANDSHAKE_UDP_EXPERIMENTS.md).
Local product/rustls/H3/retained-quiche checks are complete: 786 product-workspace
tests passed (three existing historical cases ignored), alongside formatting,
strict Clippy and the expanded TLS/QUIC matrices. An initial existing SDK test
reported an unidentified bind conflict; setup contexts were added and the
17-test SDK group/full H3 gate passed. The later Linux diagnosis and the limits
of this original log are recorded [above](#test-port-conflicts--investigation-closed-2026-11-18).
Product runtime/defaults and package versions
remain unchanged; only an existing socket2 test dependency edge is added to
size test-owned UDP buffers. Field work remains deferred.

## Local Feedback, TLS and QUIC Development — 2026-11-17

The owner subsequently authorized development of the three proposed directions
within the existing local-only boundary. Test-side feedback now reproduces a
first-record parser failure, evaluates two TLS splits with complete sessions,
and requires a reassembly control to continue blocking. The extended TLS
compatibility matrix passes 12 configurations and 48 identity/credential
rejections. Product QUIC observation confirms an already fragmented ClientHello;
the selected unchanged-byte, two-datagram reorder passes full-session,
half-close, single-Initial-loss recovery and identity/authentication comparisons.
See [the current experiment report](../../../../docs/HANDSHAKE_EXPERIMENTS.md) for scope,
initial observer failures, corrected evidence and limits. The complete local
product/rustls/H3/retained-quiche gates passed, including strict Clippy and 785
product-workspace tests (three existing historical cases ignored). New QUIC
tests and no-default-feature TLS tests are included in the existing gates.
Product runtime/defaults and dependency locks remain unchanged; field
trials, product integration and publication are not authorized by these tests.

## Independent Local TLS Record Experiment — 2026-11-17

The owner authorized an independent loopback-only outer ClientHello record-split
experiment, preserving all default product behavior. The dedicated integration
test reuses the existing server/client harness, connector, fingerprint parser
and resource metrics; no runtime/configuration/dependency change is introduced.
The focused matrix passed browser TLS/rustls and auth v1/v2, complete
bidirectional transfers, both half-close orders, cancellation, pool reuse and
32 invalid-identity/credential cases. See the
[experiment method, results and limits](../../../../docs/TLS_CLIENTHELLO_RECORD_EXPERIMENT.md).
The complete local harness also passed on Apple Silicon: formatting, strict
Clippy, 784 workspace tests (three existing historical cases ignored), SDK
forwarding, rustls compatibility, product smoke and isolated script/release
checks. This is not censorship-resistance, performance, H3, Linux/CI or field
evidence. Protocol/SDK features, real-network trials and Stable publication
remain under their existing freeze.

## RC.6 Checkpoint — 2026-11-16

The owner separately authorized the RC.6 tag and prerelease checkpoint after
maintenance qualification. Annotated `v1.2.0-rc.6` directly targets
`9adc014c29084877de6c5d6520e0622b76c3efa6` (tag object
`65b119602b5d85dc571febfb91d48d1de2447bcf`). The
[checkpoint Release](https://github.com/ilhaformosa/maverick/releases/tag/v1.2.0-rc.6)
is prerelease/non-Latest, not Stable. The
[publication workflow](https://github.com/ilhaformosa/maverick/actions/runs/43880495784)
reverified the six exact-main qualified archives, checksums and SBOMs before
upload; all six public downloads match the preserved candidate bytes.

The dated publication notice preserves the source release note verbatim and
explains its pre-publication wording. Frozen tag-bound documents describe their
source snapshot; this dated record gives the subsequent publication status.
RC.5 and earlier tags/assets remain unchanged. Source, Git history and all
review/delivery/validation evidence are preserved. The owner approved the exact
two-path build-cache cleanup list; those caches were removed after occupancy
and preservation checks. Source, Git state, all candidate files and verification
tools remained intact. Cleanup removed no worktree, branch or delivery evidence.
Field trials, real deployment, infrastructure and Stable publication remain
deferred. This checkpoint adds no protocol/SDK feature or readiness claim.

## Completed Maintenance Review — RC.6

The 2026-11-16 comprehensive review and maintenance is delivered through
[PR #115](https://github.com/ilhaformosa/maverick/pull/115). The qualified
candidate is RC.6 at `9adc014c29084877de6c5d6520e0622b76c3efa6`;
its source tree equals independently reviewed `3263250`. The Rust 1.100.0
migration in PR #114, replay-verifier binary-path fix, Cargo cache-layout
support and 45-minute macOS cold-build allowance remain preserved.

Three independent ordinary-model reviews covered runtime/security,
SDK/configuration and delivery tooling at `9fbcad2`, then reviewed the fixes
at `3263250` with no remaining actionable finding in their recorded scope.
The automated Deep Scan did not start; the owner approved ordinary-model
reviews instead. No plugin/Daybreak result or complete upstream-library audit
is claimed.

Reproduced findings were repaired with existing mechanisms: bounded ordinary
H2 fallback-body collection, H2 cancellation during half-close/backpressure,
legacy WebSocket half-close, search-error handling, macOS shell assertions,
historical P1 lock identity, SBOM package identity/relationships and current
configuration guidance. The initial `9fbcad2` P1 tests ran, but bare assertions
were not enforced reliably on the older macOS shell; that overall pass is not
credited. The repaired complete gate passed on both native platforms.

Qualification applies to the exact source and files, not merely the RC.6 name:

- Local product/rustls/H3/SDK/retained-quiche gates, strict Clippy, formatting,
  shell/YAML checks and dependency/security inventories passed. Workspace tests:
  782 passed, 3 existing historical Beta.1/Beta.2 process-matrix cases ignored.
- Full SBOM verification covers both target graphs and 61 negative cases. Both
  preserved RC.5 SBOMs also passed the stricter repaired verifier.
- Local Apple Silicon and native Linux/macOS CI packages passed their full
  artifact/SBOM checks, fixed Beta.4 upgrade/rollback and private Stable-format
  rehearsals. Those rehearsals are not published Stable artifacts.
- [PR product/native](https://github.com/ilhaformosa/maverick/actions/runs/43855150319),
  [supply chain](https://github.com/ilhaformosa/maverick/actions/runs/43855150736)
  and [CodeQL](https://github.com/ilhaformosa/maverick/actions/runs/43855144556):
  8/8 checks passed. [Exact-main product/native](https://github.com/ilhaformosa/maverick/actions/runs/43860928833)
  and [CodeQL](https://github.com/ilhaformosa/maverick/actions/runs/43860928669):
  6/6 passed; both main candidate sets were preserved and their downloaded ZIP,
  archive, source/target identities and complete SBOMs reverified.
- Each parser completed 10,000 local fuzz iterations; the
  [bounded fuzz CI](https://github.com/ilhaformosa/maverick/actions/runs/43848048543)
  passed. Parser sources, toolchain, workflow and dependency locks are unchanged
  between that tested snapshot and the repairs, so the component evidence is
  reused. Existing optional long timing/soak comparisons were not rerun.

Active compatible dependencies, pinned workflow actions, security/SBOM tools
and the fuzz nightly are updated. libc remains 0.2.189 because quiche 0.30.1
requires a version below 0.2.190. serde-saphyr remains 1.3.0 because 2.x breaks
the documented null-to-empty configuration contract. The historical quiche
comparison and its original lockfile remain separate from the product graph.

Protocol/SDK functionality remains frozen. Field trials, real deployment,
resource creation and Stable publication remain deferred. Only the RC.6
checkpoint tag/prerelease was subsequently authorized, as recorded above.
No Mac/Surge settings changed. Published RC.5 stays immutable at `e4a21e2`.
Later documentation records do not change the qualified RC.6 archive identity;
use SOURCE.txt and the linked exact-main qualification, not a moving branch name.

## Current Product

The latest owner decision requires full H2/H3 and TCP/UDP support for Stable,
not a Direct-H2-only claim. The full-transport goal was delivered as RC.3 at
`2aeaaf9` through PR #109, with all applicable local gates, PR 8/8 and main 6/6
checks and both native candidate packages. Independent review then corrected
two reproduced resource issues in RC.4 `d12c6a6` through PR #110. All applicable
local checks, PR 8/8 and merged main 6/6 passed, including both native candidate
archives, full SBOMs and Beta.4 upgrade/rollback. Field trials,
actual deployment and Stable publication remain deferred. RC.5 checkpoint
publication was separately authorized on 2026-11-11. The table describes the
current source implementation, not
Stable qualification. Focused implementation evidence is
recorded below. A distributable candidate must also have the complete gates
and exact artifact evidence for its SOURCE.txt revision; see the associated
Git/PR/Actions records, not results from a different commit.

The Stable-tooling task's CI subsequently reported RUSTSEC-2026-0486 against
locked rustix 1.1.4. RC.5 updates only that registry package to 1.1.6 and retains
the protocol/SDK functionality freeze. This dependency change requires new
candidate evidence; RC.4's earlier passing records remain historical. See
[RC.5 notes](../../../../docs/releases/v1.2.0-rc.5.md) and the associated PR/CI for exact results.

| Area | RC.6 checkpoint state (historical) |
|---|---|
| Stage | Experimental Beta; not production-ready |
| Published release | [RC.6 checkpoint](https://github.com/ilhaformosa/maverick/releases/tag/v1.2.0-rc.6) at `9adc014`, prerelease/non-Latest, full transport; RC.5 and older releases remain unchanged |
| Current qualified candidate | Published RC.6 `9adc014`: full transport, SDK, reviewed maintenance and release tooling; local/PR/main qualification and both native packages complete; field acceptance deferred |
| Build/configuration defaults | Full candidate packages include H2/H3; new direct generation uses dual/auto with `allow_reliable`; omitted existing settings retain their prior meaning |
| Protected H2 intermediary | RC.6 retains origin-pinned inner TLS 1.3; local terminating-relay validation passed; real intermediary qualification pending |
| Explicit H3 | Direct TCP through SOCKS5/HTTP CONNECT and native UDP through SOCKS5 or the Rust fixed-target API |
| Dual/automatic transport | H2/H3 on one port; core-owned new TCP/UDP selection, shared temporary avoidance/retry and explicit UDP policy; active sessions never migrate |
| Configuration/authentication | Runnable config v1; existing authentication v1/v2; native H3 UDP adds an explicit control-frame extension; config v2 is policy-only |
| SDK | Listener-free TCP/UDP connector; persistent selected UDP sessions expose carrier, payload cap, independent send/receive and close; local listener state is not remote health |
| Field validation | Deferred by the owner; no new real-network trial authorized |
| Stable | Not published; exact-RC field use and owner rollback remain incomplete |

The historical provider-fronted H2 without inner TLS and older WebSocket routes
remain legacy compatibility paths, outside the supported protected-route claim. A TLS-terminating provider can
observe Maverick authentication and tunnel traffic; this is not native ECH or
provider-independent privacy. Prior provider-pilot browsing observations and
video/large-image usability problems are historical, not validation of current
source.

## Integration and Service Delivery

### Rust 1.100.0 development toolchain

The owner authorized the local stable update and Maverick's migration to Rust
stable 1.100.0 on 2026-11-15. `rust-toolchain.toml`, product CI, supply-chain
checks and release workflows pin that exact version. That migration retained
`nightly-2026-10-14`; the subsequent RC.6 maintenance updates only the fuzz
toolchain to `nightly-2026-11-16`. The previously uncommitted replay-verifier test-path fix
is included; it uses Cargo's binary path instead of assuming a build-directory
layout. That migration did not change dependencies or published RC.5 artifacts;
RC.6 separately updates the active dependency graph.

The cache inventory now recognizes Cargo 1.100's per-package build outputs;
focused tests cover both layouts and preserve source attribution. The release
workflow integrity expectation was updated for the two reviewed version pins.
Initial local Apple Silicon validation passed: 776 workspace tests (3 existing ignored),
formatting, strict Clippy, H2 product smoke and SDK forwarding, rustls/H3 and
retained-quiche gates, cache regressions and release-gate tests. Workflow YAML
was parsed locally. The owner subsequently authorized review, commit, push and
native Linux/macOS CI validation. The associated PR/Actions records carry the
exact-commit CI and artifact results; initial local tests alone do not qualify
those artifacts or replace the published RC.5 checkpoint.

The macOS job now allows 45 minutes for a full compiler-change cold build. Its
previous 30-minute limit stopped the initial Rust 1.100 CI run while compiling
the Stable-format rehearsal, after product checks, native artifact/SBOM checks
and Beta.4 rollback had passed. All checks remain required.

### Stable publication tooling preparation

The owner froze protocol and SDK functionality on 2026-11-11 and authorized
Stable tooling design, implementation, independent review and local/CI tests.
PR #112 completed strict Stable classification, full H2/H3 artifact/SBOM
checks, native rollback support and private Stable-format rehearsals. The
reviewed `3ceddb9` and merged `e4a21e2` have the same source tree. All applicable
local checks, PR 8/8 and main 6/6 passed, with both native candidate packages,
full SBOMs, Beta.4 rollback and both native Stable-format rehearsals.
The owner subsequently authorized only the RC.5 checkpoint tag/Release.
Field use, real deployment and Stable publication remain deferred; the exact-SHA
Stable approval remains unset. See
[the design and validation boundary](../../../../docs/STABLE_RELEASE_TOOLING.md).
The real package version is RC.5 because CI required the minimal rustix 1.1.6
dependency correction. Protocol/SDK/runtime Rust functionality is unchanged;
rehearsal success is not Stable qualification. Independent review
also identified an incorrect standalone-fixture lock rewrite in the rehearsal;
the correction preserves its own version and verifies locked metadata.

### RC.5 checkpoint and remaining acceptance

The approved checkpoint is annotated `v1.2.0-rc.5`, directly targeting
`e4a21e2af755c5ed6656ffc6c2a480f208c2b11e`. It uses the six unchanged archive,
checksum and SBOM files from the successful exact-main qualification run. The
[publication workflow](https://github.com/ilhaformosa/maverick/actions/runs/43003524307)
passed; all six public downloads match the qualified bytes, and the remote
annotated tag resolves to the exact source. It is a prerelease/non-Latest, not Stable. The dated publication notice preserves the source note verbatim
as a pre-publication record and makes the later owner authorization explicit.

Qualification: [PR #112](https://github.com/ilhaformosa/maverick/pull/112),
[main product/native checks](https://github.com/ilhaformosa/maverick/actions/runs/42998811651),
[main Rust/Actions CodeQL](https://github.com/ilhaformosa/maverick/actions/runs/42998811027),
and [dependency correction](https://github.com/ilhaformosa/maverick/actions/runs/42994553289).
Independent supplemental model review covered all 28 changed paths from
qualified RC.4 through final RC.5, with no remaining reportable security or
concrete correctness finding. It is not a paid human/full dependency audit.
Two local H3 checks encountered a post-shutdown guard-bind address conflict;
unchanged source passed the affected group and remaining gate after bounded
diagnostics, and both PR/main platform gates passed. The cause remains
unconfirmed; failures are preserved, with no assertion suppression or retry.

Within the frozen scope, no known protocol/SDK feature or release-tooling
implementation remains a prerequisite. Real proxy-app integration belongs to
its consumer, using the existing Rust SDK; additional language bindings are
not an automatic prerequisite. Supported packages are Apple Silicon macOS and
x86_64 GNU/Linux. Native H3 UDP is bounded at 1200 bytes; reliable H2 UDP at
65507, subject to negotiated/path limits and local SOCKS overhead.

Still required before Stable: agree the named environment, cost/lifetime and
client/intermediary routes; qualify the exact RC in real use, including the
72-hour soak and owner rollback; resolve observed failures if any; then review
the narrow Stable version/note promotion and qualify its actual final artifacts
before a separately approved publication. No performance selector, active-session
migration, Atlas work, endpoint-block recovery or new relay architecture is added.
[ROADMAP.md](ROADMAP.md#proposed-field-acceptance--discussion-only) contains the
proposal for discussion; listing steps does not authorize their execution.

### SDK integration handoff

This source adds a runnable public-SDK consumer and integration guidance,
without changing runtime code, API, wire policy or dependencies. The example
uses ephemeral loopback servers and generated test trust; its TCP and persistent
UDP checks join the existing product/rustls/H3 gates. Fixed H2 (browser TLS and
rustls), fixed H3 and auto with both supported UDP policies pass focused local
execution. The associated PR/Actions records qualify the complete handoff;
those checks retain all prior security, native artifact/SBOM and rollback gates.
See the [runnable example and consumer guide](../../../../docs/INTEGRATION.md).
The qualified
RC.4 runtime remains `d12c6a6`; a later example/documentation commit does not
replace those archive bytes or retroactively change the independent review.

### Independent RC.3 review and RC.4 corrections

The [review record](../../../../docs/RC3_SECURITY_REVIEW.md) covers published RC.2 through
RC.3 `2aeaaf9`: independent model reviewers inspected all 69 changed source/tool
files plus 35 tests/fixtures/locks, with a separate architecture review; the
parent checked the remaining 20 documentation/deployment files and validated
the findings. Ordinary models were used when Daybreak was unavailable.

Two issues were reproduced on unchanged RC.3 runtime code: a Medium shared
connection-limit bypass during QUIC setup, and Low resource retention when a
pending reliable UDP close is canceled. No Critical or High finding was found
in this reviewed scope. This is not a paid human or exhaustive dependency audit.

Current code reserves shared H2/H3 connection capacity before QUIC allocation
and retains it through transport completion. Reliable UDP close retains task
ownership across its await so cancellation runs the existing abort cleanup.
Focused regressions pass for both arrival orders, global/source limits,
capacity recovery, UDP cancellation, timeout and successful forwarding. The
replacement patch review and full local/CI artifact/SBOM/rollback evidence are
kept separately from the immutable original scan; only results for the exact
replacement source/bytes qualify RC.4. See [candidate notes](../../../../docs/releases/v1.2.0-rc.4.md).

No UDP policy, authentication, configuration or wire semantics changed. The
original RC.3 packages and review records remain preserved; field use and
Stable publication remain deferred.

Exact RC.4 qualification: [PR #110](https://github.com/ilhaformosa/maverick/pull/110),
[merged-main product/native checks](https://github.com/ilhaformosa/maverick/actions/runs/42834991677),
and [Rust/Actions CodeQL](https://github.com/ilhaformosa/maverick/actions/runs/42834991406).
The replacement review at `4db613a` and merged `d12c6a6` have the same source
tree. Existing CodeQL alert #36 is intentional public-certificate fingerprint
output, reviewed as not secret logging; its state/rule was not suppressed.

### RC.3 implementation and qualification boundaries

Scope: general H2 UDP sessions; core/SDK selection for new TCP/UDP sessions;
explicit native-required or reliable-compatible UDP policy; full-featured
candidate packages and new direct dual/auto configuration defaults. Omitted
policy retains existing behavior. New protected relay configs require inner
origin TLS and use H2 only. TLS-terminating H3 fronting is not supported.

The protocol owns wire/security/compatibility rules; the official client core
and SDK own selection, reachability avoidance/retry and sessions; the server
owns dual entry and target sockets. Integrators supply user policy and UI, not
a replacement selector. Performance ranking is frozen. Active session migration
is excluded permanently. See ROADMAP.md and the UDP/selection contract.

Baseline `3b1db6a` passed local checks, final PR 8/8 and main 6/6, including native
artifact/SBOM/rollback checks. Those H2-only archives do not qualify RC.3.
The new implementation uses authenticated capability bit 62 and fixed-target
H2 UDP (OpenUdp/UdpPacket flags 2), with one connected target socket per session.
Legacy flags 0 and configuration omission retain request/response behavior.

Focused local tests pass for continuous/multiple UDP messages, stable source
ports, empty/maximum packets, native and reliable carriers, protected H2,
SOCKS multi-target/control cleanup, idle cleanup, shared TCP/UDP avoidance and
actual 30-second retry, security rejection without H2 contact, and authenticated
capability absence versus malformed protocol. A terminating relay test covers
UDP confidentiality with auth v1/v2. These are local observations, not field
qualification or universal application interoperability. The complete shared
local/CI and exact RC.3 artifact/SBOM/rollback results are required for candidate
delivery and retained with its revision-specific evidence. Field qualification
and public release remain outstanding regardless of those results.

A maximum-packet test reproduced macOS's default UDP socket send-buffer limit.
Only the new owned session/SOCKS socket buffers were bounded to 131072 bytes;
no host network setting changed. `socket2` reuses the already locked version.

The owner prioritized integration and deployability on 2026-11-10. The public
SDK now offers `ProxyConnector`, which reuses the existing H2 pool and H3/auto
selector without binding local proxy listeners. `connect_tcp` completes target
admission before returning a session that relays caller-owned async I/O.
Shared flow admission, cancellation, both half-close directions and pool reuse
remain enforced. `open_udp` offers persistent native or reliable sessions under
explicit policy; legacy H2 exchange APIs remain available with omitted policy.
Closing the connector stops new opens; returned/in-progress sessions remain
caller-owned, with cancellation controlled by their owners.

The SDK's default-off `experimental-h3` feature enables client/server H3;
builders accept complete auth/advanced settings and custom trust roots.
Stored profiles now preserve required inner exporter binding for protected
fronting, fixing a metadata check that incorrectly treated it as unsupported.
SDK loopback coverage exercises actual forwarding after profile restoration.

The CLI server handles SIGTERM/SIGINT through the existing server-handle stop
path for H2, H3 and dual listeners. The prepared Linux systemd unit and runbook
cover private files, source/build identity, low-port binding, startup, stop and
matched binary/config rollback. They do not install a host or change its
network settings. Native Linux CI validates unit syntax; CLI loopback tests
verify process exit, peer closure and restart. Field deployment remains deferred.
See [integration](../../../../docs/INTEGRATION.md) and [deployment](../../../../docs/DEPLOYMENT.md).

## Origin-pinned H2 Intermediary Protection

The protected source path carries existing Maverick H2 sessions inside a
separate TLS 1.3 connection through an outer H2 POST. Clients verify independent
origin CA/hostname trust and a mandatory leaf certificate pin before sending
Maverick authentication or proxy requests. Authentication uses the inner TLS
exporter. The server requires the protected envelope when configured, and a
protected client never retries as an unprotected session. Direct defaults and
published RC.2 are unchanged. H3 stays direct; new generated direct pairs use
auto/dual, while protected intermediary pairs remain H2.

Seven local integration cases cover auth v1/v2, both half-close
orders, concurrent transfers, encrypted-body observations, wrong inner identity,
handshake/record tampering, replay, pool reuse, shutdown cleanup and protection
mismatch. The default product suite, rustls suite, H3 checks, retained candidate
checks and dependency inventory passed locally; PR/main gates remain required.
No new registry dependency version was introduced. This is not an independent
release security review, a real-CDN qualification or a native Datagram claim.

Low-level public carrier APIs also reject incompatible protection before
opening a socket or emitting authentication; callers cannot bypass this by
constructing a config directly instead of using ordinary startup. A regression
reproduced ignored protection through the legacy WebSocket tunnel API. Explicit
H3 frame-channel and server constructors reject the H2-only envelope as well.

The intermediary still sees outer metadata, origin ClientHello/SNI, timing and
volume and can deny service. Historical unprotected trusted-provider routes
remain separate compatibility modes. See [configuration](../../../../CONFIG.md#origin-pinned-end-to-end-h2)
and [protocol boundaries](../../../../docs/END_TO_END_PROTECTION.md).

## Configuration Handoff

The CLI provides a consistent path from generating a configuration to checking
and using it, while preserving omitted settings in existing files:

- An explicit `gen-config --quiche-h3` option requires an H3-enabled build and
  selects H3 in both generated v1 files. Bare generation in full builds now
  selects dual/auto; `--h2` explicitly selects H2.
- Generation checks whether either output already exists before writing the
  pair. Existing configurations and secret-file permissions remain protected.
- `version` describes compiled carrier support, separately from the default
  carrier and runtime configuration.
- Server `advanced.max_frame_size` is checked against the existing client
  range, 65536 through 1048576 bytes. Unsupported values fail configuration
  checking and startup instead of advertising a limit the client will reject.
- Profile URI v1 export rejects connection, authentication or trust settings
  that its format cannot preserve, instead of silently changing their meaning.

The old-code custom-CA loss and partial-pair cases were reproduced before their
fixes. Local validation passed the complete shared product/rustls/H3/candidate
checks and dependency inventory. Public-command handoff cases run in each
build variant; an additional ordinary-process H3 case uses the generated pair
for SOCKS/HTTP payloads, half-close and cleanup. PR/main quality gates remain
required. This does not add a configuration version, change transport defaults
or update the immutable public RC.2 artifacts.

## Native UDP and New-Connection Selection

`gen-config --relay --origin-name NAME --origin-cert CERT` now requires
owner-supplied origin identity and generates protected H2 on both sides. An
optional `--origin-ca` supplies private roots. Bare generation now selects direct dual/auto with `udp_policy: allow_reliable`.
`--auto-h3` remains an explicit alias. In existing files, omitted carrier and
policy fields retain their earlier behavior.

The dual server binds TCP and UDP on the same port before announcing readiness,
with shared replay, authentication, connection and user-flow budgets. A failed
second bind releases the first. Normal shutdown stops both carriers.

For new TCP flows, automatic selection gives H3 at most one second (or half the
configured connection budget). Only a typed network failure before a peer
response permits H2; a 30-second negative cache avoids repeated blocked-UDP
probes. The next connection after expiry tries H3 again. Every TLS, pin,
authentication or protocol failure is terminal. Existing flows stay on their
original carrier. `native_required` never falls back; `allow_reliable` may select
H2 for a new UDP session on eligible network failure or authenticated capability
absence before data. Target silence, security/protocol/target errors and
post-send failures never cause replay or a carrier change.

Local product regressions cover independent UDP replies, multiple targets,
empty/maximum/oversized payloads, packet loss/reordering, egress/auth rejection,
single-slot admission, idle/control cancellation and TCP reuse. Selection tests
exercise shared dual limits, atomic bind/restart, H3 preference, cached H2
selection with an existing H3 flow still active, H3 recovery after cache expiry,
and no H2 contact after identity,
authentication or protocol failures. Existing shared checks remain required.
See [the wire and selection contract](../../../../docs/NATIVE_UDP_AND_SELECTION.md).

## Default H2 Startup and Duplex Relay

H2 server startup loads and validates TLS material and the user/runtime state
before binding listeners or reporting readiness. The SDK start call returns
initialization errors directly; the CLI does not announce a listening server
or metrics endpoint when TLS initialization fails. This describes server
startup, not remote connectivity from a client.

The client H2 relay polls upload and download independently while retaining
one connection-pool lease and the existing framing, shaping and gRPC response
checks. The server keeps at most one pending target-write frame while its
response direction continues. A blocked H2 request window, paused local reader
or blocked target write no longer holds the opposite direction in the same
await. Existing flow/admission limits, rate-limiter policy and timeout values
are retained; this does not redesign rate-limit scheduling.

TCP FIN ends only its direction. Full CloseFlow/Error stops further upload
before response trailers are drained. Partial writes report activity while
individual send/write stalls still return their existing errors. No unbounded
queue, extra background relay task or new transport framework is introduced.

Old-code regressions reproduced delayed startup errors and all three blocking
paths. SDK/CLI cases cover missing/malformed certificates and mismatched keys,
initialization before bind, corrected startup and listener release. In-memory
H2/duplex tests use a paused clock to check directional progress, slow writes,
true stalls, FIN/trailers and full-close ordering without host-speed thresholds.
Shared product/rustls/H3/candidate checks and dependency inventory passed
locally. Native CI retains its platform coverage; bounded resource runs
complement these regressions and record shared-host context.

## SDK Readiness and CI Tool Reuse

Client startup binds every enabled local listener before spawning listener or
pool tasks. A DNS/HTTP bind failure releases the earlier sockets before returning,
so corrected startup can retry immediately. Deterministic current-thread tests
reproduced the old retained-port failure in the client and public SDK; coverage
includes DNS and HTTP conflicts, explicit H3, successful retry and shutdown.
No retry loop, background supervisor or new timeout is introduced.

The GUI-facing SDK wrapper reports `Listening` / `Unverified` after local
startup, rather than manufacturing `Connected` / `Ready` from a listener handle.
Local start errors remain `Error`; configuration/debug snapshots provide no
remote verification. `is_listening()` names the local lifecycle explicitly,
while deprecated `is_connected()` preserves its old local-only boolean for
compatibility. New/old enum token handling and migration are documented in
[CONFIG.md](../../../../CONFIG.md#sdk-diagnostics-and-local-lifecycle). No automatic remote
probe, connection-health observer or GUI product-readiness change is added.

Regression tests reproduce the former false state, exercise an unavailable and
a rejecting loopback peer, and verify local bind failure, cleanup, redaction,
legacy tokens and no unsolicited connection. These checks have no performance
threshold and do not require unrelated development tasks to stop.

The supply-chain workflow caches only its pinned audit/deny/CycloneDX binaries,
keyed by OS/architecture, compiler and installer content. It verifies tool
versions after restoration and installs only missing or mismatched tools.
Only successful main runs save the reusable cache; every advisory, dependency
policy and SBOM check still runs. Cold and warm hosted-run results belong to
the associated PR/Actions evidence, not a claim that all CI waits disappear.

For PR #90, the complete product workflow took 719 seconds; its main run took
671 seconds. Linux was the critical path, including 188/118 seconds restoring
the same approximately 4.98 GB compressed cache. The macOS job and CodeQL ran
in parallel and completed earlier. These observations identified cache contents
as a measurement target, not a fixed speedup promise.

The subsequent hosted baseline found 3.42 GB of restored project-output bytes
rewritten on Linux and 321 MB on macOS (logical sizes per path, not compressed
cache savings). The pinned cache action selects parent directories and tar
recursively archives them, so the old child-glob exclusions did not remove
those outputs. A small reproduction against the pinned action confirmed this.

Product cache v2 uses Cargo's workspace selection after every check and native
artifact upload has succeeded. It removes generated workspace artifacts from
the runner's root, isolated fixture and pilot build directories, retaining
dependency artifacts. The fixture's Maverick path dependencies are selected
through the root workspace. The Mac's shared development cache is untouched.
Only successful main jobs save; an exact cache hit skips preparation and save.
The unchanged path list allows v1 restoration during migration. Read-only
inventories distinguish rewritten from unchanged files; unchanged metadata does
not prove reuse. Warm-cache size, restore, rebuild and whole-workflow results
are recorded with [PR #92](https://github.com/ilhaformosa/maverick/pull/92).
All existing checks remain, and no fixed speedup is promised.

## Explicit H3 TCP and Native UDP

Build with `--features experimental-h3` and set `advanced.quiche_h3: true` on
both endpoints. Omission keeps H2; the retired `advanced.experimental_h3` flag
still rejects. Existing endpoint, certificate, credential and timeout fields
are reused. Each authenticated H3 request carries one TCP flow or one
fixed-target native UDP association. Since 1.4.0, compatible peers can
share a [bounded H3 pool](../../../../CONFIG.md#transport) across these requests.
`auto_h3` (client) and `dual_h2_h3` (server) stay false when omitted from an old
configuration; new direct generation explicitly enables them.

The H3 dialer tries resolved server addresses in order after a network
failure before any peer response, instead of discarding every address after the first.
Resolution and all attempts share the original connection timeout. A silent
first address may still consume it; parallel dialing is not implemented.
TLS server-name/trust checks apply to each attempt, and the first established
connection must pass the existing certificate pin check before authentication.
The old first-address failure was reproduced on loopback; regressions cover
transfer through the next address, pin rejection before application data and
the original timeout releasing its socket without contacting a later address.

The optional `maverick-quiche` crate supplies the shared UDP/QUIC/H3 driver.
The ordinary client/server path verifies CA, hostname and optional certificate
pin, then applies existing exporter-bound authentication v1/v2, replay checks,
user/flow limits, egress policy and shaping. The server retains bounded packet
queues, global/per-source admission and the pre-auth permit through authentication.
Fronting/WebSocket, local DNS/TUN and rustls selection are rejected. SOCKS UDP
uses authenticated fixed-target HTTP Datagrams over QUIC, independently in both
directions. Payloads are capped at 1200 bytes and the negotiated path limit;
full queues/oversized packets drop, with no application retransmission.
H3 authentication failures close the session without H2 fallback
content. Profile URI v1 cannot represent H3; v1-to-v2 policy projection also
reports the unsupported choice.

Requests whose HTTP method or tunnel path does not match the H3 endpoint are
actively closed before application processing. On receiving this rejection,
the client terminates its authentication wait instead of leaving it to expire.
The existing rejection, admission and target-access rules remain unchanged.

If the H3 transport disappears while the server is resolving or connecting to
a target, the session stops waiting and releases its connection and user-flow
permits. A request-side TCP FIN does not cancel target setup or its response.
An operating-system DNS lookup already submitted may still finish independently;
the cancelled session no longer continues from that result to TCP connection.
Established relays also observe transport loss while waiting for target data,
including after upload FIN or while an upload is blocked on a target write.
They release the target and user-flow slot without waiting for idle expiry.
Target-first FIN continues to permit upload until the client finishes it.
After the response ends, the client also releases its local connection when
the transport closes while it waits for more upload. A normal upload FIN
continues to permit the remaining response.

Explicit server-handle shutdown cancels unfinished setup and notifies active
H3 peers through the existing QUIC close path before joining their drivers.
It ends active TCP transfers and releases local listeners for restart. Close
delivery remains best effort; forced process termination or datagram loss can
still leave peers waiting for failure or idle detection.

Product H3 uses upstream quiche 0.30.1 and its official Boring integration,
with Boring, boring-sys and tokio-boring 5.5.0 aligned across H2/H3.
No private quiche patch enters the product. This shared TLS update also affects
default H2, so its default/rustls compatibility checks remain required.

The retained private-patch decisions are narrow: actual pushed streams are
rejected; ignored push metadata cannot create proxy flows (P1); ordinary
priority controls and GOAWAY are handled for the sole request (P2); a
process-wide compile-time Debug log cap and disabled qlog limit the tested
H3/QPACK logging surface (P3). This is neither full push-ID conformance nor an
exhaustive logging audit. Old fork-qualification documents retain their
historical results, not a second current adoption decision.

## Local Evidence and Limits

The shared checks cover configured CLI processes, TLS/auth v1/v2, wrong
credential/CA/hostname/pin rejection before target access, sequential and
concurrent TCP flows, both half-close orders, duplex payload integrity,
admission cleanup and restart. Later cases cover selected packet loss/delay,
slow-reader isolation/resume/cancellation, partial-write idle progress and
configured shaping. These are bounded local scenarios, not field qualification.

| Evidence | Result and scope |
|---|---|
| [Configured carrier, #76](https://github.com/ilhaformosa/maverick/pull/76) | Ordinary client/server integration, shared TLS closure and default-off configuration |
| [Comparison and half-close, #77](https://github.com/ilhaformosa/maverick/pull/77) | H2 target-first FIN correction; H3 stream/connection credit of 64/128 KiB; local throughput observations |
| [Resource baseline, #78](https://github.com/ilhaformosa/maverick/pull/78), [receive work, #79](https://github.com/ilhaformosa/maverick/pull/79), [client work, #80](https://github.com/ilhaformosa/maverick/pull/80) | Sustained/churn traffic, cleanup and measured bounded receive batching; one receive turn handles at most 64 packets |
| [Concurrency, #81](https://github.com/ilhaformosa/maverick/pull/81), [CI calibration, #82](https://github.com/ilhaformosa/maverick/pull/82), [burst/send correction, #83](https://github.com/ilhaformosa/maverick/pull/83) | 32 sustained flows, four short flows/s, 30 minutes H3 plus 10 minutes H2 reference; observed ingress loss and shared-send cost corrected |
| [Reliability/context, #84](https://github.com/ilhaformosa/maverick/pull/84), [partial writes, #85](https://github.com/ilhaformosa/maverick/pull/85) | Cancellation after upload FIN and premature idle expiry reproduced and corrected without widening deadlines |
| [Self-check, #86](https://github.com/ilhaformosa/maverick/pull/86), [shaping, #87](https://github.com/ilhaformosa/maverick/pull/87) | Explicit H3 smoke; Auto/Stable shaping configuration and payload/cleanup coverage |

The shared UDP listener requests a 2 MiB receive buffer, preserves larger
existing values and permits OS caps; one asynchronous lock serializes its
flushes. It changes only the process-owned socket, not host network settings.
A permanently blocked kernel send can still delay other flushes. The manual
32-flow workload offers 40 MiB/s aggregate traffic; the normal 12-second CI
lifecycle case uses smaller blocks for 10 MiB/s. These are paced workloads,
not maximum-capacity measurements. H3 still costs more CPU than H2 in the
observed loopback workloads; no general H3 performance advantage is claimed.

Earlier A/B/A runs excluded this task's own builds/profiling but did not record
all background work. Their gains are observations, not fixed speedups. Current
manual runs record anonymous whole-host load and platform-specific memory
context without process names or command lines. Load averages are not CPU
percentages; available parallelism is not idle-core count. macOS pressure/swap
activity and Linux available-memory/swap occupancy have different meanings.
Resource samples are not peaks or proof of leak freedom. Context never skips
an assertion, changes a deadline or excuses a failure. Comparisons require
matched workloads and sufficiently comparable conditions; other projects need
not stop. Long runs are repeated only for relevant changes or unresolved results.

## Release and Quality Gates

[RC.2](https://github.com/ilhaformosa/maverick/releases/tag/v1.2.0-rc.2) contains
dependency, certificate and configuration maintenance from
`966d29966d05287bc2eef6401c6297582db605f6`. Its six public files were verified
against reviewed Apple/Linux artifacts, with native upgrade/rollback to the
fixed Beta.4 partner. Later source changes are absent from those immutable files.

Under the v1.2 RC and Stable contract, a changed release requires a new
exact RC, its applicable compatibility, independent security, supply-chain,
native artifact/SBOM and rollback checks.
Stable requires H2/H3, TCP/UDP, both UDP policies and supported protected H2
routes. Its exact candidate additionally requires authorized field use,
72-hour observation and rollback across that scope, followed by publication
checks. Local success cannot replace these gates. See the
[release contract](../../../../docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md).

[CI parallelism/cache, #75](https://github.com/ilhaformosa/maverick/pull/75) and
the shared `scripts/check.sh` entry retain all product, rustls, H3, historical
candidate, security, native artifact/SBOM and upgrade/rollback checks on the
applicable platforms. Product CI installs only missing tools; the separate
supply-chain job now reuses its compatible pinned-tool binary cache. PR and main checks
remain. Linux runs the full workspace/rustls matrix; macOS runs H3/candidate
and native artifact/rollback gates, not the identical full matrix.
Independent development can continue while CI runs, with failed main checks
taking priority over dependent integration.

The 15 existing CodeQL alerts received owner-approved, individually recorded
dispositions on 2026-10-28: #27–33 are test-only nonce samples; #16–22 are
non-secret/redacted output or explicit operator previews; #15 is intentional
`gen-user` credential delivery to its operator. That behavior and the scanner
rules remain. This was per-alert review, not a new exhaustive security audit.

## Authorization and Deferred Scope

The original transport scope covers TCP/UDP,
new-connection/session H2/H3 selection, reachability avoidance/retry, and explicit
native-required/reliable-compatible UDP policy. It includes the core/SDK,
protocol/config/integration/release documentation, full candidate packages and
all applicable local/CI gates. Routine technical, commit and PR actions remain
authorized. Candidate completion does not publish Stable.

New direct configurations default to dual/auto; fixed H2/H3 remain available.
Omitted existing settings retain their meaning. Protected relay generation
requires inner origin TLS and stays on H2. TLS-terminating H3 relays, new crypto
architectures, external client/Atlas development, endpoint/IP-block recovery
and new infrastructure are excluded. The [preview decision](../../../../docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md#preview-after-133)
covers prerelease publication. Field use and deployment remain deferred.
Mac network and Surge settings are never changed.

Performance-based selection is frozen until explicitly unfrozen, including
background scoring/testing and preparatory frameworks. Existing necessary
checks remain. Active-session migration and seamless cross-carrier continuation
are permanently excluded, with no future reserved design. Standard CONNECT-UDP,
runnable Config v2/migration, auth v3, TUN and additional providers are not
prerequisites. Historical Beta/audit/field results do not qualify RC.3.
