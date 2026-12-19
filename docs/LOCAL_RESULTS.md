# Local validation through the 1.4.0 preview

These are historical development measurements. See the
[current local checks](LOCAL_VALIDATION.md) and [quick start](QUICKSTART.md)
for the current release. No credentials or external servers are needed
for the built-in smoke check.

## Transport

The [preview comparison](LOCAL_VALIDATION.md#preview-transport-results)
paired development revisions `0fd8152` and `f92d55b`, alternating order
over three rounds. The 1,152 timed transfers and 48 first downloads
checked contents and end of stream. Rates below are medians of nine
256 MiB transfers in Gbit/s. Duplex counts both directions.

| Path | Download | Upload | Duplex | Endpoint CPU s/GiB |
|---|---:|---:|---:|---:|
| Direct | 48.94 → 48.73 | 47.57 → 47.05 | 51.77 → 51.44 | — |
| H2 | 13.17 → 13.61 | 12.56 → 13.02 | 13.73 → 13.30 | 1.60 → 1.44 |
| H3 | 1.99 → 2.02 | 1.81 → 2.97 | 2.02 → 2.44 | 12.21 → 6.14 |
| Automatic | 1.96 → 2.01 | 1.77 → 2.89 | 2.01 → 2.45 | 12.28 → 6.16 |

At 2.5 Gbit/s, the new H2, H3 and automatic paths delivered 99.51%,
75.96% and 80.46% of paired direct downloads. At 1 Gbit/s each reached
at least 99.73%. See [file transfers](LOCAL_VALIDATION.md#matched-file-transfers),
[delay](LOCAL_VALIDATION.md#controlled-delay) and
[bursts](LOCAL_VALIDATION.md#server-receive-bursts) for the other workloads.

## Recovery and handoff

The [stop record](LOCAL_VALIDATION.md#owner-requested-stop) identifies
partial runs. Keep their observations separate from
[completed recovery checks](LOCAL_VALIDATION.md#combined-local-acceptance).
The preview exercised template generation, private portable profiles,
software QR decoding, credential matching and restoration. Local checks
cannot establish that a new user can scan a code on another device or
that a real path will deliver packets reliably.

For subsequent decisions see [1.4.0](CORE_TRANSPORT_1_4.md),
[1.5.0](TRANSPORT_1_5.md), [1.6.x](TRANSPORT_1_6.md) and
[1.7.0](TRANSPORT_1_7.md).
