# Maverick Architecture

Status: compact description of the active product path.

## Data Path

```text
local application
  -> loopback SOCKS5 / HTTP CONNECT / DNS listener
  -> Maverick client
  -> client-facing TLS + HTTP/2 connection
  -> authenticated Maverick frames
  -> Maverick server
  -> policy-checked target connection
```

The direct Maverick origin accepts and uses TLS 1.3 with H2. A
TLS-terminating provider-facing outer H2 leg may negotiate TLS 1.2 or TLS 1.3.
The pool's shutdown-only diagnostics can classify the actual outer-TLS version
and negotiated key-exchange group for each installed physical H2 generation.
This client-facing observation does not describe provider-to-origin TLS,
destination TLS, end-to-end security, post-quantum policy, or a security proof.

The client reuses a bounded H2 connection across local flows. Authentication is
inside the encrypted carrier and can bind to TLS exporter material. The server
checks authentication and replay state before opening a relay target.

## H2 flow control

Direct H2 keeps room for interactive requests when two TCP destinations
stop reading. The server starts at 3.875 MiB per stream and 8 MiB per
connection. After 1 MiB on an admitted upload it can offer 6 MiB per
stream and 12.25 MiB per connection. The server limits extra credit
across connections to 64 MiB. If no slot is available, that connection
keeps its original windows. The direct rustls client accepts the larger
windows for downloads. Browser settings stay fixed.

