# Maverick 1.16.0 acceptance record

[Stable CLI downloads](https://github.com/ilhaformosa/maverick/releases/tag/v1.16.0) · [Release notes](releases/v1.16.0.md) · [Download manifest](releases/v1.16.0.manifest) · [Installation guide](https://github.com/ilhaformosa/maverick/blob/v1.16.0/docs/STABLE_START_HERE.txt)

This version lets an operator prepare independent access for another
device. It also gives SDK applications a way to wait for local shutdown
and fixes cases where a stopped client could hold a server slot.
Keep a known working setup and check a new application reply after an
upgrade. Never restore access that has been revoked.

**Heavy traffic still carries risk.** A Mac client using one UDP
receiver could transfer less data and wait longer for short requests
under load. Tests with different client and server versions also found
slow uploads. See [transfer order](#mac-transfer-order) and
[startup under pressure](#mac-startup-under-pressure). Maverick remains
experimental.

## Release identity

| Record | Identity |
|---|---|
| [PR #303](https://github.com/ilhaformosa/maverick/pull/303) and [product checks](https://github.com/ilhaformosa/maverick/actions/runs/52402091702) | [`6de076ebd2b584c4551335b8391db6f0d3df9607`](https://github.com/ilhaformosa/maverick/commit/6de076ebd2b584c4551335b8391db6f0d3df9607) |
| [First main run](https://github.com/ilhaformosa/maverick/actions/runs/52404691734) | [`c2e790491326095d832918e614a60002ad542ca6`](https://github.com/ilhaformosa/maverick/commit/c2e790491326095d832918e614a60002ad542ca6) |
| [Publication](https://github.com/ilhaformosa/maverick/actions/runs/52414122500) | Annotated tag `v1.16.0`, object `369cb2051cbcba51b255578e9910c95ca6f5c774` |

The two revisions had the same source tree. Both product workflows
passed on the first attempt. The archives identify their own revision.
The executable within each archive matched across the two builds.

Publication reused the two archives, two checksums and two CycloneDX
inventories from the qualifying main run. On December 29, 2026 (UTC),
the immutable release was Stable and Latest. All six public downloads
matched the qualified files byte for byte. GitHub's release statement
covered the tag object and the six asset digests. Each downloaded asset
also passed individual verification. The approval for the single commit
was removed and its absence confirmed.

Use a trusted checkout containing the [unsigned manifest](releases/v1.16.0.manifest)
added after publication. The tag itself predates this file.
[Check all three downloads](DEPLOYMENT.md#check-downloaded-files-before-extraction)
for your platform. The executable digests below refer to files inside
the archives. These checks establish the delivered file identities.
Build reproducibility remains unverified.

| Platform | Executable SHA-256 | Listed components | Dependency edges |
|---|---|---:|---:|
| Apple Silicon macOS | `5ab4c5a518329bbbd078157d8a393a9691dd07b3439cce5b3f6a03b52c58bc8e` | 178 | 412 |
| Linux x86-64 | `33add6f1f4a3ecc2f151f6fa51b6390a5aadb22eaf409a60ab0772a724ae8c0c` | 180 | 413 |

The component counts exclude each inventory's root application. After
matching the five workspace components across versions, both graphs
and all third-party component metadata agreed with 1.15.0.

## Dependency and code review

The [supply chain checks](https://github.com/ilhaformosa/maverick/actions/runs/52402091744)
covered five lockfiles and four dependency policies. The release job
refreshed RustSec at `488409539a41dad06af92ce9b896740d80d25e19`.
The workspace, upstream fixture, candidate fixture, fuzz and independent
consumer scans covered 295, 197, 63, 64 and 185 dependencies respectively.
The target inventory tests included 65 rejection cases. Both native
inventories passed the full dependency checks. A local reader initially
refused terminal escapes in a job log. The review extracted the required
fields from that same run with control sequences removed.

Rust, Swift and Actions analyses were reviewed at both exact revisions.
No code alerts remained open. The main review matched 22 earlier test
dispositions, five false positives and the existing credential output
decision. The Swift archive included all 32 required paths out of 42
Swift files. Seven test files and three tools were outside the archive.
Automated checks have limited coverage.

Use `gen-user --output` for a private file. For an existing private
pipe, `--stdout` makes the output choice explicit. Omitting both flags
still prints a credential. This behavior is deprecated. See
[credential precautions](../SECURITY.md#credentials-and-configs).

## Native package results

Each native job exercised 27 earlier Stable releases and 30 installation,
mixed-version, upgrade and restore cases per release. Both targets also
passed the separate Beta.4 rollback drill. Registration adds 1.16.0 as
the 28th baseline for subsequent jobs, bringing each target to 840 cases.
The original release qualification remains 810 cases per target.

The table includes both programs, repeated positions with the same
program, purposefully paused workloads and the eight Linux receiver
buffer controls. Each timed window includes 32 short TCP requests.
Missing counts numbered UDP messages for which the application never
observed a reply during the check. Late counts replies received over
100 ms after sending. A fresh pair checks a new TCP and UDP exchange.
Short requests that finished after the load interval can also be in
the last column. All short requests eventually completed.

| Native job | Installed | Windows | UDP sent | Missing | Late | Fresh pairs | Short TCP | After load | Over 100 ms |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| [Mac PR](https://github.com/ilhaformosa/maverick/actions/runs/52402091702/job/162092947647) | 810 | 51 | 747,000 | 0 | 0 | 57 | 1,632 | 0 | 5 |
| [Linux PR](https://github.com/ilhaformosa/maverick/actions/runs/52402091702/job/162092947536) | 810 | 92 | 1,391,000 | 378 | 0 | 101 | 2,944 | 0 | 0 |
| [Mac main](https://github.com/ilhaformosa/maverick/actions/runs/52404691734/job/162101734037) | 810 | 51 | 747,000 | 0 | 8,196 | 57 | 1,632 | 5 | 33 |
| [Linux main](https://github.com/ilhaformosa/maverick/actions/runs/52404691734/job/162101734069) | 810 | 92 | 1,391,000 | 13 | 0 | 101 | 2,944 | 0 | 0 |

On Linux, all 378 missing replies in 15 PR windows and 13 in one main
window matched drops reported by the receiving application's own
socket. The proxy had submitted every reply. The affected windows
used a single receiver reporting a 212,992-byte buffer. Most main
windows used a larger buffer. The difference in missing counts cannot
establish a version improvement. A fresh reply cannot repair an earlier
gap.

On Mac, a shared connection without deliberate pauses produced 1,290
late UDP replies and a 254 ms short request with 1.15.0 on main.
The other 6,906 late replies were in deliberate server pauses. In the
unpaused shared group the new program received all UDP replies on time,
but three short TCP requests finished after load in one window.

## Mac transfer order

The fixed H3 profile warms one pair of processes. Each of three rounds
downloads 64 MiB, uploads 64 MiB and transfers 64 MiB each way together.
For each program we divided the total verified bytes by total transfer
time. Second-round upload throughput was 23.12% lower on the PR
and 21.14% lower on main than with 1.15.0. Both endpoints together
used 18.28% and 20.83% more CPU time for that round. Seven of eight
adjacent comparisons were slower and all eight consumed more CPU.
Release approval was held for additional measurements.

[Study #304](https://github.com/ilhaformosa/maverick/pull/304)
ran the exact executable digests on [one additional Mac](https://github.com/ilhaformosa/maverick/actions/runs/52409835045/job/162118952828).
The study changed only the measurement and workflow code. It was closed
after review. Both versions ran in both orders, exchanged inner and
outer positions and ran against themselves. The study recorded 128
transfer order positions and 16 separate client and server combinations.
All 144 completed, accounting for 108 GiB of checked application data.
Each used one connection and 17 reuses. No packet queue drops were
reported in these profiles.

| Second upload, summed bytes over total time | Speed change | Combined endpoint CPU change |
|---|---:|---:|
| Original order, download first | +7.35% | −8.05% |
| Upload first in each round | −11.78% | −0.20% |

Each row has 16 adjacent comparisons across versions. The original
order did not reproduce the initial slowdown consistently. In the
upload-first order, one pair took about 37 and 160 ms. Removing the
pair would change the speed result to +0.67%. The table retains it.
With the previous client, changing only the server to 1.16.0 slowed
the second upload in all four combinations of positions. With the
new client the direction reversed. The mixed-version transfers
finished correctly. Their timing warrants further study.

## Mac startup under pressure

The same study recorded 192 additional cold startup windows with
16 duplex transfers, 32 short exchanges and 16,000 numbered UDP messages
per window. No deliberate pauses were used. The table compares only
the interleaved versions, with 16 windows and 512 short requests on
each side per row. Delivered bytes count verified blocks before the
1.4-second deadline. Unit CPU divides both endpoints' CPU time,
including recovery, by all verified bulk bytes including drain.
P95 and P99 measure application start to completion.

| Workload | Delivered bytes | Unit CPU | P95 | P99 | Over 100 ms, old → new |
|---|---:|---:|---:|---:|---:|
| Fixed H3, one receiver | −11.42% | +7.58% | +12.08% | +64.44% | 4 → 8 |
| Automatic, multiple receivers | +6.77% | −4.28% | +4.40% | +25.74% | 1 → 3 |
| Automatic, one receiver | −3.70% | +0.75% | −1.93% | +3.58% | 1 → 3 |

Fixed H3 with one receiver was slower in 13 of 16 adjacent comparisons.
The mean of the weakest upload in each window fell from 127.54 to
108.16 Mbps. Results remained adverse when omitting any one batch.
The three ordinary native jobs disagreed across program orders, and
same-program comparisons also showed large swings. For example, the
two position groups with 1.15.0 alone differed by 21.17% in transferred
bytes. These controls leave a real performance concern. They establish
neither the cause nor equivalent performance.

Across the full 192 windows, 4,294 of 3,072,000 UDP messages went
missing, all before the proxy's first receive counter in one 1.15.0
self-comparison. The system's receive-full count rose by the same
amount. Per-socket attribution was unavailable on Mac. The 1.16.0
program received all 1,536,000 replies at the application with 57
late replies. All windows completed the retained and fresh checks.
These observations cannot establish a reduction in loss from upgrading.

## Sustained load and recovery

A separate local release-profile build of the reviewed PR tree passed
the full sustained, mixed, recovery and idle check. It used synthetic
loopback traffic. Each row below reports verified long-flow bytes and
concurrent short flows. These local binaries were built separately
from the downloadable packages.

| Mode | Seconds | Long-flow MiB | Short flows |
|---|---:|---:|---:|
| Fixed H3 | 720 | 14,399.3125 | 2,880 |
| Automatic | 600 | 11,997.8125 | 2,400 |
| Fixed H2 | 360 | 7,200 | 1,440 |

Each of three separate mixed workloads verified 1,453 TCP replies,
normal relay endings and 180,000 UDP replies at the application.
Automatic mode exercised six failure probes. The check also completed
three recovery rounds and verified reuse after idle. Sustained CPU cost rose relative
to an earlier development run while the generator's pacing and CPU use
also changed. Additional local comparisons stopped because of other
activity. They yielded no valid matched positions. The sustained run
establishes functional coverage only.

## Independent client

The [independent application](../examples/connector-client/README.md)
was exported from the full main revision and again from the published
tag. Each used a fresh build directory, its own application lockfile
and the verified native 1.16.0 and 1.15.0 CLI servers. Both snapshots
passed the six transport and policy cases per server, the seven
restart checkpoints per server and the application's four unit tests.
The Linux variants job also checked the 1.15.0 application source
with the current SDK and application lockfile.

Keep the runtime alive while finishing required work. An early response
can precede completion of an upload. Use an application receipt and
wait for local shutdown with [the SDK](INTEGRATION.md#verify-from-a-separate-application).
A timeout leaves the connector closed and allows a later wait.

## Operational recovery and limits

The [client shutdown checks](https://github.com/ilhaformosa/maverick/pull/299)
covered cancellation after the upload ended and a silent target. A
normal TCP half-close still allows a later reply. On a server with
only one available connection, the old per-request client failed to
obtain a fresh reply on two immediate restarts. The changed client
received one on the first attempt in all six restart controls. This
does not guarantee recovery after a forced termination.

For device replacement, [remove old access](OPERATOR.md#remove-a-user-when-the-client-file-is-lost)
before preparing a new private handoff. If the final report fails after
a command wrote its files, keep those files unused and repeat the
operation in a fresh directory. Restoring an older executable must
preserve the revocation. Keep a service with no enabled accounts stopped.

Both native Mac jobs passed 75 tests against the corresponding verified
CLI. Maverick Menu is a separate local build. This release distributes
only the CLI. Testing used isolated loopback and hosted checks. Visible
desktop use, independent devices, real networks and multi-day operation
remain unverified. See [platform limits](releases/v1.16.0.md#limits)
before using a package.
