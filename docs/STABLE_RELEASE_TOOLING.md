# Stable release tooling

Use the [Stable release policy](V1_2_RC_STABLE_RELEASE_CONTRACT.md#stable-release-policy)
and the [current validation limit](../STATUS.md) for every release.
The [current product record](../STATUS.md) links the published version
and its evidence. This guide explains the procedure.

## Reviewing package jobs

The public gate requires the native Linux and macOS jobs, the Linux
rustls and experimental builds, and the isolated macOS research job.
Both auxiliary jobs run the four H3 groups, verify upstream QUIC and
check the isolated candidate. Each H3 group must pass exactly once on
each auxiliary host. The native jobs retain the installed H3 comparisons.
The Linux variants job runs both the product harness and the offline
delivery and publication fixtures.
It checks the latest release tag against its manifest and compiles
that version's example source with the current SDK, example manifest
and lockfile. The public gate
requires both upstream outcomes, both harness steps and that upgrade.
The native jobs run the current example against both the candidate
and the last published server. After a release is pinned, those
server versions can coincide.
Tag qualification checks the actual named steps on the same first-attempt
main run alongside the product harness and both installed program checks.
The alternate Linux builds share the checkout, compiler and restore
definitions with the native job. They run on a different machine and
have no cache save or artifact publication step. Each required job
must pass for product changes. A skipped, cancelled or failed variant
blocks the public gate. The scope check handles documentation changes
separately.

Check the Bash and jq versions in the coverage step. The Mac job runs
the shell fixtures before restoring dependencies and the Linux product
harness runs them before its own compilation. Replaying the 22 complete H3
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
test for both installed programs. In a separate H2 exercise it changes
the certificate and credential together. Each combination of installed
client and server programs must reject the old handoff, a stale pin and
a revoked key, then return TCP and UDP data with the replacement.
Use the [operator guide](OPERATOR.md#5-replace-exposed-access) for the
difference between preparing files and revoking live access.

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
Both platforms run one version and one route at a time, including
the silent UDP fallback. Keep the offline client and server checks
concurrent. The latest peer owns the performance trials.

In the [first main run after pairing](https://github.com/ilhaformosa/maverick/actions/runs/51638343684/attempts/1)
the 1.6.0 dual server reported a busy address at its first restart on
Linux. The original port was unreserved through file replacement and
offline checks. The identity of the other socket is unknown.
A [later Mac run](https://github.com/ilhaformosa/maverick/actions/runs/51912658147)
failed to start the upgraded direct H3 server against 1.6.2. The
reservation before startup succeeded. We could not identify the other
socket. Serializing live versions and routes removes a source of
competition for ephemeral ports. Static archive inspection stays parallel.

On both hosts, reclaim the original server address after every stop that
precedes another installation. Release it only for the next server start.
A bind conflict fails the comparison. Never change the address, skip a state
or retry a failed start. Keep every fallback deadline and timing record.
The short handoff to the server still requires a free port.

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

## Preparing a Stable update

Qualify the CLI and SDK together. The local [Mac app](../apps/macos/README.md)
uses a separate version. Run its Swift tests against the verified native
CLI in a temporary directory. Publish only the existing six CLI assets.
The independent Cargo project must pass for both server executables in
each native job. Keep its own lockfile in the dependency audit and the
Rust cache key. Retain the previous guide as a versioned fixture.

### Versions and guides

The [channel classifier](../scripts/release-channel.sh) holds the exact
Stable allowlist. Listing a version grants no publication approval.
The last entry uses the current installation guide.
The first eleven packages have frozen identities in the
[installed comparison](../scripts/test-stable-patch-interop.sh). Later
published packages use their individual [manifests](releases/).
The [offline fixtures](../scripts/test-release-gates.sh) independently
specify both expected lists. Missing entries, unexpected additions and
order changes fail the comparison.

```sh
version="$(awk -F'"' '/^version =/ {print $2; exit}' Cargo.toml)"
./scripts/release-channel.sh --list stable
./scripts/release-channel.sh --list manifests
./scripts/release-channel.sh --guide "$version"
```

1. Copy the previous guide unchanged to
   `crates/maverick-tests/fixtures/release/START_HERE.VERSION.txt`,
   substituting the previous version for `VERSION`. Update the
   [current guide](STABLE_START_HERE.txt) and separately pin its SHA-256
   in the [archive verifier](../scripts/verify-pilot-artifact.sh).
   Preserve all earlier digests, including shared patch guides.
2. Prepare the workspace version, lockfiles and
   `docs/releases/vVERSION.md`. Append the new literal version as the
   final entry in `stable_versions` and `fixture_stable`, after the
   manifest expansion in each array. Leave both manifest lists unchanged.
   Set the README release link, Quick Start download link and archive
   prefix for this version **before** qualification. Describe the files
   as conditional on publication. Only add the new manifest and acceptance
   links once the downloads have been verified. Leave old tags intact.
3. Check that the listed versions differ from the published baselines
   only by the new workspace version. Each native job checks the candidate
   against every published baseline. Run the [offline gates](#validation-without-publication)
   with the actual new guide and its digest.
4. After [publication and verification](#publication-procedure), add the
   reviewed manifest. Move the final version from the two Stable arrays
   to the ends of `manifest_versions` and `fixture_manifests` respectively.
   Both Stable arrays already include their manifest entries. Check both
   native runs again with the expanded recovery matrix.

The classifier also supports the original `1.2.0-beta.N` and
`1.2.0-rc.N` formats with positive integers and no leading zeros, plus
[1.4.0-beta.1](DEPLOYMENT.md#check-the-140-beta1-preview). These builds
use `--prerelease --latest=false`. The package profile is separate.
RC.3 through RC.7 and the 1.4 preview use the full package checks.
The Beta.4 rollback drill accepts RC.4 through RC.7, the 1.4 preview and
the explicit Stable list.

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

Only a green first-attempt main run for the precise reviewed commit qualifies.
Review the [Rust, Swift and Actions scans](../SECURITY.md#code-scanning-review)
and open alerts on the PR and merged revisions. Confirm that both native
archives and software inventories belong to that run. The CI artifact
retention window is seven days. If the files expire, resolve qualification
under the release policy. Local copies cannot replace those artifacts.

The approval variable must be free. With authorization to publish this
release, set `MAVERICK_STABLE_APPROVED_SHA` to
the reviewed main commit, verify the annotated tag locally and push just
that tag. The workflow checks approval before qualification and again
before publication. To stop a release already in progress, cancel the run.
Changing the variable alone cannot stop it.

The tag workflow repeats the main scanning check, verifies the required
jobs and refreshes advisories for all five lockfiles. It rechecks both
archives and inventories, release notes, tag and main before publishing
the exact six files with `--prerelease=false --latest=true`. Artifact
names retain `pilot` and internal job labels retain `rc-candidate`.
Check the version and revision in the files.

Compare all six downloads byte for byte with those qualified artifacts.
Check the annotated tag, the GitHub release statement and every individual
asset. Confirm the one-commit approval still belongs to this release before
retiring it. Prepare the [unsigned manifest](DEPLOYMENT.md#check-downloaded-files-before-extraction)
using the verified files.

```sh
./scripts/pq-release-manifest.sh create "$version" "$commit" "$assets"
```

Review the output separately before committing it as
`docs/releases/vVERSION.manifest`. Record the PR, main and tag runs,
identities, checks, failures and remaining limits in that release’s
acceptance record.

<a id="stable-140"></a>

### Installed comparisons

The [1.4.0 qualification](archive/history/through-1.9.0/STATUS.md#maverick-140)
covered thirteen earlier releases and 390 cases per platform. The matrix
grows by thirty installation, mixed-version, upgrade and restore cases
per verified baseline on each native target. Every baseline from 1.2.8 also
exercises strict hybrid TLS. Check H3 requests in both directions from
1.3.3 onward. Only 1.3.3 uses the single-stream compatibility path.
The latest baseline runs the full installed group, including the
bidirectional test, plus starter parity, SDK and credential rollover.

For one local pair use
`scripts/test-stable-patch-interop.sh OLD_ARCHIVE NEW_ARCHIVE`.
Use `--all-published` in place of the first archive for the full matrix.
A single local pair covers only a subset of release checks.

The installed CLI comparison uses the latest verified baseline in the
same native job. Keep transfer checks mandatory and record throughput
separately. Shared build machines cannot establish a user speed guarantee.
Compare both the original fixed transfer and the fixed-duration mixed
load. Inspect actual delivery, per-client delay and queue drops even
when both tests pass.
For 16 targets using a single connection, check 111 reuses before
recovery and two more for post-load TCP and UDP. Count the shared
transport drops once. Inspect the unpaused windows and the
10, 20, 40 and 60 ms receiver interruptions separately. Preserve the
separate four-client test. The candidate must also complete an existing
and a new H2 request while two other readers remain paused, then deliver
all retained data. Check both directions on both TLS profiles. Review the
[macOS network memory counters](LOCAL_VALIDATION.md#diagnosing-socket-memory-pressure)
alongside any connection resets.

### Historical evidence

See the [historical package records](archive/history/through-1.9.0/STATUS.md)
for the earlier main and tag runs. Measurements and limits are recorded
for [1.16.0](ACCEPTANCE_1_16.md), [1.15.0](ACCEPTANCE_1_15.md), [1.14.0](ACCEPTANCE_1_14.md), [1.13.0](ACCEPTANCE_1_13.md), [1.12.0](ACCEPTANCE_1_12.md), [1.11.0](ACCEPTANCE_1_11.md), [1.10.0](ACCEPTANCE_1_10.md), [1.9.0](LOCAL_VALIDATION.md#published-190-packages),
[1.8.0](LOCAL_VALIDATION.md#published-180-packages), [1.7.0](LOCAL_VALIDATION.md#published-170-packages),
[1.6.2](LOCAL_VALIDATION.md#published-162-packages), [1.6.1](LOCAL_VALIDATION.md#published-161-packages),
[1.6.0](LOCAL_VALIDATION.md#published-160-packages), [1.5.0](LOCAL_VALIDATION.md#native-150-release-measurements)
and [1.4.0](LOCAL_VALIDATION.md#stable-140-acceptance).
See the [earlier release decisions](V1_2_RC_STABLE_RELEASE_CONTRACT.md#historical-scope)
and [versioned release notes](releases/) for the original patches and
preview restrictions. The SBOM verifier takes its required generator
version from the selected source revision to preserve historical tool
identity.

## Validation without publication

Keep builds outside the download directory. Set `MAVERICK_PILOT_DIST_DIR`
to an absolute path for a new private staging directory when running
`scripts/build-pilot.sh`. The default is `dist/`. Record the full Git
revision, target and archive hash for each build.

Run `./scripts/test-release-gates.sh` for focused offline feedback.
The [local harness](../scripts/local-harness.sh) already includes it.
The suite checks accepted and rejected versions, tag type, main ancestry,
artifact tampering and H3/UDP omissions. It also executes the workflow's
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
The independent H3 fixture keeps its own 0.0.0 version. A locked offline
metadata check rejects any mismatch before packaging.
It builds a real full-feature binary, verifies its native H2/H3 TCP/UDP behavior,
generates and verifies full SBOMs and performs native Beta.4 upgrade
and rollback. The inventory regression suite builds its own copies in a
private directory while the synthetic package compiles. Both must succeed
before native verification begins. Their elapsed times overlap. The host
fixtures check each failure and wait for the other process. Both CI
platforms run this rehearsal after the ordinary candidate checks.
Rehearsal files are not uploaded as release assets.
Local output remains available as evidence. Shared caches stay intact.

```sh
./scripts/test-stable-release-rehearsal.sh \
  --previous-dir /path/to/verified-beta4-files \
  --output /path/to/new-private-rehearsal-directory
```

Use a new output path, a clean checkout and one of the two
supported native targets. Inputs are the existing pinned Beta.4 archive and
checksum for that host. The script needs the same Rust/native tools and pinned
SBOM generator as ordinary candidate verification. `REHEARSAL.txt` distinguishes
test artifacts from releasable files. Its results apply only to the
packaging tools. It cannot qualify a release or verify field performance.