These limits control bytes in flight. They do not isolate arbitrarily
many slow destinations. See [the delay and stalled-reader tests](TRANSPORT_1_8.md#direct-h2-receive-credit)
for the scope of the improvement and the memory tradeoff.

The [duplex scheduling comparison](TRANSPORT_1_8.md#sharing-the-connection-in-both-directions)
also checks local buffering. On Apple Silicon macOS, the direct H2 server
polls its existing output task before accepting another burst of input.
If a write has to wait, the next read turn uses the 128 KiB pipe
capacity as its budget. Otherwise H2 can take a normal 256 KiB turn. The local
client send queue fits six ordinary messages, matching the server's
six-message limit. These settings leave the browser's advertised receive
windows unchanged.

The [read scheduling experiments](TRANSPORT_COSTS.md#why-the-faster-build-did-not-ship)
explain why even sustained downloads retain the normal turn. A longer
turn improved concurrent downloads but delayed occasional requests on
the same connection. Test both continuous uploads and half-closed
requests with ongoing downloads before changing that budget.

## Default TLS Path

On supported macOS arm64 and Linux x86_64 builds, the default client enables the
BoringSSL-backed browser-like H2 profile. It uses TLS and ECH GREASE, extension
permutation, exporter channel binding, and pinned browser-reference TLS/H2
settings. ECH GREASE provides protocol cover but does not encrypt the
ClientHello without a real ECHConfig. Known differences remain; the profile is
not browser-identical.

The rustls path remains available through an explicit config selection or a
`--no-default-features` build. It is a compatibility/debug path, not the
preferred pilot path.

## CDN-Fronted H2 Pilot Path

The historical provider-fronted Beta path carries the browser-like client TLS/H2 path to
a Cloudflare edge and forwards H2 to the origin. Both configs must explicitly
enable `cdn_fronting`, select `carrier: h2`, and acknowledge the
TLS-terminating provider. The provider can observe tunnel content.

TLS exporter channel binding is disabled on this path because the client-edge
and edge-origin connections have different exporters. Direct H2 keeps exporter
binding. This provider-dependent path works around the absence of native
server-side ECH by placing a reverse proxy in front of the origin. Its project
name is `provider-fronted workaround`; it is not ECH and is not equivalent to
native ECH. It hides the origin address and delegates client-facing TLS to the
provider; the first pilot did not load a real ECHConfig or demonstrate ECH
acceptance. The current plan tracks upstream rustls server-side ECH work without
forking rustls or vendoring an unmerged patch.

The fronted path is loopback-tested and completed one owner-only real-provider,
real-network pilot. General browsing was smooth, but video playback, large-image
loading, and weak-network completion behavior exposed open usability problems.
`STATUS.md` is authoritative for the result and claim boundary.

## Protected H2 Intermediary Path

The new [origin-pinned H2 envelope](END_TO_END_PROTECTION.md) provides a separate
TLS 1.3 connection inside an outer HTTP body for untrusted terminating relays.
It reuses the H2 session loop and existing auth with the inner exporter. This is
distinct from the historical trusted-provider path above: it adds origin CA,
hostname and mandatory pin verification, and never retries as a plain tunnel.
It does not enable terminating-relay H3 or turn inner TLS into native Datagram.

## Explicit H3 TCP and Native UDP Path

An H3-enabled build and `advanced.quiche_h3: true` select direct H3.
Each TCP flow or fixed-target native UDP association owns an independent
request. The [client pool](../CONFIG.md#transport) reuses a QUIC
connection across those requests within a single immutable profile.
Pre-pool peers can keep using only stream zero. Per-stream authentication,
replay checks, admission and egress policy still apply. A reset discards
that stream. A failed connection ends all requests on it. H3 provider
fronting remains unsupported. HTTP Datagrams identify the owning request
separately from reliable control frames. Opt-in dual servers
share admission state; automatic clients select H2 after eligible pre-response
H3 network unavailability. Explicit UDP policy may additionally use authenticated
capability absence before data. See the
[wire/selection contract](NATIVE_UDP_AND_SELECTION.md). Server UDP acceptance
uses bounded packet queues and existing global, per-source and pre-auth limits.
After verified TLS, existing Maverick authentication and egress policy run.
The 1.2.0 packages include both carriers; new direct configurations select
auto/dual and an explicit UDP policy. Omitted old settings retain their meaning.
Persistent H2 UDP uses authenticated fixed-target sessions, bounded queues and
independent directions with a retained target socket/source port.

Stable must cover H2/H3, TCP/UDP and supported protected H2 intermediaries.
Field use remains deferred. Performance-based selection is frozen; active-session
migration is permanently excluded. Client core/SDK owns selection and session
management; integrators supply policy/UI, and the server owns listeners/egress.

## Unauthenticated Requests

H2 requests without valid Maverick authentication receive configured static or
reverse-proxy fallback behavior. They must not receive protocol-specific error
details. This reduces obvious active-probe signals but does not prove perfect
indistinguishability. H3 rejects and closes unauthenticated sessions without
serving the H2 fallback.

## Boundaries

- The core owns config, authentication, frames, replay, padding, and metrics.
- The client owns local listeners, transport connection management, and relay
  sessions.
- The server owns TLS/H2 acceptance, authentication gates, fallback, egress
  policy, and target relay.
- The CLI owns operator commands and the local product smoke.
- The optional `maverick-quiche` crate owns UDP/QUIC acceptance, TLS export,
  multiplexed H3 framing, datagram dispatch and connection cleanup. Client/server session layers
  retain authentication and target policy. Existing loopback tests use the same
  driver as the configured product path.
- Config-v1 Quinn H3 is retired from the product. QRET-2 removes its code,
  feature, dependencies, and loopback oracle from the current source tree;
  immutable Git and archived material preserve provenance. Any future product
  H3 uses the separately implemented quiche carrier, an optional build feature,
  and the new default-off `advanced.quiche_h3` field. The ordinary client/server
  commands reuse v1 endpoints, credentials and certificate settings; Config v2
  remains a separate future policy/migration project.
- ECH, TUN, experimental cryptography, GUI, and governance tracks are outside
  the first user pilot.

## Local Verification

`scripts/user-smoke.sh` is the human-readable product check. It runs the real
server/client path on loopback with OS-assigned ephemeral ports, proves a
correct credential relay, and proves a wrong credential is rejected.

`scripts/local-harness.sh` adds formatting, Clippy, and the Rust test suite.
Neither check changes host network settings or proves real-network usability.
