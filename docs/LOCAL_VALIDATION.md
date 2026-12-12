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
model, channel limits, native UDP limits and transport selection are unchanged.
This tests flow control, not the merits of a new automatic selection policy.

For a separate paced comparison, each build ran three 30 s H2 cycles and
three 90 s H3 cycles at 16 simultaneous flows, with short-flow churn and
restarts. Each verified 7200 MiB of bidirectional long-flow payload.
All twelve drain points reached zero active flows. File descriptor counts
after each drain stayed at 12 per process on H2 and 11 on H3. Maximum
sampled H3 client/server RSS was 25,712 / 24,176 KiB for the original
build and 24,832 / 23,664 KiB for the 1 MiB cap. These are samples on a
low-delay host. They do not bound worst-case memory on delayed links.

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
All 18 transfers completed. The path-wide drop schedule includes handshake
and control traffic. Measured goodput still falls sharply with loss.

| RTT | Every 200th | Every 100th | Every 50th |
|---:|---:|---:|---:|
| 20 ms | 27.54 / 21.39 | 16.57 / 16.43 | 8.49 / 7.17 |
| 50 ms | 17.00 / 11.28 | 7.86 / 7.71 | 3.33 / 3.31 |
| 100 ms | 6.79 / 5.70 | 4.00 / 4.11 | 1.62 / 1.99 |
