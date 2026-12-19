# Maverick 1.7.0 transport measurements

[Release](releases/v1.7.0.md) · [Reproduction](LOCAL_VALIDATION.md#comparing-programs-on-a-shared-machine) · [Recovery and packaging](LOCAL_VALIDATION.md#macos-h3-server-in-170)

The package improved long downloads on Apple Silicon loopback. The
application received all shared candidate replies in four native jobs.
Some replies were late. Sustained CPU exceeded the targets. No
independent device or field path was involved.

## Workload comparisons

The control was the verified 1.6.2 package. Rates count payload delivered
and checked by the application. Each transfer used one application
connection. A warmed outer transport could serve subsequent requests.
The 64 MiB tests used the installation harness. Longer transfers used
the optimized harness. Four blocks ran ABBA, BAAB, BAAB and ABBA, with
the same route order within each block. Each block gives two adjacent
pairs. Changes below are medians of within-pair changes.

| Download | H2 Gbit/s | H2 change | Faster pairs | H3 Gbit/s | H3 change | Faster pairs |
|---|---:|---:|---:|---:|---:|---:|
| 64 MiB | 19.80 → 20.43 | +3.83% | 6/8 | 14.40 → 16.73 | +16.90% | 8/8 |
| 1 GiB | 18.72 → 19.62 | +4.80% | 8/8 | 14.13 → 16.29 | +15.81% | 8/8 |
| 4 GiB | 19.71 → 20.44 | +3.78% | 8/8 | 14.64 → 17.29 | +18.59% | 8/8 |
| 256 MiB file | 19.11 → 20.22 | +6.24% | 7/8 | 15.25 → 18.21 | +19.61% | 8/8 |

H2 repeat variation at 64 MiB reached 6.77%. On two hosted macOS jobs
H2 download fell about 22% in that workload. Neither job established
the cause. The 4 GiB H2 changes ranged from +2.39% to +5.65%. Combined
CPU seconds per GiB fell from 0.843 to 0.828 for H2 and from 1.109 to
0.909 for H3. The H3 server fell from 0.585 to 0.448.

In memory at 4 GiB, H2 and H3 reached 39.57% and 33.71% of paired
direct downloads. At source caps of 2.5, 5 and 10 Gbit/s, each reached
over 99% of matched direct speed. File timing included source reads,
destination writes and sync. Full readback checked contents and order
after timing. OS caching was allowed. H2 file throughput reached 58.33%
of paired direct, H3 reached 52.52%. Direct file repeat variation reached
12.51%. H2 gained speed in all four blocks but its direct share fell in two.

## Where the time went

On the tested CLI configuration each endpoint used one network worker.
The packaged H2 client and server used about 0.419 and 0.407 CPU seconds
per GiB at 4 GiB. At 51.25 Gbit/s direct, reaching half of direct on
one fully occupied core per endpoint would require at most 0.335 seconds
per GiB on **each** side. At 85% the budget falls to 0.197. Scheduling
and waiting consume part of that budget.

The client checked ordinary response headers, retained up to sixteen
fragments covering four messages and returned flow credit before
suspension. Partial writes resumed at the first unwritten byte. A
truncated response became an error. The server retained the 128 KiB
handoff. A simple write buffer cost about 16% throughput. Separate
write threads on both ends reduced browser-profile throughput 26.8%
and raised CPU 75.5%. A fixed socket receive buffer also traded away
automatic window growth. Neither became a default.

Raw HTTP/2 and framed HTTP/2 changed rank with local write aggregation.
For one 1 GiB worker-thread comparison with a 128 KiB write buffer the
browser-profile rates were 19.00 and 17.90 Gbit/s, with 0.845 and 0.951
CPU seconds/GiB. On the calling thread with direct writes the rates were
13.11 and 21.10. Framing changed system call counts too. Subtracting
these rates would not isolate protocol overhead. Profile-guided builds
gave uncertain H2 gains. Full link-time optimization lost throughput
on rustls. The release kept the normal build settings.

## Sustained load

Use the last combined candidate run here. Each mode exercised 16 duplex
flows at about 20 MiB/s total and four short requests a second. The CPU
numerator includes both proxies from initial setup through cancellation,
recovery and drain. Only verified long-stream data is in the denominator.
Interior thirds use started bytes and omit setup and the outer intervals.

| Mode | Long MiB | Short requests | CPU ms/MiB | Early / middle / late | Sampled combined peak MiB |
|---|---:|---:|---:|---|---:|
| H2 | 7,200 | 1,440 | 6.188 | 5.85 / 6.69 / 6.38 | 38.02 |
| H3 | 14,400 | 2,880 | 9.605 | 8.74 / 9.37 / 10.84 | 44.08 |
| Automatic | 12,000 | 2,400 | 9.311 | 8.78 / 9.19 / 10.03 | 44.56 |

Automatic selection admitted 2,430 H3 requests including recovery.
All modes returned to baseline descriptor counts. Two combined runs
with unchanged H2 code cost 5.515 and 6.188 ms/MiB. The writes formed
46.1 and 53.7 groups/s, counting gaps above 1.5 ms. Groups only describe
the generator. In a separate 30-second fixed comparison against 1.6.2,
four H2 blocks gave a median change of −0.01%, H3 −12.27%. Natural
cadence gave two H2 blocks at −7.54% with 12.93% repeat variation.

## UDP and overload

With at least 45 ms for recovery between scheduled pauses, the local
candidate received 160,000 of 160,000 replies in the standard cases.
Stopping for 60 ms every 71 ms reduced delivery to about 99.74%.
Check both elapsed time from actual submission and from scheduled
submission. A sender that catches up can still deliver a late reply.

### Generator memory

The test senders share a fixed memory budget. See
[the first comparison](LOCAL_VALIDATION.md#first-170-native-comparison)
for the original incomplete windows, memory observations and limits.

### Linux progress

The Linux endpoints recheck acknowledgments and stream progress during
large writes. The comparison checks application delivery, server queues
and attributable socket drops separately. See
[Linux observations](LOCAL_VALIDATION.md#first-170-native-comparison).

### Pause timing

Scheduling delayed some stop and resume operations. The jobs retain the
actual interruption durations and the recovery interval. See
[interruption timing](LOCAL_VALIDATION.md#timing-the-server-interruptions).

### Shared client queues

With less execution time for the local client, the ingress queue could
fill while the server queue stayed empty. A backlogged native upload
can send one ready batch before a bulk write. See
[queue counts and combined acceptance](LOCAL_VALIDATION.md#shared-client-queues)
and [the macOS socket change](NATIVE_UDP_AND_SELECTION.md#macos-ipv4-server-sockets).

## Package qualification

The [PR](https://github.com/ilhaformosa/maverick/pull/194) and main
passed 540 compatibility, upgrade and recovery cases per platform.
In these package tests the one- and four-client cases delivered 7,000
replies per version. The shared cases used 16 targets per connection.
Each shared column gives received / over 100 ms from actual send /
over 100 ms from scheduled send. Late counts overlap. Up to 352 short
requests could finish inside the eleven windows. Drops are client /
server / attributable kernel drops. macOS lacks the per-socket figure.

| Job and package | Shared, no pause | Shared, paused | In-window short requests | Drops |
|---|---:|---:|---:|---:|
| [PR Linux](https://github.com/ilhaformosa/maverick/actions/runs/50444402593/job/155648046068) 1.6.2 | 48,000 / 0 / 0 | 125,553 / 27,404 / 27,575 | 339 | 0 / 4,181 / 225 |
| [PR Linux](https://github.com/ilhaformosa/maverick/actions/runs/50444402593/job/155648046068) 1.7.0 | 48,000 / 0 / 0 | 128,000 / 121 / 137 | 352 | 0 / 0 / 0 |
| [PR macOS](https://github.com/ilhaformosa/maverick/actions/runs/50444402593/job/155648046025) 1.6.2 | 47,930 / 1,012 / 1,026 | 127,524 / 9,246 / 9,914 | 271 | 16 / 0 / — |
| [PR macOS](https://github.com/ilhaformosa/maverick/actions/runs/50444402593/job/155648046025) 1.7.0 | 48,000 / 0 / 0 | 128,000 / 0 / 141 | 327 | 0 / 0 / — |
| [Main Linux](https://github.com/ilhaformosa/maverick/actions/runs/50446438107/job/155654499910) 1.6.2 | 47,996 / 0 / 0 | 126,875 / 109 / 163 | 352 | 0 / 1,076 / 245 |
| [Main Linux](https://github.com/ilhaformosa/maverick/actions/runs/50446438107/job/155654499910) 1.7.0 | 48,000 / 0 / 0 | 128,000 / 0 / 0 | 352 | 0 / 0 / 0 |
| [Main macOS](https://github.com/ilhaformosa/maverick/actions/runs/50446438107/job/155654499928) 1.6.2 | 47,418 / 12,024 / 12,411 | 127,469 / 286 / 306 | 331 | 0 / 4 / — |
| [Main macOS](https://github.com/ilhaformosa/maverick/actions/runs/50446438107/job/155654499928) 1.7.0 | 48,000 / 0 / 0 | 128,000 / 4,088 / 4,143 | 352 | 0 / 0 / — |

The main macOS run had 4,066 late replies in a single shared window,
with a longest measured stop of 86.35 ms for a requested 20 ms. The
[six verified files](releases/v1.7.0.manifest), [native checks and
recovery](LOCAL_VALIDATION.md#published-170-packages) apply only to
this release. No run covered hardware sleep or long-term field use.
