# Native UDP and new-connection selection

Date: 2026-11-10
Status: active implementation contract; current delivery state is in STATUS.md.
The latest owner decision supersedes earlier opt-in generation and TCP-only selection scope.

## Scope and defaults

The protocol defines authentication, authenticated capabilities and wire behavior.
The official client core/SDK owns default selection, reachability state and
session lifecycle. The server owns both listeners and target forwarding.
Integrators supply policy/UI; they do not need to reimplement these core rules.

The 1.2.0 packages include H2 and H3. New direct generation selects
client auto/server dual, with explicit `udp_policy: allow_reliable`; fixed H2
and fixed H3 remain options, and `native_required` may be selected explicitly.
New protected intermediary generation selects H2 and `allow_reliable`, requiring
owner-supplied origin identity. Existing YAML omission keeps its prior behavior:
H2 legacy UDP exchanges or H3 native datagrams according to the existing carrier.
No implicit migration of saved settings or weakening of protection is allowed.
Explicit UDP policy on a TLS-terminating intermediary requires inner origin
protection; only omitted policy retains the historical trusted-provider path.

The new optional `advanced.udp_policy` has two values:

| Mode | `native_required` | `allow_reliable` |
|---|---|---|
| Fixed H2 / protected H2 | Reject incompatible config | Fixed-target reliable H2 session |
| Fixed H3 | Native H3 only | Native H3 only (fixed carrier is respected) |
| Direct auto | H3 only; fail if unavailable | Prefer H3; eligible setup failures may select H2 |
| Omitted | Preserve the existing carrier's legacy behavior | Not an implicit policy value |

TLS-terminating H3 fronting, new relay/crypto architectures, Atlas work, IP-block
recovery, field trials and publication are excluded. Performance ranking is
frozen (no probing/scoring framework). Active-session migration and seamless
cross-carrier resumption are permanently excluded, with no future reservation.

## Reliable H2 UDP sessions

Keep legacy OpenUdp flags=0 unchanged for older configurations/peers. The new
fixed-target session uses OpenUdp flags=2 with the same address/port and empty
initial-data encoding as native UDP. Auth hello feature bit 62 advertises this
extension; the server selects only offered/supported bits and authenticates its
selection in the existing hello MAC. A missing capability is an explicit
unsupported result before sending an extension request or application data.

WindowUpdate flags=2 admits the target and carries a two-byte maximum payload.
UdpPacket flags=2 carries raw data for that fixed target, preserving empty
packets and packet boundaries. The limit is 65507 bytes (also bounded by the
negotiated frame limit); no fragmentation/reassembly is added. CloseFlow closes
the association. Invalid flags, flow IDs and payloads are protocol errors.

One admitted session holds one connected UDP socket and its user-flow permit.
Replies are accepted only from that target; arbitrary unsolicited UDP ingress
and SOCKS fragmentation are not implemented.
Upload/download run independently, retaining the source port and accepting
multiple replies without requiring another upload. Queues, SOCKS child count,
flow limits and timeouts reuse existing bounds. Target silence is valid and is
not evidence that the tunnel is unreachable. Idle retirement never replays a
packet or migrates a session. Reliable transport may delay later packets while
retransmitting earlier bytes; this is not native unreliable datagram delivery.

## Native UDP

Use the maintained quiche QUIC DATAGRAM implementation (RFC 9221) and HTTP/3
Datagram request association (RFC 9297). One authenticated H3 request owns one
fixed-target UDP association. The existing origin TLS, CA/hostname/pin checks,
auth v1/v2, replay checks, per-user admission and egress policy apply before
target traffic. TLS-terminating H3 intermediaries remain unsupported.

The reliable Maverick control stream uses OpenUdp with flags=1 and an OpenTcp
address/port payload whose initial_data is empty. This is distinct from legacy
H2 OpenUdp. WindowUpdate with flags=1 acknowledges admission and carries a
two-byte network-order maximum UDP payload. CloseFlow ends the association.
Errors never cause fallback to legacy UDP semantics.

