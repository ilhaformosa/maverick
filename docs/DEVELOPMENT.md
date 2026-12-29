# Build and test Maverick

Read the [project guide](../AGENTS.md) and the [current limits](../STATUS.md)
before choosing a check. Use the [Mac guide](../apps/macos/README.md) for
the native application. Use the [operator guide](OPERATOR.md) for a
prepared handoff with supplied TLS files.

## Where to record a change

| If you change | Update |
|---|---|
| The published version or first steps | [README](../README.md) and the relevant setup guide |
| Current capabilities, authorization or limits | [Status](../STATUS.md) |
| Outstanding work or execution order | [Roadmap](../ROADMAP.md) |
| Configuration, server operation or the public API | [Configuration](../CONFIG.md), [operator guide](OPERATOR.md) or [SDK guide](INTEGRATION.md) |
| Development checks or publication steps | This guide or [Stable tooling](STABLE_RELEASE_TOOLING.md#versions-and-guides) |
| A release | Its [release notes and manifest](releases/), plus a version-specific [acceptance record](ACCEPTANCE_1_10.md) |
| A measurement or experiment | The relevant study, with the tested revision, workload, controls and limitations |

Link to the primary record from other guides. Keep release evidence tied
to its original revision. The [supported surface](../STATUS.md#supported-surface)
describes product behavior. Default-off experiments and [historical
research](archive/README.md) have their own verification scope.

## Build and Configure

Source builds and ordinary CI use Rust stable 1.100.0, pinned in
`rust-toolchain.toml` and the active workflows. Rustup selects that version
inside this checkout. Fuzzing uses the separately pinned nightly toolchain.

The release packages include H2 and H3. To build the same capabilities from
source and generate a matched configuration pair, run this from the repository
root. It creates a private directory named `maverick-config` in your home
directory and stops if that directory already exists.

```sh
cargo build --locked --target-dir target -p maverick-cli --features experimental-h3 && (
  cli="$PWD/target/debug/maverick"
  mkdir -m 700 "$HOME/maverick-config" &&
  cd "$HOME/maverick-config" &&
  "$cli" version &&
  "$cli" gen-config &&
  "$cli" check-config --kind server -c server.generated.yaml &&
  "$cli" check-config --kind client -c client.generated.yaml
)
```

New direct generation uses a dual H2/H3 server, an automatic client and explicit
`udp_policy: allow_reliable`. Use `gen-config --h2` or `gen-config --quiche-h3`
for a fixed carrier. Add `--udp-policy native_required` to auto/H3 generation
to forbid reliable UDP compatibility. Existing files are not overwritten and
omitted settings retain their prior meaning. Minimal H2 source builds remain
available without the H3 feature and require `gen-config --h2`.

The examples under `config/` illustrate older direct H2 configurations.
A v1 file containing `mode: auto` still uses H2 when it omits the transport
switches. In 1.2.1, add `--explain` to either
`check-config` command above to see the configured route, UDP behavior and
direct transports compiled into your binary. This works offline.

Before restarting either role, add `--check-local` to its `check-config`
command to check private file permissions and conflicting TCP listeners.
You can run it while the service is using its port. [Local checks](../CONFIG.md#check-local-cli-startup-settings-before-restarting).

Before handing off a pair of files, use `maverick check-pair --client client.yaml
--server server.yaml`. Add `--at` to rehearse a scheduled credential switch.
Version 1.2.3 also checks the staged server certificate and key, or a protected
H2 client's public origin chain, before restart. [Offline checks](../CONFIG.md#validation).

Version 1.4.0 writes shorter starter templates with the same settings.
Use [portable handoff](../CONFIG.md#portable-client-handoff) for automatic,
fixed H2/H3 and origin-protected starters. Export a secret-free link or QR
and a separate, matching private credential file. Keep both private.
Version 1.3.3 supports [legacy profile links](../CONFIG.md#profile-uri-v1-sharing-and-parser-boundary)
and private YAML. For a preview use `config-uri import --uri - --dry-run`.
Add `--output client.yaml` to check the intended destination and inputs.

For a running client, use `maverick client --diagnose-udp -c client.yaml` in
1.2.1 to see which SOCKS UDP carrier was admitted and whether
the client received a reply from the target. [Read the diagnostic fields](../CONFIG.md#observe-socks-udp-sessions).

In 1.4.0, inspect the scope of protection with
`maverick check-config --kind client -c client.yaml --privacy --explain`.
For connection troubleshooting, add `--diagnose-tcp` or
`--report summary.json` to the client command. Stop cleanly to write the
[local summary](../CONFIG.md#local-connection-report). It separates configured
preferences, admitted connections and observed replies. Normal logs can
include private information. The CLI leaves system-wide routing and DNS
unchanged.

Generation creates matching credentials in owner-only files. `version` reports
compiled support, not remote connectivity. The `experimental-h3` feature name
is retained for source compatibility.

The generated files are examples: replace `example.com`, the server address
and certificate paths before any separately authorized deployment. Keep the
matching credential private. `check-config` validates configuration syntax and
policy; it does not prove certificate files or a remote server work. Ordinary
startup uses `server -c server.generated.yaml` and
`client -c client.generated.yaml`. Field validation remains deferred.

## Local Product Checks

Run the small loopback product check:

```sh
./scripts/user-smoke.sh
```

To explicitly check H3 in a build that includes it:

```sh
cargo run --locked -p maverick-cli --features experimental-h3 -- user-smoke --quiche-h3
```

Both modes use temporary local certificates, credentials, `127.0.0.1` and
OS-assigned ports. They verify the real client/server path, correct-credential
payload exchange and wrong-credential rejection. The result identifies
`carrier: h2` or `carrier: h3`. Bare `user-smoke` and the default-build shell
wrapper keep H2; a build without H3 rejects an explicit H3 request. Neither
check uses a deployment configuration or establishes real-network usability.
The negative control requires a complete SOCKS failure reply and a rejection
recorded at server authentication. A broken connection alone fails the check.

Use `maverick bench-local --bytes 1048576 --concurrency 4 --rounds 5` to
compare equal direct and proxied echo workloads. Add `--quiche-h3` for
fixed H3 in a full build. See [timing definitions, delay experiments and
local results](LOCAL_VALIDATION.md).

### Choose a development check

For quick feedback after a CLI or configuration edit, run
`./scripts/check.sh quick`. It checks formatting, the full-build CLI,
configuration handoff, H2/H3 smoke, imported-profile transfers, a local
diagnostic report, load timing limits and one automatic SDK example. This is an opt-in
shortcut for iteration. All required checks remain in place.

| Scope | Command |
|---|---|
| Default product, SDK packet adapter and release gate regressions | `./scripts/check.sh product` |
| Minimal H2 with rustls | `./scripts/check.sh rustls` |
| H3, automatic and shared UDP integration | `./scripts/check.sh h3` |
| Historical QUIC candidate | `./scripts/check.sh quiche-candidate` |
| Native Mac client on Apple Silicon | `./scripts/check.sh macos` |
| All applicable groups above | `./scripts/check.sh` |
| Local dependency policy using cached advisories | `./scripts/security-dependency-inventory.sh --offline` |
| Platform dependency inventories after changing dependencies or features | `./scripts/test-cyclonedx-sbom.sh` with the [pinned tools](../scripts/install-security-tools.sh) |
| Transfer speed and CPU cost | [Stable results](LOCAL_VALIDATION.md#stable-140-measurements) and [matched transfers](LOCAL_VALIDATION.md#matched-file-transfers) |
| One combined local acceptance run | `./scripts/check.sh load` |

Use the complete entry for changes spanning those paths. The product
group already runs `./scripts/local-harness.sh` and the local smoke test.
These scripts require existing Rust, C/C++ build and shell tools,
including `jq`, `rg` and `shellcheck`. They do not install tools.

The historical QUIC check compares the revision, Git status and main
build directory before and after its isolated run. Finish any staging
first. Wait for this group to exit before switching branches, staging
more files or building in the same target directory. Use the build tree
for disposable source copies. A full copy in a results folder can bring
archived tools into the active source check.

The standalone product command runs the whole harness. It checks shell
syntax, lint, formatting and workflow coverage before compiling Rust.
The full local check runs the product group first. If it fails, fix
that error before starting the eight offline delivery fixtures. Those
run alongside the rustls and H3 groups. Both paths must pass before
the isolated backend and Mac client run. In CI the Linux variants job runs the product portion
and all eight delivery fixtures as separate required steps. It shares
the native job's checkout and compiler definitions. This frees the native
runner to exercise the installed programs one at a time. The final gate
and tag qualification require both harness results on the tested commit.
The native release archives, SBOM, upgrade/rollback and
CodeQL checks remain required. Linux and macOS run in parallel. Long
performance runs are opt-in and are repeated for relevant runtime changes or
unresolved failures, not every PR.

For README or Quick Start edits, `./scripts/test-ci-coverage.sh --guides-only`
checks the current download, extraction directory and expected version
alongside the previous release links. This read-only check also runs in
the documentation-only CI job.

The [installed comparison](STABLE_RELEASE_TOOLING.md#installed-comparisons)
keeps each original address through upgrade and rollback. Use one
live version and one route at a time on both hosts. Overlapping live
versions is disabled. Keep parallel file checks, the actual fallback
timeout and all 30 cases per release. Record the last started stage,
completed proofs and time to failure as well as successful durations.

The ordinary CLI integration suite starts separate local client/server processes:

```sh
cargo test --locked -p maverick-cli --features experimental-h3 --test h3_product
```

It covers authentication/TLS, payload integrity, half-close, concurrency,
cleanup and process recovery. Filter with `resilience::` for selected datagram
loss/delay, slow-reader isolation and same-client server-restart recovery;
filter with `shaping::` for configured Auto/Stable padding behavior. Separate
authenticated client tests verify frame ordering and batching with a paused
clock. These checks have no performance thresholds and change no host networking.

### Check idle recovery and cancellation

For focused feedback on the local client and server, run these existing
loopback cases. The full product and H3 groups already include them.

```sh
cargo test --locked -p maverick-tests --test tcp_relay -- cancels_upstream h2_reset_cancels_ local_tcp_reset_cancels_pending
cargo test --locked -p maverick-cli --features experimental-h3 --test h3_product -- legacy_h2_udp_reopens reliable_udp_reopens native_udp_idle_reopen control_stdio_reports configured_h3_client_recovers
cargo test --locked -p maverick-client --features experimental-h3 --lib listener_shutdown_drains_queued_upload_after_response_fin
cargo test --locked -p maverick-server --features experimental-h3 --lib -- cancelled_paced_response paced_upload_after_response_fin blocked_upload_after_response_fin
cargo test --locked -p maverick-quiche --lib cancelled_upload_does_not_wait_for_a_blocked_body_after_peer_fin
```

The first group checks the only user slot with a silent upstream and
a new request on the same H2 connection. A request FIN must still
allow a reply. The rate-limited cases check cancellation on both sides
of an exchange, the remaining bandwidth reservation and absence of a
late upload at the target. The second group waits for the legacy client
to retire a server-expired stream before the next request. It also
holds back a reliable UDP close response
while new packets arrive, then checks delivery in order and accounts for
an interrupted close. It also checks a second active target on H3,
listener release on controller exit and recovery after a server restart.
Run the `auto_silent_reuse_and_replacement` case in the same H3 test
binary to include the real cooldown. A fresh reply does not change
the outcome of an earlier failed request.

The last three groups cover both directions after a half-close. The
client test checks that the H3 peer gets the queued upload and request
FIN during listener shutdown. The server tests cover a blocked target
write and cancellation while waiting for either upload or download
bandwidth. The next byte must still wait its turn. The transport test
distinguishes a queued final frame from an abandoned upload. For an
application-level check, verify the entire payload and wait for a
separate receipt from the target before stopping.

### Local build reuse and retention

Use the normal Cargo target directory for serial product builds. Keep
SwiftPM under `target/macos`. To limit local compilation, set
`CARGO_BUILD_JOBS=1` and `MAVERICK_SWIFT_JOBS=1` for the invoking command.
The Mac build and test scripts pass the latter to SwiftPM. Neither setting
changes the proxy runtime or the test matrix. When checking a supplied CLI,
the Mac revision peer uses the installed matrix's Cargo features. Local
source builds keep the ordinary H3 test feature set.
Use a separate target only for an independent
workspace, incompatible features or a measurement that needs isolation.
Record which job owns it. Reuse that directory for later compatible work
when no other job holds it. Let explicit snapshot checks use their
temporary target unless a separate reusable directory is warranted.
Do not build in a directory under measurement or start a second high-load
run on the same host.

[Cargo runs each unit and integration test](https://doc.rust-lang.org/cargo/commands/cargo-test.html#working-directory-of-tests)
in its package directory. Resolve test fixtures relative to that directory.
A cached test binary with a compiled-in source path can read another
checkout's files or fail after that checkout is gone. If invoking a test
binary that reads repository fixtures directly, run it from its package
directory.

Do not share Cargo output between a live checkout and a temporary
source copy. An archive made from a commit uses its commit time.
Older source timestamps can leave a previously built diagnostic
library in place. For an SDK snapshot, the script exports the pinned
tree with new timestamps. Prefer the fresh target it supplies.
Verify the executable identity before using a comparison.

Keep verified distribution files, tool versions, exact source revisions,
input hashes, environment summaries, raw samples (including failures)
and decisions independent of compiler caches. Record the reproduction
command with placeholders for private input. Keep experimental source
outside active source checks. An uncommitted experiment needs its patch
or source as well as its measurements. Preserve signed or otherwise
irreproducible outputs separately.

When space is tight, inventory exact paths and owners. Check for active
compilers, locks, linked checkouts, embedded source or unique evidence.
Start with unused, reproducible incremental caches. Review the path list
and expected savings with the owner before historical cleanup. Keep
installed tools and current dependency builds available. Filesystem
sharing means directory totals and newly available space may differ.

### Reviewing elapsed time and failures

Use one start time before verification. Include local setup, retries,
review, both revisions and cleanup in the [total limit](../STATUS.md).
Before a push, merge or retry, reserve time for the remaining checks and
cleanup using recent comparable runs. Stop early if they will not fit.
A step timeout only bounds that step. Keep the first failure, exact
revision, last started step and elapsed time. Separate startup or tool
failures, product exchanges, incomplete observations and cancellations.
Report unknown causes as unknown. Compare first attempts separately
from final results and use wall time instead of adding parallel jobs.

On macOS Bash 3.2 a bare failed `[[ ... ]]` can continue under `set -e`.
Use `|| exit 1` or handle the result explicitly for required checks.
Capture each background exit status and wait for all peers before
continuing. The [host fixtures](../scripts/test-ci-coverage.sh) exercise
both sides of the concurrent rehearsal.

Set one absolute deadline before the first setup step. Keep the original
start through review, retries, both remote revisions and cleanup.
Never renew an expired deadline. For a routine check use the default
one-hour budget.

```sh
export MAVERICK_VALIDATION_DEADLINE=$(( $(date +%s) + 3600 ))
```

For longer qualification with a documented extension, keep the overall
deadline separately. Set `MAVERICK_VALIDATION_DEADLINE` for each command
to the earlier of its local limit (at most 3,600 seconds from invocation)
and the overall deadline less time reserved for the remaining work.
The scripts reject a deadline more than an hour away.

With the variable set, `./scripts/check.sh` uses GNU `timeout` and reserves
30 seconds for cleanup. The standalone load and comparison scripts reserve
five minutes and still respect their shorter limits. Check the remaining
time before starting any external operation. A local timeout cannot stop
a hosted workflow. Unset the variable after the complete task closes.

For the same revision, record the creation time, first failure (including
a failed step in an eventually cancelled run), queue time, last native
completion, each analysis record, first successful poll, final required
check and final verification. Compare time to a mergeable revision and
total worker time. A faster native job can expose a late Swift scan.
The gate waits only for missing evidence (up to eight minutes of polling
intervals within its ten-minute job). API errors and failed analyses stop
the gate immediately.
A service timestamp is not the first instant a record was readable.

Each package route reports an `install` time in milliseconds alongside
offline verification, startup, exchange and shutdown. The baseline includes
creating both backups. Later steps include staging and replacing both
executables and configurations. Compare these times within the same phase.
Workflow log timestamps can reflect buffered output. Use the measured
intervals for individual operations and elapsed wall time for the whole job.

When the Stable rehearsal fails, check its build and SBOM statuses
separately. A focused SBOM assertion reports the test line, its caller
and the number of completed negative cases. Match those numbers to the
tested revision. Never paste a raw generator log or a private fixture
into a public issue. The mutation checks change the original before and
after the first byte comparison. Both must reject it. Keep the real
comparison, all other rejection cases and the final verification.

### Reviewing Swift coverage

After the main analysis, use a trusted checkout and a GitHub CLI session
with read access. Supply the full main SHA.

```sh
./scripts/check-swift-coverage.sh "$(git rev-parse origin/main)"
```

The check compares paths with the Swift database source archive and
reports every tracked Swift file outside it. Missing application sources
or the package manifest fail the review. File inclusion alone cannot
establish which lines were analyzed. At 9ce034e the archive contained
all 29 application files and the package manifest, matching the scanner's
30 of 37 files. At 9d39935 this reached 32 of 39, again including the
full application and manifest. The Swift tests run through SwiftPM.
Standalone development, icon and Keychain probe tools receive compiler
checks. CI runs the offline status map and never invokes the Keychain
store. Review uncovered utilities when they change, especially private
input and diagnostics. Keep all
languages, query coverage and required checks when evaluating build time.

For a manual comparison, run the Swift extraction comparison workflow
once on the reviewed public main commit. Record the original verification
start first. Supply its fixed one-hour deadline in UTC epoch seconds and
the full main commit. Monitor the hosted queue and both jobs within the
same budget. Cancel an outstanding run before that deadline. Each job
needs 41 minutes left after checkout, including a cleanup reserve.

The two standard macOS 26 hosts use Xcode 26.6. One builds the
application. The other adds tests and compiles the auxiliary
tools to object files, including both native probe variants and the
offline status map. No probe, app or test suite runs. Source coverage and
timings are reported. The database stays on the disposable runner.
Use the CLI version and image in the automatic job as a reference.
Check the official bundle digest and the compiler support range when
updating the experiment. Compare the same commit, including the package
manifest. Record queue and setup separately. Compare SwiftPM elapsed
time directly. Its progress markers are relative to script start and
can reflect output buffering. File presence cannot establish coverage
of every conditional branch. Keep missing paths and failed commands
visible.

Both builds run the default Swift queries in the pinned bundle. The job
reports elapsed time, rule count and result count. No source, SARIF or
analysis is uploaded. Review any nonzero result separately. Check the
[default setup upload boundary](https://docs.github.com/en/code-security/reference/code-scanning/sarif-files/troubleshoot-sarif-uploads/default-setup-enabled)
before considering changes to the formal scanner. Keep that scanner active
throughout. One pair of hosts cannot establish equivalent coverage or
end-to-end savings.

### Checking a live Mac import

Use only a synthetic handoff and an isolated test library. Verify the
application support location before launching. Run the packaged app and
activate Import Profile from the welcome screen. Choose a file, review
it, go back and review again using Return. Repeat with an invalid file
and replace it in the open sheet. Confirm the alert goes away. Try
the same flow through an update from Profile. The sheet must stay
responsive while controls behind it become unavailable.

A view can fit in the layout test while AppKit loops resolving keyboard
focus in a real window. If that happens, sample the test process before
stopping it. Check for a key-view search during a button state update.
Verify the full action again. Keep real credentials, raw traces and
machine details out of shared reports.

### Checking the live dashboard

Use the same isolated setup with both listeners active. Narrow the
window, widen the sidebar and try larger text. Check that the entire
port stays together and each listener still has one action to copy
the port and one to copy the address. Scroll to the last action, open
Activity and return to Overview. Each section should start at the top.
Check that the address actions disappear when status goes stale and
return after a fresh reading.

When comparing UI cost, match the actual window and sidebar widths.
A restored size can override the requested launch size. Reverse the
order on fresh copies of the same library. Measure Menu and its client
separately with the window open and closed. Keep the status interval
and traffic plan the same. Verify the data and leave compilers and
profilers out of timed runs.

### Diagnosing a stalled H3 check

All five groups run on `linux-variants` and `macos-quiche-candidate`
before each host's isolated candidate experiment. The native jobs fetch
the upstream fixture's locked packages for the offline rehearsal. Read the last started step
and its conclusion even when the job archive is unavailable. Use
`./scripts/check.sh h3 GROUP` to isolate that group locally.

| Group | Coverage |
|---|---|
| `loopback` | Concurrent CLI product and SDK connector suites |
| `sdk` | H3 and automatic examples, both UDP policies and SDK lint |
| `transport` | Relay, initial packets, client, server and transport libraries |
| `cli` | Configuration, startup, desktop readiness, lint and dependency selections |
| `upstream` | Authentication fixture, release logging, proxy smoke test and feature checks |

`./scripts/check.sh h3` still runs all five groups in order. Each hosted
step has a [12-minute timeout](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idstepstimeout-minutes).
The job and [total time limit](../STATUS.md) still apply. Count setup,
retries, any local confirmation and cleanup on the same clock. A failed,
timed-out or cancelled group leaves the check incomplete. Save completed
observations and the exact revision. A missing log cannot distinguish a
stalled test from an unresponsive runner.

## Manual Performance and Resource Measurements

Allow one hour by default, including setup, all stages, retries and
cleanup. Follow the [elapsed time guidance](#reviewing-elapsed-time-and-failures).
Choose a workload that fits. Stop if the required work cannot finish
in the remaining budget.
See the [combined load limits](LOCAL_VALIDATION.md#one-hour-validation-limit).

For a full local acceptance pass on a changed runtime, run
`./scripts/check.sh load` once. It starts with H3, checks automatic and H2
connections, mixes TCP and UDP with curl and Python, then exercises
interruption and idle recovery. It saves private evidence as it runs.
Read `progress.log` to see which groups started and finished. An interruption
can leave useful samples in the group logs. Only a successful run with
`summary.json` covers the full plan. The summary requires a complete load
and a mixed run for each of H3, automatic and H2.
See the [time budget and prerequisites](LOCAL_VALIDATION.md#combined-local-acceptance).

To compare two verified programs, use the
[paired measurement guide](LOCAL_VALIDATION.md#comparing-programs-on-a-shared-machine).
The [request schedule](LOCAL_VALIDATION.md#scheduled-short-requests)
measures small exchanges with zero, one or four busy streams. Check the
time from the planned start so a slow connection cannot hide queueing.

For a shorter release-mode H2/H3 loopback comparison:

```sh
cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product compare_h2_h3_loopback -- --ignored --nocapture
```

This measures connection setup and verified bulk transfers, then checks
30 seconds of bounded concurrency and recovery. Each carrier records
`comparison_host` context before and after the work. Use the same workload and
comparable conditions for quantitative comparisons; report an unreliable
comparison instead of claiming a speedup.

For sustained traffic, short connections and resource sampling, this
example uses a shorter workload within the one-hour budget.

```sh
MAVERICK_SOAK_SECONDS=300 cargo test --locked --release -p maverick-cli \
  --features experimental-h3 --test h3_product \
  soak::long_running_carrier_resources -- --ignored --nocapture
```

This uses three 300-second H3 phases and three 100-second H2 reference phases,
eight sustained bidirectional flows and four short flows/s. Each long flow
sends 64 KiB per direction every 100 ms. Idle, cancellation and client-exit/
restart checks bring the total to about 22 minutes. Set
`MAVERICK_SOAK_SECONDS=10` for a preflight. For the established higher-load recipe:

```sh
MAVERICK_SOAK_SECONDS=600 MAVERICK_SOAK_CONCURRENCY=32 \
  cargo test --locked --release -p maverick-cli --features experimental-h3 \
  --test h3_product soak::long_running_carrier_resources -- --ignored --nocapture
```

Allow about 42 minutes for three 600-second H3 and three 200-second H2 phases
plus cleanup and recovery. All peers are paired before the common traffic window.
The report records concurrency, block size, setup time, verified bytes and
transfer time. The byte/transfer-time ratio excludes setup and later recovery;
it is an achieved paced rate, not maximum throughput. The normal CI lifecycle
case instead uses 32 flows for 12 seconds per carrier and 16 KiB blocks, keeping
debug offered load at 10 MiB/s versus 40 MiB/s for the manual 32-flow recipe.

The sampler requires `ps` and `lsof` and records numeric CPU time, RSS,
descriptor counts and server metrics. Whole-host context includes available
CPU parallelism and 1/5/15-minute load averages. macOS adds its raw pressure
code and cumulative swap-in/out pages; Linux adds total/available memory and
used swap in KiB. These platform-specific memory values are not interchangeable.
Load averages include Maverick and other work, are not CPU percentages, and do
not identify idle cores. No other project names or process command lines are
collected. Unavailable context fails the manual measurement explicitly.

Keep this task's builds/profiling separate from timing runs; other projects may
remain active. Context never skips an assertion or changes a deadline. CPU uses
counter differences over elapsed time, restarted after a process restart;
100% represents one core. RSS/descriptor observations are samples, not peaks or
proof of leak freedom. H2 and H3 may retain idle pooled connections briefly.
Both carriers must release connections/admission after client termination,
within the existing 15-second allowance, before restart. Manual phases retain
15-second idle observations. There are no CPU/RSS thresholds in CI.
[STATUS.md](../STATUS.md#local-evidence-and-limits) links measured results and limits.

## Retained Developer References

The shared H3 checks also use the isolated TLS/auth fixture. For focused work:

```sh
cargo test --locked \
  --manifest-path crates/maverick-tests/fixtures/quiche-tls-auth/Cargo.toml
cargo run --locked \
  --manifest-path crates/maverick-tests/fixtures/quiche-tls-auth/Cargo.toml \
  --features proxy --bin h3-proxy-smoke
```

The fixture uses the same H3 driver as the product with its separate lockfile.
Proxy mode verifies authentication and 512 KiB transfers in both directions;
adding `--features proxy` to its test command includes rejection, limits,
timeouts and cleanup. Control/push and debug/release logging checks retain their
bounded scope, rather than claiming full HTTP/3 conformance.

The earlier single-request loopback lab remains available:

```sh
cargo run --locked -p maverick-tests --no-default-features \
  --features quiche-candidate --bin backend-capture-lab -- quiche-loopback
```

It accepts no external address, uses temporary credentials and a five-second
network deadline, and does not complete the separate Chrome qualification.

## Isolate the question

Run routine compilation and lint checks together where practical. Use
separate temporary credentials, profile libraries, processes and OS-assigned
loopback ports for each functional case. Never use an operator profile in
the local practice. Keep the experimental transport gate isolated from
other builds that change its workspace or dependency state.

Run only one local load comparison at a time, apart from compilation or
other measurements. Alternate the same workload in both program orders,
retain the original traffic schedule and read the host counters before
and after. Compare the same executable in both roles to estimate variation.
For [shared H3](LOCAL_VALIDATION.md#shared-h3-delivery-and-recovery),
check completion counts and the recovery exchanges before interpreting
any rates.

| Evidence | Decision |
|---|---|
| Corrupt payload, wrong authentication, process leak, failed recovery | Treat as a functional failure. Keep the failure and stop qualification. |
| Slow or incomplete response with correct payloads | Retain the counts and timings. Compare both roles and confirm the stage before changing code. |
| Scheduling delay, thermal warning, swap or socket pressure | Mark affected readings as potentially confounded. Keep every sample. |
| Missing measurements or unresolved attribution | Record the remaining uncertainty. Do not claim an improvement. |

## Check configuration compatibility

The ordinary CLI tests exercise malformed files and portable handoffs.
The bounded `client_settings` target also compares detailed and private
readers on synthetic version, duplicate field, unknown field and numeric
cases. It uses the existing pinned nightly toolchain and has no listener.

```sh
cargo +nightly-2026-11-16 check --locked --manifest-path fuzz/Cargo.toml --bins
(cd fuzz && cargo +nightly-2026-11-16 fuzz run client_settings -- -runs=256 -max_len=4)
```

For release evidence see [package verification](STABLE_RELEASE_TOOLING.md),
[prior versions](archive/history/through-1.9.0/README.md#which-version-do-i-have)
and the [stable policy](V1_2_RC_STABLE_RELEASE_CONTRACT.md#stable-release-policy).
