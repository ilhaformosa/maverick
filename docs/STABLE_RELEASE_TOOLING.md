# Stable release tooling preparation

## Reviewing package jobs

The public gate requires the native Linux and macOS jobs, the Linux
rustls and experimental builds, and the isolated macOS research job.
The Linux variants job also runs the isolated delivery and publication
fixtures. The public gate checks the step outcome. Tag qualification checks
the same named step on that first-attempt main run alongside the product
harness and both platforms' installed program checks.
The alternate Linux builds share the checkout, compiler and restore
definitions with the native job. They run on a different machine and
have no cache save or artifact publication step. Each required job
must pass for product changes. A skipped, cancelled or failed variant
blocks the public gate. The scope check handles documentation changes
separately.

Check the Bash and jq versions in the coverage step. The Mac job runs
the shell fixtures before restoring dependencies and the Linux product
harness runs them before its own compilation. Replaying the 22 complete
records from a [failed Mac job](https://github.com/ilhaformosa/maverick/actions/runs/50864671334/job/156995573680)
reproduced the failure. The old expression
passed with jq 1.7.1 and returned false with 1.8.1. Binding the pause
count before the conditions made both versions agree. Keep the negative
cases and review the shared delivery step separately from profile counts.

Inspect the [shared H3 record](LOCAL_VALIDATION.md#shared-h3-delivery-and-recovery)
for each role. A comparison needs three unpaused trials and two at
each intentional pause per program. A complete record includes the
fresh recovery replies. The operator drill uses the candidate to prepare
new private credentials and retains the original four-state rollover
test for both installed programs.

`test-stable-patch-interop.sh` labels the target, reference version,
current step and number of completed baselines. Check the last
`package trial` for the route and installation phase, the paused H2
direction, or the H3 mode, client count and candidate flag. The original
failed process status still fails the gate. A partial run cannot qualify
a release. Upgrade and Beta.4 checks follow the native comparison.

A [Linux installation check](https://github.com/ilhaformosa/maverick/actions/runs/50905729154/job/157137461395)
saw the 1.2.2 server exit before readiness on the protected H2 route
after changing only the client. The original test discarded stderr.
A controlled test with the released programs produced the same exit
status when a client held the server port. It does not establish the
cause on that runner.

Keep the original server address through all five states. After checking
both installations offline, start the server and verify its bound address
before starting the client on an OS-assigned port. The harness drains
child stderr in memory and classifies only the first 4 KiB using fixed
labels. It never exports child text or retries a failed startup. An
unclassified exit is still a failure.

For `--all-published`, prepare public files with up to four concurrent
downloads before starting traffic. Optionally set `MAVERICK_STABLE_ARCHIVES`
to an existing local directory of published archives and matching
`.sha256` sidecars. Present pairs are copied into the private scratch
directory. Every pair must pass the same pinned digest and static
checks. A bad copy fails, with no silent replacement. The input directory
is read only. No remote cache upload is needed.

Cargo selects the installed-comparison and matrix test programs once
for their original locked feature sets. Keep the workspace, compiler
and dependency checks unchanged. Each baseline gets separate processes,
independent fixtures, all route checks and both rollback directions.
Within one version the silent UDP fallback runs alongside the five other
routes. Its server still binds first and the original fallback deadlines
remain in effect. Each timing line names the route and installation state.
Both groups finish before the next baseline or performance trial.
The default-off candidate still checks dependency isolation and the
peer-push behavior of a separate library experiment. Its registry and
workspace checks require a quiet build tree. Keep that gate separate
from concurrent builds or package measurements.

## Build provenance review

The release workflow downloads the exact six assets from a successful,
first-attempt main run. It revalidates both archives and both inventories
before publication. Keep the tag, release verification, local manifest
and direct byte comparisons. [Immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases)
bind the published release to its tag and assets.

A [build attestation](https://docs.github.com/en/actions/concepts/security/artifact-attestations)
would add evidence of the builder, source and workflow for a specific
artifact digest. This is useful to a recipient who cannot retrieve the
original CI job files. It cannot establish that the program is safe, that
a source build is reproducible or that a local desktop bundle is signed.
Public attestations create persistent public transparency records.

There is no new signing or token permission here. If separately approved,
produce provenance in the trusted native **build** jobs on main, restricted
to exact reviewed outputs. Avoid attributing a build to the later download
and publication job. Keep pull requests and documentation-only jobs
read-only. GitHub's [binary instructions](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations)
require contents read, identity token write and attestation write. Evaluate
the pinned action, permissions, public metadata, output selection,
additional service dependency and failure handling before enabling this.
Require verification against the intended repository, workflow and source
revision for both targets. A missing, mismatched or stale proof must stop
a release that claims this guarantee.

## Stable 1.10.0

Qualify the CLI and SDK together. The local [Mac app](../apps/macos/README.md)
uses a separate version. Run its Swift tests against the verified native
CLI in a temporary directory. Publish only the existing six CLI assets.
The independent Cargo project must pass for both server executables in
each native job. Keep its own lockfile in the dependency audit and the
Rust cache key. Retain the previous guide as a versioned fixture.

The rehearsal includes 22 published releases through 1.10.0. Expand
the matrix only after public downloads match the reviewed release files.
A GitHub release statement covers the annotated tag and files. It does
not attest to the build process.

### Hosted Linux tools

A hosted job can fail during package setup when an unrelated vendor
repository rejects an index request. For product checks, dependency
audits and release jobs, [the installer](../scripts/install-linux-tools.sh)
uses the [Ubuntu source file](https://manpages.debian.org/trixie/apt/sources.list.5.en.html)
from the [runner image](https://github.com/actions/runner-images/blob/main/images/ubuntu/scripts/build/configure-apt.sh).
The [APT options](https://manpages.debian.org/trixie/apt/apt-get.8.en.html)
apply only to index refresh and installation. A missing source file, a
failed Ubuntu refresh or a failed install stops the job. Keep signature
checks enabled. Test-server preparation has its own procedure.

### Publication procedure

Follow the [stable release policy](V1_2_RC_STABLE_RELEASE_CONTRACT.md#stable-release-policy).
Only a green first-attempt main run for the precise reviewed commit qualifies.
Verify the Rust, Swift and Actions analyses and the open alert inventory
before tagging.
Confirm the stable approval variable is free, set `MAVERICK_STABLE_APPROVED_SHA`
to that commit, verify the annotated tag locally and push just that tag.
The tag workflow repeats the main scanning check, refreshes advisories,
rechecks the archives and inventories, and publishes with
`--prerelease=false --latest=true`. Compare every download with that run
and retire the one-commit approval after confirming it is still yours.

The installed CLI comparison uses the latest verified baseline in the
same native job. Keep transfer checks mandatory and record throughput
separately. Shared build machines cannot establish a user speed guarantee.
Keep the previous guide unchanged in the 1.9.0 release fixture and
verify the digest of the 1.10.0 guide separately. Run all 22 pinned
baselines on each native target. Compare both the original fixed
transfer and the fixed-duration mixed load. Inspect the actual delivered
counts, per-client delay and queue drops even when both tests pass.
For 16 targets using a single connection, check 111 reuses before
recovery and two more for post-load TCP and UDP. Count the shared
transport drops once. Inspect the unpaused windows and the
10, 20, 40 and 60 ms receiver interruptions separately. Preserve the
separate four-client test. The candidate must also complete an existing
and a new H2 request while two other readers remain paused, then deliver
all retained data. Check both directions on both TLS profiles. Review the
[macOS network memory counters](LOCAL_VALIDATION.md#diagnosing-socket-memory-pressure)
alongside any connection resets.

### 1.10.0 qualification

[Run 50884063266](https://github.com/ilhaformosa/maverick/actions/runs/50884063266) qualified the
[native packages](https://github.com/ilhaformosa/maverick/commit/a68e509288d6057a68e869c5dbb3573e6ce70048) against 21
previous versions. The [publication run](https://github.com/ilhaformosa/maverick/actions/runs/50888311061)
rechecked the exact six files. The [manifest](releases/v1.10.0.manifest)
matches both the release statement and each download.
See the [acceptance record](ACCEPTANCE_1_10.md).

### 1.9.0 qualification

The [qualified main run](https://github.com/ilhaformosa/maverick/actions/runs/50733242620)
covered 600 cases per platform against twenty releases. The
[tag workflow](https://github.com/ilhaformosa/maverick/actions/runs/50737169578)
published the six files in the [unsigned manifest](releases/v1.9.0.manifest).
See the [release and local checks](LOCAL_VALIDATION.md#published-190-packages).

### 1.8.0 qualification

The [reviewed main run](https://github.com/ilhaformosa/maverick/actions/runs/50554779227)
passed 570 cases per platform against 19 releases. The
[tag workflow](https://github.com/ilhaformosa/maverick/actions/runs/50559517710)
published the six files in the [unsigned manifest](releases/v1.8.0.manifest).
Compare the downloaded files with the separately trusted manifest before
running an installation. See the [package and pressure checks](LOCAL_VALIDATION.md#published-180-packages).

### 1.7.0 qualification

The [1.7.0 qualification](https://github.com/ilhaformosa/maverick/actions/runs/50446438107)
passed 540 cases per platform using 18 earlier releases. The
[tag run](https://github.com/ilhaformosa/maverick/actions/runs/50449358397)
published the six files in the [unsigned manifest](releases/v1.7.0.manifest).
See the [download drill](LOCAL_VALIDATION.md#published-170-packages)
for package verification, mixed-version operation and recovery.

### 1.6.2 qualification

The [1.6.2 qualification](https://github.com/ilhaformosa/maverick/actions/runs/50332409109)
passed 510 cases per platform using 17 earlier releases. The
[tag run](https://github.com/ilhaformosa/maverick/actions/runs/50345917149)
published the six files in the [unsigned manifest](releases/v1.6.2.manifest).
See the [download drill](LOCAL_VALIDATION.md#published-162-packages)
for verification of the archives and recovery from the previous version.

### 1.6.1 qualification

The [1.6.1 qualification](https://github.com/ilhaformosa/maverick/actions/runs/50288013533)
passed 480 cases per platform using 16 earlier releases. The
[tag run](https://github.com/ilhaformosa/maverick/actions/runs/50299517493)
published the six files in the [unsigned manifest](releases/v1.6.1.manifest).
The [download drill](LOCAL_VALIDATION.md#published-161-packages)
covers matching archives and recovery with the previous version.

### 1.6.0 qualification

The [1.6.0 qualification](https://github.com/ilhaformosa/maverick/actions/runs/50230742164)
passed all 450 cases on each platform. The [tag run](https://github.com/ilhaformosa/maverick/actions/runs/50234830189)
published the six files in the [unsigned manifest](releases/v1.6.0.manifest).

### 1.5.0 qualification

The 1.4.0 installation guide has a frozen copy in the release fixtures.
The 1.5.0 guide has a separate digest. Keep 1.3.3 in the single-stream
interoperability drill. The [1.5.0 qualification](https://github.com/ilhaformosa/maverick/actions/runs/50088615740)
passed all 420 cases per platform against the 14 previous releases. The
[tag run](https://github.com/ilhaformosa/maverick/actions/runs/50093202547)
published the six files in the [unsigned manifest](releases/v1.5.0.manifest).
Native comparison output records both worker settings, server queue counts,
application UDP receipts and small-request latency under load.

## 1.4.0-beta.1 preview

This preview uses the full H2/H3 package and dependency checks. The
release channel and package profile are separate. The only approved 1.4 preview is `1.4.0-beta.1`. The tag workflow must use both archives from
the qualified main commit, verify their inventories and publish with
`--prerelease --latest=false`. Stable releases still require approval
for the exact revision. The [preview check](DEPLOYMENT.md#check-the-140-beta1-preview)
does not use a stable manifest.

The original November 11 tooling review covered only local and CI
verification. Historical preparation sections below grant no publication
or deployment authority.

## Offline development after 1.3.3

Keep local builds out of the download directory. Set
`MAVERICK_PILOT_DIST_DIR` to an absolute path for a new
private staging directory when running `scripts/build-pilot.sh`. The default
remains `dist/`. Identify each build by its full Git revision, target and
archive hash. Never treat a local rebuild as a published archive.

The [download check](DEPLOYMENT.md#check-downloaded-files-before-extraction)
and the native recovery matrix share the archive digests for 1.3.2,
1.3.3, 1.4.0, 1.5.0, 1.6.0, 1.6.1, 1.6.2, 1.7.0, 1.8.0, 1.9.0 and 1.10.0.
To prepare a new record,
compare all six published files to the qualified run first. Verify the two archives and locked inventories.
Generate the matching unsigned manifest with
`scripts/pq-release-manifest.sh create "$version" "$commit" "$assets"`.
Review it separately before adding that release to the recovery matrix.

<a id="stable-140"></a>

The 1.4.0 qualification matrix contains thirteen published baselines from
1.2.0 to 1.2.8 and 1.3.0 to 1.3.3, thirty cases per baseline and platform.
Subsequent checks include the [1.4.0 downloads](releases/v1.4.0.manifest)
as the fourteenth stable baseline, giving 420 cases per platform.
The 1.6.0 release was qualified against 15 baselines, 450 cases per
platform. The 1.6.1 release used 16 baselines. The 1.6.2 release
used 17, the 1.7.0 release used 18 and the 1.8.0 release used 19.
The 1.9.0 release used 20 baselines and 600 cases per platform.
The 1.10.0 release used 21 baselines and 630 cases per platform.
With 1.10.0 pinned, subsequent checks cover 22 baselines and 660
cases per platform. Keep 1.3.3, 1.4.0, 1.5.0, 1.6.0, 1.6.1, 1.6.2,
1.7.0, 1.8.0 and 1.9.0 for H3 requests in both directions.
Only 1.3.3 requires the single-stream compatibility path.
Use the latest baseline for starter parity, native profiles and rollover.
Use `scripts/test-stable-patch-interop.sh OLD_ARCHIVE NEW_ARCHIVE` for
one local pair. The `--all-published` option downloads historical packages.
An individual local comparison is a subset of the release checks.

## Stable patch 1.2.3

Both native jobs run the CLI configuration tests against the executable
extracted from the candidate archive during the published 1.2.2 drill.
The same archive is used for all Stable mixed-version and rollback cases.
The installation guide adds commands for staged certificates and credential
switches. The artifact verifier retains the original guide digests for earlier
releases. Publication requires approval for the qualified main commit.

## Stable patch 1.2.2

1.2.2 shares the installation guide and full H2/H3 package profile with
1.2.1. The native package drill pins the published archive and source for
each Stable baseline (1.2.0 and 1.2.1) on each platform. The tagged workflow
retains the one-commit approval, six-file verification and exact-run selection.

## Stable patch 1.2.1

The same annotated-tag, exact-commit approval and six-asset publication
checks apply to 1.2.1. The archive includes the patch installation guide.
The verifier retains the original 1.2.0 guide digest and requires the full
H2/H3 profile for both versions. Both native jobs compare their actual
candidate archive with the pinned published 1.2.0 archive on six loopback
routes before uploading the candidate. The separate Beta.4 drill remains
part of both jobs.

## November 19 promotion decision

For 1.2.0 the owner approved publication and deferred field acceptance until
after release. The exact-SHA approval still binds the release to the reviewed
Stable commit and its CI-qualified packages. The original tooling decisions
below predate that exception. See the [release contract](V1_2_RC_STABLE_RELEASE_CONTRACT.md#owner-decision-for-v120-only--2026-11-19).

## Small implementation boundary

Protocol/SDK Rust functionality, wire/auth/configuration semantics and client
selection remain frozen. CI dependency checks detected RUSTSEC-2026-0486 in
rustix 1.1.4, requiring its minimal patch to 1.1.6 and a new RC.5 package identity.
Only rustix changes registry version/checksum; independent RC.5 review and fresh
native candidate evidence are required. RC.4 `d12c6a6` and its historical records
remain preserved. Tool rehearsals are not independent candidate qualification.

`release-channel.sh` accepts only `1.2.0-beta.N`, `1.2.0-rc.N` (positive integers
without leading zeros) and `1.2.0`. The tag verifier still requires an annotated
tag directly targeting the checked-out commit on main. Classification never
creates a tag or authorizes publication.

| Version | GitHub prerelease | Latest | Extra publication condition |
|---|---|---|---|
| Beta | true | false | Existing exact-tag/commit/artifact checks |
| RC | true | false | Existing exact-tag/commit/artifact checks |
| Stable `1.2.0` | false | true | Repository variable `MAVERICK_STABLE_APPROVED_SHA` exactly equals the selected commit |

The Stable approval is absent by default. Only a later explicit owner decision,
after the required field acceptance and independent promotion review, may set
it for one exact commit. No wildcard, branch name or older candidate approval
is accepted. The publication workflow checks it before qualification and again
in the publishing job immediately before producing the release arguments.
It is an operator authorization gate, not machine evidence that field use
happened. To stop an already running release, cancel that run; changing a
repository variable is not an in-flight revocation protocol.

All existing six-file selection, source/target/digest matching, privacy checks,
release-note snapshot/recheck, tag/main recheck and immutable release handling
remain. The workflow consumes the successful exact-commit CI archives; it does
not rebuild during publication. Existing artifact names retain `pilot` and
the internal `rc-candidate` job labels for compatibility. File contents and
SOURCE.txt identify the exact version and revision.

Stable package verification requires the full H2/H3 feature profile and both
TCP/UDP native smoke modes. Its SBOM must match that full locked dependency
graph. The stable installation guide retains experimental/non-production
limitations while avoiding a false prerelease label. Legacy Beta/RC archive
profiles remain unchanged. The rollback drill defaults to the workspace package version. It accepts RC.4
through RC.7 and Stable 1.2.0. The Beta.4 partner and its digests stay pinned.

RC.6 maintenance upgrades the SBOM generator to cargo-cyclonedx 0.5.10.
Verification derives the required generator version from the selected source
revision, so historical published SBOMs retain their original tool identity.
This changes neither publication authorization nor the final upload gate.

## Post-1.3.1 release verification

Both native jobs exercise eleven published baselines, 1.2.0–1.2.8 and
1.3.0–1.3.1. Each runs 330 loopback transfer and recovery cases. The
strict hybrid H2/H3 check also runs with every baseline from 1.2.8.

For a release, the read-only verification job looks up the first attempt
of the successful main push for the tagged commit. It requires both native
jobs and their recovery steps to have succeeded, including the full Linux
product harness. This reuses the tested main build. The tag job still
runs its SBOM regression suite. Immediately before handing the two
artifact IDs to publication, it clones the RustSec database, logs its
revision and audits all five locked dependency lists against that snapshot.
A failed fetch, tool error or advisory blocks the handoff. The publishing
job independently verifies the six files, tag and exact-commit approval.

## Validation without publication

The existing release gate suite tests valid/invalid versions, annotation/main
checks, artifact tampering and H3/UDP omissions. It also executes the workflow's
actual publication-argument block using a local `gh` stand-in. Missing/wrong
Stable approval must never reach that stand-in. Approved Stable, Beta
and RC runs must pass exactly the expected arguments and six files.
The workflow, Linux tool installer and final publication step have separate
digest checks. Mutation tests check for altered inputs. Synthetic tags
exist only in isolated test repositories.

The release workflow lists push runs of `ci.yml` on `main` for the tagged
commit. It reads completion and success directly from each run. A partial
listing cannot establish uniqueness and stops qualification. The workflow still
requires one completed, successful first attempt with the exact workflow and
commit, then checks both platform artifacts from that run.

An offline replay of the [1.2.1 qualification record](https://github.com/ilhaformosa/maverick/actions/runs/44840213099)
used the saved run and artifact metadata, and an empty success-filtered response
to reproduce the [first publication attempt](https://github.com/ilhaformosa/maverick/actions/runs/44843087555/attempts/1).
The previous query stopped. The updated query selected the original Linux
artifact `14681162677` and macOS artifact `14681253592`. The regression suite
executes the workflow lookup with a local GitHub API stand-in. It verifies
the selected IDs and publication arguments on success. Pending, failed,
ambiguous or unrelated runs and incomplete or expired artifact sets leave
the publication stand-in untouched. The replay uses the artifacts' recorded
state at qualification time.

`test-stable-release-rehearsal.sh` creates a private source snapshot with no
remote or tags, changes only workspace package versions to `1.2.0`, and records
the actual source commit separately from its local synthetic fixture commit.
The independent H3 fixture keeps its own 0.0.0 version; a locked offline
metadata check rejects any mismatch before packaging.
It builds a real full-feature binary, verifies its native H2/H3 TCP/UDP behavior,
generates and verifies full SBOMs, runs the existing SBOM negative suite, and
performs native Beta.4 upgrade/rollback. Both CI platforms run it after the
ordinary candidate checks. Rehearsal files are not uploaded as release assets.
Local output is preserved for evidence; the script does not clean shared caches.

```sh
./scripts/test-stable-release-rehearsal.sh \
  --previous-dir /path/to/verified-beta4-files \
  --output /path/to/new-private-rehearsal-directory
```

The output must be new; source must be clean; the host must be one of the two
supported native targets. Inputs are the existing pinned Beta.4 archive and
checksum for that host. The script needs the same Rust/native tools and pinned
SBOM generator as ordinary candidate verification. `REHEARSAL.txt` distinguishes
test artifacts from releasable files. This is packaging/tooling evidence,
not exact-candidate security sign-off, field evidence or Stable publication.

## Later authorized promotion

After field acceptance, choose the exact passing candidate and perform the
narrow version/release-note/tooling promotion review under the
[release contract](V1_2_RC_STABLE_RELEASE_CONTRACT.md). Generate and qualify the
actual Stable archives/SBOMs, review the exact files and publication decision,
then configure the matching approval and create the annotated release tag only
when explicitly authorized. Existing local rehearsal files are never promoted.
Changing runtime code or dependencies still requires a replacement RC.

CI qualification artifacts currently expire after seven days. Plan promotion
while the exact run's files are available; local copies preserve evidence but
do not bypass the workflow's exact-run artifact selection. If they expire,
resolve qualification deliberately under the contract rather than disabling
selection or uploading different bytes.
