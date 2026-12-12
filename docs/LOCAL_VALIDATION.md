# Local measurement and recovery

These checks exercise loopback only. No system proxy, DNS, interface,
routing, VPN, firewall or network service changes are needed. Use a release
build for measurements. Tests create temporary credentials and certificates,
bind loopback on OS-assigned ports, and verify the payload at the endpoints.
Keep raw output private. The observations below are development evidence,
not a field qualification or a promise about Internet performance.

## Compare direct TCP and SOCKS

```sh
cargo build --locked --release -p maverick-cli --features experimental-h3
./target/release/maverick bench-local --bytes 1048576 --rounds 5 --concurrency 4
./target/release/maverick bench-local --bytes 1048576 --rounds 5 --concurrency 4 --quiche-h3
```

Run the same command with `--client-shaping` or `--server-shaping` to
isolate that endpoint. Use `--mode stable` for the shaping-disabled control.
This command measures fixed H2 or fixed H3 and never uses deployment YAML.

- Each round runs one direct and one proxied batch with the same number of
  flows. The first path alternates. The client stays alive across rounds,
  so H2 can reuse a connection. The first connection is included.
- For more than 1024 flows per path the default pause between rounds is
  25 ms times concurrency. `--pause-ms` overrides it. Pauses are excluded
  from batch throughput. At the first failed round both paths report their
  actual counts and failure classes, and the benchmark exits nonzero.
  Each pair of flows uses at least three local TCP connections. Consecutive
  bursts can temporarily consume the host's available ephemeral ports.
- Each flow starts its own clock immediately before opening TCP. Connect
  includes SOCKS negotiation and target admission on the proxy path.
  First byte runs from the same start through the first echoed byte.
  Transfer covers the interval after connect through verified echo.
  Total is connect plus transfer. First byte overlaps these intervals.
- Each distribution reports the arithmetic mean and nearest-rank p50, p95
  and p99 in milliseconds. Read the sample counts. At small sample sizes
  the reported tail can be a single observation.
- Echo MiB/s divides verified payload bytes, counted once per successful
  round trip, by the sum of batch wall times. This includes scheduling
  overhead. Failed flows are counted separately and cause a nonzero exit.
  Never divide batch time by concurrency to estimate individual latency.
- The old `overhead_ratio` and `maverick_socks_avg_per_flow_ms` mixed
  different time boundaries. Consumers should switch to the per-path
  distributions. `user-smoke` reports functional checks separately.

## Controlled delay

```sh
cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product delayed_path::compare_delayed_paths -- --ignored --exact --nocapture
```

Each sample starts fresh local client and server processes. A test-only relay
delays the encrypted traffic in both directions by half the selected RTT.
H3 delays complete UDP datagrams, including acknowledgments. H2 delays TLS
bytes between two local TCP sockets. TCP still acknowledges locally. The
H2 sample is useful for studying protocol round trips but cannot estimate
the relative performance of the two carriers on a real network.

- `MAVERICK_RTT_MS` selects a comma-separated sequence of 1–200 ms RTTs.
  Repeat an entry to take independent samples.
- `MAVERICK_DELAY_MIB` selects 1–8 MiB per direction, default 2. Each flow
  has a 30 second deadline. Use shorter transfers for very slow paths.
- `MAVERICK_DROP_EVERY` drops every Nth datagram across the two directions
  (N at least 20). Zero disables loss. Only H3 runs with injected loss.
  This is deterministic packet loss, not an Internet loss distribution.
- `MAVERICK_CANDIDATE_CLI` can select an absolute path to a trusted local
  binary. Both processes use that binary. Keep the measurement code fixed
  when comparing the same workload on different binaries.
- A one-byte signal after SOCKS admission starts the transfer. Timing ends
  after **both** endpoints check the byte count, content and EOF. The
  result includes startup of the data phase and uses decimal Mbit/s.
- After timing, the fixture reads `h3_packet_queue_drops` on the local
  server. A null value means the binary predates this counter. Zero does
  not rule out loss in the test relay, socket buffers or network.

## Window comparison

