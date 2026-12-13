# Maverick Threat Model

Maverick is an experimental privacy proxy. This threat model describes
intended protections and their limits for owner-operated use.

## Field evidence

An earlier Beta pilot covered ordinary, non-sensitive browsing on an
owner-controlled client and server. Its evidence applies to that build and
network. Field acceptance for 1.2.0 was deferred. The [status record](STATUS.md)
identifies the scope of the pilot and the current release decision.

The current adversary model is an access-network observer that can:

- see endpoint IPs, connection timing, volume, and TLS metadata;
- block based on TLS/H2 fingerprint or endpoint reputation;
- connect to and actively probe a public server;
- reset, delay, or drop connections.

Evidence so far observes the behavior of one privately identified,
owner-controlled lawful restricted access network. It does not publish that
network's type or identity and does not name or claim resistance to a particular
country, firewall, provider, or censorship system.

## Intended Protections

On the direct path, Maverick is intended to provide:

- TLS 1.3 encryption between client and server;
- authenticated tunnel access using high-entropy credentials;
- replay resistance for captured authentication messages;
- browser-like client TLS/H2 behavior on supported default builds;
- on H2, fallback content instead of Maverick-specific unauthenticated errors;
- bounded parsers, flows, timeouts, and pre-auth work;
- redaction of credentials and payloads from ordinary logs;
- server egress defaults that reject common private and local address ranges.

An authorized Cloudflare-fronted evaluation may run only with Cloudflare Full
(strict), or equivalent origin-authenticated TLS, and H2-to-origin. It then uses
one encrypted connection from the client to Cloudflare and another from
Cloudflare to the origin. With only these two TLS connections the provider
can observe Maverick authentication and tunnel payloads. The optional
inner TLS layer described below changes this trust boundary.

The quiche H3 TCP/native UDP source path uses the same credential and target
policy, verified certificates and TLS exporter binding. The 1.2.0 packages
include H3; new direct configs use dual listeners and automatic selection.
Omitted settings in existing configs retain their earlier behavior. H3 has local and CI coverage. Its behavior on real networks remains
unverified. Each H3 request gets independent authentication, replay
protection, policy and resource checks. A rejected request is reset
without H2 fallback content. Reuse groups different targets on one
observable transport. They share congestion control, connection failure
and the outer TLS identity. Use separate client configurations for
separate identities. Browser fingerprint observations do not transfer
to H3. It does not support provider
fronting. Native UDP uses authenticated fixed-target datagrams with bounded
queues and existing egress/user limits. Automatic TCP selection permits H2 only
after a network failure before any peer response. New UDP sessions additionally
require `allow_reliable` and may use H2 after authenticated capability absence;
`native_required` never does. TLS, pin, protocol and authentication failures are
terminal. Both carriers verify the same origin
identity; live flows are never moved. Dual listeners share replay/admission
state. See [the protocol boundary](docs/NATIVE_UDP_AND_SELECTION.md).

## Origin-pinned Intermediary Protection

The explicitly configured origin-pinned H2 envelope places existing Maverick
authentication, proxy destinations and frames inside a separate TLS 1.3 session
whose private key remains at the origin. Outer TLS termination does not grant
access to this inner content. The client verifies CA, hostname and a separately
obtained origin pin; the endpoints use inner exporter binding without 0-RTT or
plaintext fallback. Historical unprotected provider modes do not inherit this
property. Intermediaries still see the origin ClientHello, timing and volume,
and can deny service. See [design and limits](docs/END_TO_END_PROTECTION.md).

## Explicit Non-Claims

Maverick does not currently protect against or prove:

- global traffic correlation;
- endpoint-IP blocking;
- all TLS, HTTP/2, timing, volume, DNS, or certificate side channels;
- exact equivalence to any browser version;
- a compromised client or server;
- a malicious server operator;
- destination-site browser fingerprinting;
- a TLS-terminating fronting provider observing legacy unprotected tunnel content;
- every active-probe strategy;
- anonymity or resistance to a named censorship system.

## Trust Boundaries

The client trusts the local user, the configured server, and its configured TLS
roots or certificate pin. The server trusts its local certificate/key files,
configured users, fallback content, and egress policy.

In the legacy provider-terminated configuration, the provider can observe
Maverick authentication and tunnel payloads. With [origin-pinned inner
TLS](#origin-pinned-intermediary-protection), the provider still sees
connection metadata and can interrupt service. See [who can see
what](README.md#who-can-see-what). Any provider evaluation requires
separate owner authorization as described in [STATUS.md](STATUS.md).

## Safety Boundary

Repository-local tests use `127.0.0.1` and OS-assigned ephemeral ports. They do
not change system proxy, DNS, routes, firewall, VPN, interfaces, or network
services. Real-network testing is limited to the private environment and owner
authorization recorded in `STATUS.md`.

## Evidence Standard

Loopback tests show implementation behavior only. A real-network test record
must say:

- who consented to test;
- what user task was attempted;
- what client/server artifact was used;
- what network observations were available;
- what failed or remained unknown;
- whether any system network settings were changed.

One successful evaluation remains one observation, not a universal security
claim.
