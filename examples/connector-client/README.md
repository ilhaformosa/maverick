# A standalone Rust client

This small application consumes `maverick-sdk` from a separate Cargo
workspace. It has a separate lockfile and does not import the CLI, client,
server or transport crates. Only the test driver prepares a temporary
identity and starts a real, separate Maverick server.

## Try it

From the repository root with the [build prerequisites](../../README.md#build-and-configure)
installed, run one command.

```sh
./scripts/test-sdk-consumer.sh
```

For a source comparison with locally available, trusted tags, choose
one of the following commands in the invoking checkout. Before a tag is
published, use the full reviewed local commit ID instead of `v1.12.0`
in the snapshot command. Keep the prior tag for the upgrade check.

| Command | Application source | SDK, application manifest and lock |
|---|---|---|
| `./scripts/test-sdk-consumer.sh --snapshot v1.12.0` | 1.12.0 | 1.12.0 |
| `./scripts/test-sdk-consumer.sh --upgrade-from v1.11.0` | 1.11.0 | Invoking checkout |

Both modes move the example outside the workspace, adjust the relative
SDK path and keep the chosen lockfile unchanged. The script checks that
the SDK is the only direct Maverick dependency. Unless you set
`CARGO_TARGET_DIR`, each mode removes its temporary build on exit.

The script builds the application independently in three configurations.
Each build receives private test YAML through standard input. The driver
uses an OS-assigned loopback port for every service. No real profile,
system network changes or external service is required. For a manual
integration check, pass an absolute path to a separately verified full
server binary in `MAVERICK_CANDIDATE_CLI`. Set `MAVERICK_BASELINE_CLI`
to a second verified executable to repeat the cases against that server.
The driver checks each route and UDP policy exactly once per build and
server. Duplicate trials cannot compensate for a missing pair.
Do not supply a production profile.

| Build | Sessions |
|---|---|
| No default features | H2 with rustls and reliable UDP |
| `browser` | H2 with browser TLS and reliable UDP |
| `h3` | H3 with required native UDP, automatic selection with both UDP policies, and an H2-only server with silent UDP |

On native package jobs each build runs against the candidate and the
most recent published baseline. Cargo can share its build directory
while resolving each manifest independently. The application lock aligns
the build dependencies of the native TLS libraries with the reviewed
product versions. Application dependencies can still differ. An Apple
Silicon trial with the product cache ready took about 16 seconds across
the three application builds, down from 62 seconds when the native
libraries rebuilt. These are warm-cache observations only.
The SDK and the application
are still compiled from source. The packaged server is a separate process.

## Use the interface

See [the application](src/main.rs). The application owns the Tokio runtime.
Its deliberately small limit of one flow makes cancellation observable.
It completes the following tasks in order.

1. Read the client with `client_config_from_yaml` and resolve trust files
   with `with_ca_base`. The driver starts the process in the YAML directory.
   For a file picker, [use the selected file's parent directory](../../docs/INTEGRATION.md#resolve-trust-files-beside-the-client-yaml).
   Require a numeric loopback server, exercise profile recovery and create
   a `ProxyConnector` from the restored selection.
2. Open a live connection. Observe `OpenFailure::LocalCapacity` during
   a second open, cancel the relay and wait for its task to finish.
3. Reuse that slot with `connect_tcp`. Let the caller close its write side
   and verify the destination can still return a response.
4. Use `open_udp` with an explicit policy. Check `carrier` and
   `max_payload`. Reject a payload one byte too large. Verify both an
   empty packet and a maximum-size packet at the destination and back.
   The temporary echo target uses `socket2` for its own buffers so it
   can return large datagrams on macOS. No global settings change.
5. Close the UDP session and inspect statistics. Hold one final TCP
   session while checking the shared UDP limit. Close the connector,
   release the owned session and confirm both TCP and UDP report
   `OpenFailure::Closed`. See [shutdown and credential retention](../../docs/INTEGRATION.md#close-an-application-and-retain-its-profiles).

The 1.11.0 example checks that each first reply follows the corresponding
TCP or UDP admission. The direct SDK session records the UDP reply without
a SOCKS delivery. The second datagram leaves that first reply unchanged.

An accepted send means queued. A reply might never arrive. The sample
has a deadline and never replays application data. The maximum describes
the negotiated session. Actual path and socket limits can be lower.
The application uses `anyhow` for local error handling and only prints
fixed labels. See [the supported source boundary](../../docs/INTEGRATION.md#connector-compatibility-boundary)
before relying on other APIs. Keep your own dependency lock when upgrading.

### Recover an interrupted profile update

The [recovery exercise](src/recovery.rs) uses the public SDK with
synthetic credentials and an in-memory store. It stages a replacement
under the same display name. The selected metadata stays unchanged.
Three interruptions leave different evidence.

| Interruption | New entries recorded for this attempt |
|---|---|
| Active credential write fails | None, with the operation still marked pending |
| Scheduled credential write fails | Active only |
| Both succeed, but the new metadata is never selected | Active and scheduled |

The sample drops the candidate and the temporary writer. On simulated
restart it reads the old selection from the store and checks the pending
record. An explicit discard checks for references still in use, removes
only this attempt's entries and verifies their absence. It loads the
previous profile again for real TCP and UDP exchanges. It never opens
the system credential store. The driver checks that the original client
file is byte-for-byte unchanged. This demonstrates a host recovery decision
in one process. It does not test disk durability or OS crash recovery.
Older source comparisons run the code in their chosen application revision.

## Compatibility evidence

For the current release, see the [1.12.0 acceptance record](../../docs/ACCEPTANCE_1_12.md).

An earlier version of this example ran with the published 1.8.0 SDK
and the development SDK after 1.8.0. Each build used its own lock.
The six cases per SDK ran
against both the verified 1.8.0 CLI server and a locally verified candidate.
All 24 local cases passed. The first trial exposed a small default send
buffer at the temporary UDP echo target. The corrected fixture keeps
the full payload limits and checks the actual reply.

The [1.9.0 package checks](../../docs/LOCAL_VALIDATION.md#published-190-packages)
also ran the 1.9.0 SDK with the 1.8.0 and 1.9.0 servers on both native
platforms. After a new release is pinned, the two server executables
can be identical. Use the package revisions to distinguish a repeated
check from a version upgrade.

### Dependency assessment

An isolated experiment removed the embedded server and its dependency
from the SDK in a disposable source copy. All four fresh builds used
one client prototype, optimized builds with six compiler jobs, local
registry inputs and separate empty output directories. The order was
standard, reduced, reduced, standard. Times include compilation and linking.

| Apple Silicon, H2 with rustls | Standard | Without embedded server |
|---|---:|---:|
| Normal and build packages including the application | 123 | 116 |
| Same package count with H3 enabled | 161 | 154 |
| Clean H2 build seconds | 27.74, 27.50 | 25.73, 25.65 |
| H2 executable bytes | 9,043,472 | 9,040,000 |

The dependency counts use distinct name/version pairs in the native
graph. These measurements predate the sample's explicit UDP buffer
configuration. They are local observations, with no claim about every
compiler, machine or consumer.

Keep the existing feature behavior, including embedded servers in
no-default-feature builds. The prototype saved about two seconds and
3,472 bytes. Removing a public constructor from that build would change
existing calls. Revisit a smaller package if actual application builds,
license policy or distribution size justify another supported surface.