Development measurements from the same machine, with the unmodified
`f9f89416e0d2` binary as control. Only the flow-control caps changed in
the two comparison builds. Initial stream credit stayed at 64 KiB and
connection credit at 128 KiB. Each pair below is upload/download in Mbit/s,
one 2 MiB sample per direction, with no intentional packet loss.

| Injected RTT | Fixed 64 KiB | Up to 512 KiB | Up to 1 MiB |
|---:|---:|---:|---:|
| 20 ms | 12.05 / 11.64 | 56.89 / 50.70 | 64.38 / 79.31 |
| 50 ms | 5.79 / 5.42 | 27.28 / 23.80 | 30.03 / 26.13 |
| 100 ms | 3.10 / 2.91 | 14.58 / 12.86 | 17.93 / 17.20 |
| 200 ms | 1.55 / 1.48 | 7.65 / 6.69 | 8.43 / 7.27 |

For 8 MiB at 100 ms, three-sample medians were 17.70 / 16.97 Mbit/s
(512 KiB) and 29.06 / 27.15 Mbit/s (1 MiB). A 50 ms upload at 1 MiB
was unusually slow (12.65 Mbit/s). Three further samples ranged from
47.05 to 49.35 Mbit/s. These short runs do not establish tail reliability.

Use the 1 MiB stream and 2 MiB connection caps for development. The QUIC
library grows credit with consumption. More outstanding data can increase
memory use on busy connections. The initial allowance, the one-request
model, application channel limits, native UDP limits and transport selection
are unchanged.
This tests flow control, not the merits of a new automatic selection policy.

For a separate paced comparison, each build ran three 30 s H2 cycles and
three 90 s H3 cycles at 16 simultaneous flows, with short-flow churn and
restarts. Each verified 7200 MiB of bidirectional long-flow payload.
All twelve drain points reached zero active flows. File descriptor counts
after each drain stayed at 12 per process on H2 and 11 on H3. Maximum
sampled H3 client/server RSS was 25,712 / 24,176 KiB for the original
build and 24,832 / 23,664 KiB for the 1 MiB cap. These are samples on a
low-delay host. They do not bound worst-case memory on delayed links.

## Server receive bursts

With the 1 MiB stream cap in packaged revision `241f6f3`, three 8 MiB
uploads at 100 ms took very different amounts of time. Rates were 8.48,
7.59 and 32.21 Mbit/s. Downloads were 30.08, 31.45 and 30.08 Mbit/s.
No intentional loss was applied. A test build of that revision marked
the first full server receive queue in each process. Six runs per size
alternated ascending and descending order, with a fresh process per
direction. Every driver kept its 64-packet limit per receive turn.

| Queue capacity | Uploads with overflow | Upload min / median / max in Mbit/s | Downloads with overflow | Download median in Mbit/s |
|---:|---:|---:|---:|---:|
| 64 | 6/6 | 10.03 / 21.34 / 29.27 | 6/6 | 27.84 |
| 128 | 0/6 | 29.26 / 30.23 / 31.04 | 2/6 | 28.81 |
| 256 | 0/6 | 29.19 / 29.89 / 30.86 | 0/6 | 28.68 |

The development server allows 256 packets, the smallest tested capacity
without observed overflow in either direction. At the 1,350-byte packet
limit, a full queue can hold 337.5 KiB of payload per connection, up by
253.125 KiB, excluding metadata. It allocates payloads on arrival. The
shared listener still drops packets when full. The delay fixture can
release bursts together, so these counts describe this workload only.

## Optional client shaping

One 1 MiB echo per round, three rounds on each fixed carrier. The median
total time with client shaping enabled went from 1431.3 to 49.6 ms on H2
and from 1438.1 to 56.7 ms on H3 after the upload loop began collecting
more frames during the delay. The unshaped control medians for the two
builds were 7.8 / 4.5 ms (H2) and 17.1 / 14.7 ms (H3). All samples used
the corrected benchmark and 1 MiB stream cap. This verifies the cost of
sequential waiting. It does not demonstrate a privacy benefit.

## Many small transfers

