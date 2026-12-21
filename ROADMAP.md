# Maverick Roadmap

Date: 2026-12-21

[STATUS.md](STATUS.md) records current capabilities and evidence. This file
contains the execution order, not a second history of completed pull requests.

## Product priorities

1. Connect the local checks and private comparisons to the Mac client.
   Keep a recoverable profile library with explicit revisions and
   distinct records of selection and successful use. Exercise the real
   app with temporary profiles and application-specific proxy settings.
2. Make offline operator preparation, preflight, credential handoff
   and recovery usable without a running server. Keep original files.
3. Account for missed and delayed packets on a shared H3 connection,
   including progress of short TCP requests. Require a reproducible
   cause before changing the transport.
4. Exercise an independent Rust consumer from a release snapshot.
   Preserve source compatibility and keep experiments separate.
5. Qualify a combined user milestone, including local desktop upgrades,
   native installations, historical recovery and release verification.

Keep CI timing and user documentation current throughout. No change to
host networking, public desktop distribution or field testing is planned.

## After 1.9.0

1. Maintain the [client journey](docs/LOCAL_VALIDATION.md#first-use-recovery-and-independent-clients-in-190)
   and the [independent Rust consumer](examples/connector-client/README.md).
   Prioritize reproducible setup failures, unclear status and recovery gaps.
2. Keep app and core versions separate. Check the Mac client against the
   verified packaged CLI. Preserve explicit proxy scope and passive
   observations. Independent usability, field trials and public desktop
   distribution need additional evidence or a separate decision.
3. Review the time spent on native builds and historical comparisons.
   Retain verified downloads, separate test processes and all recovery
   cases. Avoid overlapping load comparisons with builds.

## Ongoing transport checks

Use [1.9.0](docs/releases/v1.9.0.manifest) as the packaged control.
Keep the [comparison methods](docs/LOCAL_VALIDATION.md#comparing-programs-on-a-shared-machine)
and [results by workload](docs/TRANSPORT_1_8.md) together. The
[follow-up study](docs/TRANSPORT_COSTS.md) closes the current round
of broad performance experiments. Prioritize reproducible reliability
issues and normal maintenance. Reopen a transport change when a
specific mechanism can reduce work on the complete path.

1. Start with [same-program variation](docs/LOCAL_VALIDATION.md#reading-a-comparison).
   Check the delivery path, generator timing and host references before
   assigning a change to a version. Keep both native roles symmetric.
   Separate the cost of elapsed time, transfer volume, active streams and
   new requests. Prioritize measured per-event and per-byte costs.
2. For changes to shared H3, inspect both late replies and losses at
   each handoff. Preserve bounded queues, short-request progress, the
   single-connection comparison and the independent four-client test.
3. For CPU or throughput work, compare the two endpoints at matched
   pacing. Report files, memory, capped links and low-rate CPU separately.
   Check [short-request timing under load](docs/LOCAL_VALIDATION.md#scheduled-short-requests)
   and progress while two destinations stop reading. Keep both H2 TLS
   choices, H3, automatic selection and the SDK covered. Require a
   measured end-to-end gain before replacing a protocol library or
   adding workers. Recheck [first uploads](docs/SHORT_TRANSFERS.md#what-the-server-changed)
   alongside receive credit, delayed links and stalled readers. Keep
   first use separate from [resumption](docs/LOCAL_VALIDATION.md#what-the-gap-changed-in-180)
   and continuous use. Compare the sum of the first two transfers.
   For scheduling changes, measure occasional requests beside downloads
   before scaling up. Retain an independent schedule for final validation.
4. Retain all 21 [pinned baselines](docs/STABLE_RELEASE_TOOLING.md)
   and 630 cases per platform. Follow the [stable release policy](docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md#stable-release-policy)
   for security review, qualification, publication and recovery.

The one-hour total limit remains in force. Independent devices, field
trials and deployments remain on hold.

## 1.4.0 and continuing constraints

Keep the [earlier partial results](docs/LOCAL_VALIDATION.md#owner-requested-stop).
Do not resume those runs. For new runtime changes use the
[combined local check](docs/LOCAL_VALIDATION.md#combined-local-acceptance)
when warranted. Until the owner explicitly
changes the limit, routine sustained validation has a **one-hour total
budget**. Every validation is capped at one hour, counting elapsed time,
setup, all stages and cleanup together. Never split a validation to extend it.
Earlier proposals for longer trials are inactive.

| Phase | Outcome and remaining decision |
|---|---|
| 1. Comparable measurements | Check [bulk and constrained transfers](docs/LOCAL_VALIDATION.md#stable-140-measurements), cold and reused requests, both endpoints' CPU, bursts, pacing and simulated delay against a matched baseline. Keep the uncapped 85% comparison as a research target. |
| 2. Observed product issues | Preserve per-request authentication and bounded H3 reuse for TCP and UDP. Choose settings using the [four pool sizes and platform comparisons](docs/CORE_TRANSPORT_1_4.md). Keep automatic selection based on availability for new sessions. |
| 3. Recovery and endurance | Require applicable local mixed load, idle reconnect, restart, timeouts, fault recovery and resource release. Preserve the partial historical runs above. |
| 4. Delivery | Apply the [stable policy](docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md#stable-release-policy). Check scanning on the PR and main, qualify both native packages, upgrade, restore, verify all six published files and retain their digests. |

The 1.4.0 milestone covers core transport, reliability and necessary
security and delivery work. [Historical preview](docs/releases/v1.4.0-beta.1.md)
remains a prerelease. Separate devices, a first independent installation
and real networks remain unverified. They are outside routine qualification.
Revisit field work only with a named owner-controlled environment and
explicit authorization. Availability of those resources alone does not lift
the time limit. Do not arrange 24–72 hour tests. Deliver qualified code through
[the main-branch workflow](AGENTS.md#delivery-to-main). No deployment, host
networking changes or new protocols are planned.

The entries below retain earlier release plans and their original scope.

## Pin inventory and recovery after 1.3.2

Start at `59f2500`. Qualify 1.3.3 on Apple Silicon macOS and native x86_64
Ubuntu, following the latest Ubuntu LTS for Linux development and releases.

| Priority | Work | Offline or loopback acceptance |
|---|---|---|
| P0 | Review dependency security first. The four-lock audit found no matching vulnerability at RustSec `b6bd079`, but reported withdrawn Serde 1.0.229 packages. | Move the three affected locks to the non-yanked replacement, review both package inventories against 1.3.2, and repeat the fresh audit before publication. |
| P1 | Distinguish the client's outer TLS pin from its protected H2 origin pin in `key-inventory`. | With each installed CLI, check direct and protected configurations with and without an outer pin. Preserve the old outer status and print fixed states without pin values or credentials. |
| P2 | Add the two published 1.3.2 archives to the existing recovery matrix. | Pin the tagged commit and both digests. Require 360/360 cases per platform across twelve baselines, including both mixed directions, upgrade and fresh TCP and UDP after restoring binaries and YAML. Retain strict H2/H3 checks with hybrid-capable baselines. |
| P3 | Reuse verified main-branch security tools for release verification. | Require an exact OS, architecture, Rust compiler and installer match, recheck tool versions and fetch fresh advisories on every tag. Retain cold installation on a miss. Record the actual cache result and time against the 199-second installation in 1.3.2. |

Run the installed handoff suite once per platform. Publish the six files from
the qualified main run and compare each with its public download.

## Scheduled protected H2 origin certificate checks

Starting from `4f53f56`, deliver the offline origin certificate time check
in a patch release once both native packages qualify.

| Priority | Work | Acceptance |
|---|---|---|
| 0 | Review advisory results for the starting commit and recheck the tagged locks before publication. | The December 11 [four-lock audit](https://github.com/ilhaformosa/maverick/actions/runs/48706108856) passed. An affected release dependency takes priority. |
| 1 | Add an optional RFC3339 `--at` to the protected H2 client's `check-config --origin-cert`. | Verify the configured inner roots, name and leaf pin at the specified instant. Cover inclusive validity boundaries, adjacent seconds, equivalent offsets, an expired intermediate, invalid arguments and redacted failures. Preserve the existing current-time command. |
| 2 | Qualify scheduled replacement and rollback checks with the installed CLI on macOS arm64 and Linux x86_64. | Exercise the staged and saved materials, stale pins, and fresh TCP/UDP transfers on loopback after replacement and restoration. Extend the existing handoff and rotation tests. Run the installed CLI cases once per native candidate alongside the eleven-baseline recovery matrix. |

## Release verification after 1.3.1

Starting from `72caf06`, keep 1.3.1 as the public CLI for workflow-only
changes. Qualify transfers on loopback. A user-facing defect or a newly
affected shipped dependency can justify a separate patch release.

| Priority | Work | Offline or loopback acceptance |
|---|---|---|
| 1 | Refresh RustSec data before publication and audit the tagged source. | Report the database revision and check the workspace, maintained H3 fixture, isolated QUIC fixture and fuzz lockfiles against that snapshot. Simulate a new advisory, a failed refresh and a tool error. Each must block publication. Retain daily auditing. |
| 2 | Pin published 1.3.1 in the native upgrade and recovery matrix. | On macOS arm64 and native Linux x86_64, pass 30 cases for each of eleven baselines (330 per platform). Exercise both mixed directions with 1.3.1 and fresh TCP and UDP after restoring the saved binaries and YAML. Reject a wrong archive before transfer. Retain strict H2/H3 with 1.2.8, 1.3.0 and 1.3.1. |
| 3 | Reuse the completed product tests from the first successful main run for the exact tagged commit. | Require both native jobs to have executed successfully and both candidate artifacts to belong to that run. Offline publication tests must reject skipped, failed, missing or wrong-commit evidence. Reverify the six files, tag and approval before upload. Compare the next real tag run with the [483-second repeated harness in 1.3.1](https://github.com/ilhaformosa/maverick/actions/runs/47806732081). |

## 1.3.1 patch release

Starting from `227c024`, deliver the JSON security fix, four TLS dependency
updates and offline `check-pair` diagnostics. Qualify the versioned macOS arm64 and Linux x86_64
archives against all ten published baselines, including both mixed roles,
two-sided upgrade and restoration with 1.3.0. Each platform must pass 300
transfer and recovery cases. Check all four lockfiles against current RustSec
advisories and verify `serde_json` 1.0.157 and the four TLS updates in both
native inventories. Publish the six files from the qualified main
commit and compare each public download with its qualified counterpart.
[Upgrade and rollback guide](docs/releases/v1.3.1.md).

## Offline development after 1.3.0

Starting at `270e1c9`, prioritize TLS dependency maintenance, then make the
published binary and the two endpoints' configured TLS policies visible in
routine recovery checks. Public defaults and release signing require separate
decisions. Field qualification remains deferred.

| Priority | Work | Offline or loopback acceptance |
|---|---|---|
| 1 | Update Rustls to 0.23.48 and the Boring, boring-sys and tokio-boring family to 5.6.1. Include the isolated CI fixture's frozen lockfile in advisory scanning. | Audit all four locks with current RustSec data, retain the existing three policy checks, and compare both native inventories with published 1.3.0. Exercise hybrid and classical P-384 negotiation, strict refusal, TCP half-close and UDP replies. |
| 2 | Show the client and server key-exchange policies in `check-pair`. | Test all four preferred/required combinations and a protected H2 pair. Mixed policies can interoperate. Diagnostics use fixed labels and leave the actual negotiated group unverified offline. |
| 3 | Pin the published 1.3.0 archives in the native recovery gate. | Each native candidate passes 30 transfer and recovery cases per baseline (300 across ten versions). Check strict mixed-version H2 and H3 with both 1.2.8 and 1.3.0 and the restored TCP and UDP traffic. Check that a wrong pinned digest stops the macOS gate before transfer. |
| 4 | Overlap the two independent, timer-bound SDK and CLI H3 loopback suites on each existing runner. Target Cargo's filtered unit tests explicitly and remove the Linux archive's duplicate static pass. | Preserve the test filters, native archive checks, supported feature combinations and both suite exit statuses. Record the two suite durations, overlap and the H3 gate time against the 1.3.0 main run. |

[1.3.0 main run](https://github.com/ilhaformosa/maverick/actions/runs/47255676215),
[Rustls release](https://github.com/rustls/rustls/releases/tag/v/0.23.48)
and [tokio-boring shutdown fix](https://github.com/cloudflare/boring/commit/a7d740f099632b3d83a7331e4ef0144a48fa9686).

The December 7 scan found no dependency matching a RustSec advisory across
the four lockfiles.
The workspace still resolves 285 third-party package versions. The isolated
fixture now participates in the same advisory check as the product, H3 fixture
and fuzz harness. [Dependency audit](https://github.com/ilhaformosa/maverick/actions/runs/47784956805).

All four offline policy pairs passed. The installed macOS candidate also
reported each pairing with H2 configuration generated by the public 1.3.0
CLI and left the negotiated group unverified. On loopback, preferred mode accepted
classical P-384 after a TLS retry and strict mode refused it. A wrong baseline digest stopped the
macOS recovery script before transfer.
[Product pull request](https://github.com/ilhaformosa/maverick/pull/165).

At `8e4aee8`, each native installation passed 30 transfer and recovery
cases against each of ten published versions (1.2.0–1.2.8 and 1.3.0).
After restoring the original executables and YAML, both TCP and UDP
transferred fresh data. Strict H2 and H3 also passed in both directions
with 1.2.8 and 1.3.0. The downloaded archives match the digests used
for all ten runs. Compared with published 1.3.0, the only third-party
inventory changes on either platform were the four TLS updates above.

| Platform | Recovery cases | Third-party package versions | SDK / CLI / together | Test execution overlap | H3 gate, 1.3.0 → current | Native job, 1.3.0 → current |
|---|---:|---:|---:|---:|---:|---:|
| macOS arm64 | 300/300 | 173 | 150 / 142 / 150 s | 26.2 s | 314 → 766 s | 1164 → 2021 s |
| Linux x86_64 | 300/300 | 175 | 87 / 100 / 100 s | 23.9 s | 188 → 463 s | 770 → 1181 s |

The SDK and CLI timers include Cargo build time. Test execution overlap
counts only time spent running both test binaries. The current native
jobs recompiled the updated TLS libraries and exercised one additional
published baseline. The two full runs therefore measure different workloads.
[Main verification and native packages](https://github.com/ilhaformosa/maverick/actions/runs/47788327054).

In a local macOS comparison with the same compiled binaries, the SDK and
CLI H3 suites took 67.35 seconds sequentially and 34.85 seconds concurrently.
Both runs used the same tests and transport deadlines.

## 1.3.0 CLI qualification

At `d2291ce`, the macOS and native Linux x86_64 packages each passed
270/270 transfer and recovery checks across all nine published 1.2.x
versions, including 30/30 with 1.2.8. Both native jobs verified strict
mixed-version H2/H3 and the separate Beta.4 rollback. Their inventories
matched 1.2.8 (173 and 175 third-party package versions respectively).
An external Rust consumer verified the documented one-field migration.

The rehearsal rebuilt five Maverick crates on both platforms. Compared
with the previous main run, the macOS rollback and rehearsal step fell
from 372 to 165 seconds, and Linux from 169 to 70 seconds. The full
product workflow fell from 29m33s to 23m49s in these two runs.
[Qualification and native logs](https://github.com/ilhaformosa/maverick/actions/runs/47248801743).

The owner approved publication after loopback qualification. Field testing
and production signing await separate decisions. [1.3.0 release notes](docs/releases/v1.3.0.md).

## Post-quantum migration after 1.2.8

1. Report the TLS version, handshake type and negotiated key exchange at the
   client for H2, H3, automatic fallback and the inner and outer protected H2
   handshakes. Check the installed binaries on loopback. A resumed session must
   not inherit a fresh-group claim from an earlier connection.
2. Prefer X25519MLKEM768 by default and offer a strict TLS 1.3 policy for
   controlled peers. Exercise hybrid and classical peers, both protected legs,
   fallback and ordinary transfer. Preserve hostname, CA, pin and binding checks.
3. Pilot an offline ML-DSA-65 signature covering the source revision, version
   and six release assets. Verify the original files, changed files and wrong
   public key with a temporary signing identity. Production key custody and
   distribution are a separate owner decision.
4. Exercise private-CA ML-DSA-65 origin certificates, rotation and rollback.
   Record handshake size and timing evidence and QUIC loss on loopback before
   considering a stricter public default. Internet interoperability remains open.

Local results on Apple Silicon include a hybrid edge with a classical inner
origin, strict refusal on the inner leg and after automatic H2 fallback,
and a real resumed Rustls session with no fresh-group claim. The private
origin drill transferred TCP and UDP before rotation, after updating trust
and after restoring the original files. Stale pins failed in each direction.
The offline signing trial verified all six published 1.2.8 files and rejected
a modification to each one, a different public key, a classical signature,
an altered manifest or signature, and a different source revision.

One in-memory Rustls measurement used 11 fresh TLS 1.3 handshakes per row,
one self-signed leaf and zero tickets. Sizes are client/server TLS record
bytes at the median sample. Times are local processing in a debug build.

| Certificate and key exchange | Client bytes | Server bytes | Median time |
|---|---:|---:|---:|
| ECDSA P-256 and X25519 | 312 | 663 | 327 µs |
| ECDSA P-256 and X25519MLKEM768 | 1,496 | 1,751 | 435 µs |
| ML-DSA-65 and X25519MLKEM768 | 1,496 | 10,114 | 580 µs |

The strict H3 loopback client also completed a transfer after its first QUIC
Initial datagram was dropped. Field handshake times, public certificate
interoperability and lossy Internet paths remain open.

For the 1.3.0 release, native CI ran the installed candidate against
published 1.2.0–1.2.8.
The compatibility script verifies and extracts the candidate once per host.
Each baseline retains its own pinned digest and static check, 30 transfer
and recovery checks, and a final candidate digest comparison. The latest
baseline also exercises strict-to-old and old-to-strict H2/H3, per-leg
diagnostics, and private ML-DSA-65 H2 transfer. The H3 client/server unit
suites share one Cargo invocation. The next decisions are owner custody of
the release signing key and field qualification before changing defaults.

## 1.2.8 native package qualification

Starting at `ef16769`, candidate `7ba4d52` packages the Rustls update
and profile v1 export fix. Each native job ran the executable extracted
from its own 1.2.8 archive. Compared with the published 1.2.7 inventories,
the only third-party change was Rustls 0.23.46 → 0.23.47.

| Native runner | Third-party package versions | Packaged configuration checks | TCP/UDP with 1.2.7 | Across 1.2.0–1.2.7 |
|---|---:|---:|---:|---:|
| [Apple Silicon macOS](https://github.com/ilhaformosa/maverick/actions/runs/47045841099/job/144045330915) | 173 | 27/27 | 30/30 | 240/240 |
| [Linux x86_64](https://github.com/ilhaformosa/maverick/actions/runs/47045841099/job/144045330899) | 175 | 27/27 | 30/30 | 240/240 |

An encoded 16,384-byte secret-bearing link went through stdout and stdin
and produced a usable private client configuration. Adding one byte made
export fail with empty stdout. Omitting the secret produced a shorter
link that passed import preview. Both packages rejected an unreadable
field before producing text or QR output.

The six-route matrix used the pinned public 1.2.7 archives for the original
pair, each mixed client/server pair, the two-sided upgrade and the restored
pair. After restoring the saved binaries and YAML, each route passed fresh
bidirectional TCP and UDP reply checks. Credential rollover, restart, legacy
link migration with 1.2.6 and the separate Beta.4 rollback drill also passed.
[Candidate qualification](https://github.com/ilhaformosa/maverick/actions/runs/47045841099).

## Offline maintenance after 1.2.7

At the start of this stage (`3fbffab`), the dependency audit covered the workspace,
the H3 fixture and the fuzz harness. Upstream's 0.23.47 release notes
identify a further TLS 1.3 early-data fix after the locked Rustls 0.23.46.
The published 1.2.7 CLI also exported a valid client YAML as a 17,563-byte
profile that its own 16 KiB reader rejected. The recovery gate covered
Stable releases through 1.2.6.
[Upstream Rustls notes](https://github.com/rustls/rustls/releases/tag/v/0.23.47).

| Priority | Work | Offline or loopback acceptance |
|---|---|---|
| 1 | Update Rustls in both affected locks and check the H2 server's early-data setting. | Pass the existing advisory, source and license checks. Verify 0.23.47 in both candidate inventories, compare with public 1.2.7, and exercise TLS 1.3, certificate checks and H2/H3 loopback. |
| 2 | Make profile v1 export honor the receiving CLI's limits. | A valid link at the 16 KiB boundary imports through stdin. Over-limit or otherwise unreadable fields fail before text or QR output, with a fixed diagnostic that directs the user to YAML and omits private values. |
| 3 | Pin the published 1.2.7 executables in the native recovery drill and retain the 1.2.6 migration path. | On both platforms, verify published archive hashes, run the installed configuration and rollover checks against the latest baseline, and run the seven legacy-link re-export cases with the 1.2.6 binary. Pass 30 transfer cases per Stable version (240 total), including fresh TCP/UDP transfers after restoring the saved programs and YAML. |

All three items landed in [PR #159](https://github.com/ilhaformosa/maverick/pull/159).
The candidate's [dependency and policy checks](https://github.com/ilhaformosa/maverick/actions/runs/47033131057)
passed. Compared with the public 1.2.7 inventories, only Rustls changed.

| Native candidate | External package versions | Packaged configuration checks | TCP/UDP with public 1.2.7 | Across 1.2.0–1.2.7 |
|---|---:|---:|---:|---:|
| [Apple Silicon macOS](https://github.com/ilhaformosa/maverick/actions/runs/47033129767/job/144002702310) | 173 | 27/27 | 30/30 | 240/240 |
| [Linux x86_64](https://github.com/ilhaformosa/maverick/actions/runs/47033129767/job/144002702259) | 175 | 27/27 | 30/30 | 240/240 |

Both candidates re-imported the 16 KiB link, rejected the 16,385-byte export,
and recovered identical private YAML from all seven legacy spellings through
the published 1.2.6 executable. Both restart checks and all four credential
rollover phases passed. Real-network interoperability and field soak remain
deferred. [Merged-source qualification](https://github.com/ilhaformosa/maverick/actions/runs/47036576612).

## 1.2.7 native package qualification

Starting at `128cbef`, [PR #157](https://github.com/ilhaformosa/maverick/pull/157)
updated pin-project-lite to 0.2.19 in the workspace and H3 fixture.
The tagged main revision `83a09cd` passed the [dependency audit](https://github.com/ilhaformosa/maverick/actions/runs/47025732578).
Both installation archives and their inventories were checked on native runners.

| Target | pin-project-lite in the SBOM | Archive bytes | TCP/UDP cases with 1.2.6 | Across 1.2.0–1.2.6 |
|---|---|---:|---:|---:|
| [Apple Silicon macOS](https://github.com/ilhaformosa/maverick/actions/runs/47025670865/job/143977924273) | 0.2.19 | 6,886,833 | 30/30 | 210/210 |
| [Linux x86_64](https://github.com/ilhaformosa/maverick/actions/runs/47025670865/job/143977924210) | 0.2.19 | 7,736,995 | 30/30 | 210/210 |

Each platform passed 26 packaged configuration checks, including migration
of older profile links through the 1.2.6 exporter. Both 1.2.6 and 1.2.7
passed all four credential rollover phases. The six-route matrix exercised
both mixed-version directions, two-sided upgrade and fresh TCP transfers
and UDP replies after restoring the 1.2.6 executables and private YAML.
The separate Beta.4 rollback drill also passed. After publication, the two
archives, two checksum files and two SBOMs downloaded from the release
matched all six files from the tagged main run by SHA-256.
[Candidate qualification](https://github.com/ilhaformosa/maverick/actions/runs/47022504883)
and [published assets](https://github.com/ilhaformosa/maverick/releases/tag/v1.2.7).

## CLI compile-time features and local certificates

Starting at `d7f0a5f`, first disable the unused time and tracing macros.
Then compare that control with a candidate using Rustls's existing AWS-LC
provider to generate temporary certificates for `user-smoke` and
`bench-local`. Keep the provider change if the native archives get smaller
and both H2 and H3 pass on loopback. [PR #155](https://github.com/ilhaformosa/maverick/pull/155)
includes both changes.

| Native target | CLI ordinary dependency versions, start → control → final | Compressed archive bytes, control → final | Executable bytes, control → final |
|---|---:|---:|---:|
| Apple Silicon macOS | 157 → 155 → 153 | 7,115,920 → 6,888,092 (−3.20%) | 18,702,384 → 18,408,432 |
| Linux x86_64 | 159 → 157 → 155 | 7,997,294 → 7,737,253 (−3.25%) | 23,426,208 → 23,034,848 |

The counts use `cargo tree --frozen -p maverick-cli --no-default-features
--features experimental-h3 --target <target> -e normal`, counting each
external name and version once. The sizes come from the actual CI archives.
On each platform, both candidates passed H2/H3 self-tests, credential
rollover and 210 TCP/UDP interoperability cases against published
1.2.0–1.2.6, including upgrade and restore. Local checks also covered
credential time windows and opt-in SOCKS UDP diagnostics. The macOS
packages kept identical help and typo output in a terminal and a pipe.
[Macro-only control](https://github.com/ilhaformosa/maverick/actions/runs/47006100391)
and [final candidate](https://github.com/ilhaformosa/maverick/actions/runs/47006286552).

## Canonical v1 profile links

Starting at `bf4a7e7`, the CLI replaced `url` with a fixed v1 envelope
and the existing `form_urlencoded` query codec. [PR #152](https://github.com/ilhaformosa/maverick/pull/152)
qualified the native archives, including the migration from public 1.2.6.
The table compares third-party package versions and compressed archive
bytes with the previous qualified development revision `3b35606`.

| Platform | Third-party package versions | Archive bytes | TCP/UDP with 1.2.6 | Across 1.2.0–1.2.6 |
|---|---:|---:|---:|---:|
| [Apple Silicon macOS](https://github.com/ilhaformosa/maverick/actions/runs/46985328214/job/143837468409) | 198 → 173 | 7,229,322 → 7,115,543 | 30/30 | 210/210 |
| [Native Linux x86_64](https://github.com/ilhaformosa/maverick/actions/runs/46985328214/job/143837468418) | 200 → 175 | 8,100,267 → 7,996,891 | 30/30 | 210/210 |

Each native runner extracted the two programs, checked the seven legacy
spellings, and used the public program to re-export links the candidate
could import with identical private YAML and mode 0600. All 26 packaged
configuration tests passed per platform. The six-route matrix covered
both mixed roles, upgrade and restored TCP and UDP transfers.
[Merged package qualification](https://github.com/ilhaformosa/maverick/actions/runs/46989783815)
and [migration guide](CONFIG.md#importing-links-created-before-the-canonical-v1-reader).

## Runtime dependency reduction after 1.2.6

Starting at `956cda7`, remove the Brotli encoder from product builds and
use only the Futures utilities needed by the relay and TUN code. [PR #150](https://github.com/ilhaformosa/maverick/pull/150)
contains the code and the updated inventory regression counts. Both native
package jobs compared actual installation archives against the seven public
Stable releases on loopback. The counts below exclude Maverick's own crates.
Archive sizes are observed compressed bytes for public 1.2.6 and the PR candidate.

| Native platform | Third-party package versions | Archive bytes | With public 1.2.6 | Across 1.2.0–1.2.6 |
|---|---:|---:|---:|---:|
| [Apple Silicon macOS](https://github.com/ilhaformosa/maverick/actions/runs/46868530520/job/143416551748) | 203 → 198 | 7,230,004 → 7,229,319 | 30/30 | 210/210 |
| [Native Linux x86_64](https://github.com/ilhaformosa/maverick/actions/runs/46868530520/job/143416551691) | 205 → 200 | 8,096,909 → 8,100,222 | 30/30 | 210/210 |

On six routes, both mixed client/server directions, the two-sided upgrade
and freshly restored 1.2.6 programs and YAML passed bidirectional TCP and
independent UDP reply checks. See the [merged revision's native package run](https://github.com/ilhaformosa/maverick/actions/runs/46873404647)
and [dependency and profile comparison](STATUS.md#runtime-dependency-reduction-after-126).

## Dependency maintenance after 1.2.6

Starting at `78aa299`, the December 1 Snow advisory flags the workspace
lockfile used by core tests and opt-in Noise. Both published 1.2.6 CLI
inventories exclude Snow. At that revision, the scheduled audit ran on Mondays
and the native recovery jobs covered Stable releases through 1.2.5.
[RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2026-0626.html).

| Priority | Work | Offline or loopback acceptance |
|---|---|---|
| 1 | Upgrade Snow to the upstream 0.10.3 patch and re-evaluate its built-in X25519 provider. | Resolve the patched registry package, pass the existing advisory and policy checks, match the original Noise transcript and exercise opt-in handshakes, frame transfer, rejection and random-source failure. Preserve private-key erasure and compare the CLI dependency graphs with the two public 1.2.6 inventories. |
| 2 | Check newly published advisories daily on main. | Verify the daily UTC schedule, the pull-request and manual triggers, and run the existing dependency workflow on the merged commit. |
| 3 | Add public 1.2.6 to both native package recovery jobs. | Pin the tagged commit and both public archive digests. On Apple Silicon and Linux x86_64, test six routes with the original pair, both mixed directions, both upgraded and both restored. Compare restored programs and YAML with backups and require fresh TCP and UDP transfers. Retain every previous Stable baseline and the Beta.4 drill. |

All three items landed in [PR #148](https://github.com/ilhaformosa/maverick/pull/148).
The native jobs below tested the packages built at `3346bd0` and compared
them with the seven public releases. The configuration and credential
rollover checks and the separate Beta.4 recovery drill also passed.

| Native package | Runtime components matching public 1.2.6 | TCP/UDP cases with 1.2.6 | Across 1.2.0–1.2.6 |
|---|---:|---:|---:|
| [Apple Silicon macOS](https://github.com/ilhaformosa/maverick/actions/runs/46844114951/job/143331970806) | 207 | 30/30 | 210/210 |
| [Linux x86_64](https://github.com/ilhaformosa/maverick/actions/runs/46844114951/job/143331970821) | 209 | 30/30 | 210/210 |

The dependency workflow passed on the merged commit `dc8472a`, including
advisories, licenses, sources and target-specific package inventories.
[Main dependency audit](https://github.com/ilhaformosa/maverick/actions/runs/46847750876),
[main package qualification](https://github.com/ilhaformosa/maverick/actions/runs/46847724343)
and [release decision](STATUS.md#dependency-maintenance-after-126).

## 1.2.6 native package qualification

Candidate `f03d08f` packages the dependency updates from `0a7efe9`.
Both native jobs ran the executables extracted from their candidate and
published 1.2.5 archives. The 1.2.5 archives matched the pinned SHA-256
digests and tagged commit `2941506`. Each candidate inventory matched
its platform, source revision and runtime dependency graph.

| Native platform | h2 in 1.2.6 | bytes in 1.2.6 | TCP/UDP cases with 1.2.5 | Across 1.2.0–1.2.5 |
|---|---|---|---|---|
| [Apple Silicon macOS](https://github.com/ilhaformosa/maverick/actions/runs/46529809610/job/142240543895) | 0.4.21 | 1.12.2 | 30/30 | 180/180 |
| [Linux x86_64](https://github.com/ilhaformosa/maverick/actions/runs/46529809610/job/142240543910) | 0.4.21 | 1.12.2 | 30/30 | 180/180 |

The public 1.2.5 inventories list h2 0.4.20 and bytes 1.12.1. On six
loopback routes the jobs checked the original pair, each mixed client/server
pair, both roles upgraded and both roles restored. They checked the restored
executables and private YAML against their backups before new bidirectional
TCP transfers and independent UDP target replies. Both platforms also passed
25 packaged configuration checks, corrected client and server restarts,
credential rollover with each version and the separate Beta.4 rollback.

Publication uses the six files qualified on the tagged main commit.
[Release notes](docs/releases/v1.2.6.md).

## Dependency maintenance after 1.2.5

Start at `2941506`. The [November 30 dependency check](https://github.com/ilhaformosa/maverick/actions/runs/46347167980)
found RUSTSEC-2026-0620 in the workspace lockfile. The 1.2.5 macOS and
Linux release inventories exclude Snow and curve25519-dalek. This stage
prioritizes the failing security check and updates with testable effects.

| Priority | Deliverable | Offline or loopback acceptance |
|---|---|---|
| 1 | Remove the flagged 4.x dependency from Snow tests and the opt-in Noise feature. Preserve Snow 0.10.0 behavior and the existing audit policy. | Verify the upstream source and the version change, resolve curve25519-dalek 5.1.0 or later, pass the unchanged deterministic vector and optional Noise handshake/transport tests, and run the repository advisory, license and source checks. |
| 2 | Update the h2 and bytes patch releases used by the transport and its active fixtures. | Review the lockfile changes, run H2 relay and duplex tests, validate both release-target dependency inventories and exercise the native package matrix. Keep existing exact pins and historical research fixtures intact. |
| 3 | Add published 1.2.5 to the native upgrade and recovery baselines. | Check both public archive digests and tagged revision. Verify both mixed directions, two-sided upgrade and restored TCP/UDP transfers on six loopback routes on Apple Silicon and native Linux x86_64. Retain earlier baselines and Beta.4 recovery. |

The [development record](STATUS.md#dependency-maintenance-after-125) gives
the verification that preceded 1.2.6 packaging.
The 1.2.6 maintenance follow-up above records the Snow 0.10.3 provider review.
A field trial and the 72-hour soak still require a separately authorized environment.

## 1.2.5 native package qualification

1.2.5 delivers `check-config --check-local` from `bdaaf0c`. Both native
jobs ran the programs extracted from the 1.2.5 archives at `3685992`.
The published 1.2.4 archives were checked against their pinned SHA-256
digests and source commit `ff6aed2`.

| Platform | Packaged configuration checks | Corrected restarts | TCP/UDP cases with 1.2.4 | Across 1.2.0–1.2.4 |
|---|---|---|---|---|
| [Apple Silicon macOS](https://github.com/ilhaformosa/maverick/actions/runs/46077547949/job/140768756081) | 25/25 | Client and server passed | 30/30 | 150/150 |
| [Native Linux x86_64](https://github.com/ilhaformosa/maverick/actions/runs/46077547949/job/140768756126) | 25/25 | Client and server passed | 30/30 | 150/150 |

- For both roles, the offline check and real startup rejected mode 0640
  and an overlapping TCP listener. With mode 0600 and separate listeners,
  each role started twice on the same main port. The client answered the
  SOCKS greeting and the server returned metrics after each start.
- Configuration checks covered enabled and disabled listeners, same-family
  wildcard overlaps, port zero and TCP/UDP reuse. An already occupied
  port could be checked offline.
- Six routes each exercised original peers, both mixed directions, both
  upgraded and both restored. Restored program and YAML contents matched
  their backups before fresh bidirectional TCP transfers and independent
  UDP replies. The credential rollover and separate Beta.4 drills passed.

Publication uses the six artifacts from the successful qualification of the
tagged main commit. [Release notes](docs/releases/v1.2.5.md).

## Development after 1.2.4

Starting at `ff6aed2`, published 1.2.4 accepts a client YAML with identical
SOCKS and HTTP TCP listeners in plain `check-config`, then fails to start.
A group-readable YAML also passes the plain check with a warning and is
rejected at default startup. The following work covers checks an operator
can run before stopping a working process.

| Priority | Work | Offline or loopback acceptance |
|---|---|---|
| 1 | Add an optional `check-config --check-local` for each role. | Apply the default CLI configuration-file permission rule on Unix and detect overlapping enabled TCP listeners within that role. Test the same address and same-family wildcard overlap, disabled listeners, OS-assigned ports and TCP/UDP reuse. Check an externally occupied port offline. Keep the ordinary check compatible and omit private paths and addresses from the new diagnostics. |
| 2 | Exercise correction and restart with the installed CLI. | On loopback, compare the offline result with real client startup for a duplicate listener and an insecure Unix mode. Correct the cause, verify the client answers a SOCKS greeting, then stop it and restart. Document what still needs a real start or a target reply. |
| 3 | Qualify changes against the latest public installation archive. | Check the published 1.2.4 source and digests on Apple Silicon macOS and native Linux x86_64. Run both mixed directions, upgrade and restore in the six-route TCP/UDP matrix. Retain all earlier Stable baselines, the credential rollover and the separate Beta.4 recovery check. |

The [development record](STATUS.md#development-after-124) gives the packaged
results and release decision. Provider interoperability, public-network
performance and the 72-hour field soak still require a separately authorized
environment.

## 1.2.4 native package qualification

1.2.4 delivers the profile import preview fix from `fae7fa3`. Both native
jobs tested the CLI extracted from the installation archive at `207b500`.
The 1.2.3 comparison used the published archives at `69a3cc8` and checked
their pinned SHA-256 digests before running either program.

| Platform | Packaged configuration checks | With published 1.2.3 | Across 1.2.0 through 1.2.3 |
|---|---|---|---|
| [Apple Silicon macOS](https://github.com/ilhaformosa/maverick/actions/runs/45907972889/job/140209261586) | 23/23 | 30/30 | 120/120 |
| [Native Linux x86_64](https://github.com/ilhaformosa/maverick/actions/runs/45907972889/job/140209261547) | 23/23 | 30/30 | 120/120 |

- Valid file previews left the destination unwritten and hid the secret.
  Previews with missing credentials, occupied paths or missing directories
  failed. Using isolated clipboard commands, previews and failed imports
  retained the link and a successful file import cleared it.
- The 1.2.3 and 1.2.4 programs each ran the fixed-H2 credential drill.
  Fresh connections agreed with all eight offline decisions across the
  original, overlap, retired and restored states. Accepted clients transferred
  TCP and UDP. Rejected clients reached neither target.
- Six routes each exercised the original pair, both mixed directions, the
  upgraded pair and the restored pair. After restoring both saved programs
  and private YAML byte for byte, bidirectional TCP and independent UDP
  replies worked on every route. Both platforms also passed the Beta.4 drill.

Publication uses the six files from the successful build of the tagged
main commit. [Release notes](docs/releases/v1.2.4.md).

## Development after 1.2.3

Start from the published `69a3cc8`. The 1.2.3 archive can already compare two
private configurations at a chosen time. The next operator tasks are to
preview an import accurately and to carry a staged credential change through
a running client and server. At this starting revision, the package jobs
covered Stable baselines through 1.2.2.

| Priority | Deliverable | Offline or loopback acceptance |
|---|---|---|
| 1 ([implemented](STATUS.md#development-after-123)) | Make profile URI import previews usable before creating a private YAML file. In 1.2.3 the default secret-free export passes a dry run with an output path, although the write fails. Clipboard preview also consumes its input. | Preview without an output may inspect a secret-free profile. With an output, preview and import reject missing credentials, occupied destinations (including dangling links) and missing parent directories. A valid preview creates nothing, preserves clipboard input and omits the secret. An actual import creates a private runnable YAML and clears an explicitly used clipboard after success. |
| 2 ([verified procedure](docs/DEPLOYMENT.md#rotate-and-restore-a-user-credential)) | Document and rehearse a complete routine credential rollover using the packaged CLI. | On fixed H2, compare the offline verdict with fresh connections using the original credential, both clients during overlap, and each client after retirement. Positive cases must verify bidirectional TCP and independent UDP replies. Verify that a rejected old credential cannot reach the test target, then restore the original private YAML byte for byte and recheck transfer. Use loopback, fresh credentials and staged windows without changing the clock. |
| 3 ([native package gate](scripts/test-stable-patch-interop.sh)) | Include the installed 1.2.3 release in regular native upgrade and recovery checks. Share one pinned list between both CI jobs. | On Apple Silicon macOS and native Linux x86_64, check archive digests and source revisions for all four published Stable baselines. Run six routes and five phases per baseline, the packaged configuration suite once per candidate, the rollover drill and the separate Beta.4 rollback. Preserve the two-archive offline entry point. |

Provider behavior, public-network performance and the 72-hour field soak
still require a separately authorized environment. The profile preview correction is included in 1.2.4.
With 1.2.3, an operator can supply a link via stdin and import it explicitly
to a fresh path. The credential rollover uses commands already in 1.2.3.

## 1.2.3 native package qualification

1.2.3 delivers the offline configuration and rotation work from `fbb6db1`.
The [first candidate run](https://github.com/ilhaformosa/maverick/actions/runs/45881026669)
tested the actual installation archives at `3985c4f`. Each native runner
extracted its CLI and used it for the configuration tests. For each Stable
baseline, all six TCP/UDP routes were exercised with the original programs,
each mixed client/server combination, both upgraded and both restored.

| Native runner | Archived CLI configuration tests | With published 1.2.2 | Across 1.2.0, 1.2.1 and 1.2.2 |
|---|---|---|---|
| [Apple Silicon macOS](https://github.com/ilhaformosa/maverick/actions/runs/45881026669/job/140120144192) | 21/21 | 30/30 | 90/90 |
| [Linux x86_64](https://github.com/ilhaformosa/maverick/actions/runs/45881026669/job/140120143846) | 21/21 | 30/30 | 90/90 |

Both jobs checked saved program and YAML contents on restoration, followed
by bidirectional TCP data and EOF and four independent UDP replies on each
route. The separate Beta.4 direct-H2 rollback passed on both platforms.
The release workflow takes its six files from the successful run for the
tagged main revision. [Release notes](docs/releases/v1.2.3.md).

## Offline rotation and current-release qualification

At `fe7dfce`, the previous three items were complete. Checking a replacement
origin certificate still required a handshake, and a credential change could
only be checked at the current time. The package matrix covered upgrades from
1.2.0 and 1.2.1. This phase adds tests for all three gaps.

| Priority | Deliverable | Offline or loopback acceptance |
|---|---|---|
| 1 ([verified](STATUS.md#development-rotation-and-upgrade-checks)) | Before restarting a protected H2 origin, check its staged public certificate chain with the client's inner trust settings. | Verify the configured CA, hostname, validity period and leaf pin using the live inner TLS verifier. Accept the original, renewed and restored matching pairs. Reject a stale pin, a wrong CA or name, an expired leaf and an unusable chain. Keep outer trust separate, read no server private key and omit private values from diagnostics. Cross-check the result against a protected H2 TCP/UDP loopback rotation. |
| 2 ([verified](CONFIG.md#compare-a-client-and-server-configuration-offline)) | Let an operator check a staged client/server credential rotation at a specified time. | With two unchanged YAML files and no clock change, check immediately before and at the client switch, during the server overlap and at its exclusive end. Show the selected credential slot without its ID or secret. Reject a missing or disabled credential and an invalid timestamp. Preserve the existing check when no time is supplied. |
| 3 ([native PR checks](https://github.com/ilhaformosa/maverick/pull/140/checks)) | Qualify upgrades from the published 1.2.2 archives on native macOS and Linux x86_64. | Pin each public archive digest and its source revision. On each platform run the existing six-route, five-phase TCP/UDP matrix with 1.2.2, including both mixed directions, two-sided upgrade and byte-checked restoration. Keep the 1.2.0, 1.2.1 and separate Beta.4 gates. Identify same-version development builds by source revision. |

Public-network reliability, provider interoperability and the 72-hour field
soak need an authorized environment. Transport tuning remains deferred until
an observed workload gives it a measurable goal.

## Development after 1.2.2

The plan starts from the 1.2.1 route and rollback results. The baseline for that phase was
[1.2.2](https://github.com/ilhaformosa/maverick/releases/tag/v1.2.2),
which delivers the dependency fix with the same CLI and transport behavior. The following items address failures an operator can identify or
recover from without access to a field environment. Keep the dependency
inventory green as maintenance work throughout.

| Priority | Deliverable and reason | Offline or loopback acceptance |
|---|---|---|
| 1 ([implemented in development](STATUS.md#development-server-tls-file-check)) | Add an opt-in server TLS file check to `check-config`. In 1.2.2 a valid YAML file can pass even when renewal left the service with an unusable certificate or key. | From the service working directory, load the configured certificate chain and private key through each selected TLS backend. Accept matching pairs for H2, protected H2, fixed H3 and dual mode in a capable build. Reject missing, malformed or mismatched files and H3 in an H2-only build, with private-safe output. Run the check with the service port occupied. Existing plain checks still accept a valid configuration before certificates exist. |
| 2 ([verified in development](STATUS.md#offline-client-and-server-configuration-comparison)) | Compare both private configuration files before handoff using `check-pair`. Separate TCP and UDP carrier results identify a partial match. | Start with the generated 1.2.1 direct and protected pairs. Report the shared carriers and whether the selected credential ID and secret match an enabled server credential. Change one field at a time to cover a disabled user, a wrong secret, a carrier mismatch and a protected client with protection disabled at the origin. Keep both files byte-identical and omit credentials and endpoints from every report. Confirm one matching pair by transferring TCP and UDP over loopback. |
| 3 ([verified by offline replay](docs/STABLE_RELEASE_TOOLING.md#validation-without-publication)) | Tolerate the GitHub success-index delay seen during 1.2.1 publication by checking completion and success on the run itself. | Replay saved-shape API responses locally, including a completed first-attempt run absent from the success-filtered listing. Require one successful push run on main for the exact commit and workflow, with both expected artifacts. Reject pending, failed, duplicate, wrong-commit and expired-artifact cases. Use the existing publication stand-in to verify that rejected cases cannot publish. |

Real-provider behavior, application performance across public networks and the
72-hour field soak still require an authorized environment. The local short-flow
study does not establish a production need for H3 pooling or carrier ranking.

## 1.2.2 dependency patch

[1.2.2](https://github.com/ilhaformosa/maverick/releases/tag/v1.2.2) at
`04049de` distributes the `url` repair from [PR #135](https://github.com/ilhaformosa/maverick/pull/135).
The release candidate passed 60/60 loopback cases on each native platform,
30 with published 1.2.1 and 30 with 1.2.0. Each baseline exercises six routes,
both mixed client/server directions, upgrade and restoration of the saved
programs and private configurations. The distinct Beta.4 direct-H2 drill
is also retained. [macOS candidate](https://github.com/ilhaformosa/maverick/actions/runs/45306317238/job/138150963596)
and [Linux candidate](https://github.com/ilhaformosa/maverick/actions/runs/45306317238/job/138150963591).

The [tagged main run](https://github.com/ilhaformosa/maverick/actions/runs/45308849245)
qualifies the final archives. Each platform has a checksum and a full
CycloneDX runtime inventory with `url` 2.5.9 and `form_urlencoded` 1.2.3.
Field acceptance remains deferred for this dependency patch.

## 1.2.1 package qualification

The [1.2.1 release](https://github.com/ilhaformosa/maverick/releases/tag/v1.2.1)
comes from `e9c3673`, based on `810e39f`. These are the final installation
archives tested against [published 1.2.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.2.0).
Both native jobs performed upgrades and rollbacks with staged executables.

| Native platform | Final 1.2.1 archive SHA-256 | Loopback result |
|---|---|---|
| [Apple Silicon macOS](https://github.com/ilhaformosa/maverick/actions/runs/44840213099/job/136646479126) | `fa4b06f000402a6b2707de05bb9bb68e828a230e31c4bfb2176c9829fba60238` | 30/30 passed |
| [Linux x86_64](https://github.com/ilhaformosa/maverick/actions/runs/44840213099/job/136646479131) | `683383108b2281989222ca7265c1f3d5446cef243e64c76d72aa1f0625ca1b84` | 30/30 passed |

The six routes were fixed H2, fixed H3, automatic with reliable UDP
allowed, automatic with native UDP required, automatic with an H2-only
origin, and origin-protected H2 through a TLS-terminating intermediary.
Every route passed with the original pair, each mixed-version direction,
both upgraded roles, and both restored roles. After copying back the
original executables and private YAML, the test checked the installed
files, restarted on the same origin port, verified TCP contents and EOF
in both directions, and received four independent UDP replies over one
association. Both platforms also passed the separate Beta.4 direct-H2 drill.

A local repeat with the downloaded `3ba824f` macOS archive encountered one
code-signature termination after the drill overwrote a previously executed
file. Both original archive binaries passed static code-signature verification.
Subsequent in-place attempts did not reproduce the failure. The drill now
stages a fresh executable in the installation directory and renames it into
place on upgrade and rollback. It checks that the file identity changes.
Three complete macOS runs with those same archive binaries passed all 90
cases using this procedure. The bundled guide includes the manual steps.

The release workflow selects the [tagged revision’s qualification run](https://github.com/ilhaformosa/maverick/actions/runs/44840213099).
The [publication workflow](https://github.com/ilhaformosa/maverick/actions/runs/44843087555)
stopped before upload on its first attempt because the Actions success filter
temporarily omitted that completed run. The same tag was retried when the
query returned the unique run. Both native packages came from its first attempt.
Each platform has an archive, its checksum and a CycloneDX software bill of
materials. The two archive digests above identify the tested download for
each platform. Field interoperability and the 72-hour soak remain deferred.

## Delivered after 1.2.0

Plan for a prolonged period without real-network testing. Use the published
[1.2.0 packages](https://github.com/ilhaformosa/maverick/releases/tag/v1.2.0)
as the comparison point. Each development step needs a user-visible outcome
that can be checked with offline files, controlled loopback processes or the
existing CI. Keep evidence tied to its build, configuration and workload.

| Order | Deliverable | Acceptance |
|---|---|---|
| 1 (in source) | Explain a configuration offline with `check-config --explain`. Align the examples and bug report form with the supported routes. | Old v1 files retain their route and omitted UDP policy. Newly generated client/server pairs describe fixed, automatic/dual and protected configurations correctly. Report the binary's compiled transports and keep private values out of the explanation. |
| 2 (development build verified on both platforms) | Published 1.2.0 and development revision `599d02a` passed both mixed-version directions, two-sided upgrade and restoration on Apple Silicon macOS and native Linux x86_64. | All six routes transferred TCP and UDP after restoration on each platform. See the [results](STATUS.md#local-120-interoperability-and-rollback) and [Linux Actions run](https://github.com/ilhaformosa/maverick/actions/runs/44796735752/job/136498106065). The [1.2.1 package qualification](#121-package-qualification) extends release classification, the installation guide and H2/H3 archive verification to the selected patch. Retain the Beta.4 direct-H2 drill. |
| 3 ([CLI diagnostics on main](https://github.com/ilhaformosa/maverick/pull/129)) | Inspect an actual SOCKS UDP session with [`client --diagnose-udp`](CONFIG.md#observe-socks-udp-sessions). | The client reports the configured choices, admitted carrier and first observed target reply. Controlled loopback applications separately verify receipt. The regression covers reliable fallback, native-only failure, wrong identity and target silence. |
| 4 (loopback verified) | [Rotate and restore a protected H2 origin certificate](docs/DEPLOYMENT.md#rotate-the-origin-certificate-for-a-protected-h2-intermediary) using the existing pin and restart commands. | The real CLI passed the original, replacement and restored pairs for TCP and reliable UDP. Both mismatched pins were rejected before target access. A persistent regression checks the inner pin failure. The tested coordinated restart needs no new rotation mechanism. [Verification record](STATUS.md#protected-h2-origin-certificate-rotation-and-rollback). |

All four development items above have loopback or offline evidence. The
[matched short-request comparison](STATUS.md#direct-h2-and-h3-on-short-tcp-requests)
is also complete. Pooled H2 used one underlying connection for 128 fresh TCP
flows. Direct H3 used 128. When the application reused a single TCP flow,
both carriers served all 128 exchanges through one connection. This was
before the [1.4.0 pool comparison](docs/CORE_TRANSPORT_1_4.md) and
its compatibility check for servers accepting only stream zero.

Reproducible transfer, cancellation, resource-release or upgrade defects take
priority when observed. The 1.2.1 package results are recorded above. Provider buffering, public-network application behavior
and the 72-hour field soak require an authorized environment. A future release
decision needs evidence for its own candidate. The owner deferred field testing separately
for 1.2.0 and 1.2.1.

The [field plan](#proposed-field-acceptance--discussion-only) is available if
an owner-controlled environment is separately authorized. The sections below
record earlier deliveries and decisions. The development-after-1.2.2 section sets the active order.

## Delivered — Bounded Local Handshake Research

The owner-authorized empirical feedback, outer TLS fragmentation and observation
followed by a selected QUIC layout candidate are implemented in the existing
test package. Default product behavior remains unchanged; complete local gates
pass, using only loopback/ephemeral ports and full identity/authentication/transfer
checks. The existing product, rustls and H3 gates include the new tests. No online
search system or private transport fork is introduced. Outcomes and limits live in
[STATUS.md](STATUS.md) and [the experiment report](docs/HANDSHAKE_EXPERIMENTS.md).

This bounded research precedes any decision about production integration.
Field work remains deferred; it adds no Stable prerequisite and does not unfreeze
unrelated protocol/SDK development, performance ranking or active-session
migration. The existing release/field-acceptance sequence below is preserved.

## Delivered — Comprehensive Review and Maintenance

The 2026-11-16 review is complete through PR #115. Qualified RC.6 `9adc014`
retains the Rust 1.100.0 migration and frozen protocol/SDK scope. Compatible
active dependencies/tools are updated; explicit libc and YAML compatibility
holds and immutable historical samples are documented in [STATUS.md](STATUS.md).

Three independent ordinary-model reviews, concrete reproductions, focused
repairs and independent patch follow-ups are complete. All applicable local and
CI checks, both native candidate packages, full SBOMs, historical RC.5 SBOM
compatibility, fixed Beta.4 rollback and private Stable-format rehearsals passed.
Passing fuzz evidence is reused only for demonstrably unchanged inputs. Preserve
original failures, provisional packages and qualified replacement evidence.

The next decision is the field-acceptance proposal below, still deferred. Do not
add protocol/SDK features, performance ranking, active-session migration, Atlas
work or endpoint/IP-block recovery. The owner subsequently authorized the
RC.6 checkpoint tag/prerelease, published from the unchanged qualified bytes.
The separately approved two-path build-cache cleanup is complete; source,
Git history and all delivery/validation evidence remain preserved. Provisioning,
deployment and Stable publication remain deferred.

## Delivered — Reliable Local Startup and Handoff

Configuration generation/handoff, H2 server initialization and duplex progress,
and explicit SDK local-state reporting are delivered; [STATUS.md](STATUS.md)
records their behavior and limits. Client startup now also completes all local
binds before spawning tasks. A later listener conflict releases earlier sockets
before returning, permitting immediate corrected startup through the SDK.
Regression coverage includes DNS/HTTP conflicts, explicit H3 and shutdown.

Server frame-size configuration now shares the existing client negotiation
limits. Configuration checking rejects unsupported values before startup;
ordinary H3 forwarding is covered at the supported upper limit as well as the
default. No larger protocol limit or automatic value adjustment is introduced.

The pinned security-tool cache has already been verified cold and warm on the
same revision: the supply-chain job took 410 and 42 seconds respectively, with
every scan retained. Do not repeat that completed experiment without a relevant
change. See [cold](https://github.com/ilhaformosa/maverick/actions/runs/40947204197)
and [warm](https://github.com/ilhaformosa/maverick/actions/runs/40948666434) evidence.

## Delivered — Evidence-Based Product Cache Preparation

PR #90's product workflow took 719 seconds and its main run 671 seconds.
Linux was the critical path; restoring its approximately 4.98 GB compressed
cache took 188/118 seconds. Parallel macOS and CodeQL finished earlier.
These observed runs justify examining cache contents, not dropping checks.

A hosted before/after inventory and a reproduction of the pinned cache action
showed that parent-directory tar recursion bypassed the existing child
exclusions. Product cache v2 therefore uses Cargo's workspace-scoped cleanup
after successful checks and artifact upload, preserving reusable dependencies.
Root, isolated fixture and pilot build directories are covered; no local shared
cache is cleaned. The same paths can restore v1 during migration, while only
successful main runs save v2. See [STATUS.md](STATUS.md#sdk-readiness-and-ci-tool-reuse)
and the associated PR for baseline and warm-run evidence.

## Delivered — H3 Connection Setup

The H3 client previously discarded every resolved server address after the
first. It now tries subsequent addresses after a pre-response network failure,
within the original total connection budget. Focused loopback regressions cover
TLS/frame transfer, certificate-pin rejection, timeout and socket release;
ordinary CLI authentication and forwarding coverage remains in the shared gates.

This does not add parallel dialing or promise recovery when a silent first
address consumes the entire budget. At that delivery H3 was explicit/default-off; new generation follows the active contract below.

Mismatched tunnel paths now receive an explicit rejection before authentication.
Local regressions distinguish the rejection from an authentication timeout;
the CLI cases check target isolation, admission release and successful forwarding
with corrected configurations. Normal authentication and timeout policy remain.

Target setup also observes transport loss so a disconnected H3 session releases
its user-flow slot while resolution or connection is pending. Keep normal TCP
half-close behavior covered alongside cancellation and subsequent slot reuse.
Established relays waiting for target response data likewise end on transport
loss, including after upload FIN, while retaining target-first half-close.
Client relays waiting for local upload after response completion also end on
transport loss. Keep normal half-close in both directions covered alongside it.
SOCKS UDP now uses the native datagram path below; admission, control-close
cleanup and subsequent TCP reuse remain covered.

Explicit server-handle shutdown cancels unfinished setup and notifies active
H3 peers before joining their drivers. Keep same-endpoint restart and subsequent
TCP use covered, with forced process termination distinct from this API path.

## Delivered — Protected Generation, Native UDP and New Connections

The authorized sequence is implemented: generated intermediary configurations
require owner-verified origin protection; direct H3 carries native UDP; an
opt-in dual server shares policy/admission across H2/H3; automatic clients choose
only for new TCP connections. TLS/authentication/protocol failures never cause
fallback, and native UDP never silently becomes reliable H2 UDP. The earlier
opt-in generation is superseded by the active candidate contract below. See the [protection contract](docs/END_TO_END_PROTECTION.md) and
[UDP/selection contract](docs/NATIVE_UDP_AND_SELECTION.md).

## Delivered — Integration and Deployment Preparation

The owner prioritized proxy integration and deployability on 2026-11-10, while
keeping field use deferred. This source delivery now provides:

1. An explicit SDK H3 feature, complete builders and protected-profile roundtrip;
   a listener-free connector reusing the existing pooled TCP and native UDP paths.
2. A current wire integration guide with checked native UDP frame examples.
3. A Linux service template and deployment runbook, with normal CLI stop signals
   releasing server sessions/listeners and tests running only on loopback/CI.
4. Local/CI coverage through the existing native artifact, rollback, dependency
   and scanning gates.

## Delivered — RC.3 Complete Transport Candidate

The owner's decision supersedes the earlier Direct-H2-only Stable scope
and generated-direct H2 default. PR #109 delivered the following together at
`2aeaaf9`, with applicable local/CI and exact native archive evidence:

1. Persistent fixed-target H2 UDP sessions: independent upload/download, stable
   target socket/source port, multiple replies, bounded resources and cleanup.
   Preserve the legacy wire path for configurations omitting the new policy.
2. Core-owned selection for new TCP connections and UDP sessions, with bounded
   reachability avoidance/retry and explicit `native_required` / `allow_reliable`
   UDP policy. Authenticate capability decisions; never replay application data.
3. Public SDK and SOCKS integration using those same sessions and selection rules;
   configuration, protocol vectors and integration documentation.
4. A new versioned candidate with H2/H3 built in. Newly generated direct configs
   use dual servers and automatic clients; fixed H2/H3 remain explicit choices.
   Protected intermediary configurations stay H2 with origin protection required.
5. All applicable product, rustls, H3, retained candidate, security, dependency,
   compatibility, native artifact/SBOM and upgrade/rollback checks, and preserved
   exact-source archives/evidence. No field deployment or public release.

See [the implementation contract](docs/NATIVE_UDP_AND_SELECTION.md). Current
completion/evidence lives in STATUS.md; a passing earlier revision does not
qualify this candidate. Reuse existing implementations and add no new crypto,
configuration framework, FFI layer or automatic host provisioning.

## Delivered — RC.4 Independent Review Corrections

The owner authorized independent RC.3 security review and correction of actual
findings, while keeping field work and publication deferred. The complete
RC.2-to-RC.3 review identified two reproduced resource issues; its immutable
record remains bound to `2aeaaf9`. See [review scope and outcomes](docs/RC3_SECURITY_REVIEW.md).

1. Keep reliable UDP task ownership through cancellable close, retaining normal
   completion, timeout and bounded cleanup behavior.
2. Reserve shared connection/source capacity before QUIC setup and hold it
   through transport completion; retain separate pre-authentication limits.
3. Independently review the replacement patch, run all applicable local/CI,
   dependency and native artifact/SBOM/rollback gates, and preserve exact-source
   RC.4 packages and updated delivery records. Do not overwrite RC.3 evidence.

This is a correction candidate with the existing full transport scope, not
new protocol functionality. No further speculative hardening is required by
the findings. Actual failures take priority over unrelated optimization.

RC.4 `d12c6a6` passed all applicable local gates, PR #110's 8 checks and the
merged main's 6 checks. Both native candidate archives, SBOMs and Beta.4
upgrade/rollback passed. The exact source and artifacts remain preserved;
the independent review and two corrections are complete, not a pending queue.

## SDK Integration Handoff

This bounded delivery makes the completed core easier to integrate:

1. A runnable public-SDK example owns its application I/O, performs
   TCP half-close and persistent UDP with independent replies, reports the
   selected carrier/packet cap, and closes its sessions. It uses generated test
   trust, loopback and ephemeral ports only; keep setup separate from real
   consumer configuration.
2. The integration guide documents Cargo dependency/feature setup, ownership
   and error handling, links the full example, and distinguishes this source
   companion from the qualified RC.4 archives. No runtime/API/dependency changes.
3. The example executes in the existing product/rustls/H3 gates, including fixed
   H2, fixed H3 and auto with both supported UDP policies. Keep all current CI,
   security, artifact/SBOM and rollback checks; record exact revisions/results.

Acceptance is real SDK forwarding and clean completion in each supported
example mode, applicable local/CI success and a preserved integration handoff.
Failure/recovery, security rejection and protected-route coverage remain in
the existing regression suites; the example is not another selection engine
or a substitute for those tests. Field work and Stable publication remain deferred.

Performance-based selection is frozen until explicitly unfrozen: no scoring,
continuous speed tests, background ranking or preparatory framework. Keep
existing necessary checks. Active-session migration and seamless cross-carrier
resumption are permanently out of scope, with no reserved future design.

External client development, endpoint/IP-block recovery, node distribution and relay infrastructure
management are outside scope. Field trials remain deferred. Ordinary resolved
address attempts and connection cleanup remain product work. Do not restore
archived prerequisite chains or add a new crypto framework.

## Continuing Execution Discipline

Protocol/SDK functionality remains frozen. PR #112 completed the authorized
[Stable release tooling](docs/STABLE_RELEASE_TOOLING.md), independent review,
all applicable local checks, PR 8/8 and exact-main 6/6. RC.5 `e4a21e2` includes
only the required rustix 1.1.6 dependency correction beyond the existing
runtime scope; both native packages/SBOMs, Beta.4 rollback and Stable-format
rehearsals passed. The standalone H3 fixture version correction is included.
Do not repeat this tooling work or introduce new protocol/SDK features.

The owner separately authorized an RC.5 checkpoint tag and prerelease on
2026-11-11, plus explicitly allowlisted local cache/duplicate-output cleanup.
The checkpoint preserves the reviewed source and exact qualification bytes;
its current publication state is in STATUS.md. Field deployment and Stable
publication are still deferred. Documentation after this source commit does
not relabel or rebuild the frozen RC.5 checkpoint.

Judge further CI changes by restore, rebuild and whole-workflow time together.
A smaller archive alone does not establish a faster PR; runner variation and
parallel CodeQL/macOS work can limit the benefit. Do not repeat the completed
cache experiment without a relevant change or unresolved failure, or add a
recurring benchmark. Preserve every quality check.

Concrete ordinary-use failures still take priority. H3 pooling and further CPU
work need a measured problem. New-connection selection is authorized above. A remote-status
capability needs defined observations and freshness; local listeners or
cumulative counters cannot establish health. The SDK entry now has explicit H3
support and real forwarding tests. Additional language bindings or adapters
need a concrete consuming application requirement.

## Proposed Field Acceptance — Discussion Only

This historical proposal is inactive. The [current limits](docs/LOCAL_VALIDATION.md#one-hour-validation-limit)
take precedence over every earlier duration or candidate mentioned below.

This is the field plan proposed before the one-release waiver. A future trial
requires a fresh choice of candidate and environment. The original candidate was the
published RC.6 checkpoint at `9adc014`, replacing the earlier RC.5 field
proposal. Obtain its exact CI-qualified Release assets and independently verify
them. No infrastructure or client application work is silently included.
Private environment identifiers and credentials stay outside the repository.
Do not change the development Mac's network or Surge settings.

1. **Agree the environment and limits.** Name an owner-controlled, fresh Linux
   x86_64 test origin, an Apple Silicon client/test device, an owner-controlled
   intermediary test route, duration, traffic/cost cap, operator and stop/cleanup
   decision. Follow the existing host preparation policy only after explicit
   authorization; no provider, region, host purchase or network change is assumed.
   A missing intermediary environment leaves that matrix cell unqualified.
2. **Freeze and install the exact files.** Obtain both qualified RC.6
   sets, independently verify digests/source identity, prepare private
   credentials, valid certificates/origin pins and matched rollback backups,
   and check actual
   service start/stop/restart on the named host. Use explicit test-client
   endpoints or a separately approved test device, not a Mac system-proxy change.
3. **Exercise each route with the RC.6 clients.** On the separate Apple Silicon
   test Mac, run the packaged CLI with `maverick client -c client.generated.yaml`.
   Point a dedicated browser profile at its local SOCKS5 listener for browsing,
   video and downloads. Use a SOCKS5 UDP ASSOCIATE client for application UDP.
   For individual TCP/UDP measurements, use a caller of the matching Rust SDK
   configured for the same route and a controlled remote target. The bundled
   SDK example and CLI `user-smoke` both create their own loopback environments.

   | Route | Test client and configuration | Carrier evidence for a successful session | Pass criteria |
   |---|---|---|---|
   | Direct H2 | CLI and SDK with the fixed pair from `gen-config --h2` | Verified transfer through the H2-only origin. SDK reports TCP `H2` and UDP `H2Reliable`. | TCP content matches in both directions. Persistent UDP with `allow_reliable` delivers independent replies through the same target-facing source port. A fixed H2 configuration with `native_required` is rejected. |
   | Direct H3 | CLI and SDK with `gen-config --quiche-h3`. Exercise each UDP policy. | Verified transfer through the H3-only origin. SDK reports TCP `H3` and UDP `H3Native`. | TCP content matches. Both UDP policies deliver native datagrams within the session's reported limit (at most 1200 bytes). An oversized send is rejected or dropped. Native delivery allows loss and reordering. |
   | Direct auto | CLI and SDK with the default dual server and auto client. Open fresh sessions under each UDP policy. | For TCP, correlate the CLI selection line below with completed data transfer. The SDK reports the actual TCP and UDP carrier for each admitted session. | With H3 healthy, fresh sessions use H3. During a verified pre-response H3 outage, new TCP uses H2, `allow_reliable` UDP uses `H2Reliable`, and `native_required` UDP fails to open. After recovery and cooldown, new sessions use H3 again. |
   | Protected intermediary H2 | CLI and SDK with the protected pair from `gen-config --relay` and the independently verified origin identity. Route both through the test intermediary. | The intermediary terminates outer TLS and forwards to the protected origin. The SDK reports TCP `H2` and UDP `H2Reliable`. Verify inner origin authentication separately. | TCP and reliable UDP deliver synthetic markers in both directions. Inspect the decrypted outer body at the intermediary for the synthetic authentication identifier, proxy target and payload markers. All must remain unreadable. A wrong inner CA, name or pin must fail before target access. |

   Use the [configuration recipes](docs/DEPLOYMENT.md#prepare-private-configuration)
   for the fixed carrier, UDP policy and protected origin settings. For each auto
   policy, keep the same CLI process or SDK connector across outage and recovery
   so that new sessions exercise its 30-second avoidance window.

   **Reading the carrier.** For an isolated auto TCP request, start the CLI with
   `RUST_LOG=maverick_client::connection_manager=debug` in its process
   environment. Match `automatic selection chose H2 for new TCP connection`
   or its H3 counterpart to that request. The line precedes target admission,
   so require the target's verified response. For auto UDP through the CLI,
   isolate one SOCKS association and correlate its known transfer with sustained
   bidirectional TCP (H2) or QUIC/UDP (H3) traffic on the origin's Maverick
   port. An initial probe alone cannot identify the carrier that delivered data.
   If attribution is ambiguous, record the CLI carrier as unverified. For an
   SDK session, read [the returned session's carrier and UDP limit](docs/INTEGRATION.md#integration-acceptance)
   directly. An SDK result applies only to that SDK session.

   **Recording a pass.** Record attempts and completions per route, client and
   policy. For a failure record the last observed stage (connection, identity,
   authentication, target admission or transfer) and mark unknowns explicitly.
   Compare synthetic TCP bytes at both ends. For each UDP route, check packet
   boundaries, repeated independent replies, source-port continuity, the reported
   size limit and resource release on close. For the [intermediary check](docs/END_TO_END_PROTECTION.md#acceptance),
   use a synthetic target that receives the marker in plaintext after Maverick
   decryption. Keep the origin key only at the origin. Record marker checks as
   present or absent without retaining bodies or credentials. The intermediary
   can still see the origin TLS name, timing and traffic volume.

4. **Check failure and recovery before the soak.** In the authorized test
   environment, make the H3 path unreachable and restore it; verify TCP and
   eligible reliable-UDP new sessions can select H2, native-required UDP cannot,
   and later opens retry after the existing 30-second avoidance expires. Do not
   mutate the Mac's networking. Wrong credentials, certificate/name/pin and
   malformed protocol must not trigger fallback. UDP target silence must not
   classify the tunnel as dead or replay data. Existing sessions keep their
   carrier and may fail on disruption; seamless migration is not an acceptance
   criterion. Observe session cleanup and bounded resource use with existing
   tools. Check existing configurations with omitted transport or UDP settings
   against their [documented behavior](docs/NATIVE_UDP_AND_SELECTION.md#scope-and-defaults).
5. **Exercise real rollback, then perform ordinary use and a 72-hour soak.**
   Validate both native platforms' installation/config restore. Beta.4 only
   supports the older direct-H2 route: use an isolated, explicit matching
   binary/config pair for that drill and then restore RC.6. Never weaken an
   origin-protected configuration or pretend Beta.4 restores H3/protected-route
   functionality. After functional/fault/rollback tests, freeze the accepted
   RC.6 configuration for the soak and ordinary browsing/video/download plus
   intended UDP application use within the agreed traffic budget. A runnable
   SDK example alone does not establish proxy-app interoperability.
6. **Record the go/no-go.** Every required matrix cell must have attributable
   evidence; TCP transfers must preserve content; UDP must obey its documented
   delivery/size semantics; there must be no unresolved security bypass,
   unexplained crash, persistent resource growth or blocking intended-use failure.
   Keep failures and uncertainties visible. A runtime/dependency fix creates a
   replacement RC and repeats affected exact-candidate gates; do not silently
   change the checkpoint or broaden scope. Only after owner acceptance perform
   the narrow Stable version/note promotion review, final package qualification
   and a separately authorized Stable publication.

The practical order is a short functional/fault/rollback session followed by
three days of normal use/soak and final review. Exact dates, applications and
budgets remain to be agreed. Paid audit, extra platforms, FFI bindings, new
providers, performance ranking and active-session migration are not added as
new mandatory work.

## Historical field prerequisites before the November 19 waiver

The owner has deferred named-environment installation, ordinary use and field
rollback. Stable must cover H2/H3 and TCP/UDP and the supported protected H2
intermediary route; field evidence must cover that matrix. The historical
Direct-H2-only qualification is insufficient. A changed release needs a new RC and the applicable exact-candidate
security, compatibility, artifact, supply-chain and native rollback evidence;
do not replace RC.2 assets or count older evidence as a newer candidate's pass.
See the [release contract](docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md).

Standard CONNECT-UDP, complete runnable Config v2/migration, auth v3, TUN
and additional providers are not
automatic prerequisites for this work.
Browser equivalence, field performance and production claims need evidence for
those claims. Paid audit, signing or provenance work belongs to a specific
approved release need.

## Execution Discipline

- Deliver one observable user result with its implementation, relevant tests
  and documentation. Measure time to verified usefulness, not PR count.
- Use the shared local/CI entry and preserve every required quality check.
  Review before the first push; continue independent work during CI and resolve
  failed main checks before dependent integration.
- Measure the whole CI critical path and preserve every scan and native
  artifact/rollback check. A faster noncritical job need not shorten completion.
- Repeat a passing long test only for a relevant runtime change or unresolved
  failure. Use focused regressions first, including native checks for OS-sensitive
  fixtures, before expensive workloads.
- Keep this task's builds/profiling out of performance runs, record anonymous
  host context and report incomparable conditions honestly. Other projects
  continue running; background load never turns a failing assertion into a pass.
- Preserve existing configuration meanings and keep field validation deferred.
  New direct generation uses dual/auto as authorized above. Phase 3 recovery, giant
  convergence, policy-only prerequisite chains and new receipt/registry/watchdog
  systems remain stopped.
