# Proxy integration

Pair the Rust SDK with the source revision of the CLI you use. The
[release list](https://github.com/ilhaformosa/maverick/releases) provides the
tags and packages for Apple Silicon macOS and Linux x86_64. Application
interoperability on real networks remains unverified for 1.16.0.

## Use the Rust SDK

Start with a [separate application](#verify-from-a-separate-application).
Use its working TCP and UDP exchanges as a reference. Then [pin the SDK](#add-the-dependency-to-your-application)
in your own app, review the [compatibility boundary](#connector-compatibility-boundary)
and test [shutdown and credential retention](#close-an-application-and-retain-its-profiles)
before accepting real access material.

Serializing `ClientConfig` replaces credential values with `[REDACTED]`.
For recovery, save `StoredClientProfile` metadata privately and keep the
matching active and scheduled credentials in the host's `ProfileSecretStore`.
The metadata still identifies the server and credential references.

### Connector compatibility boundary

For new integrations, depend only on `maverick_sdk` for Maverick types.
The following is the supported Rust source surface for 1.16.0.
Preserve these call patterns across patch changes. Pin a reviewed
revision and compile the application with its own lockfile before upgrading.

| Task | Supported calls and types |
|---|---|
| Read the operator's v1 YAML | `client_config_from_yaml` returning `ClientConfig` |
| Reuse one connection pool | `ProxyConnector::new` inside Tokio, then `close` to stop new opens or `close_and_wait` for bounded shutdown |
| Relay one TCP connection | `connect_tcp(TargetAddr, port)`, `TcpSession::carrier` and `relay` |
| Open a fixed-target UDP session | Set `UdpPolicy`, call `open_udp(TargetAddr, port)`, then `carrier`, `max_payload`, `send(Bytes)`, `recv` and `close` on `UdpSession` |
| Describe the actual session | `TransportKind` for TCP and `UdpCarrier` for UDP. Use `as_str()` for both. |
| Classify and count | Use `OpenFailure::classify`, `OpenFailure::as_str` and `connection_snapshot()` returning `ConnectionSnapshot` |

Keep a wildcard when matching non-exhaustive error categories. Read the
snapshot fields you need. It can gain fields. Use safe labels for reporting.
Limit handling, retries and user messages are application decisions. Never
automatically resend application data because the caller missed a reply.

This boundary covers Rust source calls. It does not freeze a binary ABI,
error prose, the shape of configuration struct literals, internal connection
pool counters, helper IPC, experimental packet adapters or OS credential
backends. Existing public entry points remain available. Changes to the
supported calls need a documented migration and consumer check. The
new calls above are absent from the 1.3.3 tag.

### Low-level H3 adapters

Applications using `ProxyConnector`, `TcpSession` or `UdpSession` keep their
existing calls. The experimental `maverick_core::h3_channel` interface
changed after 1.6.2. Its outbound queue now carries `(WireFrame, bool)`.
Use `FrameChannel::send` or `send_frame` with the same `Frame` and limit as
before. A direct queue producer can call `WireFrame::encode(frame, max)?`.
When removing a body from the queue, use `wire.into_bytes(max)?` for the
transport or `wire.decode(max)?` to inspect the frame. Keep the end flag
separate. The peer still receives exactly one Maverick frame with the
same header, flow identifier and payload. The inbound queue is unchanged.

Existing calls to `maverick_quiche::serve_observed` with a `UdpSocket`
retain their original socket behavior. The configured server prepares
a `ServerSocket` immediately after binding and before advertising readiness.
See [macOS IPv4 server sockets](NATIVE_UDP_AND_SELECTION.md#macos-ipv4-server-sockets)
for the temporary port reuse, extra socket and fallback behavior.

### Run a complete consumer first

From a checkout containing the integration companion, run the
[public SDK example](../crates/maverick-sdk/examples/connector_loopback.rs):

```sh
# Browser TLS, fixed H2 and reliable-compatible UDP.
cargo run --locked -p maverick-sdk --example connector_loopback -- h2
# Full build, fixed H3 or automatic selection; UDP remains application UDP.
cargo run --locked -p maverick-sdk --features experimental-h3 --example connector_loopback -- h3 native_required
cargo run --locked -p maverick-sdk --features experimental-h3 --example connector_loopback -- auto allow_reliable
cargo run --locked -p maverick-sdk --features experimental-h3 --example connector_loopback -- auto native_required
# Supported minimal H2 build.
cargo run --locked -p maverick-sdk --no-default-features --example connector_loopback -- h2
```

The program creates temporary test trust and credentials, an embedded server
and TCP/UDP targets bound only to `127.0.0.1` on OS-assigned ports. It uses
`ProxyConnector` without a local SOCKS listener, checks a TCP response after
upload FIN, queues two UDP messages before receiving three independent replies
(including an empty packet), and verifies the target-facing UDP port stays
the same. It prints the chosen carrier and payload cap, closes the sessions and
server, and removes its temporary files. No certificate checks are disabled.
It does not use a real endpoint or change system networking. Its 20-second
deadline bounds this demonstration; it is not an SDK health/retry policy.

This is a readable starting point, not proof of universal application or
network compatibility. In particular, the example's healthy auto route does
not test fallback: existing SDK/CLI tests cover unreachable H3, recovery,
capability absence and security failures. Native UDP still permits loss and
reordering; the demonstration never retries or replays application packets.

### Add the dependency to your application

For a source bundle placed beside your application, use:

```toml
[dependencies]
maverick-sdk = { path = "../maverick/crates/maverick-sdk", features = ["experimental-h3"] }
tokio = { version = "1", features = ["full"] }
anyhow = "1"
```

Pin the Git dependency to the tag for your package. Use the following
dependency with the [Stable 1.16.0 CLI](ACCEPTANCE_1_16.md#independent-client).

```toml
maverick-sdk = { git = "https://github.com/ilhaformosa/maverick", tag = "v1.16.0", features = ["experimental-h3"] }
```

The CLI's Apple
Silicon worker counts apply only to its client and server commands. An
embedded connector uses the Tokio runtime supplied by the application.

When pairing an application with a release binary, check that the resolved
Git commit in the application lockfile matches `git_revision` in the CLI
archive's `SOURCE.txt`.

Choose one SDK dependency line, preserve your application's own `Cargo.lock`,
and build with `--locked` after resolving it. Pinning the SDK source does not
pin every dependency in the embedding application's graph: review its lockfile
and run its own integration checks. Release checks cover the repository's
locked graph. The SDK is consumed from source;
the CLI archive is not a linkable SDK library, and this delivery does not add a
C/Swift/Go ABI or a registry publication. Use Rust stable 1.100.0/Cargo and a native
C/C++ toolchain. Browser TLS/H3 also need CMake and libclang for the bundled
TLS build; Linux CI's build/verification tool list is in
[install-linux-tools.sh](../scripts/install-linux-tools.sh). Do not run that
privileged Linux runner helper on the development Mac. The example's certificate generator
and embedded target setup are development scaffolding, not dependencies your
proxy front end needs. Use the configuration and independently verified trust
delivered by your operator in the real application; keep the example's
loopback egress allowance out of deployment configuration.

### Verify from a separate application

In addition to the build tools above, the verification script uses `jq`
and the Rust `rustfmt` component. Run `./scripts/test-sdk-consumer.sh`
from a trusted checkout. The
[standalone consumer](../examples/connector-client/README.md) uses
its own Cargo manifest and lockfile. It receives a generated test
configuration through a pipe and talks to a separate CLI server. The
sample covers minimal H2, browser TLS, H3 and automatic fallback. It
also tests cancellation, closure, typed failures, TCP half-close and
the negotiated UDP payload boundary. Every mode verifies the independent
workspace and its sole direct Maverick dependency. Native package jobs
repeat the cases against the previous trusted server.

Snapshot mode was introduced in 1.10.0. Before publication, run
`./scripts/test-sdk-consumer.sh --snapshot FULL_COMMIT` with the reviewed
40-character commit ID in place of `FULL_COMMIT`. After verifying the
published tag locally, run `./scripts/test-sdk-consumer.sh --snapshot v1.16.0`.
The script exports that tree, moves the consumer
outside it and changes only the path to the SDK. Cargo checks the separate
application workspace, direct dependencies and original lock. The current
driver and chosen server still come from the invoking checkout or the
explicitly selected binaries. Snapshot mode builds into a fresh scratch directory unless
you explicitly select a `CARGO_TARGET_DIR`. Keep it separate from the
product cache. Native package jobs retain their in-checkout builds.
Run the detached check for release qualification and again for the tag.

To check an older application's source against the current SDK, run
`./scripts/test-sdk-consumer.sh --upgrade-from v1.15.0` with a trusted
local revision. Only the example source comes from that revision. The
invoking checkout supplies its application manifest, independent lock
and SDK. A verified `MAVERICK_BASELINE_CLI` repeats each case with the
previous server. Neither source check proves binary compatibility.

Every product run checks the latest published application source against
the current SDK and current server in the Linux variants job. It checks
the latest manifest against the corresponding release tag before building.
That job never saves its build tree. Native package jobs independently
exercise the current application against both server versions.
Publication requires both checks.

Each server and build has its own list of required route and UDP policy
pairs. A repeated result cannot replace a missing trial. Release commits
listed in manifests through 1.14.0 exercise their original recovery
steps. Detached candidate builds must also pass the current restart checks.

### Resolve trust files beside the client YAML

From 1.12.0 onward, use `ClientConfig::with_ca_base` when
the handoff directory should supply relative CA paths. Pass the absolute
path of the selected file and its private YAML text together.

```rust
use anyhow::{ensure, Context, Result};
use maverick_sdk::{client_config_from_yaml, ClientConfig};
use std::path::Path;

fn parse_handoff(file: &Path, input: &str) -> Result<ClientConfig> {
    ensure!(file.is_absolute(), "expected an absolute file path");
    let directory = file.parent().context("missing handoff directory")?;
    Ok(client_config_from_yaml(input)?.with_ca_base(directory))
}
```

The helper joins relative `server.ca_cert` and
`advanced.end_to_end.ca_cert` paths to that one directory. It leaves
absolute and omitted paths alone. It performs no file access, search,
path confinement or trust verification. Review the handoff and its trust
files independently. Parsing alone leaves paths unchanged, so existing
callers keep their working-directory behavior.

Use `ClientConfig::from_yaml_private` when a UI needs fixed failure
classes. If you need parser detail, keep the `client_config_from_yaml`
result private.
A profile rejected by an older or smaller build may still be valid for
the build that produced it. Review the [credential storage contract](../CONFIG.md#stored-client-profile-json)
before updating a stored profile.

### Close an application and retain its profiles

1. Stop accepting application work. Keep ownership of relay tasks and
   returned sessions. Dropping a task handle alone can leave it running.
2. Finish useful transfers or explicitly cancel the relay and await the
   cancelled task. Drop a pending open to cancel that attempt. A local
   capacity error is a reason to wait for a slot. Avoid retry loops.
3. If delivery matters, verify the application's reply with a deadline
   before closing the UDP session. Even on reliable H2, a successful
   `close().await` can discard packets that `send` accepted into its queue.
   A timeout leaves delivery unknown. Never automatically replay a packet.
4. Close the connector. This stops new opens. If another owner already
   closed it, release any sessions you still hold. Create a new connector
   to resume. Keep the last observation separate from current readiness.
5. With the 1.16.0 SDK, keep Tokio running and call
   `connector.close_and_wait(Duration::from_secs(3)).await?`
   before exiting. You can use it in place of or after `close()`. Choose
   a deadline appropriate for your application. The wait includes
   pending opens, sessions you still own and the local pool drivers.
   A timeout (`error.is::<tokio::time::error::Elapsed>()`) or cancelling
   a started wait leaves the connector closed. Release outstanding
   work and wait again if needed. The wait never forces a session to end.

Keep ownership of your relays on error paths too. Dropping a Tokio
task handle leaves its task running. The [sample](../examples/connector-client/README.md#use-the-interface)
runs the relay and its local exchange together. An error or deadline
drops unfinished work before the bounded shutdown wait. If you spawn
separate tasks, finish the ones that must deliver and cancel and join
the rest. Keep the first failure if shutdown also fails.

**Keep the connector open until both directions of a TCP transfer finish.**
In a loopback check using the SDK built from tag `v1.15.0` with protected
intermediary H2, the host called `ProxyConnector::close` after
`connect_tcp` returned and before starting `TcpSession::relay`.
The target sent a reply and closed its write half first.
The application read through EOF and then wrote
its upload to the local stream. The relay returned success, but the
target received none of the upload. Keeping the connector open through target
receipt delivered the upload in the control.

Even after `relay` returns successfully, stopping the runtime immediately
after synchronous `close()` can lose the last upload bytes. A separate
loopback host using the SDK from that tag reproduced this on both direct
and protected H2 when the target finished writing first. Protected H2 in
1.16.0 keeps the outer response alive for bounded shutdown.
A completed `close_and_wait` means the local work has exited. A driver
can exit with an error, and a timeout leaves delivery uncertain.
For protected H2, the local driver can reach its own deadline before
the intermediary ends the outer response. Even a successful local
wait cannot establish that the intermediary finished cleanly.

A reply that arrived before the upload cannot confirm it. If the
application protocol cannot confirm receipt, treat delivery as unknown
and avoid automatic replay.

The [application example](../examples/connector-client/src/main.rs)
tests a one-flow limit, successful reuse after cancellation, UDP refusal
while TCP holds the slot and closure for both carriers. The current
source tests an immediate close with an unconfirmed datagram and uses
a returned TCP session after closing the connector. On a second pool
the target withholds a UDP reply until the application's first wait
expires. The caller cancels and replaces a TCP relay, closes the
connector and receives the delayed UDP reply. It checks another exchange
on the same UDP socket and verifies both TCP admissions and the UDP
carrier against the first pool.

A `GuiClientRuntime` has an additional local lifecycle. Inspect
`connection_snapshot().local` on a present snapshot to distinguish
a bad SOCKS5 or HTTP request from a failed remote open. Statistics
belong to one runtime. Start a fresh view when restarting. Listener
startup cannot establish reachability.

#### Collect the final listener counters

On development source after 1.16.0, call
`client.shutdown_with_snapshot().await?` on a `MaverickClient` to
consume it and get its final `ConnectionSnapshot`. For a
`GuiClientRuntime`, call `runtime.disconnect_with_snapshot().await?`.
It returns `Some(snapshot)` for the run it stopped and `None` if there
was no client. The GUI runtime does not retain an earlier snapshot.
The original `shutdown` and `disconnect` calls still return `()` on
success.

A relay active at the last live observation can end as cancelled during
shutdown. A final UDP send to the local socket can also finish after
that observation. A shutdown error returns no partial snapshot. Keep
the original error and treat unconfirmed results as unknown. Wait for
the receiving application to confirm important data before stopping.

#### Retain a profile across restarts

For a stored profile, stage a new revision under fresh references. Record
the intended reference before each write, including any scheduled slot.
If the second write fails, `StoredClientProfile::store_from_config` can
return an error after the active entry has been stored. Use the host's
write record to identify the active entry even when no metadata returns.
Keep an uncertain result separate until ownership is established. Read the
metadata and both credentials back before selecting it. If a store
refuses access, retain the references and leave the previous selection
alone. If saving metadata fails, re-read the selection before marking
anything unused. A completed selection can outlive a failure to clear
the operation record. Preserve both entries when it references them.
A later, explicit retention decision can remove just those entries
after checking that no preserved revision still references them.
Deselecting, archiving, removing local material and revoking server
access have four different effects. Do not reactivate a revoked key.

The current [standalone recovery example](../examples/connector-client/src/recovery.rs)
fails each write in turn, resumes an interrupted discard and refuses
cleanup when a write takes effect without confirmation. It also checks
that a scheduled reference shared by two retained revisions stays protected
when one of those revisions is removed. The two-slot fixture records the
selection and history, the operation receipt and the test store's live
references separately. Credential values travel only over private pipes.
After the original host exits, the driver starts a new process for each
of seven checkpoints. It reconstructs the test store from the original
test inputs and actual writes and deletions. A swapped ordering of old
and new records must be rejected before any connection.

Denial of access to either selected credential must stop cleanup. After
access returns, the host verifies TCP and UDP replies on loopback. Only
the new revision can authenticate in the committed case. In the other
cases only the original selection can authenticate. This models a store
that survives application exit. It does not test a system keychain, power
loss or filesystem recovery.

The [failure and recovery test](../crates/maverick-sdk/tests/profile_update.rs)
uses a memory store. The [local Mac app](../apps/macos/README.md#private-files-and-diagnostics)
keeps reviewed credentials in memory for **Use Once**. Explicitly saved
profiles use owner-only plaintext files. Keychain storage is disabled.
Keep host errors and recovery lists private.

### Rust source compatibility with the 1.3.0 CLI

The CLI version identifies the packaged programs. The SDK is consumed from
pinned Git source. Use the matching release tag or the full revision in
the archive's `SOURCE.txt` as the Git dependency's `rev`.

An external Rust consumer compiled against both 1.2.8 and 1.3.0 using
`ClientAdvancedConfig::default()`, `ServerAdvancedConfig::default()` and
struct update syntax such as `ClientAdvancedConfig { idle_timeout_secs: 30,
..Default::default() }`. An exhaustive struct literal written for 1.2.8
requires one additional field in **each** of the two types it constructs:

```rust
tls_key_exchange: Default::default(),
```

This selects `prefer_hybrid`. For an explicit requirement use
`maverick_sdk::config::TlsKeyExchange::RequireHybrid`. Compile the consumer
with its own lockfile when updating its Git pin. This release qualifies CLI
and configuration interoperability; the public Rust structs have the source
change described above.

### Configure and own the connector

Depend on `crates/maverick-sdk` from a reviewed checkout/revision. Default
features support H2 with the browser TLS profile. Opt into the SDK's
`experimental-h3` feature for H3, native UDP and automatic TCP/UDP selection. New generated direct YAML explicitly enables
auto/dual and `allow_reliable`; omitted runtime fields remain false/None. The tested browser TLS/H3 platforms are
macOS arm64 and Linux x86_64. An explicit `--no-default-features` SDK build
retains rustls H2; it does not provide H3.

`ProxyConnector::new(config)` must run inside a Tokio runtime. It validates the
configuration and creates a reusable pool, without binding local proxy/DNS/TUN
listeners or contacting the server. Keep one connector per configured endpoint
to reuse idle and active H2 or H3 connections. Never share the connector
across identities, pins or trust policies. For H3, the optional
[`advanced.h3_pool_size`](../CONFIG.md#transport) controls only reusable
connections. The connector's flow cap still applies. YAML, complete builder `auth`/`advanced`
options, custom `ca_cert`, origin protection and stored-profile restoration all
use the existing configuration and trust checks.

```rust
use maverick_sdk::{ProxyConnector, TargetAddr};
use tokio::io::{AsyncRead, AsyncWrite};

async fn forward<S>(proxy: &ProxyConnector, input: S,
                    host: String, port: u16) -> anyhow::Result<()>
where S: AsyncRead + AsyncWrite + Unpin {
    let session = proxy.connect_tcp(TargetAddr::Domain(host), port).await?;
    // TLS, Maverick authentication and remote target admission have succeeded.
    // A SOCKS/HTTP front end can now send its own success response.
    session.relay(input).await
}
```

When the application already owns a bidirectional stream, pass it
straight to `relay`. Creating a second local TCP connection solely
to bridge into the SDK adds a socket handoff in each direction.
If two in-process tasks need separate endpoints, a bounded
`tokio::io::duplex` pair can connect them. Give one endpoint to
`relay` and drive the other at the same time. Shut down the write half
when input ends, read the reply through EOF, and check the relay
result. The buffer is per direction and per session. Choose its size
together with the maximum number of sessions.

The [local SDK comparison](TRANSPORT_COSTS.md#caller-owned-io)
shows how the application's write size affects this choice. Making
the bridge much smaller than the application's ordinary writes can
move work to the server. An application that already receives TCP
from another process still has to handle that socket.

The caller owns I/O and task scheduling. `TcpSession::carrier()` reports the
actual chosen transport without implying remote application health. `TcpSession::relay` preserves both
half-close directions and returns I/O errors and remote resets. Successful
return alone cannot establish application delivery. Drop its future to cancel
the flow; drop an unopened session to release it. Open cancellation, rejection
and drop release the connector's shared `max_concurrent_flows` permit.
`close()` rejects new opens and releases idle H2 and H3 pool ownership.
The caller still owns pending opens and returned sessions. Closing the
connector does not wait for their data to reach the target. Follow the
[shutdown order](#close-an-application-and-retain-its-profiles) before
stopping the application.

Neither close operation waits for the server to release a connection
slot. If you stop Tokio immediately after synchronous `close()`, the H3
driver may have no chance to send its final close. A server can then
show zero active flows while the idle connection still counts against
the global and per-source limits. Reuse a connector for related work.
If you monitor both ends, check active flows and connections separately
instead of assuming a fixed delay after shutdown.

**Upgrade note for 1.4.0.** In 1.3.3 a local idle timeout
could end an H2 or WebSocket relay with `Ok(())`. It now returns a
typed error on all three transports. Test `error.is::<maverick_sdk::TcpIdleTimeout>()`
on a relay error to distinguish idle expiry from an ordinary close. The
client also increments `tcp_idle_timeouts`. This counts local idle timers
only. A peer close or a blocked socket write can end the relay earlier.

For persistent UDP, set `config.advanced.udp_policy` to
`Some(UdpPolicy::NativeRequired)` or `Some(UdpPolicy::AllowReliable)` and call
`open_udp(target, port)`. The official core selects and admits the session before
returning. It owns shared reachability avoidance/retry and uses the same policy
for SOCKS; integrators own user policy/UI, not a separate selection algorithm.

#### Check a single UDP echo

This example expects a single echo from a cooperating target. Adapt
the deadline and reply check to your application protocol.

```rust
use anyhow::{ensure, Context, Result};
use maverick_sdk::{Bytes, ProxyConnector, TargetAddr};
use tokio::time::{timeout, Duration};

async fn echo(proxy: &ProxyConnector, target: TargetAddr, port: u16) -> Result<()> {
    let mut session = proxy.open_udp(target, port).await?;
    let exchange: Result<()> = async {
        let packet = Bytes::from_static(b"example");
        ensure!(session.send(packet.clone())?, "packet was not queued");
        let reply = timeout(Duration::from_secs(2), session.recv())
            .await
            .context("no reply before the application deadline")??;
        ensure!(reply == packet, "unexpected echo");
        Ok(())
    }.await;
    let closed = session.close().await;
    exchange.and(closed)
}
```

The first `?` after `context` handles the elapsed application deadline.
The second propagates a session error. A timeout leaves delivery unknown.
The example attempts closure on either outcome, keeps the original
exchange error and reports a close error after a successful echo.
It never resends the packet.

`send` true means queued, not delivered; false means oversize/queue-full drop.
`recv` receives independent replies, including empty packets. Each session
retains one carrier and target and accepts replies only from that target; errors/target silence never replay data or move
it to another carrier. `max_payload` is at most 65507 for reliable H2 or 1200
for native H3, also subject to actual path/socket limits. SOCKS encapsulation
reduces the local usable payload. H2 may add retransmission delay; it is not
native unreliable delivery. Close/drop releases session resources and the SDK
flow slot. Keep returned sessions caller-owned when closing the connector.
Canceling a pending reliable-UDP `close()` future also releases its background
task and H2 stream; graceful completion and the configured close timeout remain
separate outcomes.

`UdpCapabilityUnsupported` is a typed authenticated capability-absence result.
Only pre-response H3 network unavailability, or authenticated capability absence
before data, may select H2 under auto + `allow_reliable`. Identity, auth, protocol,
target and admission failures are terminal. Fixed H3 never selects H2;
`native_required` never does. Protected intermediaries remain fixed H2.

`open_native_udp` requires an H3-enabled build and either H3 or
automatic transport. Even if reliable fallback is allowed, this call
only attempts native UDP. A fixed H2 profile returns
`OpenFailure::Unsupported` locally. Use `open_udp` with an explicit
policy for general bidirectional traffic. On an eligible H2, H3 or
automatic profile a missing policy for that call is a local
`OpenFailure::Config`. With omitted policy, `exchange_udp` retains the
legacy H2 exchange or H3 native behavior. With a policy it uses the
selected session for one exchange.

WebSocket cannot carry UDP. On this version all three connector
calls return `OpenFailure::Unsupported` for that route. A closed connector
or an occupied last slot can reject an open first. Local refusals do
not attempt a connection or update remote admission counters. A failure
after attempting the remote open still counts. No performance ranking,
background probes or live-session migration are provided.

The low-level legacy `UdpAssociation` rejects explicit UDP policy before opening
a connection. Use the selected session API or the policy-aware exchange helper;
this prevents a manually constructed config from bypassing native-required UDP.

`MaverickClient::start` remains available for software that wants local
SOCKS5/HTTP listeners, and `MaverickServer::start` embeds a server. Those APIs
do not install process signal handlers. `GuiClientRuntime` still distinguishes
local listening from remote connectivity; a listener is not a health probe.

### Handle completion and errors in the embedding application

| Observation | Consumer action |
|---|---|
| `connect_tcp` / `open_udp` returns a session | Authentication and target/session admission succeeded; hand caller-owned traffic to that session. This is not an application-level delivery acknowledgment. |
| Opening returns an error | End that open and report failure. The core already applies the eligible auto-selection rules; do not catch every error and manually try H2 or weaker trust. |
| `UdpCapabilityUnsupported` in the error chain | The authenticated peer lacks the requested capability. Report that distinction if useful; preserve the configured policy. The core owns any permitted pre-data compatibility selection. |
| UDP `send` returns `false` | The packet was oversized or the bounded queue was full. Count/drop it according to application policy; it was not accepted by this queue. `true` still does not prove network delivery. |
| UDP target is silent | Wait according to the application's own timeout. Silence does not establish tunnel failure and must not cause replay or a carrier change for this session. |
| Relay or receive returns an error | End this flow, release its resources and report the outcome. Never replay bytes/packets that might already have been sent. |
| Application is shutting down | Stop taking work. Finish and await transfers you need to keep, cancel unwanted work and release UDP sessions, then [close the connector](#close-an-application-and-retain-its-profiles). |

Keep one owner of each UDP session. A typical event loop uses `tokio::select!`
between `session.recv()` and the application's outbound-packet queue; in the
outbound branch, call `session.send(packet)`. This permits receive progress
without waiting for a reply to each send. Do not hold a mutex across a receive
while another task needs that same mutex to send. Independent send/receive
does not require separate connectors or a new tunnel per packet.

Use `OpenFailure::classify` at the connector open call. Handle local input,
credential recovery and relay failures in their own context. An I/O error
from reading a private file can otherwise appear to be a network failure.
`UdpCapabilityUnsupported` supports downcasting from `anyhow::Error`.
Display strings can change between versions.
Do not infer retry/security decisions by matching those strings. Keep secrets,
private endpoint details and entire configurations out of UI telemetry/logs.

#### Receiving many UDP replies

Before sending a burst, start a reader. Keep application work off the
receive path. If another task processes the messages, give it a bounded
queue and count refusals there separately. On shutdown, stop submitting
new work first. If the application requires a reply, track the expected
responses and a deadline while the session is still open. Closing the
session cannot recover missing packets.

An application using SOCKS5 can receive many targets on one UDP socket.
It owns the final receive queue. Record the effective receive capacity
after any request to change it. A host may cap or account for the
requested bytes differently. Keep reading while sending and count
replies by target and sequence where the application protocol allows.
A successful local socket send and the proxy's queue counters cannot
prove application receipt. Check the application's own drops before
changing a transport limit. If several targets share one socket, count
its drops once per measurement interval. For example, six targets can
report missing replies while all six readings refer to the same 35
drops. An unavailable or conflicting counter leaves the cause open.

In the [Linux receive tests](LOCAL_VALIDATION.md#linux-client-and-server-workers),
a shared 208 KiB receive queue lost replies that arrived with a 1 MiB
queue or separate sockets in the comparison runs. Measure your own
burst rate, processing delays and effective capacity before choosing
a size. Direct SDK sessions use their own bounded channels and have
no final SOCKS5 socket.

### Connection observations

The SDK exposes `connection_snapshot()` on `ProxyConnector`,
`MaverickClient` and `GuiClientRuntime`. The latter two return `None`
when no runtime is held. Read the live snapshot or use the
[final listener counters](#collect-the-final-listener-counters) when
stopping. Keep local listener state separate from these observations. For one
particular flow use the session's `carrier()`. A successful TCP admission
counts even when the peer sends no reply. The first successful write of
target data to the caller's stream increments `tcp_with_reply` once.

Read `tcp_relay_ends` for [how started relays ended](../CONFIG.md#read-status-from-a-child-process).
An admitted session dropped before its relay future is polled has no
relay outcome. Dropping a running future increments `cancelled`.
`failures_after_reply` counts resets or interruptions where that
same relay had already written data locally. A buffered writer can
accept a reply and fail later while flushing. Check the shutdown
result as part of relay completion. For a particular transfer, handle
the result of its own `relay` call. Cumulative counts can span
multiple targets and overlapping requests.

Read `h3_connections`, `h3_streams_reused`, `h3_single_stream_peers`
and `h3_idle_replacements` separately from admissions. Reuse counts
assignments, including requests that fail later.
SOCKS-specific packet counters do not measure caller-owned SDK packets.
Local capacity denials and cancelled futures are outside the completed
remote open counts. The low-level configuration debug helper describes
preference only.

The current `ListenerTcpSnapshot` groups in `local.socks_tcp` and
`local.http_tcp` distinguish parsed requests on those listeners. Direct
`ProxyConnector` sessions leave both groups at zero. Read the
[request numbers](../CONFIG.md#read-status-from-a-child-process)
only across samples from the same listener and client run. Comparing
`newest_replied_request` with the earlier `requests` total excludes
late replies to old requests. This does not identify an application.

For automatic TCP, read `newest_admitted_path` and `newest_failure_path`
with their own listener request numbers. These optional `AutomaticTcpPath`
values describe the setup choice even when detailed tracing is off.
For example, `H3Replacement` records another checkout after a silent
reuse. Multiple callers can share a replacement. A later successful
open has its own number and leaves the earlier failure intact.

In 1.11.0, `activity.udp_first_delivery` records the first successful local
socket send per SOCKS5 UDP association. The most recent `udp_first_reply`
can come from a different association. An SDK-only session receives the
target payload directly and leaves the SOCKS delivery field unset.
A local send cannot establish whether an app read the reply.

Use `OpenFailure::classify(&error)` to classify an open failure without
parsing or sharing error strings. The enum is non-exhaustive.

| Label | Interpretation |
|---|---|
| `config`, `unsupported` | Check local policy and compiled or authenticated peer capabilities. |
| `local_capacity`, `remote_capacity` | Local slots are occupied or the peer reported its flow limit. |
| `closed` | For an SDK connector, new opens have stopped and existing sessions remain caller-owned. For SOCKS5 or HTTP CONNECT, the local app socket reported an error during setup. A normal upload half-close still allows a response. |
| `network`, `tls`, `handshake` | Transport failed, TLS setup or verification failed, or the proxy handshake did not complete. A handshake failure alone does not identify a bad password. |
| `proxy_timeout` | The client ran out of time selecting or acquiring a transport, opening a legacy UDP association without a target, or waiting for H3 datagram readiness. |
| `handshake_timeout` | The transport was available but opening and authenticating the tunnel did not finish in time. This can include waiting for stream capacity. |
| `target_timeout` | The authenticated tunnel was ready. The client did not receive target admission within the time left. |
| `target_connect` | The peer reported that the target connection failed. This can include name resolution and policy decisions. |
| `protocol`, `other` | Invalid response, or no more precise classification available. |

The local HTTP adapter returns 504 for setup timeouts and 503 for reported
capacity failures. Other remote open failures return 502. SOCKS reports a
general proxy failure when no actual destination refusal is known.

### Observations in 1.9.0

Use `ConnectionSnapshot::activity` for the latest event of each kind.
Each optional `ObservationTime` carries a monotonic instant and a sequence
number scoped to the pool. Read `tcp_requested`, `tcp_admitted`,
`tcp_failed`, `tcp_idle_timeout` and `tcp_first_reply` separately.
The first write of target bytes counts once per TCP relay. Inspect
`active_tcp_relays` while forwarding. Dropping a relay releases its
count, including on cancellation. UDP records admission, failed opens
and a first reply per session, including empty replies. A reply can be
from a different flow than the latest open. SDK packets never advance
the SOCKS-specific counters.

Both the connector and the listener now include H3 packet observations.
`h3_finished_traffic` indicates that a finished driver has contributed
incoming packet statistics. When false, zero datagram totals cannot
demonstrate an absence of drops. Drivers still running are absent from
the final QUIC totals. Local handoff drop counters are sampled live.
Closing the connector retires idle entries asynchronously. It does not
wait for live sessions or guarantee all final statistics are available
in the next sample. Reading again does not add a second copy.

For local listeners use `MaverickClient::local_addr`, `http_connect_addr`
and `dns_addr`. While listening, `GuiClientRuntime::diagnostics` uses all
three bound addresses, including OS-assigned ports. Before startup and
after stopping, diagnostics describe configuration. Use
`GuiClientRuntime::last_start_failure` for a typed local error. The
existing broad GUI category still groups bind failures under network.
A local listener result cannot establish remote health. A diagnostics
snapshot with a profile name and local addresses is private.

## Implement the wire protocol independently

Use TLS/HTTP implementations with certificate-chain, hostname, leaf pin and
TLS exporter support. Reuse the implementation and checked vectors as the
source of truth: [authentication](../crates/maverick-core/src/auth.rs),
[frames](../crates/maverick-core/src/frame.rs),
[gRPC envelopes](../crates/maverick-core/src/grpc.rs), and
[conformance vectors](../conformance/vectors). Do not copy test credentials or
nonces into live configurations. Authentication, configuration and framing
versions are separate; runnable YAML remains version 1.

### Carrier and trust

| Carrier | HTTP request/body | Trust and lifecycle |
|---|---|---|
| Direct H2 | TLS ALPN `h2`; POST to configured tunnel path; `content-type: application/grpc`, `te: trailers`; gRPC-enveloped Maverick frames | Verify origin TLS and optional leaf pin before authentication. Multiple requests may share one H2 connection. |
| Protected intermediary H2 | Outer POST `application/octet-stream`; body is an inner TLS 1.3 byte stream, then inner H2 with the preceding gRPC framing | Inner CA/hostname and mandatory independent leaf pin; bind authentication to the inner exporter. See [protection contract](END_TO_END_PROTECTION.md). |
| Direct H3 | Negotiate QUIC TLS ALPN `h3`. POST to the configured tunnel path with `content-type: application/octet-stream` and raw Maverick frames in request DATA. | One target per request. Multiple request streams may share the QUIC connection. No gRPC prefix. Verify origin TLS/pin and use that QUIC TLS exporter. |

HTTP DATA boundaries are not frame boundaries. Buffer partial frames and parse
coalesced frames. H2 peers send successful `grpc-status: 0` trailers after
normal completion. The client accepts legacy Alpha.3 terminal DATA without
trailers. H3 uses HTTP stream completion. Neither HTTP 200 nor a local listener
establishes successful Maverick authentication or target admission.

Never retry failed origin protection as an unprotected session. Current H3
does not support TLS-terminating fronting. For configured auto selection, use the
[selection contract](NATIVE_UDP_AND_SELECTION.md): only pre-response network
unavailability permits H2, never TLS, pin, authentication or protocol failure.
UDP additionally permits authenticated capability absence under
`allow_reliable`, before data. Application TCP and UDP remain distinct; existing
flows never migrate.

### Frame header and connection sequence

All integers are big-endian. A frame is `type:u8 | flags:u8 | flow_id:u64 |
payload_length:u32 | payload`. Length counts payload only. Before negotiation,
use the 65536-byte payload limit; accept the server's supported negotiated range
65536 through 1048576. Reject oversized/incomplete/malformed frames rather than
allocating from unchecked lengths. In H2, each frame is one uncompressed gRPC
message: `0:u8 | message_length:u32 | frame`. HTTP body fragmentation is free;
compression and extra bytes inside a gRPC message are rejected.

1. Client sends `ClientHello` (`0x01`, flow 0, flags 0).
2. Verify `ServerHello` (`0x02`, flow 0), including its MAC, selected auth
   version/features and limits. No target/data is sent before verification.
3. Send `OpenTcp` (`0x03`, flow 1) or native `OpenUdp` (`0x07`, flags 1,
   flow 1), then wait for the matching `WindowUpdate` (`0x0c`) admission.
4. TCP uses `TcpData` (`0x04`) and `TcpFin` (`0x05`). FIN closes only its
   direction; a response can follow upload FIN, and upload can follow remote
   FIN. `CloseFlow` (`0x09`), `Error` (`0x0d`) and resets end the flow. Ignore
   `Padding` (`0x10`) as application data. A reset/error is not graceful EOF.
   A clean HTTP end or WebSocket close cannot replace a missing Maverick
   terminal frame, even after complete data messages or a successful status.
5. Consume response completion/trailers and release the stream/session. The
   minimal interoperable model is one target per HTTP request, with fresh
   authentication per request. Use stream zero alone for peers advertising
   only one bidirectional stream. New peers accept independent client
   request streams 0, 4, 8 and so on. Respect the advertised credit.

`OpenTcp` payload: address type `0x01` + four IPv4 octets, `0x04` + sixteen IPv6
octets, or `0x03` + `length:u16` + UTF-8 domain; then `port:u16`,
`initial_data_length:u32`, and initial data. Current clients send empty initial
data. If a client includes initial data, the server forwards it after target
admission and before subsequent `TcpData` bytes. TCP admission has an empty
WindowUpdate payload.

A reset can also cancel H2 admission while the destination is still being
resolved or connected. A request FIN alone leaves the response path open.
After a complete TCP message, a peer may use `CloseFlow` to stop both
directions. Do not wait for a second terminal after response FIN. An H2
response blocked partway through a message cannot carry a new terminal
in the middle of that message. Treat the resulting abort as an interruption.

Native UDP uses the same address payload with empty initial data. Its admission
is flags 1 with a two-byte maximum payload, positive and at most 1200. QUIC
DATAGRAM and peer H3 Datagram settings must be negotiated. HTTP Datagrams carry
the [request stream ID divided by four](https://www.rfc-editor.org/rfc/rfc9297.html#section-2.1)
as a QUIC variable-length integer followed by the unmodified UDP payload,
with no Maverick frame header or gRPC wrapper. For stream zero,
`0068656c6c6f` carries `hello` and `00` carries an empty datagram.
For stream four, `01` carries an empty datagram. No fragmentation or application retransmission.
The checked [open](../conformance/vectors/native_udp_open_domain.json) and
[admission](../conformance/vectors/native_udp_admission.json) vectors give exact
control bytes. This is a Maverick extension, not standard CONNECT-UDP.

Reliable fixed-target H2 UDP requires authenticated feature bit 62 in the
ClientHello offer and ServerHello selection (auth v1/v2 MACs already cover these
fields). New-policy peers lacking the capability are unsupported; don't send
extension requests to them. Native UDP under the new policy uses the same
capability, while the legacy native API retains the earlier handshake behavior.

H2 `OpenUdp` flags 2 uses the same fixed-target address/port payload with empty
initial data. `WindowUpdate` flags 2 carries a two-byte positive limit <=65507.
`UdpPacket` flags 2 carries raw data for that target; the frame flow ID is 1.
`CloseFlow` flags 0, empty payload, ends the session with successful gRPC
completion. Reject invalid IDs, flags or oversized payloads. See checked
[open](../conformance/vectors/reliable_udp_open_domain.json) and
[admission](../conformance/vectors/reliable_udp_admission.json) vectors.

Legacy H2 UDP uses flags 0 `OpenUdp` with `idle_timeout_ms:u64`, then framed
`UdpPacket` (`0x08`) request/response messages containing destination and data.
Use its existing vectors; do not mix those messages with native datagrams.

### Authentication encodings and MACs

The secret is the **full UTF-8 `mv1_...` string**, not its base64-decoded suffix.
Use secure random 32-byte client/server nonces. Timestamps are signed 64-bit
Unix seconds. Credential identifiers/hints are nonempty and at most 512 bytes.
String/hint lengths below count UTF-8/raw bytes. Session IDs are 1–32 bytes.
Mode byte values are Auto=0, Stable=1, Private=2; Auto alone does not enable
carrier selection. Preserve configured mode and policy; do not infer a stronger
peer privacy guarantee from a successful legacy auth-v1 handshake.

| Payload | Fields in wire order (last field is the 32-byte MAC) |
|---|---|
| ClientHello v1 | `version:u16=1, nonce[32], timestamp:i64, id_length:u16, id, mode:u8, features:u64, mac[32]` |
| ServerHello v1 | `version:u16=1, nonce[32], session_length:u8, session_id, max_frame:u32, max_flows:u32, features:u64, mac[32]` |
| ClientHello v2 | `version:u16=2, epoch:u64, nonce[32], timestamp:i64, hint_length:u16, hint, mode:u8, features:u64, rotation_flags:u32, mac[32]` |
| ServerHello v2 | `version:u16=2, epoch:u64, nonce[32], session_length:u8, session_id, max_frame:u32, max_flows:u32, features:u64, rotation_window_secs:u32, mac[32]` |

For v1 the HMAC-SHA256 key is the full secret string. For v2 derive 32-byte keys
with HKDF-SHA256: IKM is that same string; salt is ASCII `Maverick auth v2 epoch`
followed by the epoch as u64; info is `Maverick auth v2 client mac` for ClientHello
or `Maverick auth v2 server mac` for ServerHello. Current clients use credential
ID UTF-8 bytes as the hint and zero rotation flags. Epoch/rotation acceptance
must match server configuration; never retry auth failure on an older version.

MAC transcripts are concatenations without separators or terminating NULs:

- Client v1: ASCII `Maverick v1 client hello`, version, client nonce, timestamp,
  u16-length-prefixed ID, u16-length-prefixed tunnel path, mode, features, binding.
- Client v2: ASCII `Maverick v2 client hello`, version, epoch, client nonce,
  timestamp, u16-length-prefixed hint, u16-length-prefixed tunnel path, mode,
  features, rotation flags, binding.
- Server v1: ASCII `Maverick v1 server hello`, client nonce, server nonce,
  u8-length-prefixed session ID, selected version, max frame, max flows,
  selected features, binding.
- Server v2: ASCII `Maverick v2 server hello`, client nonce, server nonce,
  u8-length-prefixed session ID, selected version, selected epoch, max frame,
  max flows, selected features, rotation window seconds, binding.

Feature bit 63 denotes TLS channel binding. When it is set, `binding` is ASCII
`maverick tls channel binding v1` followed by 32 exporter bytes, exported from
the authenticated TLS connection with that same label and no context. It is
not an extra Hello wire field. For protected H2 use the inner TLS exporter.
When binding is required, reject its absence; never substitute the outer relay
exporter, zeros or values sent by the peer. Compare MACs in constant time and
retain server replay/timestamp checks. Existing JSON auth vectors exercise the
non-binding transcript; live exporter behavior is covered by local/CI TLS tests.

## Integration acceptance

For an authorized field session, the consuming application supplies the private
route configuration and a controlled remote target to the matching SDK. After
`connect_tcp` returns, read `TcpSession::carrier()` before calling `relay`.
After `open_udp` returns, read `UdpSession::carrier()` and `max_payload()`.
The TCP values for the acceptance routes are `H2` and `H3`. The UDP values
are `H2Reliable` and `H3Native`. If opening fails, record the failure stage
and leave the established carrier empty. Pair each result with data verified
at the target and client in that same session. The [field acceptance plan](../ROADMAP.md#proposed-field-acceptance--discussion-only)
gives the expected results for each route. The included `connector_loopback`
example starts its own server and targets and accepts no remote endpoint.

Check actual request/response bytes, authentication and pin rejection, both TCP
half-close orders, cancellation and flow-slot reuse. For native UDP also check
independent replies, empty/oversized packets and the negotiated cap. For auto,
check no security-error downgrade and no live-flow migration. SDK tests use
only public SDK APIs and loopback targets; they include stored protected
profiles, direct H2/H3/auto and native/legacy UDP. Run:

```sh
cargo test --locked -p maverick-core --test conformance_vectors
cargo test --locked -p maverick-sdk --test connector
cargo test --locked -p maverick-sdk --features experimental-h3 --test connector
```

External proxy software should pin a reviewed source revision and run its own
interop checks before field use. No changes to another client's repository are
required or included in this delivery.