The development build ran `bench-local --bytes 4096 --rounds 375 --concurrency 8`,
then the same command with `--quiche-h3`. Each row has 3,000 verified
transfers, with zero failures. Pauses between rounds were 200 ms. Times
are milliseconds. H2 can reuse the underlying TLS connection. H3 currently
opens one QUIC connection per flow. Both still authenticate every flow.

| Path | Connect p50 | First byte p50 | Total p50 | Total p95 | Total p99 |
|---|---:|---:|---:|---:|---:|
| Direct TCP with H2 run | 0.419 | 0.692 | 0.695 | 1.475 | 3.186 |
| SOCKS over H2 | 2.277 | 2.882 | 2.887 | 5.021 | 6.754 |
| Direct TCP with H3 run | 0.493 | 0.846 | 0.849 | 1.609 | 2.316 |
| SOCKS over H3 | 8.409 | 9.441 | 9.444 | 14.308 | 17.209 |

An earlier back-to-back run without pauses had 572 direct and 584
proxied failures in the second run. The host had 16,278 loopback TCP
sockets in TIME_WAIT and a 16,384-port dynamic range. This affected the
control as well. After the OS reclaimed ports normally, the paced run
above completed. Keep failures in the record and check both controls.
The samples share a host, run and connection pool. They cannot establish
a 99.9% field success rate. For many short TCP requests, fixed H2 is the
lower-cost option in this workload. Native UDP needs H3. The loopback
results alone do not justify changing automatic selection.

## Delayed transfers with injected loss

One verified 1 MiB upload and download per cell, in Mbit/s. Each column
uses a different `MAVERICK_DROP_EVERY` setting. Each row uses fixed H3.
All 30 transfers completed. The path-wide drop schedule includes handshake
and control traffic. Measured goodput still falls sharply with loss.

| RTT | Every 200th | Every 100th | Every 50th |
|---:|---:|---:|---:|
| 20 ms | 27.54 / 21.39 | 16.57 / 16.43 | 8.49 / 7.17 |
| 50 ms | 17.00 / 11.28 | 7.86 / 7.71 | 3.33 / 3.31 |
| 100 ms | 6.79 / 5.70 | 4.00 / 4.11 | 1.62 / 1.99 |
| 150 ms | 4.67 / 4.86 | 3.26 / 2.99 | 1.31 / 1.32 |
| 200 ms | 4.77 / 4.08 | 2.48 / 2.40 | 1.04 / 1.08 |

The last two RTTs were added with runtime `3eecabd`, using the same fixture.
A later result can exceed an earlier one. Each cell is a single pair.

## Choosing a path for TCP

```sh
cargo test --locked --release -p maverick-tests --features experimental-h3 \
  --test end_to_end route_comparison::same_workload_across_routes -- --ignored --exact --nocapture
```

Five release runs with the runtime from `3eecabd`. Each cell is the median
of five per-run statistics. A separate two-flow endurance test was active
on the same host. Do not compare the absolute numbers to other machines.

- First open includes process-local initialization. The order is fixed,
  and some initialization can be shared across paths. Next are 50 serial
  4 KiB downloads per route. Times below are in ms from the start of each
  connection. Reply means the first application byte.
- The remaining columns use Mbit/s. Each trial downloads 8 MiB in total
  as one file, four concurrent files, or one file from a source paced at
  100 Mbit/s. A run takes the median of five trials per case. Batch time
  includes local listener setup, connections, reads, content verification
  and shutdown. Source pacing leaves latency and congestion local.

| Route | First open | Open p50 | p95 | Reply p50 | p95 | One file | Four files | Paced |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Direct | 0.22 | 0.10 | 0.14 | 0.19 | 0.23 | 18946 | 23243 | 99.63 |
| TLS 1.3 | 1.63 | 0.75 | 0.99 | 0.94 | 1.27 | 7246 | 19335 | 99.34 |
| H2 | 7.67 | 0.54 | 1.11 | 0.84 | 1.56 | 8246 | 10487 | 99.44 |
| H3 | 3.44 | 1.23 | 2.50 | 1.49 | 3.06 | 1275 | 1267 | 99.08 |
| Automatic | 2.88 | 1.22 | 1.93 | 1.49 | 2.25 | 1220 | 1184 | 99.13 |
| Protected H2 | 11.79 | 0.51 | 1.20 | 0.69 | 1.66 | 6026 | 7399 | 99.36 |

