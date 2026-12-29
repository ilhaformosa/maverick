# A standalone Rust client

This small application consumes `maverick-sdk` from a separate Cargo
workspace. It has a separate lockfile and does not import the CLI, client,
server or transport crates. Only the test driver prepares a temporary
identity and starts a real, separate Maverick server.

## Try it

Use the [native build tools](../../docs/INTEGRATION.md#add-the-dependency-to-your-application)
plus `jq` and the Rust `rustfmt` component. From the repository root run

```sh
./scripts/test-sdk-consumer.sh
```

For a source comparison with locally available, trusted tags, choose
one of the following commands in the invoking checkout. Before a tag is
published, use the full reviewed local commit ID in the snapshot
command. Keep the latest trusted release as the application baseline.

| Command | Application source | SDK, application manifest and lock |
|---|---|---|
| `./scripts/test-sdk-consumer.sh --snapshot v1.16.0` | 1.16.0 | 1.16.0 |
| `./scripts/test-sdk-consumer.sh --upgrade-from v1.16.0` | 1.16.0 | Invoking checkout |
| `./scripts/test-sdk-consumer.sh --upgrade-from v1.15.0` | 1.15.0 | Invoking checkout |

Both modes move the example outside the workspace, adjust the relative
SDK path and keep the chosen lockfile unchanged. All modes check that
the SDK is the only direct Maverick dependency, including the default
in-checkout build. The two detached modes remove their temporary
builds on exit unless you set `CARGO_TARGET_DIR`.

The script tests local error classification with the minimal build when
the selected source includes those tests. It builds the application
independently in three configurations.
Each build receives private test YAML through standard input. For the
two-slot recovery cases the driver includes two synthetic replacement
values in the private input and supplies a fresh owner-only directory.
It removes this fixture when the case finishes and uses OS-assigned
loopback ports throughout. No real profile,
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
The first connector has room for just one flow. A second connector
allows two, so a UDP exchange can span a TCP cancellation.
The application completes the following tasks in order.

1. Read the client with `client_config_from_yaml` and resolve trust files
   with `with_ca_base`. The driver starts the process in the YAML directory.
   For a file picker, [use the selected file's parent directory](../../docs/INTEGRATION.md#resolve-trust-files-beside-the-client-yaml).
   Require a numeric loopback server, exercise profile recovery and create
   a `ProxyConnector` from the restored selection.
2. Open a live connection. Observe `OpenFailure::LocalCapacity` during
   a second open, then drop the relay and check it has released the slot.
3. Reuse that slot with `connect_tcp`. Let the caller close its write side
   and verify the destination can still return a response.
4. Use `open_udp` with an explicit policy. Check `carrier` and
   `max_payload`. Reject a payload one byte too large. Verify both an
   empty packet and a maximum-size packet at the destination and back.
   The temporary echo target uses `socket2` for its own buffers so it
   can return large datagrams on macOS. No global settings change.
5. Queue one final datagram and close without waiting for its reply.
   Its delivery is unknown. Open a TCP session with the released slot
   and check the shared UDP limit. Close the connector, complete a
   half-close and reply on that TCP session and confirm new TCP and UDP opens report
   `OpenFailure::Closed`. See [shutdown and credential retention](../../docs/INTEGRATION.md#close-an-application-and-retain-its-profiles).
6. On the two-flow connector, send a UDP request and hold its reply
   at the target past a short application deadline. End just that wait.
   Open a TCP relay, check that the pool is full, cancel the relay
   and complete a replacement TCP exchange. Close the connector. Return
   the delayed UDP reply and exchange a second message on the original
   target-facing socket. Both TCP admissions and the UDP session must
   use the same carriers as the first connector in this fixture.
   Check the actual bytes, one cancelled relay, one graceful completion
   and no active relays or other relay outcomes. The latest event
   timestamps alone cannot identify which flow received a reply.

The current example calls `close()` to stop new opens while a caller
still owns a session. Once the sessions finish, the application and
each recovery host keep Tokio running while they await
`close_and_wait(CLOSE_TIMEOUT)` for up to three seconds per connector.
Each TCP relay runs alongside its local exchange in the same task.
An early return or timeout drops both before the wait starts. This
also applies when resuming a checkpoint. The two connectors share
one 30-second deadline. A recovery process has five seconds. Only
failed checks can spend up to half a second beyond their deadline
on cleanup. An earlier application error takes precedence over a
shutdown error. A shutdown timeout fails an otherwise successful
check and leaves the connector closed. A host can wait again.
Local shutdown cannot confirm delivery or remote slot release.

The 1.11.0 example checks that each first reply follows the corresponding
TCP or UDP admission. The direct SDK session records the UDP reply without
a SOCKS delivery. The second datagram leaves that first reply unchanged.

An accepted send means queued. Closing immediately can discard pending
packets even over reliable H2. For each required echo the sample checks
the reply with a deadline and never replays data. The maximum describes
the negotiated session. Actual path and socket limits can be lower.
The application classifies errors at the connector open calls. It reports
input pipe and working directory errors as `local_io` and profile recovery
failures as `profile_recovery`. A required reply that misses the application's
deadline reports `timeout`. A `target_timeout` occurs while opening a target.
The application prints only fixed labels.
See [the supported source boundary](../../docs/INTEGRATION.md#connector-compatibility-boundary)
before relying on other APIs. Keep your own dependency lock when upgrading.

### Recover an interrupted profile update

The [recovery exercise](src/recovery.rs) stages a replacement under the
same display name with synthetic credentials and an in-memory store.
It records the intended reference before a write. Only confirmed writes
can be considered for removal. Recheck the latest selected metadata
before using a pending record.

| Interruption | Evidence and action |
|---|---|
| A new selection was saved but the operation record remains | Retain the previous revision. Verify both newly selected entries. Refuse discard and clear only the completed operation record. |
| Active credential write fails | The pending operation has no confirmed entries. |
| Scheduled credential write fails | Only the active write was confirmed. |
| Both writes succeed before selection changes. Two historical revisions share the new scheduled entry. | Refuse removal with both revisions and again with one remaining. |
| Both writes succeed. The old selection remains in force and history no longer references the new entries. | The fixture can discard both confirmed writes. |
| Discard fails partway. | The scheduled entry was removed. Keep the active receipt and resume that removal only. |
| The scheduled write takes effect but its confirmation is lost | Keep the confirmed active reference and the unresolved scheduled reference. Refuse discard. |

The browser H2 fixture saves seven checkpoints. Each contains three
owner-only files for the selected revision and history, the operation
receipt, and the live references and slot numbers recorded by the test
store itself. None contains credential values. The driver retains the
original inputs in memory.

After the writing host exits, the driver starts a fresh process for
each checkpoint. It supplies credentials by private pipe according to
the actual backend writes and removals. The reader checks the selection
and receipt against this independent record. A separate negative control
swaps the old and new pairs while keeping every reference resolvable.
Only an explicit record mismatch before connecting passes this control.

The reader simulates access denial for each selected slot in turn.
Cleanup must stop and preserve the pending operation and all entries.
After access returns, the reader checks the retained references and
requires a TCP half-close and UDP echoes on loopback. The server
accepts only the newly selected pair's active credential in the first
case and only the original selection's active credential in the other
six. The scheduled value is checked in storage. The driver requires a
fixed H2 and reliable UDP receipt from each successful process and
compares the saved files and source configuration byte for byte.

This models a credential backend independent of the application.
No system credential store is opened. Power loss and durability of
the backend remain untested. Only release commits pinned in a manifest
through 1.14.0 use their earlier recovery cases. Unregistered historical
commits without checkpoint support fall outside this compatibility check.
An exported candidate must produce the same evidence as the current source.

## Compatibility evidence

See the [1.16.0 consumer and upgrade checks](../../docs/ACCEPTANCE_1_16.md#independent-client)
and the earlier [1.15.0](../../docs/ACCEPTANCE_1_15.md#independent-client)
and [1.14.0](../../docs/ACCEPTANCE_1_14.md#independent-client) results.
Compare the [1.13.0 application and older source](../../docs/ACCEPTANCE_1_13.md#independent-client)
with the [1.12.0 record](../../docs/ACCEPTANCE_1_12.md).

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
