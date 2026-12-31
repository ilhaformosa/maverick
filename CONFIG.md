# Maverick Configuration

All currently runnable client and server config files use YAML and `version: 1`.

| Material | What the number means | How to use it |
|---|---|---|
| Client or server YAML v1 | Settings a program can run | Check locally, then start in the correct working directory. |
| [Portable link v2](#portable-client-handoff) | A handoff that needs its matching private credential and any public CA files | Import into new private YAML v1. A QR image carries the link. |
| [Stored profile schema 1](#stored-client-profile-json) | SDK metadata with references to separate credential slots | Read with the SDK and resolve the references in the owning application. |
| [Config v2 policy](#config-v2-policy-semantic-contract) | A separate research specification | Keep it outside runnable configurations. |

These numbers are independent of the program release and
[authentication version](#auth-v2-and-rotation). For setup, start with
the [client](docs/CLIENT_SETUP.md) or [operator](docs/OPERATOR.md) guide.

The sections below describe runnable v1 configuration first. Future v2 policy
and detailed compatibility contracts follow the runtime reference. The 1.5.0 packages
include H3. Source builds require the `experimental-h3` feature for
H3. New direct configs enable dual/auto. Existing configs that omit transport
settings retain H2.

On Apple Silicon macOS the 1.5.0 CLI uses one Tokio worker per process
for direct H2, H3 and automatic clients and for servers. Clients configured
with the inner origin TLS layer retain two workers. An explicit positive
`TOKIO_WORKER_THREADS` value takes precedence for that process. Linux
uses up to two workers for a dedicated H3 client or server, depending
on available parallelism. This lets a busy relay and socket processing
make progress at the same time. Automatic clients, dual servers and
fixed H2 on Linux retain Tokio's default. A busy Linux
server can compare explicit worker counts for its user mix. SDK hosts
supply their own runtime. The
[workload comparison](docs/TRANSPORT_1_5.md) covers local traffic.

## Client

Run `maverick key-inventory --kind client -c client.yaml` to check which
certificate pins are configured. `outer_cert_pin` and the existing `cert_pin`
field both report `server.cert_pin`. A protected H2 client also reports
`origin_cert_pin: configured` for `advanced.end_to_end.cert_pin`. A direct
client reports `origin_cert_pin: not applicable`. The inventory reads YAML
offline. Use `check-config --origin-cert` to verify a staged origin chain.

```yaml
version: 1
mode: auto

local:
  socks5:
    listen: "127.0.0.1:1080"
  dns: null
  http_connect:
    enabled: false
    listen: "127.0.0.1:18080"

server:
  address: "example.com:443"
  server_name: "example.com"
  tunnel_path: "/assets/upload"
  credential_id: "u_example"
  secret: "mv1_base64url_high_entropy_secret"
  ca_cert: null
  cert_pin: null

auth:
  channel_binding:
    enabled: true
    require: false
  v2:
    enabled: false
  rotation:
    active_epoch: null
    next_credential_id: null
    auto_switch: false
    next: null

log:
  level: "info"
  redact: true

advanced:
  connect_timeout_ms: 10000
  idle_timeout_secs: 300
  max_concurrent_flows: 256
  padding: "auto"
  experimental_h3: false
  experimental_cloudflare_ws: false
  udp_idle_timeout_ms: 30000
  shaping:
    enabled: false
    max_padding_bytes_per_frame: 256
    max_overhead_ratio: 0.25
    max_delay_ms: 20
    max_batch_bytes: 65536
    cover_traffic: false
    cover_traffic_operator_approved: false
    cover_traffic_window_ms: 1000
  stealth:
    tls_fingerprint: "browser_mimic"
    active_probe_resistance: true
    cdn_fronting:
      enabled: false
      provider: "cloudflare"
      carrier: "h2"
      trusted_tls_terminating_provider: false
  allow_non_loopback_listeners: false
  experimental_ech: false
  experimental_tun: false
  ech_fallback_policy: "fail_closed"
```

Client local listeners must stay on loopback addresses by default. Setting a
SOCKS5, DNS, or HTTP CONNECT listener to `0.0.0.0` or a LAN address is rejected
unless `advanced.allow_non_loopback_listeners: true` is set explicitly.

`local.dns` is an optional UDP DNS relay. Firefox using a SOCKS5 proxy with
**Proxy DNS when using SOCKS v5** enabled sends hostname lookups through SOCKS
and does not need this separate UDP listener. Generated and example configs
therefore use `local.dns: null`.

Software that specifically needs a local UDP DNS port can opt in with an unused
loopback port:

```yaml
local:
  dns:
    enabled: true
    listen: "127.0.0.1:15353"
```

`log.redact` is a safety gate in this prototype. It must remain `true`;
`log.redact: false` is rejected instead of acting like a supported unsafe mode.

## Server

```yaml
version: 1
listen: "0.0.0.0:443"

tls:
  cert_path: "./certs/fullchain.pem"
  key_path: "./certs/privkey.pem"

maverick:
  tunnel_path: "/assets/upload"
  mode_default: "auto"
  replay_window_secs: 120
  replay_cache_entries_per_credential: 16384
  replay_cache_max_credentials_per_shard: 1024
  max_concurrent_flows_per_user: 128

users:
  - id: "u_example"
    name: "alice"
    secret: "mv1_base64url_high_entropy_secret"
    enabled: true
    rate_limit:
      bytes_per_second: 1048576
    max_concurrent_flows: 128
    rotation: null

fallback:
  type: "static"
  static_dir: "./public"
  index: "index.html"

# Alternative:
# fallback:
#   type: "reverse_proxy"
#   upstream: "http://127.0.0.1:8080"

log:
  level: "info"
  redact: true

auth:
  channel_binding:
    enabled: true
    require: false
  v2:
    enabled: false

advanced:
  idle_timeout_secs: 300
  tcp_connect_timeout_ms: 10000
  handshake_timeout_ms: 10000
  max_concurrent_connections: 2048
  max_concurrent_connections_per_source: 256
  pre_auth_max_concurrent: 512
  fallback_max_concurrent: 512
  h2_max_concurrent_streams: 256
  h2_max_concurrent_reset_streams: 50
  h2_max_pending_accept_reset_streams: 20
  h2_max_local_error_reset_streams: 1024
  auth_failure_window_secs: 60
  max_auth_failures_per_window: 24
  auth_failure_cache_max_entries: 4096
  max_frame_size: 65536
  experimental_h3: false
  experimental_cloudflare_ws: false
  udp_idle_timeout_ms: 30000
  shaping:
    enabled: false
    max_padding_bytes_per_frame: 256
    max_overhead_ratio: 0.25
    max_delay_ms: 20
    max_batch_bytes: 65536
    cover_traffic: false
    cover_traffic_operator_approved: false
    cover_traffic_window_ms: 1000
  experimental_ech: false
```

Server `log.redact` follows the same rule as the client: it must remain `true`.
The prototype does not support a non-redacted operational logging mode.

Server `advanced.handshake_timeout_ms` also bounds collection of an ordinary
H2 fallback request body. The default is 10 seconds for the complete body,
not a deadline renewed by each arriving byte. Expiry releases the request's
pre-authentication capacity; the existing 1 MiB fallback body limit also applies.

Server `advanced.max_frame_size` accepts **65536 through 1048576 bytes**,
inclusive; the default is **65536**. This is the maximum payload size of one
Maverick frame, not a limit on the total TCP transfer. The range matches the
existing H2, WebSocket and H3 clients. Values outside it fail configuration
checking and startup before TLS files are loaded or listeners are opened.

## Modes

- `auto` is the default v1 mode. The separate `advanced.auto_h3` setting
  allows automatic transport selection. A full build enables it in the
  client generated by `gen-config` without options. Older files that omit
  carrier settings keep H2.
- `stable` selects a runtime policy with shaping disabled. It says nothing
  about the software release channel or operational readiness.
- `private` enforces stricter configuration rules. It does not enable
  system-wide routing, redirect DNS, enable encrypted ClientHello or
  switch shaping on by itself. The peer can use a different mode.

Use [the visibility table](README.md#who-can-see-what) to check the trust
boundary. In 1.4.0, [the local report](#local-connection-report)
shows actual admissions and replies separately from configured choices.

On a separately prepared Linux server, the server-sent half of all three
modes' normal H2/TCP carrier uses the host's configured `fq` or `fq_codel` plus
stock BBR (commonly called BBRv1). Both qdiscs are equally supported, and an
existing approved selection is preserved. This is an operating-system policy,
not a YAML mode setting. The retired `advanced.experimental_h3=true` still
fails before opening sockets. The new quiche carrier uses userspace QUIC
congestion control without changing host settings. H2/TCP and server-to-target
TCP connections retain the host TCP policy.

Maverick does not expose transport internals as ordinary user choices. Supported
default builds and generated client configs use
`advanced.stealth.tls_fingerprint: browser_mimic`. The BoringSSL-backed path is
browser-like, not browser-identical. The currently evidence-backed targets are
macOS arm64 and Linux x86_64; other targets use or require the explicit
`rustls_default` compatibility path until matching build and fingerprint
evidence exists. `private` mode rejects `rustls_default`.

## Transport

Omitted carrier fields in config v1 retain H2/TLS. New direct configuration
generation explicitly selects auto/dual; fixed quiche H3 is described below. The
`experimental_h3` field remains present and defaults to `false`, but setting it
to `true` is retired:

```yaml
advanced:
  experimental_h3: true
```

The fixed retirement error is returned before DNS, bind, certificate or secret
file reads, local reads or writes, fallback, or cooldown work. No H3 attempt,
H3-to-H2 fallback, or H3 cooldown is created. Direct public
`h3_transport::connect` was also retired rather than retained as a public
escape hatch. QRET-2 removes Quinn/hyperium-H3 code, dependencies, the `h3`
feature, and the local loopback oracle from the current source tree.
The separately implemented quiche TCP carrier uses a new explicit opt-in:

```yaml
advanced:
  quiche_h3: true
```

This field defaults to false on both client and server. It requires a binary
built with `--features experimental-h3`; the ordinary `client -c client.yaml`
and `server -c server.yaml` commands then use the existing endpoint, certificate,
credential, and timeout fields. The server uses its configured `listen` address
for UDP instead of the H2 TCP listener. The explicit `quiche_h3` selector
never falls back.

**H3 connection reuse.** Each TCP flow and each fixed-target native UDP
session has its own authenticated HTTP request. A 1.4.0 client can share
the underlying QUIC connection across these targets. Credentials, trust
roots, server identity and transport options belong to one immutable
client configuration. Create a new client when changing them. The normal
default requires no YAML change.

| Client `advanced.h3_pool_size` | Effect with `quiche_h3` or `auto_h3` |
|---|---|
| omitted or `1` | Reuse one connection for concurrent and subsequent requests |
| `0` | Open a separate connection per request |
| `2` or `4` | Grow up to this many reusable connections when busy, then prefer the least busy one with room for a stream |

When all connections in a pool of two or four are full, the next request
waits for space on any of them within its original deadline. The client
checks the pool again before requesting a single stream. This does not
move an existing request or resend application data.

The setting is client-only. Other values or H2-only configurations
with the field are rejected. The user flow permits are enforced separately. Servers accept up to 128 simultaneous requests per QUIC
connection, subject to existing admission limits. An idle client connection
retires after one tenth of the negotiated idle interval, at most ten
seconds. Older peers advertising only one stream keep one connection per
request. Save the original YAML before upgrading. Older binaries reject
the new field and portable starters omit custom settings.

Before stopping the proxy, wait for the receiving application to confirm
any important upload. A reply sent before it finished reading is insufficient.
Stopping cancels unfinished relays. On normal shutdown, H3 connections
can still have queued uploads and acknowledgements to send. The local wait
for tracked drivers and SOCKS UDP targets shares one two-second deadline
after the listeners stop. Allow the client to exit before restarting.

After a forced exit, check both active flows and active connections on
the server. A request still in progress can occupy the user's last flow
slot until idle expiry. A full listener can also affect other accounts
and discard a new H3 connection before the shared rejection counters see
it. In automatic mode, check the actual transport on a fresh request.
A working H2 connection can occupy the last slot while H3 is unavailable.

A stream reset or a refused target releases that request. Connection loss
can affect every stream sharing it. If a reused connection is silent
through the initial handshake budget, the client can replace it once
within the original deadline, still on H3, before sending a target or
application data. A peer response, failed authentication or existing
target request rules out this recovery. There is no data replay.

For a server name with multiple resolved addresses, H3 tries them in resolver
order after a network failure before any peer response. TLS/protocol errors
stop address iteration. Resolution and all
attempts share the existing `advanced.connect_timeout_ms` budget. A silent
first address can still consume that budget; there is no parallel address race.
Every attempt uses the configured TLS server name and trust roots. Any configured
certificate pin must match before Maverick authentication begins.

This bounded v1 extension replaces the former requirement to implement all of
Product Config v2 before H3 TCP integration. It does not revive
`advanced.experimental_h3`, change authentication/frame versions, or make the
v2 policy parser a runnable configuration. Existing v1 files that omit the
carrier still use H2. New direct generation writes client auto/server dual and
`allow_reliable`, requiring an H3-capable build; `gen-config --h2` creates a
fixed-H2 pair and also works with H2-only builds. `gen-config --quiche-h3` creates a matching
explicit-H3 pair when the CLI was built with `experimental-h3`; an unsupported
build rejects the option before writing either file. `maverick version` includes
`quiche-h3` in its feature list only for a capable build. This reports compiled
capability. Use `check-config --explain` to inspect a profile's selection
policy. The entries in `maverick experimental list` come from a static
registry. They include reserved names and disabled research tracks.
They cannot establish what this binary supports or which transport a
connection used. Old binaries reject an explicitly configured new field
instead of silently using another carrier.

H3 supports SOCKS TCP, HTTP CONNECT and native SOCKS UDP. Fronting/WebSocket
combinations, the local DNS listener, TUN, and `rustls_default` are rejected.
Export to the existing Profile
URI format is rejected for H3 configurations because that format cannot retain
this transport choice. Certificate CA/hostname/pin checks and exporter-bound
authentication remain required when configured.

The client and server `tunnel_path` values must match. An H3 request with a
different path or method is rejected before Maverick authentication or target
access. The server resets that request without a fallback response.
Other requests on the connection may continue.

If the H3 transport ends while the server is opening a target connection, the
server stops waiting and releases the session's connection and user-flow slots.
Closing only the request's TCP upload direction still permits a response.
If the client cancels an H3 response while the server is waiting for
target data or download bandwidth, the server releases the target
connection and flow slot. A bandwidth reservation already made still
counts against the same user's limit.
A target can finish sending its reply and keep reading the upload.
If an unfinished request is reset while waiting for upload bandwidth or
a blocked target write, the server can release the flow. A queued upload
end still allows the final bytes to reach the target. Update both peers
for this behavior. With older peers, a stalled upload can still occupy
a slot after local cancellation, even if the connection count is zero.

After the response ends, transport closure also ends a client relay waiting
for local upload. A normal request FIN still allows the response to finish.

Explicit `ServerHandle::shutdown()` cancels unfinished connection setup and
notifies active H3 peers through the existing QUIC close path before joining
their drivers. Active TCP transfers end during shutdown. Close delivery is
best effort; forced process exit or lost datagrams still relies on peer failure
or idle detection.

H3 qualification uses loopback. Browser equivalence and
real-network performance remain unverified.

### Native UDP and automatic new connections

Native UDP uses QUIC DATAGRAM with HTTP request association. Each destination
has an authenticated fixed-target session with independent send/receive. It
supports multiple replies per request and empty datagrams. The maximum payload
is 1200 bytes, further limited by the negotiated peer/path capacity. Oversized
packets and full queues can cause drops. The first local packet and
first target reply can wait for path discovery within a bounded interval.
No fragmentation or retransmission is added.
SOCKS has at most 64 target sessions per control connection, additionally limited
by `max_concurrent_flows` (the control permit covers its first target). Server
user limits and egress checks apply to every target. `udp_idle_timeout_ms`
expires an inactive target. While it closes, new packets can wait in the
existing bounded queue for fresh admission. A failed close discards
pending packets and counts them under `session_closed`. Closing the control
connection cancels all targets. Omitted UDP policy keeps legacy H2
request/response semantics. An explicit
policy enables the persistent H2 sessions described below.

For dual listeners and automatic new TCP/UDP selection, use a binary
built with H3 support and bare `gen-config` (`--auto-h3` remains an explicit alias), or set:

```yaml
# client advanced settings
advanced:
  auto_h3: true
  udp_policy: allow_reliable
```

```yaml
# server advanced settings
advanced:
  dual_h2_h3: true
```

When absent, both flags retain false for compatibility and conflict with `quiche_h3: true`. Dual mode binds
TCP/H2 and UDP/H3 on the same `listen` port. With port zero the operating
system selects a TCP port. If the UDP port is already occupied, the
server releases TCP and selects again, up to four pairs in total.
An explicit port is never changed. Other errors stop startup immediately.
Authentication, replay, connection/user limits and metrics are shared.
Startup failure and shutdown release both listeners. Dual mode and auto
mode reject fronting, WebSocket and `end_to_end`.
Use protected H2 configurations separately for TLS-terminating intermediaries.

For each new TCP flow, the client prefers H3 within at most one second or half
`connect_timeout_ms`, whichever is smaller (minimum 1 ms). Only an explicit
network failure/timeout **before any peer response** permits H2. Partial TLS
handshake timeouts, certificate/hostname/pin errors, protocol rejection and
Maverick authentication failures do not. The overall automatic open has the
existing `connect_timeout_ms` deadline. A 30-second negative reachability cache
skips repeated H3 setup probes for eligible TCP/UDP opens; a new open after
expiry tries again. Native-required UDP never chooses H2. This does not
convert application TCP into UDP or move an established session. `mode: auto`
alone does not enable carrier selection.

`advanced.udp_policy` is optional and accepts:

| Value | Behavior |
|---|---|
| omitted | Preserve legacy H2 exchanges or existing H3 native behavior according to the configured carrier |
| `native_required` | Native H3 only; incompatible with fixed/protected H2 |
| `allow_reliable` | Fixed H2 uses persistent reliable UDP; fixed H3 stays native; auto may choose H2 after eligible setup failures |

For auto UDP with `allow_reliable`, authenticated absence of session capability
also permits H2 before sending application data. Malformed protocol, target
rejection, identity/auth failures or partial-handshake timeouts never permit it.
No reply from a UDP target is not a network-unavailable signal. Sessions do not
change carrier and accepted packets are never automatically replayed.

Reliable H2 holds a connected target socket/source port, independently sends and
receives, and supports continuous upload and multiple replies. The advertised
maximum payload is 65507 bytes; the native maximum remains 1200. Neither adds
fragmentation. Local SOCKS headers consume some of the underlying UDP packet
capacity. Bounded queues may drop full/oversized packets; `send` reports whether
a packet was queued, not delivered. The SDK exposes `carrier()` and
`max_payload()` on each selected session. Server idle expiry is cleanup, not a
fallback trigger. Per-user/client flow limits and SOCKS child limits still apply.

Protected relay generation selects H2 plus `allow_reliable`. It cannot enable
native-required or direct/H3 fallback. Old peers lacking the authenticated new
session capability return unsupported; no fallback to the old request/response
wire mode occurs under an explicit policy.
An explicit UDP policy also rejects TLS-terminating fronting without
`advanced.end_to_end`; omitted policy retains the acknowledged legacy route.

Rust callers can use `maverick_client::h3::NativeUdpAssociation` for fixed-target
`send`/`recv`, `max_payload` and `close`; `send` returning true means queued,
not delivered. The one-packet `udp::relay_udp_packet` helper also chooses native
UDP when H3/auto is configured and no new policy is set. With an explicit
policy, one-packet helpers use the selected session; `ProxyConnector::open_udp`
provides persistent sessions. The older `UdpAssociation` API remains H2-only.
Public `FrameChannel`/`TransportChannel` now include datagram channels; callers
should construct them through `h3_channel::channel()`. Existing TCP wire framing
is unchanged. See [the wire contract](docs/NATIVE_UDP_AND_SELECTION.md).

The owner-pilot fronting path is browser-like TLS/H2 to a Cloudflare edge, with
H2 forwarded to the origin. It is off by default, rejected in `stable` mode,
and does not enable native Maverick server-side ECH. Enable it on both client
and server only after accepting that the provider terminates TLS and can observe
Maverick authentication and tunnel payload:

```yaml
advanced:
  stealth:
    cdn_fronting:
      enabled: true
      provider: cloudflare
      carrier: h2
      trusted_tls_terminating_provider: true
```

The older `carrier: web_socket` path remains available with
`tls_fingerprint: rustls_default`; `experimental_cloudflare_ws: true` is its
legacy selector. WebSocket does not support the browser-like TLS profile.
Explicit quiche H3 reuses the TLS settings without claiming browser equivalence.
Omitted transport fields retain H2/TLS; new direct generation explicitly enables dual/auto. Loopback
coverage alone does not prove that a real provider configuration accepts
sustained bidirectional H2. The first owner pilot exercised the path through a
real provider and network; `STATUS.md` records the bounded success and open
usability failures.

The H2 carrier uses gRPC message envelopes for Maverick frames. A complete
response ends with a `grpc-status: 0` trailer; a reset, incomplete message, or
transport failure must not be presented as a successful gRPC response. The
client drains and validates that trailer while remaining compatible with
Alpha.3 servers that ended terminal DATA without trailers. A TCP response
ending after data alone is incomplete even if the HTTP body ends cleanly
and the gRPC status indicates success. An early WebSocket close likewise
interrupts the TCP relay. A normal response FIN still permits uploads.

## Origin-pinned end-to-end H2

Generate a new protected intermediary pair with:

```sh
maverick gen-config --relay --origin-name origin.example.invalid --origin-cert origin.pem
```

Supply an owner-verified public origin leaf certificate to derive its mandatory
pin; add `--origin-ca ca.pem` for private roots. Generation fails without the
origin identity and never fetches trust through the intermediary. Install the
matching origin certificate/key in the server's existing TLS fields, then set
the outer endpoint normally. Bare generation means direct dual/auto; use `--h2`
for a fixed-H2 direct pair. The relay
option cannot be combined with H3/automatic generation.

An H2 intermediary can terminate outer TLS while forwarding a separate inner
TLS 1.3 connection to the Maverick origin. Set this on the client:

```yaml
advanced:
  end_to_end:
    server_name: origin.example.invalid
    ca_cert: origin-ca.pem # optional when the origin uses a public CA
    cert_pin: sha256/<owner-verified-base64url-sha256>
```

Set `advanced.end_to_end: true` on the server. Its existing `tls.cert_path`
and `tls.key_path` identify the inner origin as well as the outer listener.
Keep that private key solely at the origin. Obtain the inner pin independently
of the intermediary with the existing `pin-cert --cert` command. CA, hostname
and pin validation all apply. Replacing the origin certificate requires an
explicit pin update; no automatic trust or pin update is provided.

The client's existing `server.address`, `server_name`, `ca_cert` and `cert_pin`
continue to describe **outer** TLS. `advanced.end_to_end` never inherits those
roots or pins. Existing credentials and tunnel path stay unchanged and travel
only after inner verification. Both endpoints require enabled channel binding;
authentication uses the inner TLS exporter. A protected listener rejects a
plain tunnel and a protected client never retries without inner TLS.
Public transport APIs enforce this boundary even for directly constructed Rust
configs: WebSocket/H3 entry points reject the H2-only protection setting and
H2 validates protected configuration before dialing.

The outer POST uses `application/octet-stream`; the intermediary must support
simultaneous streaming in both directions. HTTP-body boundaries are irrelevant
to the inner TLS byte stream. This path is H2-only: combining it with H3 or
WebSocket is rejected. H3 remains direct. Protected intermediary configurations
stay on H2. Profile URI v1 and Config v2 policy projection reject protection
they cannot preserve. Use private YAML or the 1.4.0
[portable handoff](#portable-client-handoff) for supported starters.
Rust callers constructing advanced-settings struct literals must supply the
new field or use `..Default::default()`; omitted YAML fields remain compatible.

With this option omitted, historical trusted-provider configurations retain
their old behavior and still expose the Maverick layer to that provider. They
do not meet the end-to-end requirement and are not fallback routes. A protected
connection hides authentication, proxy destinations and payloads from the
intermediary, but not the origin TLS name, outer metadata, timing or byte counts.
Local tests do not establish compatibility with any real CDN or network.
See [the protocol and acceptance contract](docs/END_TO_END_PROTECTION.md).

## Fallback

Maverick supports static fallback and bounded HTTP reverse-proxy fallback.
Reverse-proxy fallback currently supports `http://` upstreams through Hyper's
HTTP/1 client. Ordinary fallback requests preserve the method, path/query, safe
request headers, and body. Rejected tunnel-like requests preserve the exact
authentication-stage body bytes already read by the server without waiting for
the client to close its stream. Fixed and `Connection`-nominated hop-by-hop
headers are stripped, chunked responses are decoded, upstream response bodies
are capped at 1 MiB, and upstream failures become a generic `502 Bad Gateway`.

Fallback bodies remain bounded and buffered rather than streamed end to end.
Upstream HTTPS and request/response trailer forwarding are not supported yet.
These are explicit active-probe residuals, not origin-equivalence claims.

## DNS

DNS relay is implemented over authenticated tunnel frames. Client DNS listens
on UDP locally when enabled; server DNS sends UDP queries to the configured
upstream.

The ordinary target lookup and this listener are different paths. A domain
passed to SOCKS or HTTP CONNECT is resolved by the proxy server using its
system resolver. Applications that already resolved a name can pass an IP
address. Maverick cannot observe or protect those earlier lookups. The
optional local DNS listener forwards only queries explicitly sent to it.
It requires H2 and a configured server DNS upstream. `check-pair` rejects a
requested listener without that counterpart. No CLI command redirects the
system resolver as part of ordinary client startup. A query to this listener
shares one client `advanced.connect_timeout_ms` budget across tunnel setup,
the DNS reply, response completion and local delivery. The server's upstream
DNS timeout remains separate.

Use `check-config --kind client -c client.yaml --privacy` for an offline
description. A local mode label does not certify a matching server policy.
Client shaping requires its own enabled switch and a mode other than
`stable`. The current runtime cannot enable encrypted ClientHello.

## UDP

With an omitted UDP policy on H2, relay uses SOCKS5 UDP ASSOCIATE and authenticated
`OpenUdp` / `UdpPacket` request/response flows. One UDP ASSOCIATE control connection owns one
lazy Maverick UDP association and reuses it for later datagrams. Closing the
control connection cancels pending setup. Opening shares a single
`advanced.connect_timeout_ms` budget with authentication. A fixed-target
session that waits too long for target admission reports `target_timeout`.
Each legacy packet exchange uses a separate `udp_idle_timeout_ms` budget.
If an exchange fails or is cancelled in progress, its stream cannot be
reused. A later packet can open a fresh stream without replaying the old one.
The 1.16.0 client also watches for server closure
between legacy exchanges. Once observed, the next packet opens a new
stream. A packet submitted before closure is observed can still be lost.

```yaml
advanced:
  udp_idle_timeout_ms: 30000
```

With an explicit UDP policy, SOCKS uses persistent per-target sessions as
described under [automatic selection](#native-udp-and-automatic-new-connections).
With omitted policy, direct H3 and auto use native H3 datagrams.
UDP remains experimental and does not claim high performance for games,
realtime voice, or loss-sensitive workloads.

### Observe SOCKS UDP sessions

In 1.2.1, enable session diagnostics when starting
the client, then send UDP traffic from the application through its SOCKS5
listener.

```sh
maverick client --diagnose-udp -c client.yaml
```

For example, an automatic client permitted to use reliable UDP may print these
events for one session (logger prefixes omitted).

```text
SOCKS UDP session=1 stage=opening allowed=h3_native,h2_reliable carrier=unknown target_reply=not_observed
SOCKS UDP session=1 stage=admitted allowed=h3_native,h2_reliable carrier=h2_reliable target_reply=not_observed
SOCKS UDP session=1 stage=first_reply allowed=h3_native,h2_reliable carrier=h2_reliable target_reply=observed
```

A SOCKS UDP ASSOCIATE request sets up the local socket. The first accepted
application datagram that needs a remote session triggers `opening`.

- `allowed` describes the effective choices in the local configuration. A fixed
  H3 configuration allows only `h3_native`, even with `allow_reliable`.
- `carrier` becomes known when the remote peer admits the session. A failed open
  ends with `open_failed` and `unknown`. Cancellation can end a pending open.
- `first_reply` means the proxy client received a target datagram, including an
  empty one. Application consumption requires observation in the application.
  The final `ended` event keeps the last observed state. If the target stays
  silent, the result remains `not_observed`. The reason is unknown.

Session numbers are local to one process and restart with it. Persistent
sessions have one number per target open. Legacy H2 (`h2_legacy`) reuses one
association across targets, so its first reply can come from any target on
that association. Use an isolated association for a single-target observation.
The diagnostic lines contain fixed labels and a session number. They omit
addresses, ports, credentials and payloads. The CLI enables them only with
`--diagnose-udp`. Use `check-config --explain` to inspect the policy offline.
For a bug report, copy only the `SOCKS UDP session=` lines for the relevant
session number.

## Local connection report

Version 1.4.0 supports these optional client diagnostics.

```sh
maverick client -c client.yaml --diagnose-tcp --diagnose-udp --report summary.json
```

Use applications that explicitly target this local listener. Stop with
Control-C, or SIGTERM on Unix. On clean shutdown, `--report` writes a new
owner-only JSON file on Unix. Startup rejects a missing directory or an
occupied destination. Use a writable directory. Actual write permissions
and disk space still matter at shutdown. No file is written by default.
Forced termination can leave
no report. This feature has no upload, traffic probes or background checks.

The report contains fixed categories, software version, OS family, counters
and durations. It omits addresses, domains, paths, pins, user names, secrets
and payloads. Review usage counts and timings before sharing. Keep ordinary
console logs, profiles and credentials private.

| Field | How to read it |
|---|---|
| `configured` | Local choices and limits. Application DNS remains unverified. |
| `h3_pool` | Counts new QUIC connections, requests assigned to existing connections, single-stream peers and silent connection replacements. Reuse is counted before authentication and does not prove admission. |
| `h3_datagrams` | In builds with H3, the client pool reports `datagrams_sent`, `datagrams_received`, `datagrams_lost`, `datagrams_evicted` and `datagrams_unread` for finished QUIC drivers. `inbound_datagram_drops` and `outbound_datagram_drops` count local handoff and submission failures. Compare these with the SOCKS counts. |
| `local.socks_invalid`, `local.http_invalid` | The handshake was incomplete or invalid. A local connection may close without sending any request. These counts cannot identify which TCP request succeeded or failed. |
| `local.socks_tcp`, `local.http_tcp` | Per-listener [TCP request and reply counts](#read-status-from-a-child-process) when supported. A local handshake alone does not count as a valid CONNECT request. |
| `tcp.*_admitted` | The tunnel authenticated and the remote target accepted a connection. |
| `tcp.flows_with_reply` | At least one target byte was written to the local stream. Local proxy replies alone do not count. Upload-only connections may have no reply. |
| `tcp.relay_ends` | How [started transfers ended](#read-status-from-a-child-process), including failures that followed a reply on the same transfer. |
| `tcp.idle_timeouts` | The local relay saw no progress in either direction during its idle interval. Open failures, remote closes and blocked writes are separate. |
| `last_admitted_carrier`, `last_session_carrier` | Most recent successful TCP or persistent UDP admission. Concurrent flows can use different carriers. |
| `open_failures`, `last_failure` | Failed remote opens and the latest fixed failure label. Later successes preserve the last failure. |
| `udp.received`, `queued` | Local SOCKS datagrams received and accepted into the selected persistent session's queue. Legacy exchanges have no such queue. |
| `oversize`, `queue_full`, `session_limit`, `session_closed` | Locally observed upload drops. A failed target session can discard pending input and increment `session_closed`. Losses after carrier enqueue and cancellations on control shutdown may be uncounted. |
| `ingress_bytes_full`, `ingress_slots_full` | Local messages rejected first by the payload budget or, after reserving bytes, by the message limit. Their sum is `ingress_queue_full`. A missing split on an older client is unknown. |
| `ingress_queue_full`, `session_queue_full` | The two parts of `queue_full`. The first counts packets rejected by the local per-target queue. The second counts packets rejected by the admitted carrier's send queue. |
| `target_replies`, `delivered_to_socket`, `reply_oversize` | Replies observed at the tunnel, accepted by the local UDP socket, or too large after adding SOCKS headers. A successful local send does not prove application receipt. |
| `last_first_reply_ms` | From session opening through the first target reply, including setup. Missing observations are null. |
| `automatic_selection` | H3 pre-response unavailability, skipped attempts during cooldown, and authenticated native-UDP capability absence permitting reliable H2. |

Persistent SOCKS UDP uses a separate queue for each target. Its two limits
apply while opening the session and while forwarding. The first limit
reached stops new packets from entering that queue.

| Allowed transport at setup | Datagrams | Payload bytes |
|---|---:|---:|
| Reliable H2 only | 64 | 2,096,224 |
| Native H3 only | 256 | 153,600 |
| Native H3 with reliable H2 allowed | 256 | 2,096,224 |

These are ceilings on pending payloads, excluding queue bookkeeping.
Both H3-capable paths have room for 64 more small datagrams per
target than 1.12.0. Native-only targets can hold up to 128 full
1,200-byte payloads. The extra payload space is bounded at 22 KiB per
target. The reliable byte budget still accommodates 32 maximum-size
reliable datagrams. A sustained sender can exhaust either limit before
the target opens. Session admission and path capacity still
determine whether an individual datagram can be sent.

At 48 queued packets the receiver gives the target worker a turn.
Each relay waits for room in its own transport. When 32 or more packets
remain after taking a native packet, the worker gives the transport a
turn before sending. Other targets keep their own queues. The SDK's
nonblocking send and the legacy H2 exchange are unchanged. A zero local
drop count does not guarantee delivery.

Starting with 1.6.1, both endpoints can hand off up to 192 inbound
native datagrams per admitted request, up from 64 in 1.6.0. This covers
the server's upload to the target and the client's delivery of replies.
A full queue at 1,200 bytes per item holds up to 225 KiB of payload per
endpoint, excluding bookkeeping. For example, 128 simultaneously full
request queues on one server could hold 28.125 MiB of payload.

Compare the server's `h3_inbound_datagram_drops` and `h3_to_target`
with the client's `h3_datagrams.inbound_datagram_drops` and actual
application receipts. The sending side and the QUIC queues keep their
previous bounds. This adds no retries and does not change path limits.

For TCP, `--diagnose-tcp` emits the selected carrier and setup duration at
admission, a failure label at open failure, or `idle_timeout` after a local
relay idle expiry. For automatic TCP opens it also logs the listener type,
its request number, the current step and microseconds since that open began.
Follow one listener and request number through H3 pool wait, reuse or
connection setup, authentication, possible replacement or H2 fallback,
and target admission. When a local reply is attempted, the next step
is `local_success`, `local_refusal` or `local_write_error`. A local socket
error during setup ends the trace at `closed` without a refusal. A successful
local write does not establish that the application read it.
Times are cumulative. A cooldown skip is distinct from a new connection
attempt, which can include TLS setup. No target, credentials or server
address appear in these steps.
See [error categories](docs/INTEGRATION.md#connection-observations).
No entry in this report proves protection of other applications or current
network health.

### Check or copy a local client

Maverick 1.9.0 introduced `doctor` for [local practice and
prepared clients](docs/CLIENT_SETUP.md). With `-c FILE` this command
reads a private YAML file offline and checks runtime support, endpoint
syntax, listener overlap, loopback policy and public CA files. Relative CA
paths use the current working directory as in `client`. Keep public CA
files in certificate-only PEM format. File syntax cannot establish that
the remote peer will authenticate, that credentials are current or that a
port can be bound. Advanced listener policies still have `check-config`.

`--stage NEW_DIRECTORY` saves a separate private `client.yaml`. For
custom trust, the copy relocates references to `server.pem` and
`origin.pem` within the directory. Its JSON mapping is also valid YAML.
Before writing, the CLI rechecks the effective settings and both credential
slots. Input comments and formatting can change. An existing directory
blocks the operation. Leave incomplete copies unselected.

`--json` prints one interface-1 record on success or a handled failure.
Check the process status and `ok` field. The `check` is `loopback` or
`configuration`. The latter can include `configured` and `trust`.
These fields describe local policy only. `--private-preview` requires
a client source and `--json`, and adds the private server address and certificate
names. Keep the entire preview local. An argument or process failure
can yield no record. Do not share stderr.

When present, `private.credential_schedule` gives the review time
(`checked_at`) and the inclusive activation time of supplied material
(`next_at`) in Unix seconds. `next_referenced` alone does not mean
another credential is installed. `automatic` describes the policy and
`using_next` reports the local choice for a new authentication at review.
The record omits credential IDs, material and operator epoch labels.
Offline selection cannot establish current server acceptance.

### Check local paths and compare revisions

In the 1.10.0 CLI, `doctor --json` includes an ordered `paths` list.
Each entry reports the configured route, the check and its result. A full
run includes 19 checks. H2, H3 and automatic mode each reject a wrong
login, echo data through SOCKS TCP, a standalone UDP session, SOCKS UDP
ASSOCIATE and HTTP CONNECT, then stop and rebind the local listeners.
H2 also forwards a synthetic DNS question to a private loopback responder.
H3 and automatic profiles do not support the local DNS listener.
A failed run can stop at the first problem. Missing entries are untested.
No application settings or imported credentials participate.

For files delivered together, `doctor -c DIR/client.yaml --relative-to-config`
uses DIR for CA files, like opening the file in Maverick Menu. Start the
CLI from DIR or use the newly staged copy in its own directory.
In builds that list `--relative-to-config` under `client --help`,
`client -c DIR/client.yaml --relative-to-config` uses the same base for
the outer and origin CA files. This flag is for the ordinary client.
The private control mode keeps its own working directory contract.
Absolute CA paths and the location of `--report` stay unchanged.
There is no fallback to the other base. The 1.11.0 CLI and earlier
require starting `client` from the intended directory.
`--stage` accepts `--socks-port`, `--http-port` and `--dns-port`. These
change only enabled listeners in a new independent copy. Zero requests
an OS-assigned port. A free port at the next start is never guaranteed.

For a private review add `--json --private-preview --compare-with OLD_CLIENT`.
Add `--show-certificate-pins` only for a private comparison with the
operator. It requires `--private-preview`, `--json` and a config. The
two configured leaf pins, when present, stay in the private part of
that response. Neither is evidence of a live handshake. Do not share
this response as a diagnostic report.

The old file's directory is its CA base. The added fields include local
listener settings and the categories that changed. Credentials are
compared in memory without exporting values, identifiers or derived hashes.
Compare both certificate names and the server address with the operator.
A different authority, pin, intermediary, binding requirement or key
exchange policy needs independent confirmation. Keep prior files until
the new revision has received real replies. Never restore a revoked key.

#### One-time local review

Source builds also support a private app handoff. Only a controller with
an inherited, unnamed Unix socket pair on standard input should request
`doctor --json --private-preview --stage NEW_DIRECTORY --session-preview`.
Supply `-c CLIENT` or a v2 `--credential-file FILE` and the required CA
files. For a portable profile write the link on the socket, then close
the writing half. The helper checks the credential pair and places only
the public certificates in the new directory. On success the checked
document returns on the private socket and the JSON includes
`session_frame: 1`. Verify both results and the process exit before use.
A regular file or pipe cannot receive the document. There is no fallback
to stdout, stderr or a client file.

The frame begins with ASCII `MVS`, byte 1 and a big-endian unsigned
32-bit byte count. The body is 1 to 1,048,576 bytes of UTF-8 client
configuration, including any scheduled credential. Keep the frame private.
The ordinary file-based CLI is unchanged.

#### Which issuers are trusted

An outer pin is an additional requirement. It does not replace certificate
chain, date or name validation. Here are the existing rules for `ca_cert`.

| Route | No file | With a file |
|---|---|---|
| Browser TLS on H2 | TLS library default verification paths | Default paths plus the supplied file |
| rustls on H2 | Bundled WebPKI roots | Supplied file only |
| H3 | TLS library default verification paths | Supplied file only |
| Automatic | Default paths | H3 uses only the file. H2 adds it to default paths |
| Protected origin, independent of the outer TLS session | Bundled WebPKI roots and required pin | Origin file only and required pin |

Default paths are the TLS library's lookup paths. They need not match
the trust in a particular browser. A terminal can supply `SSL_CERT_FILE`
or `SSL_CERT_DIR`. The Mac app starts its child without these overrides.
The private preview reports whether overrides are present without their
values. To require a specific leaf certificate, verify its pin independently
and plan for renewal. A custom CA alone does not narrow browser H2 trust.
Automatic mode never treats an identity rejection as a reason to try H2.
See [the local trust trials](docs/LOCAL_VALIDATION.md#local-trust-and-listener-checks).

### Read status from a child process

The 1.9.0 CLI introduced a private standard-stream interface
for an application that launches its own local client. Use
`maverick client -c client.yaml --control-stdio` with pipes for standard
input and output. Keep input open for the lifetime of this child. This
mode uses the normal configuration and permission checks, requires
loopback-only listener policy and conflicts with log and report options.
It opens no management port, starts no remote probe and does not modify
host networking. Use a separate process for each start.

To use a [one-time review](#one-time-local-review), run the child in the
checked certificate directory with `client --control-stdio --session-config`
and no `-c`. First write exactly one private frame to its input pipe.
Invalid or truncated input fails startup. The remaining input is the same
control lease described below. The app sends no credential through command
arguments, the environment, a listener, status records or a report.

For a local port conflict, a controller can offer a one-time retry with
`--ephemeral-ports`. Current source also accepts the flag for an ordinary
[foreground client](docs/CLIENT_SETUP.md#check-the-client-and-start).
Both forms validate the original profile, including TCP listener overlap.
They require loopback-only settings. The OS assigns ports for SOCKS and
every enabled HTTP CONNECT or DNS listener on the same hosts. Use the
addresses for this session only. The profile on disk, remote endpoint,
security policy and system networking stay unchanged.

* Read one JSON line when startup finishes. Require `interface: 1`.
  `state: listening` means the listeners started. The private `listeners`
  object contains the actual SOCKS address in `socks`, and optional
  `http` and `dns` addresses. It can contain local network information.
* Write a single LF byte for another observation. Read that line before
  asking again. Send no paths, credentials, commands or configuration.
  Other input ends control with an error. Keep reading until EOF.
* Close the input pipe to request shutdown. On a clean stop the last line
  has `state: stopped` and a final report. Wait for the process to exit.
  Losing the child or a failed exit invalidates live listener state.
  A forced stop may have no final report.
* `state: error` supplies a fixed `reason` such as `config`,
  `address_in_use`, `permission`, `local_io`, `unsupported` or `internal`.
  Discard ordinary stderr for shared diagnostics. A parse failure before
  the client starts may produce no JSON.

The 1.10.0 CLI adds a `local` section with counts of accepted SOCKS
and HTTP connections, incomplete or invalid requests, handshake timeouts,
capacity refusals, malformed UDP, socket errors, DNS requests, replies and
failures. A rejected DNS request at capacity counts in both groups.
`local_accepted`, `local_failed` and `dns_reply` are separate observations.
`tcp.requests` counts attempts entering remote setup. An app can contact
a local listener without reaching that point. A send to a local socket
does not establish receipt by the intended application.

Current source adds `local.socks_tcp` and `local.http_tcp` to the same
schema. Each reports `requests`, `admitted`, `flows_with_reply`,
`open_failures` and `active_relays` for parsed TCP requests on that
listener. Request numbers start at 1. The greatest numbers to reach
admission, a first local write or an open failure are `newest_admitted_request`,
`newest_replied_request` and `newest_failed_request`. Zero means none.
`newest_failure_reason` describes that highest-numbered failed request.

For automatic TCP, `newest_admitted_path` and `newest_failure_path`
describe the decisions for those two request numbers independently.
An absent or null path gives no selection evidence. Fixed routes omit
the decision. The possible values are:

| Path | Decision at setup |
|---|---|
| `h3_pool` | Checking the H3 pool, possibly waiting for another open |
| `h3_connect` | Attempting a new H3 connection |
| `h3_reuse` | Trying an existing H3 connection |
| `h3_replacement` | Making another H3 selection after silent reuse, within the same deadline |
| `h2_fallback` | Trying H2 after an eligible H3 connection failure |
| `h2_cooldown` | Trying H2 during the temporary H3 cooldown |

For example, a replacement with `proxy_timeout` can exhaust the
original open's budget. Check a fresh request. A later H2 admission
or a return to H3 cannot change the failed request's outcome. Check
the reply number separately and confirm the result in the application.

Within one run, compare each number with the same listener’s earlier
`requests` count. A greater number identifies an outcome for a newer
request, even if an older request finished later. Outcomes may belong to
different requests. A missing group in an earlier report leaves listener
attribution unknown. Keep invalid handshakes, general capacity refusals,
UDP deliveries and DNS events separate.

In 1.16.0, each listener also reports `latest_request_state`
for its highest request number (`requests`). An older connection finishing
later cannot change that state. With no valid request the value is null.

| State | What the listener observed |
|---|---|
| `opening`, `admitted` | Opening the route, or the destination has been accepted. Neither proves a reply. |
| `open_failed` | The request failed before admission. Check `newest_failure_reason`. |
| `local_write_error` | After admission, the listener could not write the success response to the app. The relay did not start. |
| `replied` | The proxy wrote target data to the local socket. The relay can still fail later. |
| `graceful`, `idle_timeout`, `reset`, `interrupted`, `cancelled` | The request ended. Cancellation can also occur before forwarding starts. |

For an ended request, a nonzero `newest_replied_request` equal to
`requests` confirms a local write of target data on that request.
`newest_local_write_error_request` identifies the highest request
with a failed local success response. An incomplete or invalid handshake
has no request number. It sets `handshake_recovery_pending` on its
listener until a TCP request begun there after the warning gets a local
reply. This also applies to handshake timeouts. A UDP delivery or a
reply on the other listener cannot clear it.
Treat fields omitted by older cores as unknown.

Current clients also report `relay_ends` in `tcp` and in each listener
group. Each started relay eventually counts in one category. Missing
fields on older clients leave the corresponding outcomes unknown.

| Category | Observation |
|---|---|
| `graceful` | The local relay finished normally. The receiver must confirm the complete upload before you rely on delivery. |
| `reset` | The peer sent an explicit Maverick reset or error frame. |
| `interrupted` | Another error interrupted the relay, including local I/O, protocol or transport failure. |
| `idle_timeouts` | The local idle timer expired. The global value repeats `tcp.idle_timeouts`. |
| `cancelled` | A running relay was dropped, including during client shutdown. |

`failures_after_reply` counts the subset of resets and interruptions
after a first local write on that same relay. Do not add it to the totals.
Each listener's `newest_interrupted_request` is the greatest request
number with either failure, or zero. This can equal
`newest_replied_request`. The listener keeps its highest unresolved
open failure, reset or interruption in `unresolved_failure_request`.
Version 1.16.0 also includes failed local success responses here.
Only a subsequent first reply on a higher-numbered request on that same
listener clears it to zero. The historical request numbers stay intact.
`activity.tcp_reset` and
`activity.tcp_interrupted` track the latest such events by time.

Only the nested `report` uses the [local summary](#local-connection-report)
allowlist. Never export the whole envelope. The `activity` fields are null
before the corresponding event. Each observation has a sequence within this
client and an age in milliseconds at sampling time. Sequence disambiguates
observations within a single millisecond. Compare `tcp_admitted` and
`tcp_failed` to order completed opens. `tcp_first_reply` refers to the most
recent first delivery on any TCP flow. A concurrent flow may have supplied
it. `tcp.active_relays` counts relays running at sampling, including idle
ones, and excludes opens in progress. UDP first replies may be empty.

For SOCKS UDP, `udp_first_reply` records the first response from a target
in each association. The additional `udp_first_delivery` records the first
successful local socket send in each association. Encoding, size limits or
a local send failure can separate these events. Never combine the most
recent target event with the cumulative delivery count to infer a delivery
time. Treat a missing field in earlier reports as unknown.

The three H3 selection events count attempts or decisions. They cannot
identify the carrier of an unrelated successful request.

For example, a later failure and an earlier successful reply can both
appear in one observation. Keep both, show the order and report what
remains unknown. Neither successful history nor silence establishes
current reachability, which application used the proxy or its DNS path.

## Experimental Packet Runtime

`advanced.experimental_tun` defaults to `false`. It is a second runtime gate in
addition to the optional client/SDK build feature `tun-runtime`:

```yaml
advanced:
  experimental_tun: true
```

The flag alone does not create a TUN interface or change routes, DNS, firewall,
proxy, or VPN state. An embedding application must supply already-open packet
I/O through the SDK. `stable` mode rejects the flag, and a client build without
`tun-runtime` rejects startup when it is enabled. The experimental runtime has
synthetic/loopback evidence and an accepted approved-host Phase 2 IPv4 matrix
through a separate namespace-local TUN runner. That runner is not a product
network helper. IPv6 is not scheduled, and platform integration remains open.

The current packet adapter requires the legacy H2 UDP exchange. An explicit
`udp_policy` with `experimental_tun` is rejected at validation. Applications
requiring persistent UDP should use the connector or normal SOCKS listener.
CLI preflight and startup both reject packet runtime settings because the
CLI cannot supply the host's packet I/O.

## Auth v2 and Rotation

Auth v2 is disabled by default. Runtime authentication uses the v1
ClientHello/ServerHello path unless `auth.v2.enabled` is explicitly enabled.
Credential rotation fields are parsed and validated so migrations can be staged
without printing secret material. Server-side Auth v2 requires
`auth.v2.require=true` when `auth.v2.enabled=true`, so a v2-enabled server does
not silently keep accepting v1 ClientHello messages.

TLS channel binding is enabled by default for direct TLS transports. When both
sides have end-to-end TLS exporter material, the client requests the
`FEATURE_TLS_CHANNEL_BINDING` auth flag and both ClientHello and ServerHello
HMACs bind to that TLS connection. Set `auth.channel_binding.require: true` on
both client and server only for transports that support this direct TLS
binding. The retired H3 flag is rejected before binding compatibility is
evaluated; the explicit quiche carrier supplies its actual TLS exporter.
Required binding remains separately incompatible
with TLS-terminating CDN fronting. Fronted H2/WebSocket disables exporter binding
because the client-edge and edge-origin TLS connections have different
exporters.

Client rotation metadata:

```yaml
auth:
  v2:
    enabled: false
  rotation:
    active_epoch: "2026-07"
    next_credential_id: null
    auto_switch: false
    next: null
```

Clients can opt in to local next-credential switching by carrying the next
credential material and an RFC3339 activation time:

```yaml
auth:
  rotation:
    next_credential_id: "u_example_2026_08"
    auto_switch: true
    next:
      id: "u_example_2026_08"
      secret: "mv1_next_redacted_example"
      not_before: "2026-07-15T00:00:00Z"
```

When `auto_switch` is false, the client always uses `server.credential_id` and
`server.secret`. When it is true, new logins use the next credential from
the start of the second containing `auth.rotation.next.not_before`.
Diagnostic commands must redact the next secret.

Use whole seconds for rotation timestamps. Client selection and server
acceptance use the start of each RFC3339 second, including when an older
file specifies a fraction. For example, a start at `12:00:00.900Z` takes
effect at `12:00:00Z`. The ending second is excluded. An ordered interval
entirely within one second remains readable but allows no new logins.

Server previous credentials are bounded and time-windowed:

```yaml
users:
  - id: "u_example"
    secret: "mv1_current_redacted_example"
    rotation:
      previous:
        - id: "u_example_2026_06"
          secret: "mv1_previous_redacted_example"
          not_before: "2026-06-01T00:00:00Z"
          not_after: "2026-07-15T00:00:00Z"
      next:
        id: "u_example_2026_08"
        not_before: "2026-07-15T00:00:00Z"
```

Credential IDs are limited to 512 UTF-8 bytes. Active and previous IDs must
be unique across server users. A user's planned next ID must also differ from
that user's active and previous IDs. Validation rejects short rotated secrets,
more than four previous credentials per user, invalid RFC3339 timestamps,
client `auto_switch` without next credential material, mismatched client next
ids, and previous windows whose `not_after` is not after `not_before`.

For the order in which to install these files and restore the working pair,
see [credential rotation and rollback](docs/DEPLOYMENT.md#rotate-and-restore-a-user-credential).

## Shaping Budgets

Shaping is disabled by default. When enabled, the current runtime applies
bounded client-side padding, server-side padding, client-side batching, and
bounded delay according to these budgets:

```yaml
advanced:
  shaping:
    enabled: false
    max_padding_bytes_per_frame: 256
    max_overhead_ratio: 0.25
    max_delay_ms: 20
    max_batch_bytes: 65536
    cover_traffic: false
    cover_traffic_operator_approved: false
    cover_traffic_window_ms: 1000
```

Validation rejects zero padding caps, non-finite or out-of-range overhead
ratios, delay caps above 1000 ms, batch caps above 1 MiB, cover traffic without
`enabled: true`, cover traffic without
`cover_traffic_operator_approved: true`, and cover traffic windows outside
1-60000 ms. Runtime cover traffic is disabled by default and emits only bounded
`Padding` frames tied to observed payload budget; it does not generate idle
background traffic.

Each endpoint applies its own mode: client `mode` and server
`maverick.mode_default`. `stable` suppresses that endpoint's runtime padding and
cover traffic even when shaping options are configured; client batching is also
disabled. Explicit H3 uses these same existing controls.

Server `shaping_padding_frames` and `shaping_padding_bytes` include cover
traffic; `cover_traffic_padding_*` are subsets, not additional totals. These
counters describe server-generated padding payloads, not client emissions or
overall network overhead.

## ECH Gate

Native Maverick server-side ECH is not implemented. The config surface and
readiness diagnostics are present only to enforce future defaults and
fail-closed policy:

```yaml
advanced:
  experimental_ech: false
  ech_fallback_policy: "fail_closed"
```

`experimental_ech: true` is rejected until native server-side TLS stack support,
ECH config distribution, and controlled integration coverage are ready. In
`private` mode, `ech_fallback_policy: "allow_plain_sni"` is rejected even when
ECH itself is disabled. The Cloudflare-fronted H2 carrier and older WebSocket
carrier are provider-fronted experiments and do not enable this native ECH
flag. The browser-like client currently sends ECH GREASE only; it does not load
a real ECHConfig or establish that ECH was accepted. Treat the H2 path as a
`provider-fronted workaround`, not ECH. The current plan tracks upstream rustls
server-side ECH work and does not fork rustls or vendor an unmerged ECH patch.

## Metrics

The 1.10.0 CLI can save these aggregate counters at clean shutdown
with [server --report](docs/OPERATOR.md#6-diagnose-a-failed-connection).
This includes rejected client hellos that reached authentication. It
requires no metrics listener and never overwrites an existing file.

Server metrics can be enabled with a loopback-only listener:

```yaml
metrics:
  enabled: true
  listen: "127.0.0.1:19090"
```

The endpoint is `GET /metrics` and returns process-lifetime aggregate JSON
counters only. Target-opening diagnostics include:

- `target_resolution_timeouts`: hostname resolution exceeded
  `advanced.tcp_connect_timeout_ms`;
- `target_resolution_failures`: hostname resolution returned an error, excluding
  timeouts and egress-policy rejection;
- `target_connect_timeouts`: target TCP connection setup ran out of the
  time remaining after any hostname lookup in `advanced.tcp_connect_timeout_ms`; and
- `target_connect_failures`: resolution succeeded, but the target TCP connection
  returned an error before the timeout.

The server uses a single time budget for name lookup and TCP connection setup.
These resolution counters cover target hostnames carried by TCP flows.
They are separate from the optional UDP DNS relay's existing `dns_queries`
counter. An address rejected by the server egress policy is intentionally not
counted as either a DNS or target-connect failure.

`h3_packet_queue_drops` counts incoming QUIC packets discarded when a
server connection's local queue was full. It includes packets for TCP
tunnels as well as UDP traffic. QUIC can retransmit reliable stream data.
The counter excludes closed queues and losses before the listener, and
cannot establish application delivery. The client's `udp.queue_full` in
the [local report](#local-connection-report) covers a separate queue.

The 1.6.0 server limits queued payload per QUIC connection to both 256
packets and 1 MiB. This limit excludes the batch already taken for processing,
QUIC buffers, socket storage and allocator overhead. Both connection IDs
share the same allowance. Version 1.5.0 limited the same payload to 128
packets and 1 MiB. A burst of small packets can use the additional slots.
On systems that prevent fragmentation, QUIC
can probe up to 8,192 bytes on Linux and 16,320 bytes elsewhere,
within the peer's receive limit. A probe
is provisional. The 1,200-byte application UDP ceiling is unchanged.

In builds with H3 support, `h3_packet_queue_peak` is the largest
sampled number of packets waiting for any one connection. A processing
batch has already left that queue. `h3_inbound_datagram_drops` counts
full application handoffs on the server. `h3_outbound_datagram_drops`
counts rejected QUIC datagram submissions, including submissions that
no longer fit the path. `h3_outbound_datagram_waits` counts replies
that encountered a full handoff to the driver. Only the affected target's
reply task waits for space. A wait does not establish either a drop or
delivery. These counters exclude network and peer-side losses. Check
end-to-end packet counts and kernel socket drops separately.

The server adds the QUIC library's packet and retransmission totals
when each established connection driver finishes. Read
`h3_finished_received_packets`, `h3_finished_sent_packets`,
`h3_finished_lost_packets` and `h3_finished_stream_retransmitted_bytes`
after draining the test connections. A lost packet reported by the server
describes its outgoing traffic. The local dispatch queue receives incoming
datagrams. Keep the two counts separate.

Starting with 1.6.0, the server also counts `h3_to_target` for successful
native UDP writes to target sockets and `h3_from_target` for reads from them.
For replies that encounter a full handoff queue, `h3_reply_wait_us` and
`h3_reply_wait_max_us` give the total and maximum completed waits in
microseconds. Cancellation can end a wait before it contributes a duration.

Read the following server totals after draining the connections. The same
definitions apply to the corresponding fields in the client's local report.

| Server field | Meaning |
|---|---|
| `h3_finished_datagrams_sent` | DATAGRAM frames placed in outgoing QUIC packets |
| `h3_finished_datagrams_received` | DATAGRAM frames admitted by QUIC before request routing |
| `h3_finished_datagrams_lost` | Outgoing DATAGRAM frames the path reported lost, including any later judged spurious |
| `h3_finished_datagrams_evicted` | Frames displaced inside the QUIC receive queue, calculated as admitted minus extracted minus unread |
| `h3_finished_datagrams_unread` | Frames still in that receive queue on shutdown |

One packet can carry multiple DATAGRAM frames. A packet loss count cannot
establish how many application messages arrived. Count both endpoints,
including packets received after the load subsides.

Metrics have a fixed, unlabeled numeric schema. They do not contain domains, IP
addresses, ports, URLs, flow identifiers, user identifiers, credentials,
browsing content, error strings, or per-event timestamps. The metrics listener
is disabled unless configured and must remain loopback-only; Maverick does not
upload or persist these counters.

On an owner- or operator-controlled client shutdown, Maverick also emits one
info-level, fixed aggregate H2 pool summary containing only fixed,
destination-free numeric and boolean fields. If the active filter excludes
`info`, or an SDK embedding has no tracing subscriber, this event may not be
visible. In addition to the existing public connection-pool snapshot fields,
its crate-private shutdown-only data has exactly these observed outer-TLS
version counters:

- `pooled_h2_client_observed_outer_tls12_connections`;
- `pooled_h2_client_observed_outer_tls13_connections`; and
- `pooled_h2_client_observed_outer_tls_unknown_connections`.

The same snapshot has exactly these observed outer-TLS key-exchange-group
counters:

- `pooled_h2_client_observed_outer_tls_group_x25519_mlkem768_connections`;
- `pooled_h2_client_observed_outer_tls_group_x25519_connections`;
- `pooled_h2_client_observed_outer_tls_group_secp256r1_connections`;
- `pooled_h2_client_observed_outer_tls_group_secp384r1_connections`; and
- `pooled_h2_client_observed_outer_tls_group_other_or_unknown_connections`.

These counters classify only physical H2 connection generations managed by
`ClientTunnelPool` after actual TLS and H2 setup both succeeded and the
generation was installed in the pool. Each installed generation is classified
once; cached checkout and stream reuse do not increment the counters. The
counters saturate without breaking either stored invariant: TLS 1.2 plus TLS
1.3 plus unknown equals `connections_created`, and the five group classes also
sum to `connections_created`. `unknown` means the TLS backend returned no
negotiated version or a version other than TLS 1.2 or TLS 1.3.
`other_or_unknown` means its formal negotiated-group API returned no group or a
group outside the four fixed classes. Neither result is inferred from configured
or offered values, and a connection that never installs in the pool is not
counted.

The client reads rustls's actual `negotiated_key_exchange_group()` result or
BoringSSL's actual selected group ID after the TLS handshake and reduces it
immediately to the fixed class. It does not retain or emit a raw library group
name or ID. The `x25519_mlkem768` class reports only which group the TLS backend
said was negotiated. See the configured requirement and per-leg diagnostic in
[Hybrid TLS key exchange](#hybrid-tls-key-exchange).

The observation is the client-facing outer TLS leg. For direct H2 that leg is
client to Maverick server. With a TLS-terminating provider front it is client to
provider edge, not provider to origin. It is not an authenticated-tunnel count:
a physical connection remains counted if later Maverick credential or
authentication work fails. It does not describe end-to-end Maverick TLS,
origin TLS, destination HTTPS, ECH, post-quantum properties, channel binding, or
any other security proof.

Retired config-v1 H3 creates neither a connection nor a fallback. Explicit
quiche H3, WebSocket, direct non-pooled `tunnel::open` H2, and any H2 connection not installed by this pool are outside
these counters. All-zero version and group partitions mean only that this
process installed no pool-managed H2 physical connection; they do not prove
that the process used no TLS or H2. The summary never includes the server
address or name, a provider, port, destination, credential, secret, certificate
path, connection ID, raw group name or ID, error string, browsing content, or
any user-provided string. Its counter payload contains no per-connection,
per-version, or per-group timestamp, although the surrounding tracing logger
may attach one event time to the controlled-shutdown info event. The
process-lifetime connection and stream counts are still activity-volume
metadata and should be handled accordingly.

## Hybrid TLS key exchange

Maverick 1.3.x accepts the same YAML setting on client and
server. Omitting it selects `prefer_hybrid`, which permits a classical peer.
For an installation you control, first upgrade the program, retain a backup
of the original YAML, then enable the following on the endpoints that must
enforce a fresh hybrid handshake.

```yaml
advanced:
  tls_key_exchange: require_hybrid
```

Strict mode requires TLS 1.3 with X25519MLKEM768 and disables session
resumption. H3-to-H2 fallback enforces the same policy. A protected H2
client checks the outer edge and the independent inner origin connection.
A TLS-terminating edge without inner TLS covers the client-to-edge leg only.
Certificate authentication, Maverick credentials and the destination's own
HTTPS are separate. Older binaries need their original YAML. Profile v1
export directs users with strict settings to distribute the private YAML.

```sh
maverick check-config --kind client -c client.yaml --explain
maverick client -c client.yaml --diagnose-tls
```

The first command reports the configured policy offline. The second reports
a completed handshake when a connection is used. For example, `leg=origin_h2
version=tls13 group=x25519_mlkem768 kind=full` identifies the protected
origin leg. Other legs are `outer_h2`, `outer_h3` and `outer_ws`. A resumed
connection reports `group=other_or_unknown kind=resumed`. The report uses fixed labels and is off by default.

The private-certificate trial uses Rustls for direct H2 (set
`advanced.stealth.tls_fingerprint: rustls_default`) or for the protected
H2 inner connection. Keep the edge certificate compatible with its TLS
backend. Back up the certificates, private key, CA bundle and private YAML.
Stage both roots in the CA bundle, install the new origin chain and key,
and update the client's leaf pin. Check the staged chain with
`check-config --kind client -c client.yaml --origin-cert replacement-chain.pem`
for protected H2. Restore the saved files together to roll back. The trial
covers private trust and loopback. Public certificates and H3 certificate
authentication require their own qualification. [Hybrid TLS groups](https://www.rfc-editor.org/rfc/rfc10024.html).

## Certificate Pinning

`server.cert_pin` is optional. When set, Maverick first performs normal TLS CA
and hostname validation, then verifies the leaf certificate DER SHA-256 digest.
The format is:

```yaml
cert_pin: "sha256/<base64url-no-pad>"
```

Generate the value from a PEM certificate:

```sh
maverick pin-cert --cert certs/fullchain.pem
```

## User Limits

`users[].max_concurrent_flows` overrides the server default for that user.
When the limit is reached, authenticated sessions receive a coarse
`FLOW_LIMIT_EXCEEDED` error frame and local clients surface a connection
failure.

`users[].rate_limit.bytes_per_second` enables a simple per-user shared byte
pacer across TCP, DNS, and UDP relay paths. It is intended as an operator safety
control, not a precise billing-grade traffic shaper.

## Generating a configuration pair

For a pinned direct handoff with an operator-supplied TLS identity,
use [prepare-pair](docs/OPERATOR.md#1-choose-a-starting-point) in the
1.10.0 CLI. The following commands retain the original template
behavior.

Run `maverick gen-config` in an empty directory with a full H2/H3 binary for a
dual server and automatic client (`allow_reliable` UDP). Use `--h2` or
`--quiche-h3` for fixed transport; fixed H3 defaults to `native_required`.
An explicit `--udp-policy` selects either policy; incompatible combinations
fail before writing. An H2-only build requires `--h2`. Both outputs use the
same fresh credential and retain private file permissions. The generator checks
both filenames before writing, so an existing server file does not leave a new
client file with mismatched credentials. Existing files are never overwritten;
this is not a transaction across filesystem failures or concurrent generators.

The starter files use version 1 YAML. Set the server address, certificate
name and TLS certificate/key paths before use. Keep the shared credential
private. The 1.4.0 generator omits settings such as disabled experiments
and default timers. Explicit per-user limits and the disabled intermediary's
H2 setting are retained. The local SOCKS listener is the only active client
listener. HTTP CONNECT and the local DNS relay start disabled.

## Portable client handoff

For a program importing a portable v2 link, the 1.10.0 CLI supports
`config-uri import --uri - --json`. Pipe in a single link. With no files
the result reports required outer and origin CA files. This step checks
syntax only. Add the separate credential and required certificates to
validate the pair. Only a successful write to a new destination sets
`written`. Check the exit status, interface, version and `ok`. Error
categories distinguish link format, credential pairing, permissions,
missing or mismatched CA files, unsupported policy and local I/O.
Current source builds also report `endpoint` when a paired link has
an invalid remote address, port or certificate name.
Never interpret ordinary log messages as a machine interface.

Use v2-capable programs at both ends (introduced in 1.4.0). Profile URI v2 is a
handoff format for the four starter routes. The running configuration and
wire protocol retain their versions. A 1.3.3 binary needs private YAML for
these routes. The old [v1 link](#profile-uri-v1-sharing-and-parser-boundary)
has a separate, unchanged grammar.

In a private directory, first check the client you intend to transfer.
Use a new filename for each output.

```sh
maverick check-config --kind client -c client.generated.yaml --explain --privacy --check-local &&
maverick config-uri export --client client.generated.yaml --portable \
  --credential-file client.credential --output client.uri
```

An export without `--credential-file` creates a preview only. For a QR
instead, replace `--output client.uri` with `--qr`. Use a new
credential filename. Scan locally and save the single decoded line as
`client.uri`, or use `--clipboard` in place of `--uri - < client.uri`.
Do not send the QR to an online decoder. A terminal must display the full
code without line wrapping. Use a file for large profiles.

- The link and QR contain the endpoint, path, credential ID, TLS settings
  and any certificate pins. Treat these as private metadata. They never
  contain the credential secret, local CA paths or local listener settings.
  The legacy `--include-secret` flag is unavailable with `--portable`.
- Send the credential file separately over a trusted, confidential channel.
  It contains a SHA-256 digest of the exact link and the **plaintext secret**.
  Each export has a fresh identifier. Files from two exports cannot be mixed,
  even at the same address. This detects mismatches. The file is neither
  encrypted nor signed. Confirm its source independently.
- Transfer any required CA files through a trusted channel. Their SHA-256
  digests cover the exact file bytes. Supply matching local paths with
  `--ca-cert` for the outer connection and `--origin-ca` for the protected
  origin. Relative paths refer to the working directory at each invocation.
  The link cannot select a path on the receiving computer.

On the receiver, preview first. The first command needs only the link.
Include any required CA options in both credential-bearing commands.

```sh
maverick config-uri import --uri - --dry-run < client.uri &&
maverick config-uri import --uri - --credential-file client.credential \
  --output client.yaml --dry-run < client.uri &&
maverick config-uri import --uri - --credential-file client.credential \
  --output client.yaml < client.uri &&
maverick check-config --kind client -c client.yaml --check-local --explain --privacy
```

To preview a QR from the clipboard without saving a link, run
`maverick config-uri import --clipboard --dry-run`. Add the credential file
and output to validate the intended write. A successful write attempts to
clear the clipboard. Failed imports and previews leave it intact.

The portable reader requires a single literal `maverick://profile/v2?`
link of at most 16 KiB. Duplicate, unknown, malformed or conflicting fields
fail. The receiver verifies the matching credential, selected route, UDP
policy, TLS fingerprint, key exchange, channel binding, pins, CA files and
build support before writing. No server is contacted. The resulting file
uses starter listeners. Export rejects nonrepresentable source settings,
including custom listeners, rotation schedules, auth v2 and nondefault
resource limits. Use the original private YAML for those configurations.

For the [operator handoff](docs/OPERATOR.md#choose-the-handoff-format),
the 1.12.0 exporter has two explicit options. Check `config-uri
export --help`. Neither is available through 1.11.0. Both require
`--portable` and leave the v2 format unchanged.

- `--relative-to-config` resolves both public CA files beside the source
  client. It never changes the base for output files.
- `--use-starter-port` permits only the source SOCKS5 port to differ
  from the imported starter port 1080. The listener host, other local
  settings and every other preservation check must still match. The
  original file is unchanged. A receiver can stage a separate copy with
  `doctor --stage DIR --socks-port 0` and a client file.

On Unix all new files are owner-only. Keep the transferred credential private
with `chmod 600 client.credential`. Use an empty destination. Separate writes
can fail independently. If export fails, keep any partial files private and
repeat the whole export with fresh names. Never reuse an unmatched half.

## Validation

For the ordinary client and SDK connector, `connect_timeout_ms` is one
remote TCP setup budget after the local request has been parsed. It covers
carrier selection, the proxy connection, authentication and remote target
admission. On first reuse of an idle H2 connection, the handshake can use
half the remaining budget, leaving room for the existing single recovery
attempt if the connection is unshared. Local request parsing and an
established flow's idle timeout remain separate. The server's
`tcp_connect_timeout_ms` covers target resolution and TCP connection together.

```sh
maverick check-config --kind client -c client.yaml
maverick check-config --kind server -c server.yaml
maverick migrate-config --kind client -c client.yaml
maverick migrate-config --kind server -c server.yaml
```

`check-config` validates configuration rules offline. Current source
builds use the same remote address and certificate name checks for
client validation, `doctor`, pair checks, portable export, paired v2 import
and client startup. Local port zero requests an OS-assigned port.
The remote server port must be between 1 and 65535. Previewing a link
without its credential checks syntax only.

An `OK` result does not establish that certificate files exist, a remote
server is reachable, authentication succeeds or traffic can be forwarded.
The local `user-smoke` command checks its own temporary configuration.

Maverick 1.2.1 supports an optional offline summary for both roles:

```sh
maverick check-config --explain --kind client -c client.yaml
maverick check-config --explain --kind server -c server.yaml
```

| Configuration | Expected route and UDP behavior |
|---|---|
| Older direct client with `mode: auto` and omitted transport/UDP fields | Direct H2, legacy UDP request/reply |
| Client from full-build `gen-config` | Automatic for new connections; native H3 UDP preferred, reliable H2 permitted after an eligible setup failure |
| Server from the same pair | Dual H2/H3; the client chooses its UDP policy |
| Fixed H3 client with `allow_reliable` | Native H3 UDP only |
| Client from `gen-config --relay` | Origin-protected H2 through the intermediary, reliable UDP |

For a server with legacy WebSocket support, the UDP description covers clients
using that intermediary profile. A separate authenticated direct H2 client
can negotiate a reliable UDP session with the same server.

The summary reports the binary's compiled direct transports separately from the
configuration. It reads the YAML offline. Certificate files, remote identity,
target admission and application delivery remain unverified. Output uses
fixed descriptions, including file and validation errors. For detailed
troubleshooting on your own machine, use plain `check-config`.

### Check local CLI startup settings before restarting

Version 1.2.5 accepts `--check-local` for either role. Run
as the service account, from its working directory, with the intended YAML.

```sh
maverick check-config --kind client -c client.yaml --check-local
maverick check-config --kind server -c server.yaml --check-local --check-tls
```

On Unix, this check rejects group or other access to the configuration file
under the CLI's default startup rule. It compares the enabled TCP listeners
within that role. The client checks SOCKS and HTTP CONNECT. H2 and dual
servers check the main listener and metrics. A fixed H3 server uses UDP for
its main listener, and the client's DNS listener also uses UDP.

Two TCP listeners overlap when they specify the same nonzero port and the
same address, or one address is a wildcard in the same address family.
Port zero requests an OS-assigned port. Port availability, host-specific
IPv4/IPv6 dual-stack behavior and other running processes require a real
start. The check opens no sockets. Add `--explain` for the route summary.

### Compare a client and server configuration offline

Use [server-check](docs/OPERATOR.md#2-check-the-pair) in the 1.10.0
CLI to include the service files, certificate dates and identity check.
Use the following comparison when separate machines hold the files and
you have only the configuration pair.

In 1.2.3, an operator who already holds both
private configuration files can check the pair before deployment.

```sh
maverick check-pair --client client.yaml --server server.yaml
```

Read the TCP and UDP lines separately. For example, an automatic client
requiring native UDP and an H2-only server share H2 for TCP, but have no
shared UDP carrier. This pair exits nonzero. A matching legacy WebSocket
pair supports TCP only and reports `none` for UDP.

In development builds, the comparison also checks the configured
`advanced.pre_auth_max_concurrent` for H2. With one slot
on a dual server, a client can use H3 but cannot fall back to H2.
Fixed H2 and DNS relay configurations fail the check. With two slots,
H2 can work when both are available. A live connection can already hold
one, so a successful comparison cannot guarantee admission.

The command compares the tunnel path, origin-protection settings, authentication
version and epoch, and TLS channel binding policy. It uses the local clock and
the normal credential rotation rules to check the selected ID and secret
against an enabled server user. A mismatch exits nonzero. Output uses fixed
descriptions and omits private values and file paths. The check reads only the
two YAML files. DNS, certificate trust, origin pins, the carrier a live session
uses and delivery to a target require separate verification.

In 1.3.1, `check-pair` also prints each endpoint's TLS key-exchange policy. A preferred/required pair can connect when the TLS peers support
hybrid exchange. For protected H2, the outer edge and inner origin have
independent handshakes. Use `client --diagnose-tls` during a transfer to
see their actual groups.

To rehearse a scheduled rotation, add an RFC3339 time with an explicit offset.
Use the staging files for the point in the rollout you want to test.

```sh
maverick check-pair --client staged-client.yaml --server staged-server.yaml --at 2030-04-01T00:30:00Z
```

The extra lines identify the client slot (`active` or `next`) and the enabled
server slot found for that ID (`active`, `previous` or `none`). The separate
credential verdict includes the secret comparison. Check both a rotating
client and a client still using the old credential. The switch and the start
of a previous-credential window are inclusive. Its end is exclusive. The
runtime evaluates whole Unix seconds. The supplied time applies only to
credentials in this command. Omitting it uses the current clock.

### Check a protected H2 origin certificate before switching clients

On the client machine, use 1.2.3 and the public
chain intended for the origin. Put the leaf first, followed by any intermediate
certificates. Run from the client's usual working directory so relative CA
paths resolve as they will at startup.

```sh
maverick check-config --kind client -c staged-client.yaml --origin-cert replacement-chain.pem
```

The check applies the inner CA roots, hostname and leaf pin from
`advanced.end_to_end` and the current time. It needs only the client's YAML,
its configured origin CA file (if present) and the public chain. A mismatch
returns a nonzero exit code with a fixed diagnostic. The certificate the
running origin actually serves and its possession of the matching private key
are established during a fresh connection.

With 1.3.2 or later, use an explicit RFC3339 time zone to rehearse a
scheduled cutover and the end of your rollback window:

```sh
maverick check-config --kind client -c staged-client.yaml --origin-cert new-chain.pem --at 2030-05-01T22:00:00+08:00
maverick check-config --kind client -c saved-client.yaml --origin-cert old-chain.pem --at 2030-05-01T22:30:00+08:00
```

Each check uses the inner trust roots, origin name and leaf pin from the
specified client configuration. It evaluates the leaf and intermediates at
whole Unix seconds, including both ends of their validity periods. Omit
`--at` to check the current time. Use a fresh connection after switching
or restoring the files to verify the identity actually served and transfer.

### Check server certificate files before restarting

In 1.2.3, run this command as the service account
from its normal working directory. Relative certificate and key paths resolve
from that directory, just as they do at startup. A config can live elsewhere.

```sh
maverick check-config --kind server -c server.yaml --check-tls
```

The command loads the local chain and private key using the configured H2
or H3 backend, or both for a dual server. Protected H2 uses the origin's
configured identity. Success prints `server TLS certificate chain and private key: OK (offline)`.
An unavailable backend or unusable pair exits nonzero. Output omits paths,
certificate contents and credentials. Add `--explain` to include the route
summary. Both options work while the existing service occupies its ports.

The check covers local readability, parsing and key matching. Client trust,
hostname, certificate validity dates, the client's origin pin and actual
transfer require separate verification. Plain `check-config` and
`--explain` alone work before TLS files have been installed.

H2 server startup initializes TLS and the user/runtime state before binding
listeners or reporting success. Missing or invalid TLS material is a start
error, including through the SDK. A successful server start still does not prove
that a remote client can reach or authenticate to it.

Client startup binds all enabled local SOCKS5, DNS and HTTP CONNECT listeners
before starting their tasks. If a later bind fails, earlier sockets are released
before the error returns. After correcting the conflict, the caller can retry
immediately; no cleanup sleep or automatic retry is required. A successful
local start still does not verify the remote server.

H2 TCP relay keeps upload and download progressing independently when one side
waits for socket writes or H2 capacity. TCP FIN closes one direction; full
CloseFlow/Error stops uploads before response completion is drained. Client
activity and per-write/send stall handling retain the configured idle budget,
including partial-write progress. Flow limits and shared rate-limit policy are
unchanged.

`advanced.connect_timeout_ms` on the client bounds the full server connection
setup path: TCP/TLS/H2 for H2, or UDP/QUIC/H3 for explicit H3. Timeout values
must be greater than zero.

For explicit H3 TCP, `advanced.idle_timeout_secs` bounds a lack of relay
progress, not the total transfer duration. Successful partial TCP writes count
as activity; a write that stops advancing still times out. QUIC's network-idle
deadline and frame-send deadlines remain independent. Local TCP progress does
not generate keepalives or exempt a long rate-limit wait from peer/transport
idle deadlines.

`advanced.max_concurrent_flows` on the client limits simultaneous local TCP
proxy flows opened through SOCKS5 CONNECT and HTTP CONNECT. When the limit is
reached, new local TCP proxy attempts fail before opening a Maverick tunnel.

Server `advanced.max_concurrent_connections` and
`advanced.max_concurrent_connections_per_source` limit accepted TCP/TLS
connections or explicit H3 QUIC connections globally and per source IP.
H3 reserves this shared capacity before allocating QUIC/TLS connection state
and retains it until the transport driver finishes, including unfinished
handshakes. A reused QUIC connection still consumes this slot while idle.
Each new H3 request takes its own pre-authentication permit and goes
through credential, replay, egress and user-flow checks. Server
`advanced.pre_auth_max_concurrent` limits concurrent unauthenticated handshake
and tunnel admission across H2, WebSocket and H3. An H2 connection needs at
least two available slots for admission, or three when origin protection adds
an inner H2 connection. H3 and WebSocket can admit a connection with one slot.
The default is 512. Server
`advanced.fallback_max_concurrent` bounds ordinary static or reverse-proxy
fallback work. Server
`advanced.h2_max_concurrent_streams` advertises the HTTP/2 concurrent stream
limit per connection. Archived Quinn loopback history is not a config-v1
product carrier or a separate concurrency claim. `advanced.h2_max_concurrent_reset_streams`,
`advanced.h2_max_pending_accept_reset_streams`, and
`advanced.h2_max_local_error_reset_streams` make HTTP/2 reset-stream defense
limits explicit instead of relying on library defaults. Server
`advanced.max_auth_failures_per_window`,
`advanced.auth_failure_window_secs`, and
`advanced.auth_failure_cache_max_entries` bound repeated failed tunnel
authentication attempts by source IP. H2/WebSocket failed authentication
attempts receive fallback behavior; repeated failures beyond the configured
window keep fallback-shaped behavior when
active-probing resistance is on and increment `auth_rate_limit_rejections`.
Explicit H3 rejects or closes failed authentication; it does not serve the
H2 fallback site.

`migrate-config` is currently a dry-run report. It validates config and reports
missing defaults such as `advanced.experimental_h3=false` and
`advanced.experimental_cloudflare_ws=false`,
`advanced.experimental_tun=false`,
`advanced.udp_idle_timeout_ms=30000`,
`advanced.max_concurrent_connections=2048`,
`advanced.max_concurrent_connections_per_source=256`,
`advanced.pre_auth_max_concurrent=512`,
`advanced.fallback_max_concurrent=512`,
`advanced.auth_failure_window_secs=60`,
`advanced.max_auth_failures_per_window=24`,
`advanced.auth_failure_cache_max_entries=4096`,
`advanced.shaping.enabled=false`,
`advanced.experimental_ech=false`, `advanced.ech_fallback_policy=fail_closed`,
and `auth.v2.enabled=false` without rewriting files or printing secrets.

## Embedded proxy connector

The SDK provides `ProxyConnector` for applications that own their listeners and
I/O. It opens authenticated TCP sessions and relays caller-owned streams, shares
flow limits and H2/H3 pooling, and exposes selected persistent UDP through
`open_udp`, including `carrier`, `max_payload`, independent `send`/`recv`, and
`close`. Explicit UDP policies preserve native versus reliable semantics;
omission retains legacy convenience APIs. SDK `experimental-h3` is default-off; set the existing H3/auto flags
explicitly after enabling the feature. Builders now accept custom CA roots and
complete auth/advanced settings. Protected stored profiles retain required
inner TLS channel binding. See [the integration guide](docs/INTEGRATION.md).

## SDK diagnostics and local lifecycle

`GuiClientRuntime::connect()` starts the configured local proxy listeners. It
returns a local-start result; it does not verify remote TLS, authentication or
traffic forwarding. `is_listening()` reports whether the wrapper holds that
started runtime. `disconnect()` stops it and releases its listeners.

| Runtime observation | `connection_state` | `transport_status` |
|---|---|---|
| Before first start, or stopped after a successful start | `disconnected` | `unverified` |
| Local proxy started | `listening` | `unverified` |
| Local start failed | `error` | `unverified` |

There is no remote health observer in this wrapper. A failed or successful
proxy request does not turn these local lifecycle snapshots into a current
remote health claim. Startup and diagnostics do not initiate a remote probe;
only actual proxy requests open remote connections. Existing retired-config
`error` / `degraded` rejection remains separate from remote verification.

Migrate local-lifecycle checks from deprecated `is_connected()` to
`is_listening()`. The old method retains its historical local-handle boolean
for source compatibility and must not be used as evidence of remote connection
success. Existing `connected` and `ready` enum/JSON values remain readable for
callers supplying their own observations; configuration-derived diagnostics and
transport-selector debug no longer produce `ready`. Consumers with exhaustive
Rust matches or closed JSON enums must accept the new `listening` and
`unverified` values. Config and stored-profile schemas do not change.

## Design and Compatibility Reference

## Config v2 policy semantic contract

> **Policy parser only:** `maverick_core::config::v2::Policy::from_yaml_str`
> now validates the strict five-axis policy schema below. It does not define a
> complete client or server config, perform migration, read secrets, start a
> runtime, or make config v2 runnable. The canonical `ClientConfig` and
> `ServerConfig` readers still accept only config v1 and reject `version: 2`.
> T009 changes no protocol, stored-profile, authentication, frame, or wire fact.

Config v2 separates five concerns that v1 `mode` currently mixes. A persisted
config expresses requested policy or a minimum requirement. It does not prove
what a connection selected or observed at runtime.

The five canonical axes are:

| Axis | Persisted request | First accepted ID or IDs | Recommended generated value |
|---|---|---|---|
| `SecurityPosture` | `security.posture` | `standard` | `standard` |
| `TransportStrategy` | `transport.strategy` | `auto`, `h2` | `auto` |
| `TrustRoute` | `trust.route` | `direct_to_maverick`, `tls_terminating_front` | `direct_to_maverick` |
| `NamePrivacyCapability` | `name_privacy.minimum` | `plain_sni` | `plain_sni` |
| `TrafficShapingPolicy` | `traffic_shaping.policy` | `disabled` | `disabled` |

A canonical v2 config must explicitly carry all five requests. The parser must
not infer a missing axis from legacy `mode`, fill in a missing security intent,
or silently correct a conflict. Generator recommendations are not parser
defaults.

### Implemented policy-only schema

The smallest accepted direct policy is:

```yaml
version: 2
security:
  posture: standard
transport:
  strategy: auto
trust:
  route: direct_to_maverick
name_privacy:
  minimum: plain_sni
traffic_shaping:
  policy: disabled
```

The smallest accepted TLS-terminating-front policy is:

```yaml
version: 2
security:
  posture: standard
transport:
  strategy: h2
trust:
  route: tls_terminating_front
  front:
    provider: cloudflare
    trusted_tls_terminating_provider: true
name_privacy:
  minimum: plain_sni
traffic_shaping:
  policy: disabled
```

Both `transport.strategy: auto` and `transport.strategy: h2` are valid with
either accepted TrustRoute. The front shape carries only the provider selection
and the explicit acknowledgment that the provider terminates client-facing TLS.
It does not carry an endpoint, hostname, credential, path, or runtime proof.

The policy parser reads the original YAML directly into private strict wire
types. Every mapping node rejects unknown keys, and duplicate keys, multiple
documents, invalid version metadata, missing policy axes, conflicts, unavailable
reserved capabilities, and malformed values fail closed through fixed,
privacy-safe configuration errors. The public policy types do not implement
Serde, Default, a builder, a generator, or v1 conversion.

### Requested policy and observed results

Persisted configuration is an input:

- `security.posture` requests a local product security floor;
- `transport.strategy` requests carrier-selection behavior;
- `trust.route` requests where client-facing TLS terminates;
- `name_privacy.minimum` requests the lowest acceptable name-privacy result;
- `traffic_shaping.policy` requests whether traffic shaping is used.

Runtime facts are read-only outputs. The actual carrier, negotiated TLS version
and group, ECH acceptance, channel-binding status, selected authentication or
PQ policy, and other observed results must not be written back into config as
proof. A config cannot manufacture those facts. Later diagnostics must report
the request and the resolved or observed result separately.

### SecurityPosture

The first v2 contract accepts only `security.posture: standard`. It has no
`auto` value and no weaker user-selectable mode. `standard` represents the
locally enforceable product safety floor, including strict identity and
certificate checks, privacy-safe logging, authentication and replay gates
before target work, and bounded resource use.

`standard` does not claim that auth v3 is in use, that a PQ or hybrid KEX was
selected, that native ECH succeeded, or that an actual TLS version or group was
observed. Those facts require their separately owned protocol, policy, and
diagnostic work.

SecurityPosture does not select a carrier, change a TrustRoute, enable name
privacy, or enable traffic shaping.

### TransportStrategy

The first v2 contract recognizes `transport.strategy: auto` and
`transport.strategy: h2`. The stable ID `h3` is reserved, but it must be
rejected until the H3 capability is explicitly opened. Generated ordinary-user
configs use `auto`. Explicit `h2`, and future explicit `h3`, are developer-mode
choices and fail closed if unavailable.

Initially, H2 is the only eligible Auto candidate, so `auto` resolves to H2.
Auto may select a carrier only:

- within one DeploymentProfile;
- without changing server identity, credential namespace, TrustRoute, or any
  of the other four axes; and
- for a new session or flow that has not sent user data.

Auto must not fall back because of a certificate, server-name, pin,
authentication, replay, policy, KEX, TrustRoute, or name-privacy failure. It
must not replay or duplicate user data already sent on another carrier.

TransportStrategy selects an outer carrier. It does not select whether the
inner application carries TCP or UDP, choose a provider, change where TLS
terminates, or claim ECH.

### TrustRoute

TrustRoute has no `auto` value. The first v2 contract accepts two explicit
routes and reserves a third:

| ID | TLS termination and visibility | Current v2 status |
|---|---|---|
| `direct_to_maverick` | Client-facing TLS terminates at the Maverick server. A supported direct route can use exporter material shared by those endpoints. | accepted request |
| `tls_terminating_front` | Client-facing TLS terminates at a trusted front, followed by a separate front-to-origin connection. The front can observe Maverick authentication information and tunnel bytes. | accepted request with explicit route details and trust acknowledgment |
| `front_with_inner_e2e` | A front terminates outer TLS, while a separately designed inner Maverick session would provide origin end-to-end protection. | reserved and rejected |

A front must have explicit route details and an explicit trust acknowledgment.
Provider or fronting selection is route detail, not a transport strategy and
not proof of name privacy. DNS-resolution privacy is also outside TrustRoute.

A TLS-terminating front cannot claim direct exporter binding across the two TLS
connections. Future inner end-to-end protection requires its own protocol and
review; it must not be inferred from fronting.

### NamePrivacyCapability

NamePrivacyCapability is an independent conceptual axis, but persisted config
expresses only a minimum requirement. The first v2 contract accepts only:

```yaml
name_privacy:
  minimum: plain_sni
```

The stable ID `native_ech` is reserved and rejected until Maverick has a real
ECHConfig path, proof that ECH was accepted, and a diagnostic loop that reports
the observed result. ECH GREASE, using a provider hostname, hiding an origin IP,
and protecting DNS resolution are different properties; none proves
`native_ech`.

Observed name privacy belongs in read-only diagnostics and must not be written
back as configuration proof. If the requested minimum cannot be met, startup
or connection establishment must fail closed before DNS queries or user
traffic are sent on the nonconforming path.

NamePrivacyCapability does not choose a provider, carrier, TrustRoute, or DNS
policy.

### TrafficShapingPolicy

TrafficShapingPolicy is independent and initially accepts only
`traffic_shaping.policy: disabled`. It defaults to no behavior through an
explicit generated value, not through omission. Transport Auto must never
enable or change it.

Any future enabled policy would require separately frozen, explicit, bounded
padding, timing, batching, and cover-traffic budgets. It must not claim to hide
traffic analysis. The current schema names no enabled-policy ID, budget field,
or future sentinel: any extra mapping entry under `traffic_shaping` is an
invalid policy. Names shown in design discussion are non-normative placeholders
until T010a proves whether the complete v1 Auto and Private behavior can be
mapped without loss.

The v1 evaluator must account for every padding, timing, batching,
cover-traffic, and budget field before an enabled v2 policy is accepted.

### Deferred capability boundaries

This semantic contract does not imply that deferred capabilities exist:

- T013a freezes only the legacy-auth and policy-only projection boundary below.
- Later T013 work remains the boundary for authenticated policy confirmation,
  direct exporter and fronted application-session designs, per-flow MAC,
  downgrade protection, expiry, and revocation.
- T014 is the boundary for read-only observed diagnostics for the actual TLS
  version and group, actual carrier, binding status, and observed name privacy.
- T015 is the boundary for PQ and KEX policy plus downgrade tests.
- The [portable v2 link](#portable-client-handoff) transfers version 1
  starter settings independently of this Config v2 design.
- Future H3 and UDP work is the boundary for making `h3` an executable carrier
  choice and defining its data-plane behavior.

### Pure v2 validation boundary

At minimum, the following configurations are invalid or unavailable:

| Input | Privacy-safe semantic category |
|---|---|
| legacy `mode` appears with the five v2 axes | policy conflict |
| any required axis is missing | missing required policy |
| `direct_to_maverick` carries front route details | policy conflict |
| `tls_terminating_front` lacks explicit trust acknowledgment | policy conflict |
| `tls_terminating_front` requires direct exporter binding | unavailable capability |
| reserved `h3` is requested before its capability opens | unavailable capability |
| reserved `native_ech` is requested before observed proof exists | unavailable capability |
| reserved `front_with_inner_e2e` is requested before its protocol exists | unavailable capability |
| any extra field appears under `traffic_shaping.policy: disabled` | invalid policy |

These are semantic categories, not frozen public Rust enums, API signatures, or
Display strings. Errors may identify a bounded canonical schema location, but
must not echo an endpoint, credential, secret, private path, user-provided
value, or raw input fragment.

### Config v1 compatibility boundary

Config v2 never mixes with legacy `mode`. T012a does not design a config,
stored-profile, protocol, frame, or authentication schema bump.

Config-v1 schema and wire compatibility remain unchanged, with one explicit
runtime retirement: `advanced.experimental_h3=true` is no longer runnable.
Its fixed root error is
`advanced.experimental_h3=true is retired for config version 1` (full display:
`configuration error: advanced.experimental_h3=true is retired for config version 1`).
Default/explicit `false`, H2 behavior, and H2 bytes are unchanged:

- `Mode` keeps its Serde meanings and wire IDs: `auto` is `0`, `stable` is `1`,
  and `private` is `2`;
- auth v1 and v2 keep their existing transcript labels, fields, and bytes;
- Profile URI v1 remains Profile URI v1;
- stored-profile schema 1 remains schema 1 and preserves its current explicit
  channel-binding migration contract; and
- config, protocol, frame, and authentication wire versions remain independent
  compatibility boundaries.

### Legacy auth and policy-only projection contract

Auth v1 and auth v2 both carry the client's legacy Mode wire byte inside the
MAC-protected ClientHello transcript. The server authenticates the byte supplied
by the client, but it does not compare or retain that Mode as the session policy,
and ServerHello does not echo or select it. A client/server Mode mismatch can
therefore authenticate and relay successfully. After authentication, the client
continues to use its local `mode`, while the server continues to use its local
`maverick.mode_default`. This is legacy compatibility behavior, not proof that
the peers agreed on one policy.

The five config-v2 axes remain requested, local policy. A parsed or projected
policy does not prove a peer-confirmed selection or a runtime-observed result.
A config-v2 policy-only projection does not require auth v3. Any capability that
claims both peers authenticated the same policy, that the server echoed or
selected it, or that policy and auth-version downgrade was prevented must wait
for auth v3 or an equivalent separately reviewed wire contract. N/N-1
negotiation is also outside this policy-only boundary.

Legacy Mode is compatibility metadata, not a sixth v2 policy axis:

- a v2 policy must not contain legacy `mode`;
- migration must not infer Mode from the five axes or reinterpret its wire byte;
- the first positive T010b projection preserves the source `Mode::Auto` and wire
  byte `0` only as separate internal legacy compatibility metadata; and
- that metadata does not claim that the server confirmed the Mode.

The first T010b projection requires a valid config-v1 client that meets
all of the following conditions.

- Legacy `Mode::Auto`
- H2 only, with no H3 attempt, fallback or inner TLS
- No explicit `advanced.udp_policy`
- `direct_to_maverick`
- Plain SNI
- Traffic shaping disabled
- No WebSocket, mixed TrustRoute, cross-boundary fallback or other mapping
  blocker

The projection returns this policy.

```yaml
version: 2
security:
  posture: standard
transport:
  strategy: h2
trust:
  route: direct_to_maverick
name_privacy:
  minimum: plain_sni
traffic_shaping:
  policy: disabled
```

The projection sets `transport.strategy: h2` to preserve v1 behavior even
if Auto eligibility changes later. The legacy Mode and the existing
auth v1 or v2 selection stay separate from this policy document.
The runtime's `advanced.auto_h3` selection remains a v1 decision.

Stable and Private Mode, complete server migration, WebSocket, mixed
TrustRoute, enabled shaping, and peer policy confirmation remain distinct typed
migration blockers. T010b must not collapse them into one generic readiness
result; this docs-only contract does not freeze their public Rust names.
The retired `advanced.experimental_h3` flag fails source validation first and
projects as `InvalidSourceConfig`. Fixed and automatic H3 also prevent
projection to H2. The [order of checks](#t010b-autoh2-client-policy-projection-foundation)
determines which reason is reported.

The only positive readiness label allowed by this contract is **client policy
projection ready**. It does not mean that a complete or runnable config-v2
client exists, that secrets or runtime settings migrated, that a server agreed
with the policy, that auth v3 exists, or that downgrade protection exists.

Existing auth v1/v2 wire bytes, MAC labels and field order, and configured auth
version selection remain unchanged. This contract authorizes no automatic auth
v2-to-v1 fallback and no automatic strict-to-legacy fallback.

The current direct-route exporter binding is an existing authentication input;
it is not a claim of complete RFC 9266 policy confirmation. A TLS-terminating
front cannot share one exporter across its two TLS connections. Inner
application-session authentication and per-flow MAC for that route remain later
work.

## Published N/N-1 direct-H2 compatibility contract

For this repository-local contract, N is the annotated local tag
`v1.2.0-beta.2`, tag object
`3a2f7409c3193d03349219b1f8c144d76db74d67`, direct commit
`6862a3004ec9c3b1e52fd03f71dc47b771564cc4`, package
`1.2.0-beta.2`. N-1 is the annotated local tag `v1.2.0-beta.1`, tag object
`71c1a5fdf0cf74aa1c9ee7dc3a578647fba8a720`, direct commit
`75b2a666f236043c3f3c611a9f2c3de8526c3171`, package
`1.2.0-beta.1`. An unpublished development tip is not N.

Run the complete local contract with:

```sh
./scripts/test-n-minus-one-compat.sh
```

The command disables Git replace objects for every source-identity operation.
It verifies each exact tag object, tag name, direct commit target, package
version, and lock, then archives the pinned commit rather than rereading a tag
ref. Private fixture tests prove that replace objects, a rebuilt tag, or a
nested tag cannot substitute the archived source. The command then builds four
historical CLI binaries offline: Beta.2 and Beta.1 with the default
browser-TLS/H2 feature set, and both again with `--no-default-features` for
rustls/H2. Build, version, and common-config preflights run before eight
same-version process controls. Only after those controls pass does the command
run eight cross-version cells: both client/server directions, auth v1 and auth
v2, on both TLS backends. Every cell starts real historical client and server
processes and requires exact TCP bytes to traverse SOCKS5 and direct H2 on
loopback.

This contract changes no protocol, config, authentication, frame,
stored-profile, or Profile URI version. It does not relax intentional
compatibility tightening: strict YAML and stored-profile rejection remain,
published Beta.1 flat profiles still require explicit migration, and a Beta.1
reader still rejects the new stored-profile envelope. It authorizes no
auth-version fallback.

A passing result proves only direct-H2 interoperability between processes built
offline from those exact local tag sources with the current local toolchain. It
does not verify historical published archives, H3 or H3 fallback, WebSocket,
provider-fronted behavior, a real provider or network, every platform, or a
product or Live result. A nonzero process case says only that the matrix did not
complete and compatibility was not established. It is not called an
incompatibility unless separate typed protocol evidence supports that narrower
conclusion.

### T010b Auto/H2 client policy projection foundation

`maverick_core::config::v2::project_v1_client_policy(&ClientConfig)` is the
only public T010b entry point. It returns a typed policy-only projection or a
typed, value-free blocker. It first applies canonical config-v1 client
validation. The retired `advanced.experimental_h3` flag fails that step.
For a valid input, the first applicable blocker wins.

| Order | Setting | Result |
|---|---|---|
| 1 | Stable or Private Mode | `StableMode` or `PrivateMode` |
| 2 | `advanced.end_to_end` | `EndToEndConfigured` |
| 3 | Explicit `advanced.udp_policy` | `UdpPolicyConfigured` |
| 4 | `advanced.quiche_h3` or `advanced.auto_h3` | `H3Configured` |
| 5 | WebSocket | `WebSocketConfigured` |
| 6 | TLS-terminating front | `TlsTerminatingFrontConfigured` |
| 7 | Enabled traffic shaping | `EnabledTrafficShaping` |

For example, a valid Auto Mode client with automatic H3 and
`native_required` UDP returns `UdpPolicyConfigured`. A blocker limits
this projection. It does not by itself invalidate a working v1 profile.

The successful result exposes only the five-axis `Policy`, the retained legacy
Mode, and whether a peer confirmed that Mode. For this first subset the retained
Mode is Auto, its existing `wire_id()` remains `0`, and peer confirmation is
always false. The wire byte has no separate stored or serialized copy, and
legacy Mode never enters Policy.

Valid direct-H2 channel-binding choices do not block projection.
They stay in the original configuration.
This API has no raw-YAML adapter or serializer and does not produce a complete
or runnable config-v2 client, server agreement, or runtime result.

### T012b-1 first transport-axis runtime consumer

The client default-transport selector consumes only the successful T010b
projection's explicit H2 transport axis. A projection blocker, invalid v1
source, or unsupported future transport axis uses the unchanged legacy v1
selector, preserving existing non-projected paths. This is not a complete
config-v2, trust, name-privacy, shaping, authentication, or runtime migration,
and it does not claim peer confirmation or connection success.

### T010a effective-behavior handoff

T010a must evaluate strictly valid v1 configuration before T009 freezes a
strict v2 DTO or parser. The evaluator is a pure function whose inputs are:

- a valid v1 `ClientConfig` or `ServerConfig`;
- the client or server role; and
- only the necessary compile-time capability facts.

It performs no network access, secret access, cooldown lookup, clock read, or
environment mutation. Because its configuration inputs are already parsed,
T010a freezes only effective behavior that can be derived objectively from the
current in-memory values and Mode. It does not recover field-presence
information or original syntax that v1 parsing and defaults have already
erased. Its output must report effective v1 behavior field by field, including:

- legacy Mode and its wire byte;
- carrier candidates and exact fallback conditions;
- TrustRoute and the current name-privacy fact;
- route-effective channel binding and auth selection;
- all shaping, padding, timing, batching, cover-traffic, and budget behavior;
  and
- a blocker for every behavior that cannot be proven to map without loss.

When the current v1 in-memory model still distinguishes two inputs, T010a must
preserve that distinction. When omission and an explicit default have already
collapsed to the same value, T010a reports the same effective behavior and
marks source provenance unavailable; it must not guess which syntax the user
wrote. A future v2 output may normalize that behavior into explicit five-axis
values, but it promises effective-behavior preservation rather than
byte-for-byte text or original source-intent preservation. If equivalence
cannot be proven field by field, T010a returns a review or migration blocker.

Source-level deterministic migration belongs to later T010b. YAML migration can
distinguish field presence only when it receives the original, strictly
validated representation or an equivalent duplicate-safe field-presence map.
SDK stored profiles, Profile URI, and values constructed through the public API
must each migrate only the information that boundary can actually express. An
API-created value without source provenance can guarantee effective-behavior
equivalence, but it must not invent an original intent. This contract does not
choose a data structure, parser, or migration algorithm for T010b.

A later v1-to-v2 round trip must preserve the information expressible at each
core YAML, SDK stored-profile, CLI/Profile URI, and public-API boundary, plus
effective behavior. If a boundary lacks information required for a lossless
migration, it returns a migration or review blocker. It does not promise to
recover unsaved data or original text. T012a and T009 implement no migration.
T009 freezes only the strict five-axis policy DTO and parser. T010b remains
later deterministic migration work.

## Canonical v1 YAML readers

`ClientConfig::from_yaml_str` and `ServerConfig::from_yaml_str` are the
canonical core readers. The CLI and SDK YAML entry points use these readers.
Each canonical reader first inspects the root `version` with one private,
duplicate-safe discriminator, then dispatches version `1` to the existing
strict v1 reader. Any other integer version returns a fixed
unsupported-version error before v1 deserialization. Missing, duplicate, or
non-integer version metadata and a non-mapping root fail closed without echoing
the untrusted version value. These canonical v1 readers do not accept config v2;
the independent `config::v2::Policy` parser validates policy only.

After version dispatch, the v1 reader still parses the original YAML. It
recursively rejects unknown mapping keys before validation or startup;
unknown keys are not an extension mechanism and are never corrected or allowed
to select a default silently.

Every documented v1 field and its existing default keeps the same meaning.
Adding a future field requires an explicit, versioned compatibility decision.
Stored-profile serialization is a separate boundary; this contract makes no
claim about stored-profile JSON.

### YAML parsing rules

All config readers use the safe-Rust `serde-saphyr` parser with one shared
setting set. It reads one document and follows these rules:

- Any repeated mapping key fails with a fixed `duplicate configuration key`
  error that gives the line and column but not the key. A repeated root
  `version` key remains invalid version metadata.
- Anchors and aliases resolve. A `<<` merge key is an ordinary key, so a
  canonical reader rejects it as unknown.
- Tags do not change a field's type. `!!binary` is not decoded into a string
  field, a `!!str` scalar is not accepted as a number, and other local tags are
  ignored.
- Booleans are `true` or `false` in any letter case. YAML 1.1 forms such as
  `yes`, `no`, `on`, and `off` are rejected.
- Integers accept decimal, `+`, `0x`, `0o`, and `_` separators. Leading-zero
  legacy octal, floats, exponents, negative values for unsigned fields, and
  overflow are rejected.
- A scalar is read by the field's type, so a quoted `"5000"` or `"true"` is
  accepted for a number or boolean field.
- An empty value or `null` for a section reads as `{}` and for a list reads as
  `[]`; for every defaulted section this equals omitting it. A string field
  does not accept an empty value or `null`.
- Parse errors give the line and column and never quote source lines.

These rules replaced `serde_yaml_ng` on 2026-10-14. Compared with it, quoted
numbers and booleans, `_` digit separators, any-case booleans, and empty or
`null` sections and lists are now accepted. Tagged scalars of another type and
empty or `null` string fields are now rejected.

## Stored client-profile JSON

The SDK fully understands and supports two usable stored-profile
representations: published Beta.1 flat JSON containing exactly its known fields
for explicit migration, and the current schema-1 envelope. This is an
intentional, observable compatibility tightening from the published Beta.1
reader. Exact known-field Beta.1 flat profiles remain readable and explicitly
migratable. A profile carrying extra mapping keys that the old reader accepted
and ignored is now intentionally rejected. Those extras were never preserved
by migration or rewriting and were never a supported extension mechanism.

At the `StoredClientProfile` deserialization boundary, every mapping node in
both supported representations recursively rejects unknown keys. Rejection uses
the fixed error `invalid stored client profile metadata`; an unknown key or
value is never treated as an extension, corrected, or echoed. When returned by
`serde_json::from_str`, this fixed text may be followed only by numeric line and
column coordinates added by `serde_json`.

Only a `StoredClientProfile` whose `compatibility_status()` is `Current` can be
serialized by that top-level type into a schema-1 envelope. A schema-1 profile
is rejected with `invalid stored client profile metadata` when channel binding
is disabled but required. Required binding also rejects the retired
`advanced.experimental_h3` setting and TLS-terminating fronting without
end-to-end protection, including the legacy fronting flag. The current
`quiche_h3` and `auto_h3` settings do not by themselves conflict with
required binding. Validate the rest of the configuration separately.
Legacy and unsupported schemas retain the existing current-schema-only
serialization error, and schema-1 metadata missing channel binding retains its
existing missing-data error. Legal `Current` envelope content and ordering are
unchanged.

`Current` describes stored-metadata compatibility only. It does not prove that
the complete client configuration or referenced secrets are valid, or that a
runtime connection will succeed. This top-level guard also cannot prevent a
caller from hand-writing equivalent JSON outside `StoredClientProfile`, and it
is not an atomic file-persistence guarantee. Direct top-level serialization of
contradictory metadata rejects before calling its writer, but an enclosing
serializer, a caller that truncates a file first, or a downstream writer failure
while serializing a legal profile can still leave partial or empty output.
Maverick does not currently provide an atomic stored-profile file API.

In 1.9.0, `StoredClientProfile::store_from_config`
writes each revision under fresh references, including when the display
name matches. Empty or whitespace-only names are rejected. Existing
schema-1 profiles with named slots remain readable. Custom stores must
use the returned references rather than reconstructing them from the
display name. Preserve both metadata and credentials across upgrades.
Use distinct revisions for new imports, resolve both slots on readback,
then durably save the new metadata before changing the selection. Keep
the original metadata and any external CA files for rollback. Store
failures can leave unused entries. Removing a selection grants no permission
to delete credentials. Handle retention explicitly in the storage host.

The schema-1 `experimental_h3` metadata field and its Serde shape remain
readable and writable. When it is `true`, `to_client_config` returns the fixed
config-v1 retirement error before reading any referenced profile secret.

The direct generic Serde behavior of the public nested SDK and core types is a
separate compatibility surface and is not the stored-profile reader. A future
stored-profile field requires an explicit stored-schema and reader
compatibility decision. An envelope declaring a newer schema can report typed
`UnsupportedSchema` only when its payload otherwise has the shape understood
by the current reader; a payload containing future-only fields can be rejected
during deserialization before that status is available.

## Profile URI v1 sharing and parser boundary

A v1 URI carries a limited endpoint and credential profile.
Export rejects automatic selection, fixed H3, explicit UDP policy, protected
H2, custom CA paths, nondefault key exchange or channel binding, enabled auth v2,
credential-rotation settings, enabled fronting/WebSocket routing, and a TLS
fingerprint different from this build's import default. These connection,
authentication and trust settings cannot be represented by v1; silently dropping
them could make a working configuration fail or change its requested policy.
The error identifies only the unsupported field and asks for YAML; it does not
print that field's value or a partial URI, including with `--include-secret`.

In source builds, v1 export and import with an output path require
a valid server address, nonzero remote port and usable certificate name.
A syntax-only preview still makes no claim about the remote service.

Supported v1 links retain their format and defaults. Local listeners, logging,
flow/time limits and shaping are still local settings and are not transferred;
use YAML when those must be preserved. Import uses the receiving build's defaults,
so a URI does not promise identical TLS behavior across different build variants.
Secret omission remains the export default, and secret-bearing QR export remains
rejected. Starting in 1.2.8, the CLI checks the finished link with the v1 reader
before printing it or rendering a QR code. The 16 KiB limit counts the
encoded link, including any requested secret. If the values cannot be
represented, transfer the private YAML instead.

In 1.2.4, inspect a link read from stdin with
`maverick config-uri import --uri - --dry-run`. A secret-free link is enough
for this local preview. Published 1.3.3 shows the endpoint, credential ID
and any configured certificate pin. The 1.4.0 CLI reports only
the presence of the credential ID, secret and pin. It still displays the
endpoint, tunnel path and any requested output path. Keep the preview
private. To check a planned file import, also pass
`--output client.yaml`. This validates the runnable configuration and requires
an existing parent directory and an unused destination. A real write still
depends on filesystem permissions and available space. Remove `--dry-run`
to create the private file.

With `--clipboard`, previews and failed imports leave the clipboard intact.
A successful file import attempts to clear the clipboard. Clear it yourself
after a preview if it contains a secret you no longer need.

The CLI Profile URI v1 reader accepts exactly these ten decoded query keys:
`server`, `name`, `path`, `mode`, `credential_id`, `secret`, `cert_pin`,
`experimental_h3`, `experimental_ech`, and `experimental_tun`. Their order is
arbitrary, but each key may appear at most once. Before reading any individual
field, the reader checks all decoded query pairs once. An unknown or duplicate
key fails with the fixed error `invalid profile URI query`; the error does not
echo the key, value, URI, endpoint, credential, secret, control characters, or
other untrusted content.

This is an intentional compatibility tightening. The older reader silently
ignored unknown query keys and used the first value of a repeated recognized
key. It now rejects both shapes. Unknown and duplicate keys were never a
supported extension mechanism, and the old reader did not preserve ignored
data. Legal v1 fields and field order, canonical serialization order,
materialization defaults, the secret-omission default, QR and clipboard safety
rules, the file-permission rule, and the overwrite rule remain unchanged.
`experimental_h3=false` retains its existing meaning. A `true` value returns
the fixed config-v1 retirement error before credential, secret, certificate, or
file materialization. Keeping the URI field does not make H3 runnable.

### Importing links created before the canonical v1 reader

Maverick 1.2.7 accepts the literal host and path `profile/v1` in
`maverick://profile/v1?...`. The scheme is case-insensitive. Paste a single
link on one line. Surrounding whitespace and blank lines are accepted.
Dot segments (including percent-encoded dots) and embedded raw control
characters such as tabs and carriage returns are rejected. Standard exported
1.2.6 links already use the canonical format.

For an older noncanonical link, use Maverick 1.2.6 to export again from
the original private client YAML:

```sh
maverick config-uri export --client client.yaml
```

The default export omits the secret. For a complete file import, transfer a
secret-bearing export privately. If only the old secret-bearing link is
available, import it with 1.2.6 to a new private YAML file first. This example
assumes the old and new executables are in separate directories and both
output paths are unused:

```sh
./old/maverick config-uri import --uri - --output recovered.yaml < private-profile.uri &&
./old/maverick config-uri export --client recovered.yaml --include-secret |
  ./new/maverick config-uri import --uri - --output client.yaml
```

Username, password, port and fragment delimiters are rejected in the outer
envelope, including empty values. Every query escape must contain two
hexadecimal digits and every decoded field must be valid UTF-8. Query values
retain form semantics for `+`, encoded `&` and `=`, and Unicode.

The normalized single URI accepted by the parser is limited to 16 KiB. The
exact limit is legal; one additional byte is rejected. This is a parser input
contract, not a claim that every upstream allocation is bounded: the stdin and
clipboard commands may already have read their payload into memory before this
check. This slice does not add field-specific or credential-specific limits and
does not rewrite clipboard process handling or stdin as a streaming reader.

Envelope errors include a fixed format or re-export hint when applicable.
Link parsing errors omit untrusted fields and credentials. Passing a link that
appears to contain credentials on the command line triggers the argv
warning even for some malformed inputs. Prefer stdin or the clipboard.

Through release 1.3.3 the CLI accepts only v1 links. The 1.4.0 CLI
dispatches [portable v2 links](#portable-client-handoff) to a separate reader.
Both readers write version 1 client YAML. Neither changes the stored SDK
profile schema, wire protocol or experimental Config v2 policy.
