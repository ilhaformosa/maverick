# Maverick Status

Date: 2026-12-29

This is the current product-state record. [ROADMAP.md](ROADMAP.md) gives the
next deliverables. Git, pull requests, Actions and release records retain
historical evidence; a result applies to its tested revision and workload.

**Validation budget.** Allow one hour by default for a complete check.
Use one clock from preparation through retries, hosted checks, review
and cleanup. If required coverage needs longer, record the reason,
remaining work and revised deadline before the original deadline.
Include publication and download verification for a release. Keep every
[local command limit](docs/LOCAL_VALIDATION.md#one-hour-validation-limit)
and required check. Never split a task or reset its clock. Endurance
runs over two hours still require independent hardware and field conditions.
No 24–72 hour tests are scheduled.

## Maverick 1.16.0

[Maverick 1.16.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.16.0)
is the Stable CLI for Apple Silicon macOS and x86-64 Linux. See the
[installation guide](docs/STABLE_START_HERE.txt), [release notes](docs/releases/v1.16.0.md),
[unsigned manifest](docs/releases/v1.16.0.manifest) and
[acceptance record](docs/ACCEPTANCE_1_16.md).

[Qualification](https://github.com/ilhaformosa/maverick/actions/runs/52404691734)
covered 27 previous releases and 810 installed cases per platform.
The [release job](https://github.com/ilhaformosa/maverick/actions/runs/52414122500)
used those main artifacts. All six downloads matched the reviewed files
and passed individual verification. The one-commit approval was retired.
The installation matrix now includes 28 releases and 840 cases per
platform, including 1.16.0.

The [independent SDK client](docs/ACCEPTANCE_1_16.md#independent-client)
ran from both the full commit and the annotated tag. Use an application
receipt to check delivery before retrying. Under heavy load, datagrams
can still go missing and short requests can take hundreds of milliseconds.
Read the [Mac transfer results](docs/ACCEPTANCE_1_16.md#mac-transfer-order)
before drawing conclusions about speed, especially with mixed versions.
Maverick remains experimental. The Mac app is a separate local build.

In two [post-release Mac stress checks](docs/H3_RECOVERY.md#mac-stress-checks-with-1160)
configured for 32 simultaneous two-way TCP transfers, the targets
recorded none of the 16,000 numbered UDP messages in each affected
window. A separate fixed H3 check timed out without concurrent UDP
load. In a follow-up with fixed H3, all 32 streams connected but
neither side recorded another complete data block after the first
19 ms of load. The cause and the effect of the CLI version remain
unresolved.

Credential rotation dry runs now use the same whole seconds as new logins.
The dry run and `server-check` flag previous credentials with no valid login
second. Existing credentials and their acceptance windows are unchanged.

The SOCKS5 client retires an idle legacy H2 UDP stream when it sees
the peer close it. The next datagram can open a new stream on the
same SOCKS control connection. An exchange already submitted is never
replayed.

After joining the listeners, the client waits up to two more seconds
for SOCKS5 UDP target tasks and tracked transport drivers together.
Previously a client using a separate H3 connection per request could
exit before sending the connection close. On a server limited to one
connection this could prevent an immediate restart. A shutdown timeout
returns an error. Only the receiving application can confirm it read
a reply.

With 1.16.0, stopping the listener after an early response could cut
short an upload even when the local relay had finished normally. The
development client lets an active H3 driver send the queued end of an
upload during shutdown. Stopping still cancels unfinished relays. Wait
for an application receipt before stopping if delivery matters.

The development server releases a cancelled H3 response waiting for
bandwidth. With both ends updated, a cancelled upload can also release
a user slot while the target has stopped reading. Completed uploads
keep their turn and reserved bytes still count toward the limit.
[Mixed versions can retain a slot](CONFIG.md#transport).

The server also observes H2 resets during DNS and UDP rate waits.
Cancelled work can release its flow slot without refunding the user's
reserved bandwidth. A reset cannot recall data already sent upstream.
See the [loopback checks](docs/DEVELOPMENT.md#check-idle-recovery-and-cancellation).

The H3 server now notices a cancelled response after the upload
finishes, even when the target stays silent. A normal upload half-close
still allows a later response. Cancellation cannot recall sent data.

An H3 client configured to reuse two or four connections can wait for
the next available stream across a full pool. Previously a request could
time out on one connection while another had room. The default remains
one reusable connection. See [transport settings](CONFIG.md#transport).

The development Mac app checks the saved profile and its trust files
against the latest review of that selection before starting. If they
changed, it stays stopped until a new offline review. The same review
applies when editing local ports or returning to the same selection
after a temporary loss of the index or library folder. The comparison
lasts only for this app session. The app also checks the files before
making a revision preferred. History survives a change. Confirmation
requires a new run and reply. With the matching core, the app
distinguishes a request that ended without a reply from
one still waiting, and tracks recovery on the affected TCP listener.
When a reply qualifies a trial but a later request has no reply,
the preference prompt identifies the latest outcome on each affected
listener. Confirm important transfers with the recipient.

A scheduled change of credential also ends the trial's eligibility.
It leaves an existing preference and the running connection alone.
During one-time use, the reminder stays above the active page and in
the app guide, including while listener status is overdue.
A UDP open failure still requires a restart even when a TCP
failure can be resolved on the same listener.
If another edit changes the profile list, stop the proxy, reload the list
and check the selection before a new trial. Dismissing the warning keeps
the other edit and leaves the old reply in history.
See the [listener report](CONFIG.md#read-status-from-a-child-process)
and the [Mac guide](apps/macos/README.md).

Development builds exclude H2 from the shared carriers when the server
allows only one pre-authentication slot. A dual server can still accept
H3. Fixed H2, H2 fallback and DNS relay require at least two slots.
Server configuration checks and startup warn when all users are disabled.
An operator should still run `server-check` before deploying.

In 1.16.0, losing the final report during pair generation,
account preparation, credential replacement, profile import or staging
fails the command even if it finished writing the files. Keep any output
private and unused. Repeat in a fresh directory. See the
[replacement checks](docs/OPERATOR.md#remove-a-user-when-the-client-file-is-lost)
and [moving a client profile](docs/CLIENT_SETUP.md).

Use `gen-user --output` for a private record. Version 1.16.0 adds
an explicit `--stdout` choice for existing private consumers. Omitting
both flags still emits the secret and is deprecated. See the
[migration guidance](SECURITY.md#credentials-and-configs). When a
verified removal leaves only disabled accounts, `check-retired` now
warns the operator to [keep the service stopped](docs/OPERATOR.md#when-the-last-enabled-account-is-lost).

## Maverick 1.15.0

[Maverick 1.15.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.15.0)
was the previous Stable CLI for Apple Silicon macOS and x86-64 Linux.
See the [installation guide](crates/maverick-tests/fixtures/release/START_HERE.1.15.0.txt), [release notes](docs/releases/v1.15.0.md),
[unsigned manifest](docs/releases/v1.15.0.manifest) and
[acceptance record](docs/ACCEPTANCE_1_15.md).

[Qualification](https://github.com/ilhaformosa/maverick/actions/runs/52056472895) covered 26
prior Stable releases and 780 cases per platform. The
[publication workflow](https://github.com/ilhaformosa/maverick/actions/runs/52058439724) reused
the six qualified files. The public downloads and their individual
proofs were verified. After that release the installed matrix covered
27 versions and 810 cases per platform.

UDP handoff after idle and cancellation of H2 upstream waits are
[separate repairs](docs/ACCEPTANCE_1_15.md#recovery-in-ordinary-use).
Missing datagrams and delayed short exchanges remain possible under
[heavy load](docs/H3_RECOVERY.md#short-requests-and-four-clients-after-1140).
Maverick remains experimental. Menu is a separate local app.

## Maverick 1.14.0

[Maverick 1.14.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.14.0)
was a Stable CLI for Apple Silicon macOS and x86-64 Linux.
See the [guide](crates/maverick-tests/fixtures/release/START_HERE.1.14.0.txt), [release notes](docs/releases/v1.14.0.md),
[manifest](docs/releases/v1.14.0.manifest) and
[acceptance record](docs/ACCEPTANCE_1_14.md).

The [main check](https://github.com/ilhaformosa/maverick/actions/runs/51966985772)
qualified [64a1f5b](https://github.com/ilhaformosa/maverick/commit/64a1f5b51a0acbf2308069c209b0857559842fbc)
against 25 previous releases, 750 cases per platform. The
[publication job](https://github.com/ilhaformosa/maverick/actions/runs/51969486799)
used the same native artifacts. The six downloads match the release
statement and the reviewed bytes. The one-commit approval was removed.
After that release, the installed matrix covered 26 versions and
780 cases per platform.

## Datagram recovery in 1.15.0

A SOCKS5 target going idle can still be closing when the next packet
arrives. The client keeps unsent packets in the same bounded queue
for a fresh session. It never replays packets submitted to the old one.

An H2 reset can now release the user's slot while the server is waiting
for an upstream DNS or legacy UDP reply. A normal end to the request
body still allows a reply. Cancellation cannot recall a packet already
sent upstream. See the [session rules](docs/NATIVE_UDP_AND_SELECTION.md).

## TCP relay completion

A reset during H2 target lookup or connection releases the request slot.
An upload cannot keep a blocked H2 response alive indefinitely. The
compatibility WebSocket path bounds relay writes. A SOCKS negotiation
failure no longer produces an extra target refusal. TCP half-close,
full close and error handling are exercised with live local peers
on H2, H3 and WebSocket.

A reply can precede an interruption. Check the end of the same flow.
An early carrier EOF or a failed final write to the application does
not qualify as a clean end. Older reports can lack these counters.

## Desktop client

The development client reviews the connection address, certificate
name and source of trust before a one-time start or an explicit save.
The 45-second check stays with its original listener when the guide
changes type. Return leaves an active check open. Activity shows the
last check or its interruption reason while the listener set remains
active. Stopping a one-time run clears its results.

For automatic TCP the core records the selection decision for the
highest-numbered admission and open failure on each listener. Match
[paths and request numbers](CONFIG.md#read-status-from-a-child-process)
within a run. A later reply cannot change a failed request into a success.
The app separates local and server limits, setup timeouts, UDP slot
and byte pressure and interruptions after a reply. Where an older core
cannot establish recovery, check a new run before preferring a revision.

Menu 1.7.1 requests a fresh reading after you confirm a running trial.
It checks the last review before comparing an update and explains
when restoring an index can bring archived entries back. A current
reading with active TCP connections adds a reminder to check important
uploads before stopping or quitting. Only the recipient can confirm
what arrived.

Menu 1.7.0 keeps review requirements through profile recovery and
port edits. It distinguishes the latest request from an earlier reply
and keeps the one-time credential reminder visible across pages.

Since Menu 1.6.0 the app shows the build number alongside the Menu and core versions
on the welcome screen and in the sidebar. Check the source revisions in
**About Maverick** when choosing between local copies. The app remains
a separate local build.

Since Menu 1.5.0 the app separates the next start from a preferred
revision and shows which port preferences belong to a matching file.
An unsuccessful review keeps the earlier selection. Before repairing a
damaged list, [save the complete private library](apps/macos/README.md#back-up-and-restore-the-complete-library).
Registering a recovered copy rechecks the client and certificates in the
destination folder. The proxy stays stopped. An exported activity
summary survives the end of a one-time session.

When reviewing a file or reapplying saved port preferences, the app
can read the helper's complete response even if the helper already
exited. Incomplete frames still fail review.

Since Menu 1.4.0, update confirmation is bound to the reviewed
candidate. A busy-port retry can retain the same candidate. A new one
requires another review. The import sheet rechecks the selected input
when the source changes. Cancelling a discarded link after a failed
trial no longer blames the saved copy. The stopped activity view uses
a static reading. Export describes and freezes one reading, including
a warning when only a previous session is available. The
summary format stays unchanged. There is no public desktop release.

Menu 1.4.0 used the published 1.14.0 core. For a local Menu build, the
[CLI archive must match the checkout](apps/macos/README.md#build-from-a-trusted-source-checkout).
Installing a newer CLI leaves a bundled core unchanged.
The earlier local [Menu 1.3.1](apps/macos/README.md#first-use) uses
the same 1.12.0 core as Menu 1.3.0. **About Maverick** shows the app and core revisions,
build, channel, signing method and embedded core digest. The app is
a local build with an ad hoc signature. The public macOS download
contains the CLI.

Review the handoff, choose **Use Once**, then start and confirm a reply
in the application you configured. The optional 45-second check observes
events on the selected SOCKS5 or HTTP CONNECT listener. The check
uses new TCP request numbers to exclude replies to earlier requests.
A local connection can predate its request. An incomplete or invalid
handshake is reported separately on its listener.
The final sample must be requested after the observation window.
The check sends no probe. Overdue status disables address actions.
A stale or earlier reply cannot promote a trial after a failed run.
A target reply and a successful local UDP socket send have separate
records. Neither identifies the receiving app or proves it read the data.

The app rechecks the profile index before repair. If an installed
copy becomes unreadable, cancelling its review preserves the warning.
A failed recheck invalidates the earlier trial for preference.
**Check Again** can reload a restored list without starting the proxy.

The dashboard measures the scrolling area separately to reduce work
during status updates. The polling interval is unchanged. Each section
opens at the top. In a narrow window an address can move below its
copy buttons to keep the port together.

Cancel an import during local review, retry busy ports before closing
the sheet and move a profile without changing its revision history.

A one-time session keeps credentials in memory. It can review an
independent file even when the index is damaged. Local port preferences
are per revision. Applying them leaves the saved client file unchanged.
The private review shows scheduled credentials as a local estimate.
An explicit full save creates an owner-only plaintext file.
A [rebuilt test app](docs/LOCAL_VALIDATION.md#one-time-sessions-and-credential-storage)
could not access synthetic Keychain items from the first build. Native
storage stays disabled. Compare trust and local addresses on updates.
A trial keeps prior revisions available. Review an authorized copy before
restoring it. Keep each application together with a compatible copy of
its library.

## Server and operator

Current source builds can check a [lost client's removal](docs/OPERATOR.md#remove-a-user-when-the-client-file-is-lost)
against the original server file and [review several handoffs](docs/OPERATOR.md#review-several-handoffs)
for a planned certificate change. The removal check covers only the
supplied records. Close live sessions and test the remaining accounts.

On development source, a failed report write during configuration
checks, batch preflight or retirement review now returns a command
error. Read the whole report and check the exit status. A complete
pair description can still end in a rejection. A new login check
cannot confirm delivery of the handoff to its recipient.

For a busy local port, use `client --ephemeral-ports` with a loopback
profile to request different ports for this run. Read the actual
addresses at startup and keep the saved handoff unchanged. In 1.14.0
this option requires `--control-stdio`.

A complete portable handoff checks public certificate files and their
pinned bytes. Use [check-retired](docs/OPERATOR.md) for the old current
and scheduled secrets. A file check cannot close a live session.
Verify the [service account](docs/DEPLOYMENT.md#check-an-upgrade-before-stopping-the-service)
with the intended files.

The CLI validates destination ports and certificate names before
issuing a complete handoff. Version 1.16.0 adds
[`prepare-user`](docs/OPERATOR.md#prepare-b-offline) for a second
device using a pinned direct starter profile. It writes a new private
server candidate and an independent handoff with fresh local ports.
The original users, limits and key schedules are preserved. If writing
the final confirmation fails, the command reports failure even when all
files exist. Discard that handoff and use a fresh output directory.
Live access changes only when the operator installs a new configuration.
Operators can request a loopback HTTP
listener with `prepare-pair --http-port` and send generated user YAML
directly to a new owner-only file with `gen-user --output`. The latter
still contains a plaintext credential. See [rotation and recovery](docs/DEPLOYMENT.md#rotate-and-restore-a-user-credential).

[Offline tools](docs/OPERATOR.md) check credential windows and certificate
lifetime, prepare private handoffs and support replacement without
overlap. The CLI supports explicit client-relative CA paths
and a portable handoff with a deliberate change to the starter port.
The [shared credential drill](docs/OPERATOR.md#recover-a-shared-credential)
separates preparation, service replacement and live loopback evidence.
New files do not change live access. After exposure, close sessions
and retire the old key. The [automatic policy exercise](docs/ACCEPTANCE_1_13.md#replacement-and-rollback)
changed certificates and credentials and checked both generations of
the server with a safe configuration. No server
was deployed.

## Independent SDK checks

Keep the connector open until the application's TCP relays have finished.
With the SDK from `v1.15.0`, closing the connector before starting a
protected H2 relay could lose the upload. Even after a successful relay,
immediately stopping Tokio after synchronous close can lose the last
upload bytes on direct or protected H2.

Current source adds a bounded
[`ProxyConnector::close_and_wait`](docs/INTEGRATION.md#close-an-application-and-retain-its-profiles)
for applications about to stop Tokio. It waits for local opens, sessions
and pool drivers to exit. Applications still control active work.
Protected H2 keeps the outer response open during bounded shutdown.
Check application delivery and server capacity separately.
The independent client and its recovery process now release unfinished
relays and wait for local shutdown even after an error or timeout.

On development source, embedded listeners can return their
[final local counters](docs/INTEGRATION.md#collect-the-final-listener-counters)
through `MaverickClient::shutdown_with_snapshot` or
`GuiClientRuntime::disconnect_with_snapshot`. A relay may be
cancelled during shutdown. The receiving application still needs to
confirm delivery. The existing shutdown calls remain available.

Version 1.14.0 distinguishes proxy setup from UDP target admission,
bounds legacy association and DNS waits, and discards incomplete exchanges.
WebSocket datagrams and strict native requests on fixed H2 fail
locally. These refusals leave remote admission counters unchanged.
Automatic TCP diagnostics
can show how the connection budget was spent and whether the final
local reply succeeded. The UDP report separates byte and
slot limits. See [connection observations](docs/INTEGRATION.md#connection-observations).

Use the [SDK with a matching source revision](docs/INTEGRATION.md#verify-from-a-separate-application).
The independent application can build outside the checkout. A second
check pairs older application code with the current SDK. Direct SDK
sessions report target replies without a SOCKS5 delivery event. The
[UDP example](docs/INTEGRATION.md#check-a-single-udp-echo) covers
queue refusal, a reply deadline and explicit closure.

The current consumer checks recovery from seven two-credential
checkpoints after the writer exits. New processes use private test
inputs and the recorded references to check the selection and obtain
fresh TCP and UDP replies. This models a persistent store. Actual
Keychain access and power loss remain untested by this example.

## Shared connection checks

The Mac server keeps extra UDP work from moving the normal request
cursor, makes room for opening responses and checks feedback
during a large mixed burst. In the [paired study](docs/H3_RECOVERY.md#which-streams-wait-on-a-busy-mac-connection)
the median difference between the first and last four of sixteen
downloads fell from 12.94% to 1.58%. Short-request delays under load
and intermittent four-client UDP gaps remain possible.

Mac SOCKS5 associations eligible for native UDP can request 320 KiB
before the [first local read](docs/H3_RECOVERY.md#intake-before-the-first-read).
The normal fallback, per-target byte and message limits, and default
carrier selection remain in place.

The local input allowance is separate from the connection's
[return path](docs/H3_RECOVERY.md#return-traffic-on-a-busy-mac-connection).
The [larger input at 16 targets](docs/H3_RECOVERY.md#when-a-shared-input-stalls-during-transfer)
still requests 1 MiB where eligible. A silent reused H3 connection and
its replacement can consume the entire setup budget. A later request
can recover. The original request is never replayed.

The [1.13.0 package checks](docs/ACCEPTANCE_1_13.md#native-package-results)
found gaps on a Mac in a four-client upload and during repeated service
pauses. Three separate stages contributed to the latter. All follow-up
exchanges passed. In a [local sustained run](docs/ACCEPTANCE_1_13.md#sustained-load-and-recovery)
the receiving applications got all 540,000 mixed-load UDP replies. Those
results describe different conditions. Short stalls, long delays
and lost replies remain possible.

[Matched tests](docs/ACCEPTANCE_1_11.md#h3-delivery-and-transfer-costs)
localized missing UDP messages at more than one delivery step. Long
delays and early losses remain possible. Preserving one sending peer
during concurrent connections reduced some loss indicators on macOS
but slowed the least-served client. [New controls](docs/H3_RECOVERY.md)
check retained streams, retained UDP targets and fresh work separately.
A Linux association, or a Mac association using the fallback, can request
more receive space at eight native-capable targets. On macOS a further
request at sixteen destinations addresses longer scheduling
gaps. Bursts containing larger packets also caused Linux input drops.
An application can still miss a reply after a successful local send.
Every target still requires authorization.

A [Mac qualification window](docs/ACCEPTANCE_1_12.md#a-delayed-automatic-connection-on-macos)
with one destination per association recorded a 799 ms gap in short
TCP replies. All payloads arrived. Most of the wait occurred during
setup. The shared-input reserve did not apply. The underlying cause
remains open.

## Local and profile checks

The [CLI](CONFIG.md#check-local-paths-and-compare-revisions) checks local
proxy paths, reports local refusals and compares private copies. A
portable link can list required CA files before pairing.
The [trust tests](docs/LOCAL_VALIDATION.md#local-trust-and-listener-checks)
distinguish additive browser H2 trust from the file-only behavior of
rustls H2 and H3.

## Earlier releases

[1.13.0](docs/releases/v1.13.0.md) has its own
[acceptance record](docs/ACCEPTANCE_1_13.md) and
[original guide](crates/maverick-tests/fixtures/release/START_HERE.1.13.0.txt).

[1.12.0](docs/releases/v1.12.0.md) remains available with its
[manifest](docs/releases/v1.12.0.manifest), [original guide](crates/maverick-tests/fixtures/release/START_HERE.1.12.0.txt)
and [qualification evidence](docs/ACCEPTANCE_1_12.md).
Keep the original private files. Never restore a revoked credential.

## Supported surface

The stable product paths are the Rust CLI with explicit application
listeners, the server and the documented [Rust SDK calls](docs/INTEGRATION.md#connector-compatibility-boundary).
The Mac user interface is a local build with a private child process.
A [standalone consumer](examples/connector-client/README.md) checks the
public API from a separate workspace. Runtime YAML stays at version 1.
The portable link and stored SDK profile have their own formats.

## Explicit H3 TCP

The product uses the upstream H3 backend for fixed H3 or eligible
automatic connections. Direct H2 remains available. Protected intermediary
mode uses H2 with mandatory origin checks. Authentication, per-flow
admission, replay handling and egress limits remain active. Automatic
fallback is limited to eligible new opens. A trust or authentication
failure cannot select a weaker path. See [transport details](docs/TRANSPORT_ARCHITECTURE.md),
[the original research decisions](docs/archive/history/through-1.9.0/STATUS.md#explicit-h3-tcp-and-native-udp)
and [current limits](THREAT_MODEL.md). The alternate QUIC backend stays
outside the product graph.

## Local evidence and limits

- [Single-flow throughput and low-rate CPU costs](docs/TRANSPORT_COSTS.md)
  remain open. The [first small upload](docs/SHORT_TRANSFERS.md) can cost
  more than a reused connection. No broad performance rewrite is planned.
- Read local startup, actual application requests, target admission and
  first replies separately. Host pressure and UDP loss still require
  per-stage evidence. There is no general delivery guarantee.
- Private files and backups require local protection. Native credential
  migration, developer signing and public distribution of the desktop
  bundle remain outside the released surface.
- Real network performance, independent devices, ordinary-user acceptance,
  long-term use and external security review remain unverified.

## Authorization and deferred scope

Preserve the [main delivery workflow](AGENTS.md#delivery-to-main) and
[stable release policy](docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md#stable-release-policy).
No real-network trials, deployment, host network changes or production
credential access are part of routine qualification. Performance-based
automatic scoring, active probes, new providers and system routing stay
out of scope. Active-session migration and seamless cross-carrier
continuation are excluded. Experimental packet adapters, configuration
policies and research builds do not expand supported product behavior.

For detailed prior results, use the [historical status](docs/archive/history/through-1.9.0/STATUS.md)
and [local evidence](docs/LOCAL_VALIDATION.md). For outstanding work
see the [roadmap](ROADMAP.md).
