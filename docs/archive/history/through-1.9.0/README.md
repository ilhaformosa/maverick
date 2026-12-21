> Historical snapshot from [the checkout after 1.9.0](https://github.com/ilhaformosa/maverick/tree/2f133f8ba6e79b5ff46a9b443f3e2eaf1f88b9e8).
> For current instructions use the [project home](../../../../README.md), [status](../../../../STATUS.md) and [next steps](../../../../ROADMAP.md).

# Maverick

[Quick start and troubleshooting](../../../../docs/QUICKSTART.md) · [Transport results](../../../../docs/TRANSPORT_1_8.md) · [Local measurements and limits](../../../../docs/LOCAL_VALIDATION.md)

Maverick is an experimental Rust privacy proxy for TCP and UDP. The project
makes no production-readiness, anonymity, censorship-resistance or
browser-equivalence claim.

Download the archive, SHA-256 checksum and software bill of materials (SBOM)
for your platform from [Maverick 1.9.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.9.0).
Use the matching [release notes](../../../../docs/releases/v1.9.0.md) and
[unsigned download manifest](../../../../docs/releases/v1.9.0.manifest).

Use `aarch64-apple-darwin` for Apple Silicon macOS and `x86_64-unknown-linux-gnu`
for Linux x86_64. Each archive includes the CLI and `START_HERE.txt`.
Before extracting, use a separately trusted checkout to
[check the three stable downloads](../../../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction).

After verification, extract into a fresh directory. Run `./maverick doctor`
inside `maverick-pilot`. It exercises a temporary server on this machine
and leaves system networking unchanged. [Use a prepared profile](../../../../docs/CLIENT_SETUP.md)
or [build the local Mac reference app](../../../../apps/macos/README.md).
The Mac app has its own local build, version and distribution limits.

For the Rust SDK, use the release tag that matches your CLI archive.
The [standalone Rust application](../../../../examples/connector-client/README.md)
shows TCP and UDP with an independently resolved SDK dependency.

H3 can reuse one encrypted connection for multiple TCP and UDP targets.
Each request still authenticates and passes its own target and capacity checks.
See [direct H2 performance and limits](../../../../docs/TRANSPORT_1_8.md),
[package checks](../../../../docs/LOCAL_VALIDATION.md#published-190-packages)
and [earlier local results](../../../../docs/LOCAL_RESULTS.md) for methods and limits.

Real-network interoperability, independent devices and field rollback remain unverified.
Extended field runs are on hold. See the [current release status](STATUS.md).

## Which version do I have?

| Source | What you can rely on |
|---|---|
| `v1.9.0` | See [client changes](../../../../docs/releases/v1.9.0.md), [setup](../../../../docs/CLIENT_SETUP.md) and the [installation guide](../../../../docs/STABLE_START_HERE.txt). |
| `v1.8.0` | See the [release notes](../../../../docs/releases/v1.8.0.md), [H2 credit sharing and limits](../../../../docs/TRANSPORT_1_8.md) and [original guide](../../../../crates/maverick-tests/fixtures/release/START_HERE.1.8.0.txt). |
| `v1.7.0` | See [single-connection transfers and recovery](../../../../docs/releases/v1.7.0.md), the [low-level adapter migration](../../../../docs/INTEGRATION.md#low-level-h3-adapters) and [original guide](../../../../crates/maverick-tests/fixtures/release/START_HERE.1.7.0.txt). |
| `v1.6.2` | See [macOS H3 upload pacing](../../../../docs/releases/v1.6.2.md) and the [original guide](../../../../crates/maverick-tests/fixtures/release/START_HERE.1.6.2.txt). Keep both programs and private YAML for rollback. |
| `v1.6.1` | See the [native UDP fixes](../../../../docs/releases/v1.6.1.md) and [original guide](../../../../crates/maverick-tests/fixtures/release/START_HERE.1.6.1.txt). |
| `v1.6.0` | Use the [original installation guide](../../../../crates/maverick-tests/fixtures/release/START_HERE.1.6.0.txt) and [release notes](../../../../docs/releases/v1.6.0.md). |
| `v1.5.0` | Use the [original installation guide](../../../../crates/maverick-tests/fixtures/release/START_HERE.1.5.0.txt) and [1.5.0 release notes](../../../../docs/releases/v1.5.0.md). |
| `v1.4.0` | Use the [original installation guide](../../../../crates/maverick-tests/fixtures/release/START_HERE.1.4.0.txt) and [1.4.0 release notes](../../../../docs/releases/v1.4.0.md). |
| `v1.3.3` | Use the matching [release instructions](../../../../docs/releases/v1.3.3.md) and SDK tag. Look for the source revision in the archive’s `SOURCE.txt`. |
| Preview `v1.4.0-beta.1` | Use the [preview guide](../../../../docs/releases/v1.4.0-beta.1-START_HERE.txt) and [preview verification](../../../../docs/DEPLOYMENT.md#check-the-140-beta1-preview). Check the revision as well as the version when comparing a local build with an archive. |
| Recovery baselines | [Upgrade and restore checks](../../../../docs/STABLE_RELEASE_TOOLING.md#offline-development-after-133) cover 1.2.0–1.2.8, 1.3.0–1.3.3, 1.4.0, 1.5.0, 1.6.0, 1.6.1, 1.6.2, 1.7.0, 1.8.0 and 1.9.0. The [offline download check](../../../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction) requires a separately trusted manifest for that version. |

The recovery matrix tests specific combinations. It makes no commitment
to maintain every old version or backport future fixes. Keep the matching
binary and private configuration together for rollback.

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
You can run it while the service is using its port. [Local checks](../../../../CONFIG.md#check-local-cli-startup-settings-before-restarting).

Before handing off a pair of files, use `maverick check-pair --client client.yaml
--server server.yaml`. Add `--at` to rehearse a scheduled credential switch.
Version 1.2.3 also checks the staged server certificate and key, or a protected
H2 client's public origin chain, before restart. [Offline checks](../../../../CONFIG.md#validation).

Version 1.4.0 writes shorter starter templates with the same settings.
Use [portable handoff](../../../../CONFIG.md#portable-client-handoff) for automatic,
fixed H2/H3 and origin-protected starters. Export a secret-free link or QR
and a separate, matching private credential file. Keep both private.
Version 1.3.3 supports [legacy profile links](../../../../CONFIG.md#profile-uri-v1-sharing-and-parser-boundary)
and private YAML. For a preview use `config-uri import --uri - --dry-run`.
Add `--output client.yaml` to check the intended destination and inputs.

For a running client, use `maverick client --diagnose-udp -c client.yaml` in
1.2.1 to see which SOCKS UDP carrier was admitted and whether
the client received a reply from the target. [Read the diagnostic fields](../../../../CONFIG.md#observe-socks-udp-sessions).

In 1.4.0, inspect the scope of protection with
`maverick check-config --kind client -c client.yaml --privacy --explain`.
For connection troubleshooting, add `--diagnose-tcp` or
`--report summary.json` to the client command. Stop cleanly to write the
[local summary](../../../../CONFIG.md#local-connection-report). It separates configured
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

## Who can see what?

Only traffic sent to the proxy goes through it. A listening
port alone cannot tell you which applications did so.

| Participant | What remains visible |
|---|---|
| Application | Its destinations, account and application data. It can resolve names locally before contacting Maverick. |
| Local network or Internet provider | The proxy or intermediary connection, timing, volume and visible TLS metadata. Local DNS queries may be visible depending on how the application resolves names. |
| Intermediary with origin-pinned inner TLS | The outer connection, origin TLS name, timing and volume. The inner session protects Maverick authentication, requested targets and payloads. |
| Legacy intermediary terminating TLS without inner protection | Maverick authentication and tunnel contents, including requested targets. Application-level encryption such as HTTPS still applies. |
| Maverick server | Requested destinations and any application data sent without its own encryption. |
| Destination service | The server's outgoing address and whatever the application shares, including login information and cookies. |

For example, if an application sends an IP address to SOCKS after a
local lookup, the earlier DNS query stays outside Maverick. If it sends
a name, the server resolves it. Read the [DNS guide](../../../../CONFIG.md#dns)
and [trust boundaries](../../../../THREAT_MODEL.md#trust-boundaries) before relying
on a mode name.

## Choosing a transport

Automatic mode prefers H3 for new connections. For large TCP transfers
try fixed H2. An H3 client can reuse idle and active connections
within the same configuration. Set [`advanced.h3_pool_size`](../../../../CONFIG.md#transport)
only if you need separate connections or a larger pool. Connection loss
affects all its streams. A single stream reset does not close its peers.

H2 and H3 both carry TCP and persistent UDP sessions. H3 provides native
unreliable datagrams up to 1200 bytes; H2 provides reliable compatibility up to
65507 bytes, with lower limits possible from SOCKS encapsulation or the path.
The core selects only for new connections/sessions, with a shared temporary
avoidance cache after pre-response H3 network failure. UDP may select H2 only
under `allow_reliable`, including authenticated capability absence before data.
TLS, identity, authentication, malformed protocol and target/admission failures
never permit fallback. Existing sessions retain their carrier and packets are
not replayed. Target silence is not a tunnel reachability failure.

Protected intermediaries use H2 only. H3 fronting, local DNS/TUN and rustls
selection remain unsupported. Profile URI v1 rejects new transport and UDP
policies it cannot preserve. Keep custom settings in private YAML or stored
SDK profiles. Version 1.4.0 can also transfer generated starters with
[portable v2 links](../../../../CONFIG.md#portable-client-handoff).
See [CONFIG.md](../../../../CONFIG.md#transport).

For an H2 intermediary that terminates outer TLS, the CLI provides
origin-pinned inner TLS through `advanced.end_to_end`. Generate the protected
pair using `gen-config --relay --origin-name origin.example.invalid --origin-cert origin.pem`, optionally with `--origin-ca ca.pem`.
The owner-supplied public certificate determines the mandatory pin. The client verifies a
separate origin CA/hostname/pin before sending authentication, proxy targets or
payloads; protection failures never retry in the historical unprotected mode.
See [configuration](../../../../CONFIG.md#origin-pinned-end-to-end-h2) and the
[protocol boundary](../../../../docs/END_TO_END_PROTECTION.md). This is locally tested
streaming H2, not real-provider qualification or native UDP. The intermediary
can still observe the origin TLS name, timing and volume. Legacy unprotected
intermediary H2 and WebSocket expose tunnel contents to the intermediary and
are excluded from the stable route set.

## Integration and Deployment

Proxy cores can use the public SDK's `ProxyConnector` directly with caller-owned
I/O, without opening a local SOCKS listener. H2 and H3 pooling, origin protection,
H3/automatic TCP and UDP selection, and both UDP policies reuse the product paths. See
[SDK and wire integration](../../../../docs/INTEGRATION.md), including checked frame examples.

Start with the [runnable SDK consumer](../../../../crates/maverick-sdk/examples/connector_loopback.rs):

```sh
cargo run --locked -p maverick-sdk --features experimental-h3 --example connector_loopback -- auto allow_reliable
```

It runs entirely on loopback with temporary test credentials, demonstrates TCP
and independent UDP replies, and closes the embedded server. The integration
guide explains fixed carriers, native-required UDP, dependency setup and
caller-owned sessions. This is local integration preparation, not field use.

The [Linux deployment guide](../../../../docs/DEPLOYMENT.md) covers package verification,
the service template, startup and shutdown. The [field acceptance plan](ROADMAP.md#proposed-field-acceptance--discussion-only)
identifies the client, carrier observation and pass criteria for each route.

## Embedded SDK State

`GuiClientRuntime::connect()` starts local listeners. Its diagnostics report
`listening` / `unverified`, not a verified remote connection. Use
`is_listening()` for local lifecycle checks; the old `is_connected()` name is
deprecated. See [SDK diagnostics and compatibility](../../../../CONFIG.md#sdk-diagnostics-and-local-lifecycle)
for state meanings and consumer updates.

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
local results](../../../../docs/LOCAL_VALIDATION.md).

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
| All four groups above | `./scripts/check.sh` |
| Local dependency policy using cached advisories | `./scripts/security-dependency-inventory.sh --offline` |
| Platform dependency inventories after changing dependencies or features | `./scripts/test-cyclonedx-sbom.sh` with the [pinned tools](../../../../scripts/install-security-tools.sh) |
| Transfer speed and CPU cost | [Stable results](../../../../docs/LOCAL_VALIDATION.md#stable-140-measurements) and [matched transfers](../../../../docs/LOCAL_VALIDATION.md#matched-file-transfers) |
| One combined local acceptance run | `./scripts/check.sh load` |

Use the complete entry for changes spanning those paths. The product
group already runs `./scripts/local-harness.sh` and the local smoke test.
These scripts require existing Rust, C/C++ build and shell tools,
including `jq`, `rg` and `shellcheck`. They do not install tools.

The same entry runs in CI, which also retains native release archive, SBOM,
upgrade/rollback and CodeQL checks. Linux and macOS run in parallel. Long
performance runs are opt-in and are repeated for relevant runtime changes or
unresolved failures, not every PR.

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

## Manual Performance and Resource Measurements

**Current temporary limit.** Budget at most one hour of wall time per
validation, including setup, all stages, retries and cleanup. Count elapsed
time. Do not split or restart a run to extend that limit. Choose one
appropriate workload and shorten it to fit the time remaining.
See the [combined load limits](../../../../docs/LOCAL_VALIDATION.md#one-hour-validation-limit).

For a full local acceptance pass on a changed runtime, run
`./scripts/check.sh load` once. It starts with H3, checks automatic and H2
connections, mixes TCP and UDP with curl and Python, then exercises
interruption and idle recovery. It saves private evidence as it runs.
See the [time budget and prerequisites](../../../../docs/LOCAL_VALIDATION.md#combined-local-acceptance).

To compare two verified programs, use the
[paired measurement guide](../../../../docs/LOCAL_VALIDATION.md#comparing-programs-on-a-shared-machine).
The [request schedule](../../../../docs/LOCAL_VALIDATION.md#scheduled-short-requests)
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
[STATUS.md](STATUS.md#local-evidence-and-limits) links measured results and limits.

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

## Release Artifacts and Further Documentation

`./scripts/build-pilot.sh` builds the full H2/H3 CLI, start guide, checksums and
target archive under ignored `dist/`. Public archives contain no credentials;
operators generate them locally. The builder does not contact a server or
change network settings. Publication follows the
[release contract](../../../../docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md).

- [CONFIG.md](../../../../CONFIG.md): runnable configuration and compatibility.
- [docs/TRANSPORT_ARCHITECTURE.md](../../../../docs/TRANSPORT_ARCHITECTURE.md): product data path.
- [THREAT_MODEL.md](../../../../THREAT_MODEL.md) and [SECURITY.md](../../../../SECURITY.md): protections,
  reporting and limits.
- [docs/TEST_SERVER_PREPARATION.md](../../../../docs/TEST_SERVER_PREPARATION.md): preparation
  for a separately authorized Ubuntu origin; it can change that server's packages
  and TCP settings and is not a local quick-start step.
- [docs/YOUTUBE_PLAYBACK_DIAGNOSIS.md](../../../../docs/YOUTUBE_PLAYBACK_DIAGNOSIS.md):
  field diagnosis within a separately authorized trial.
- [docs/archive/README.md](../../../../docs/archive/README.md): historical-material boundary.

Local tests use loopback and ephemeral ports. Never change this Mac's system
proxy, DNS, routes, firewall, VPN or Surge settings. Real-network trials require
a separately named owner-controlled environment and explicit authorization.
Keep credentials and private infrastructure details out of git and shared logs.

Apache License 2.0. See [LICENSE](../../../../LICENSE).
