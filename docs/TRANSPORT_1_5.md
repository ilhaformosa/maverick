# 1.5.0 transport and resource measurements

The [local comparison](LOCAL_VALIDATION.md#transport-efficiency-in-150)
used release builds on one host. Each rate is the median of nine
256 MiB measurements per direction. Duplex counts both directions.
The CPU column covers both endpoints over the full matrix of 8, 32, 128
and 256 MiB in three directions, summarized across three rounds.

| Path | Download Gbit/s | Upload Gbit/s | Duplex Gbit/s | CPU s/GiB |
|---|---:|---:|---:|---:|
| Direct alongside 1.4.0 | 49.91 | 48.16 | 52.40 | — |
| Direct alongside 1.5.0 | 50.47 | 48.27 | 52.81 | — |
| H2 1.4.0 | 18.47 | 17.49 | 18.10 | 0.952 |
| H2 1.5.0 | 18.29 | 19.61 | 19.03 | 0.886 |
| H3 1.4.0 | 8.84 | 12.21 | 10.14 | 1.699 |
| H3 1.5.0 | 13.34 | 15.40 | 14.17 | 1.157 |
| Automatic 1.4.0 | 8.85 | 12.08 | 10.27 | 1.691 |
| Automatic 1.5.0 | 13.26 | 15.38 | 14.15 | 1.161 |

H2 download did not improve in this comparison. The long browser-profile
H2 download reached 17.80 Gbit/s at 4 GiB. The 1 GiB download used
0.48 and 0.49 CPU seconds per GiB at the client and server. H3 reached
13.33 Gbit/s at 4 GiB. See [matched results](LOCAL_VALIDATION.md#matched-local-results-for-150)
for workload-specific limits.

The server added queue, native datagram and final connection counters.
Examine [Linux receive queues](LOCAL_VALIDATION.md#linux-kernel-queues)
separately from application-level loss. A packet accepted by the local
socket may still miss the target. The [sustained run](LOCAL_VALIDATION.md#sustained-traffic-in-the-150-acceptance-run)
counts short requests and recovery against verified long-stream bytes.
It cannot predict CPU on a lightly used single stream.

Keep the [installation results](LOCAL_VALIDATION.md#native-150-release-measurements)
separate from development builds. The [release notes](releases/v1.5.0.md)
describe upgrade and rollback.
