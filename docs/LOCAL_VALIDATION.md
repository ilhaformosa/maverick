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

## Optional client shaping

One 1 MiB echo per round, three rounds on each fixed carrier. The median
total time with client shaping enabled went from 1431.3 to 49.6 ms on H2
and from 1438.1 to 56.7 ms on H3 after the upload loop began collecting
more frames during the delay. The unshaped control medians for the two
builds were 7.8 / 4.5 ms (H2) and 17.1 / 14.7 ms (H3). All samples used
the corrected benchmark and 1 MiB stream cap. This verifies the cost of
sequential waiting. It does not demonstrate a privacy benefit.
