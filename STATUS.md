# Maverick Status

Date: 2026-12-26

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

## Maverick 1.13.0

[Maverick 1.13.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.13.0) is Stable and Latest.
It covers the CLI for Apple Silicon and x86-64 Linux. There is no
public desktop download. See the [release notes](docs/releases/v1.13.0.md),
[manifest](docs/releases/v1.13.0.manifest) and
[acceptance record](docs/ACCEPTANCE_1_13.md).

The [main check](https://github.com/ilhaformosa/maverick/actions/runs/51721433623) qualified
[d345c27](https://github.com/ilhaformosa/maverick/commit/d345c27c4199abf5bb8544a570a0befe60a4dc64) against 24 earlier releases.
Each native platform checked 720 cases. The
[publication job](https://github.com/ilhaformosa/maverick/actions/runs/51723866800) reused those two builds.
All six downloads matched the qualified files and verified release
statement. The one-commit approval was retired. Including 1.13.0,
the baseline list now covers 25 versions and 750 cases per platform.

The TCP relay now rejects an H2 response body or WebSocket connection
that ends before TCP flow completion. A reply can precede an interruption.
Client reports, SDK snapshots and local Menu builds distinguish normal
completion, explicit reset, interruption, idle timeout and cancellation.
Only a failure on the same relay counts as a failure after a reply.
A failed final flush to the application no longer counts as a normal close.
Older reports leave the new counts unknown.

Local Menu builds re-read the profile index before repair and check
for a restored list before saving or starting a cached selection.
A readable list can return without a write. Offline review can show the
pins on an unlisted copy. Native credential storage remains disabled.

In source builds the guide follows the chosen SOCKS5 or HTTP CONNECT
listener. It explains mixed traffic, interruptions and unavailable UDP.
A failed profile recheck invalidates the prior trial for preference.
A new launch of the same saved revision keeps its previous diagnosis
until a new reading arrives. Menu now observes helper exit directly
and still waits for the last status on standard output.

Portable export and paired import now require usable certificate-only
PEM files. Operators can check whether an old client's current or
scheduled secret is still present in a server configuration with
`check-retired`. A clean file alone says nothing about live sessions.
Review [the handoff](docs/OPERATOR.md) and the
[service-account preflight](docs/DEPLOYMENT.md#check-an-upgrade-before-stopping-the-service).

If the installed copy becomes unreadable, cancelling an update or port
review keeps the warning and the earlier session. **Check Again** can
reload the profile list without starting the proxy. The setup guide
shows the selected listener's result when a check starts. An offline
check cannot establish that the server accepts new credentials.

The independent SDK client checks overlapping traffic, a released slot
and interrupted credential writes. Product CI also builds the earlier
published application's source with the current SDK. The two Linux
harness steps run on the existing variants runner. Both outcomes remain
required alongside the native packages and security analyses.

The installed [H3 checks](docs/H3_RECOVERY.md) now compare a separate
application reader and independent sender and reader processes with
the original local driver on both platforms. Extra timings separate
test setup from the wait for the proxy. The earlier 799 ms observation
remains unexplained.

On a Mac, an H3 client sharing at least 16 concurrent requests with
native UDP can request an additional 512 KiB for incoming packets.
TCP-only connections and the server retain the previous behavior.
See the [return traffic study](docs/H3_RECOVERY.md#return-traffic-on-a-busy-mac-connection).

Native-only UDP drops oversized first messages before target admission.
Both H3-capable queues can hold 256 small messages per target.
Native-only inputs allow up to 150 KiB of payload. Automatic selection
with reliable fallback keeps its previous byte cap. With 16 destinations
sharing an eligible [Mac input](docs/H3_RECOVERY.md#when-a-shared-input-stalls-during-transfer),
the client can request 1 MiB, with smaller requests on refusal. These
changes preserve route selection and never resend a missed datagram.
A silent reused H3 connection and an unavailable replacement can still
consume the setup time of simultaneous requests.

The earlier 1.12.0 programs and local Menu 1.3.1 retain their previous behavior.

## TCP relay changes in source builds

A reset during H2 target lookup or connection releases the request slot.
An upload cannot keep a blocked H2 response alive indefinitely. The
compatibility WebSocket path bounds relay writes. A SOCKS negotiation
failure no longer produces an extra target refusal. TCP half-close,
full close and error handling are exercised with live local peers
on H2, H3 and WebSocket.

## Desktop client

The local Menu 1.4.0 sources bind update confirmation to the reviewed
candidate. A busy-port retry can retain the same candidate. A new one
requires another review. The import sheet rechecks the selected input
when the source changes. Cancelling a discarded link after a failed
trial no longer blames the saved copy. The stopped activity view uses
a static reading. Export describes and freezes one reading, including
a warning when only a previous session is available. The
summary format stays unchanged. There is no public desktop release.

The earlier local [Menu 1.3.1](apps/macos/README.md#first-use) uses
the same 1.12.0 core as Menu 1.3.0. **About Maverick** shows the app and core revisions,
build, channel, signing method and embedded core digest. The app is
a local build with an ad hoc signature. The public macOS download
contains the CLI.

Review the handoff, choose **Use Once**, then start and confirm a reply
in the application you configured. The optional 45-second check observes
events on the selected SOCKS5 or HTTP CONNECT listener. New TCP
request numbers exclude earlier connections and late completions.
The final sample must be requested after the observation window.
The check sends no probe. Overdue status disables address actions.
A stale or earlier reply cannot promote a trial after a failed run.
A target reply and a successful local UDP socket send have separate
records. Neither identifies the receiving app or proves it read the data.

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

Source builds validate destination ports and certificate names before
issuing a complete handoff. Operators can request a loopback HTTP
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

Source builds distinguish proxy setup from UDP target admission, bound
legacy association and DNS waits, and discard incomplete exchanges.
Unsupported WebSocket datagrams fail locally. Automatic TCP diagnostics
can show how the connection budget was spent and whether the final
local reply succeeded. The UDP report separates byte and
slot limits. See [connection observations](docs/INTEGRATION.md#connection-observations).

Use the [SDK with a matching source revision](docs/INTEGRATION.md#verify-from-a-separate-application).
The independent application builds outside the checkout. A second check
pairs older application code with the current SDK. Direct SDK sessions
report target replies without a SOCKS5 delivery event. The consumer
example includes interrupted credential writes and recovery with a
test store. It verifies each build and route combination separately.

## Shared connection checks

Current Mac server sources keep extra UDP work from moving the normal
request cursor, make room for opening responses and check feedback
during a large mixed burst. In the [paired study](docs/H3_RECOVERY.md#which-streams-wait-on-a-busy-mac-connection)
the median difference between the first and last four of sixteen
downloads fell from 12.94% to 1.58%. Short-request delays under load
and intermittent four-client UDP gaps remain possible.

Mac SOCKS5 associations eligible for native UDP can request 320 KiB
before the [first local read](docs/H3_RECOVERY.md#intake-before-the-first-read).
The normal fallback, per-target byte and message limits, and default
carrier selection remain in place.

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

## Previous release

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