A connection can carry concurrent TCP requests and several UDP sessions.
Each HTTP Datagram starts with the [Quarter Stream ID](https://www.rfc-editor.org/rfc/rfc9297.html#section-2.1),
a QUIC variable-length integer equal to the request stream ID divided by
four, then the unmodified payload. This is zero for the first request.
Deliver only to the matching admitted UDP stream. Do not store traffic
for future or closed streams. A malformed association prefix is a
connection error. Cancellation and queue pressure stay local to a stream.
Receive and send operate independently; target responses do not require a new
client packet. Queues are bounded. A full inbound handoff can drop
packets. When the server's reply queue fills, only that target's reply
task waits for space. The driver keeps servicing other requests and
control frames, and leaves outgoing datagrams queued until QUIC has
room. This does not guarantee delivery. Socket buffers can overflow,
oversized packets are dropped and lost datagrams are never retransmitted
at the application layer.
Payloads are capped at 1200 bytes and further limited by the peer and
validated path. Allow room for the association prefix. The first local
SOCKS packet and the first target reply can wait briefly for path
discovery. A small path can still exclude a full 1200-byte payload.
There is no fragmentation or reassembly.

On paths with a measured minimum round trip of 250 microseconds or less,
the H3 driver temporarily limits large stream writes while it waits for
acknowledgments. At a QUIC payload limit of 1,500 bytes or less it uses
a shorter write turn. On macOS and Linux, the same short turn applies
when an enabled native UDP session competes with other requests. On macOS
it also applies to connections sharing a server socket. A session change
does not extend a pending pause.

As of 1.6.2 the macOS client uses a 320 KiB ordinary upload turn
instead of 384 KiB. A timeout allows the next large write without
clearing the estimate of outstanding data. If at least one full turn is
still outstanding, that write uses the same shorter turn as competing
traffic. Feedback can release it early. Small writes and datagrams can
still proceed. The estimate uses connection-wide acknowledgments.
See the [controlled tests](TRANSPORT_1_6.md#udp-feedback) for
the burst, throughput and latency tradeoffs.

On a macOS client, several streams can have large bodies ready together.
The driver checks acknowledgments again during that round once its estimate
reaches 640 KiB. This is a checkpoint. A single write can cross it. When a
deadline expires with at least 320 KiB still outstanding, only one more
large write can pass before the next feedback check. If other writers had
to wait, the next round begins with the following stream. This preserves
the existing datagram semantics, per-request admission and queue limits.

In 1.7.0 both endpoints on macOS and Linux check for an increase in
round-trip time during contention. On a path that had feedback within
250 microseconds, a smoothed round trip over 3 ms on macOS or 9 ms
on Linux can hold large writes if native datagrams are queued or were
sent in the last 18 ms. One short turn can proceed at the 18 ms
deadline even if the delay persists. This does not delay ACK handling,
cancellation or small writes. The ordinary QUIC congestion window
still applies.

Linux rechecks acknowledgments during a shared turn in both directions
after 192 KiB of bulk writes, or 96 KiB during native UDP contention.
One write can cross the threshold. An expired pause permits progress
without counting a delayed acknowledgment twice. On these very fast
paths the Linux driver also checks for progress after 64 datagrams
have been sent without new acknowledged bytes. It leaves further
datagrams in their existing queues until feedback arrives or the
current 18 ms interval expires. Large stream writes can also wait.
No request gets a larger queue or a retry. The driver still services
input, control messages, cancellations and small writes. This can
reduce peak bulk throughput during contention. One request on a
connection retains the previous Linux scheduling behavior.

During contention the server on either platform can service one
admitted session with at least eight queued replies before preparing
more stream data. The macOS client can do the same for requests. This
keeps more space available in the upload queues when a busy client
gets little time to run. The driver rotates between sessions and
keeps control messages ahead of this work. Each batch takes up to
16 ready native datagrams on macOS and eight on other platforms.
There is no wait to fill a batch. Each payload still uses its own
HTTP datagram.

### macOS IPv4 server sockets

For fixed H3 and dual H2/H3 servers, the primary UDP socket binds first.
Before reporting readiness, the server briefly enables `SO_REUSEPORT`
to bind one more UDP socket to the same address and port. It turns reuse
off immediately. Failure to restore exclusivity on the primary aborts
startup. Another local process explicitly requesting reuse at the same
time could compete for encrypted packets. Do not run a competing service
on that port. No additional external port or firewall rule is needed.

The [batch sender](../crates/maverick-quiche/src/batch/peer.rs) selects
the peer and submits an encrypted batch under the existing sender lock.
Both sockets feed the same connection ID and source checks, per-connection
queue, TLS verification and request admission. The extra socket is shared
across all connections. It adds one descriptor, receive buffers and a
kernel socket queue. It does not multiply with the number of clients.
Late unreachable errors from a disconnected peer must leave the server
and other clients live. The primary path also handles setup failure of
the optional socket, path-size errors and ordinary single packets.
Linux and IPv6 keep the single listener.

A native-capable SOCKS5 association on macOS first requests 320 KiB of
receive space before announcing its address. If the OS refuses, it
requests 128 KiB and can try 208 KiB at eight simultaneous targets.
Linux starts at 128 KiB and can request 208 KiB at eight targets.
Pending targets count. Explicit H2 keeps its existing allowance.

At sixteen targets the native-capable Mac association can ask for
1 MiB. On refusal it tries 768 KiB and then 320 KiB until one succeeds.
Each target threshold triggers at most once, even as targets come and
go. The last fallback can repeat the initial size. The
[local input allowance](H3_RECOVERY.md#intake-before-the-first-read)
lasts until the association closes. Automatic selection may subsequently
use H2. The OS controls effective capacity. On Linux a reported limit
can include extra space for packet accounting.

The client also has an outer UDP socket for the H3 connection. On macOS,
when at least 16 requests are active there and native datagrams are
enabled on one of them, the client can request up to 2,560 KiB of
receive space instead of the usual 2 MiB. It tries once per qualifying
connection, preserves a larger existing allowance and continues with
the current one on refusal. The request only applies to that socket.
See the [return traffic study](H3_RECOVERY.md#return-traffic-on-a-busy-mac-connection).

On both platforms the SOCKS relay keeps a separate
[bounded queue per target](../CONFIG.md#local-connection-report).
If H3 is eligible, up to 256 small datagrams can wait locally through
admission or a stall. The byte budget is 150 KiB for native-only
targets and 2,096,224 bytes when reliable fallback is allowed.
See the [delayed admission comparison](H3_RECOVERY.md#when-a-native-target-opens-late).
The relay leaves packets there until its transport has room. When it takes a
native packet and at least 32 more are pending, it yields to other
ready work before sending. This limits bursts after a stalled reader
resumes. The QUIC queues and SDK's nonblocking send API are unchanged.

Starting with 1.6.1, each H3 request has 192 inbound native slots at
each endpoint, including requests reusing a connection. Delivery is
enabled only after admission. If the server cannot forward uploads
quickly enough, a full application queue drops additional datagrams and
increments `h3_inbound_datagram_drops`. If the client cannot consume
replies, check `h3_datagrams.inbound_datagram_drops`. Other requests
keep their own capacity. A full receive queue holds at most 225 KiB of
application payload. Both send queues and the internal QUIC queues
remain at 64. See [controlled tests](LOCAL_VALIDATION.md#server-upload-delivery).

If a larger, previously usable packet size stops working before discovery
finishes, two probe timeouts without further acknowledgments can trigger
temporary recovery at 1,200 bytes. The application payload limit reflects
this smaller size minus framing overhead. The driver still permits path
probes and rechecks the result once discovery completes. The available
payload can increase again on the same connection.

A single encrypted packet can carry several HTTP datagrams. After
processing an outer packet, the driver returns to request handling if
at least 16 of the 64 receive slots are occupied. It keeps the unprocessed
part of the current batch in order. The application gets a scheduling
opportunity after a dense delivery. A blocked consumer cannot hold up
all requests on that connection. Compare [both endpoint reports](../CONFIG.md#local-connection-report)
after the connection ends, including the counters for unread and evicted
datagrams. The [pressure tests](TRANSPORT_1_6.md) also count replies
delivered to the application.

SOCKS UDP owns a bounded set of fixed-target children. Each child keeps one
connected target socket and its existing user-flow permit; extra local children
also consume the existing client flow budget. Closing the SOCKS control channel
cancels the children. No task is created per packet. Resolved destinations are
checked against egress policy before target sockets open; replies come only
from the connected peer.

### When a native UDP reply is missing

For a SOCKS5 exchange that expects a reply, check the exact message at
the target and at the receiving application. A timeout alone leaves
both questions open. In an isolated run, compare the changes in the
[server metrics](../CONFIG.md#metrics) with the client's
[final report](../CONFIG.md#local-connection-report).

* If the target saw nothing, check `udp.oversize` on the client.
  Admission can succeed before discovery finds room for the first
  payload. The server's `h3_to_target` counts successful socket writes.
* If the target replied, check `h3_from_target` for a server read and
  `h3_outbound_datagram_drops` for a rejected submission. The return
  path can have a different size limit.
* If `udp.target_replies` and `udp.delivered_to_socket` both increased,
  check the application's own reads and socket drops. During bursts,
  keep reading promptly and check the effective receive buffer on that
  socket. The [Linux results](ACCEPTANCE_1_16.md#native-package-results)
  include missing replies after successful local sends.

These counters cover multiple exchanges. With concurrent traffic, match
message numbers at both ends before assigning a loss to a specific hop.
A later reply to a different request cannot fill the gap.

### After idle or cancellation

On a persistent SOCKS association, the same destination can be used
again while its old session closes. Packets still in the per-target
queue keep their order and limits. A fresh session must obtain admission
before it can forward them. Other destinations can keep moving. Neither
a timeout nor a replacement authorizes replay of submitted data.

The H2 server watches for a stream reset while waiting for a DNS,
single-packet UDP or legacy association response. On reset it stops
waiting and releases the user slot. A request body that ends normally
can still receive a reply. If the client goes silent without a reset,
the configured deadlines still apply. A client that needs to know
whether a datagram arrived must check at the receiving application.

## Dual listeners and selection

A dual server binds TCP/H2 and UDP/H3 at the same configured port and uses the
same certificate, credential store, replay state and user/admission policies.
Both listeners must bind successfully before readiness is reported;
shutdown stops both. Dual mode does not combine protected intermediary H2 with
an H3 trust route. Those remain separate configurations.

Automatic selection applies only to new direct connections/sessions. The shared
client pool prefers H3 with at most one second or half the total setup deadline.
A silent reused connection may be replaced once on H3 within the original
deadline, before any target frame, application bytes or peer response.
Only a typed network-unavailable result before any peer response permits H2
selection for TCP. UDP additionally requires `allow_reliable`; it may also
select H2 after authenticated setup establishes that native datagram capability
is unavailable, before any application packet is accepted for sending.

Certificate, hostname, pin, authentication, malformed protocol, target rejection
and admission errors are terminal. Generic/partial-handshake timeouts are not
permission to fall back. Each alternative performs full identity/auth checks.
A 30-second reachability avoidance cache is shared by TCP and eligible UDP
opens; a later new open retries after expiry. Native-required UDP never chooses
H2. There is no background probing or performance ranking. Returned sessions
retain their carrier. Send failure or a silent UDP target never triggers carrier
selection or automatic replay. Protected H2 never enters a direct/H3 fallback.

## Acceptance

- Generated relay configs retain origin trust and cannot omit the required pin.
- Real native UDP verifies multiple responses, concurrent targets, empty and
  oversized datagrams, loss/reordering, admission, cancellation and cleanup.
- Authentication, certificate/pin and egress failures never reach targets.
- Dual startup is atomic; both endpoints stop and can reuse the same port.
- New TCP connections select H3 when available and H2 on bounded reachability
  failure; TLS/auth failures contact no H2 fallback. Existing flows continue
  while later connections select independently.
- Reliable H2 UDP verifies stable target/source port, continuous upload without
  replies, multiple independent responses, empty/large/oversize packets,
  concurrent targets, bounded admission and stop/idle/drop cleanup.
- Policy tests cover native-required rejection, eligible reliable selection,
  shared reachability avoidance/retry, missing capability, malformed protocol,
  target silence, no payload replay and security failures with no fallback.
- SDK calls, protected H2, generated defaults, old-config omission, full-package
  build identity and published rollback partner compatibility remain covered.
- Default/rustls/H3, retained candidate, dependency, native artifact/rollback
  and code-scanning checks remain enabled. No field or performance claim follows
  merely from local success.

References: [QUIC DATAGRAM](https://www.rfc-editor.org/rfc/rfc9221.html),
[HTTP Datagrams](https://www.rfc-editor.org/rfc/rfc9297.html).