The TLS control uses a fresh authenticated TLS 1.3 server connection to
a fixed local destination, with no resumption or client authentication.
Automatic used H3 on every connection to the H3-capable server. Protected
H2 used a local TLS-terminating intermediary with independent outer and
inner trust. The timing fixture turns off capture of the intermediary's
traffic. The separate protection tests retain capture and content checks.

The exploratory 85% of direct goodput goal was met for the paced source.
**No proxy path met it in the uncapped test.** H2 achieved about 44% of
the single-file direct result and H3 about 7%. H2 is a useful choice for
many small TCP requests or high-throughput local transfers. Fixed H3 can
reduce the first open cost here and supplies native UDP. Protected H2
serves a different trust requirement. Select it when an intermediary
terminates TLS. Use automatic when the pre-response H2 fallback is useful.
These tests cannot rank paths on the public Internet.

## Concurrent applications and recovery

```sh
cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product mixed_load::concurrent_applications -- --ignored --exact --nocapture
```

On each carrier a low-frequency HTTP CONNECT flow ran with 40 SOCKS flows
in batches of four, alternating 4 KiB and 1 MiB in each direction. All
41 had a verified reply. At the same time each UDP client sent 5,000
four-byte messages, ten per 10 ms tick. Both H2 reliable and H3 native
delivered all 5,000 to the target and returned all 5,000 to the application.
This was one low-delay run with no injected loss. Local queue counts do
not establish delivery by themselves.

Set `MAVERICK_MIXED_SECONDS` from 1 to 3600 for a longer run on each
carrier. The default is five seconds. The test offers 1,000 datagrams per
second, waits one extra second for replies and checks for invalid or
duplicate payloads. It verifies one persistent UDP admission and alternates
four concurrent small and large transfers twice per second. Report the
actual send time and both endpoints' counts, including any missing replies.

The Unix CLI integration tests also exercise the following cases on both
carriers. They use private files and only signal child processes they own.

- Suspend the client until the server releases the idle flow. Resume it,
  verify the old stream terminates and open fresh SOCKS and HTTP flows.
  This leaves the host awake and does not exercise device sleep.
- Change the server certificate and issuer at the same endpoint. With
  the correct new issuer but old leaf pin, a fresh connection must fail
  with the TLS category before reaching its target. Verify the matching
  client, restore the original server, and use the original client again.

### One changing path

The H3 integration suite also changes the minimum round-trip delay on
one established TCP flow from 20 to 100, 200 and 50 ms. The relay keeps
packet order. An older packet can delay a later one when the setting
decreases. During a one-second interruption the relay drops incoming
packets in both directions. Both endpoints have a distinct outstanding
byte. They must stay open without receiving that byte until forwarding
resumes. Check both bytes, another 256 KiB each way, a single server
admission and release of all reservations.

Ten repetitions on the installed development build `b18ecf9` dropped
four packets per interruption. Both bytes arrived 105–146 ms after
restoration, with a median of 113 ms. No server queue overflow was
observed. UDP endpoints stayed fixed. This does not exercise a change
of network interface or an IP address change.

### Concurrent delayed transfers

```sh
cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product delayed_path::compare_delayed_duplex -- --ignored --exact --nocapture
```

This test requires `ps` and `lsof`. At 100 ms injected RTT, one server
handles one or four independent clients. Each client has a dedicated
packet relay. The total payload is 16 MiB **each way** in both cases,
split evenly. All connections open before timing. Combined Mbit/s counts
both directions and ends after both endpoints verify all bytes and EOF.
The resource samples describe the server just before and after transfer.
Subtract cumulative CPU seconds. Resident memory samples cannot establish
a peak or a hard memory bound.

## Starter compatibility

Use a trusted local build of the previous full CLI. Set
`MAVERICK_BASELINE_CLI` to its absolute path, then run

