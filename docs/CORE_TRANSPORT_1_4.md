# 1.4.0 transport decisions

The [1.4.0 measurements](LOCAL_VALIDATION.md#stable-140-measurements)
cover single files, bursts, memory, artificial delay and application
recovery. The [preview](LOCAL_VALIDATION.md#preview-transport-results)
used an earlier transport. Compare versions within a run only.

## Reuse

The H3 client could retain one encrypted connection for several TCP and
native UDP targets. Each request still needed its own authorization and
capacity checks. A single-stream peer required a fresh connection.
Setting the pool size to zero disabled reuse.

| Pool size | Created / reused for 50 requests | Median open, ms | Duplex burst, Gbit/s |
|---|---:|---:|---:|
| 0 | 50 / 0 | 0.927 | 4.44 |
| 1 | 1 / 49 | 0.426 | 6.25 |
| 2 | 1 / 49 | 0.440 | 6.23 |
| 4 | 1 / 49 | 0.440 | 5.88 |

One retained connection gave the best observed tradeoff. A larger limit
did not require the pool to create more connections. We kept one as the
default and retained the independent four-client check.

## Cost and scope

At the time of the comparison the preview and 1.4.0 reached 13.22 and
15.04 Gbit/s for uncapped H2 downloads. H3 download rose from 2.05 to
7.49 and upload from 2.79 to 10.50 Gbit/s. CPU seconds per GiB across
the matrix fell from 1.44 to 1.14 for H2 and from 6.29 to 1.92 for H3.
With a source cap of 2.5 Gbit/s, H3 and automatic selection reached
99.21% and 99.29% of the paired direct path.

Path discovery, bounded batches and fewer copies contributed to these
results. The 8,192-byte internal path limit did not change the application's
UDP limit. H3 receive credit could grow to 16 MiB per stream and 32 MiB
for the connection. Credit was allocated on demand.

See [native packages](LOCAL_VALIDATION.md#installed-packages-on-both-platforms)
for Linux queue drops at saturation and
[local acceptance](LOCAL_VALIDATION.md#stable-140-acceptance) for recovery.
The [release](releases/v1.4.0.md) remained experimental. No field results
can be inferred from loopback throughput.