```sh
cargo test --locked -p maverick-cli --features experimental-h3 --test config_handoff \
  portable_profile::starter_settings_match_full_templates -- --ignored --exact
```

Both generators create temporary client/server pairs. Check credential
agreement within each pair and compare all serialized settings with secrets
redacted. The development generator and unmodified 1.3.3 source build agreed
for H2, automatic and H3 with both permitted UDP policies, and protected
H2 with and without a separate CA file. A first comparison caught a
difference in the disabled intermediary's carrier. Keeping H2 explicit
restored parity without changing the defaults of older files.

The regular handoff suite checks the seven round trips and rejects changed
links, swapped credential files, incorrect CA files and existing outputs.
The CLI process tests use imported profiles, replacing only local client
listener settings after import. They exercise SOCKS, HTTP CONNECT and UDP
on all four routes. For this test, protected H2 terminates both TLS layers
at the local test origin. The separate intermediary tests cover forwarding.
Each pooled protected H2 connection holds two admission permits until
client shutdown. All counters must drain after shutdown.

## Replay cache cost

```sh
cargo test --release --locked -p maverick-tests --test replay_cost \
  replay_shard_cost -- --ignored --exact --nocapture
```

This measures only the post-authentication replay cache. One credential
shares one shard with a 120-second window and 16,384-entry limit. The test
advances a synthetic clock by one second per burst. It checks occupancy at
every step and records lock wait and insertion time during the last 30
of 150 bursts. The JSON arrays contain mean, median and p95 nanoseconds.
The table reports medians across five runs of the old and new code.

| Workers | Inserts per burst | Median insert before / after (ns) | Median lock wait before / after (ns) |
|---:|---:|---:|---:|
| 1 | 1 | 417 / 375 | 42 / 42 |
| 1 | 16 | 792 / 125 | 41 / 41 |
| 1 | 64 | 2541 / 125 | 41 / 41 |
| 1 | 128 | 5083 / 84 | 41 / 41 |
| 4 | 128 | 6459 / 125 | 20291 / 792 |

The original implementation traversed the shard on each insert. The new
one skips that traversal when the cutoff is unchanged. The first insertion
of each new second still pays for cleanup. At 128 inserts in one worker,
the first insert median was 22.2 µs before and 20.8 µs after. The window,
per-credential limits, per-shard limits and duplicate checks are unchanged.
Small differences at low rates can reflect timer granularity. These bursts
do not measure real arrival rates, TLS or complete connection latency.

## Independent SDK consumer

A separate Cargo workspace used the source of
[`connector_loopback`](../crates/maverick-sdk/examples/connector_loopback.rs)
as its application. Its only direct Maverick dependency was the SDK path.
It had its own lockfile, with all dependency versions drawn from the source
lockfile. Seven offline runs completed TCP and UDP transfers, including a
reply after upload shutdown and multiple UDP replies. Each observed one
TCP flow with reply and one persistent UDP session before shutdown.

| Build | Cases |
|---|---|
| No default features | H2 with reliable UDP |
| Browser TLS | H2 with reliable UDP |
| Full H3 | H2 with reliable UDP, fixed H3 with each policy, automatic with each policy |

This checks that the example works with a separate dependency graph. It
does not demonstrate integration into a third-party product. The long-lived
contract is limited to the [connector surface](INTEGRATION.md#connector-compatibility-boundary).

## Timeout checks

One accepted local TCP request gets one remote setup deadline. In a test
with 100 ms total and 65 ms already spent, target admission expired at
100–102 ms on the paused clock. With a shared H2 connection deliberately
stalled after transport setup, SOCKS, HTTP CONNECT and the connector
each reported `handshake_timeout`. HTTP returned 504. A separate silent
TLS service produced `proxy_timeout`. Authentication rejection, TLS pin
failure and flow limits have separate categories.

For an established, inactive flow, the idle timer no longer looks like
a successful H2 relay. A local CLI process and the SDK each recorded
one TCP admission, one local idle timeout, no reply and no open failure.
The H3 relay tests also check the typed timeout after progress stops.
