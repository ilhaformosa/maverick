# Server deployment preparation

This runbook covers the Maverick 1.15.0 Linux server. Linux builds and
qualification use the latest Ubuntu LTS (currently 26.04) on x86_64.
Release checks are local to each platform. Separate devices and real
networks remain unverified. Deployment requires an independently authorized
environment.

## Select and verify the build

Download the archive, checksum and matching
`.cdx.json` software bill of materials from [the 1.15.0 release](https://github.com/ilhaformosa/maverick/releases/tag/v1.15.0).
Select `aarch64-apple-darwin` for Apple Silicon macOS or
`x86_64-unknown-linux-gnu` for Linux x86_64. The `pilot` segment in the
filename is retained for compatibility.

### Check downloaded files before extraction

Use a development checkout you obtained and verified separately. It needs
the corresponding local Git tag, the versioned manifest in `docs/releases/`
and the tagged commit. Place the three unmodified downloads for one platform
in a separate directory. From the checkout, pass the archive path to the
offline verifier. These examples use a sibling `downloads` directory and
the Apple Silicon archive. On Linux x86_64 use
`maverick-1.15.0-pilot-x86_64-unknown-linux-gnu.tar.gz`.

```sh
./scripts/verify-download.sh ../downloads/maverick-1.15.0-pilot-aarch64-apple-darwin.tar.gz
```

Use a trusted checkout containing the [1.15.0 manifest](releases/v1.15.0.manifest).
The manifest is added after publication and is absent at the release tag itself.
The verifier supports Apple Silicon macOS and Linux x86_64. It requires Bash, Git, jq, tar, gzip, file, strings and a SHA-256
tool. Linux packages also require GNU `readelf` or `greadelf`. The command
compares the archive, checksum file and SBOM against the checkout, checks
the archive structure, source identity and binary format, and validates
the SBOM offline. It does not execute the downloaded program. Add `--full`
before the filename to also check the runtime dependency graph against
the tagged source with Cargo and locally cached dependencies.

For an online release check, add `--github` before the filename. This
needs a trusted GitHub CLI supporting [release verification](https://cli.github.com/manual/gh_release_verify).
It contacts GitHub for the named public release. The script checks the
GitHub-verified statement against the repository, annotated tag object,
tagged commit and all six manifest digests. It still checks all three local
files for the selected platform. Repeat for the second platform if needed.

```sh
./scripts/verify-download.sh --github ../downloads/maverick-1.15.0-pilot-aarch64-apple-darwin.tar.gz
```

Without a source checkout, use `gh release verify v1.15.0 --repo ilhaformosa/maverick`
and run [verify-asset](https://cli.github.com/manual/gh_release_verify-asset)
for each downloaded file, for example
`gh release verify-asset v1.15.0 ARCHIVE.tar.gz --repo ilhaformosa/maverick`.
Use the actual filename. This checks release membership only. Keep local
package and inventory checks as a separate step. A missing or failed proof
is inconclusive. Stop and investigate rather than assuming a match.

Stop on any mismatch. Never copy a replacement manifest from the downloads
folder. A separately trusted checkout detects a changed archive even if its
checksum file changed with it. The records are unsigned and cannot establish
the publisher's identity independently. [Trust limits](../SECURITY.md#download-verification).

### Check the 1.4.0-beta.1 preview

For local evaluation, choose the three matching files from the
`v1.4.0-beta.1` entry on [GitHub Releases](https://github.com/ilhaformosa/maverick/releases).
Keep them in a separate directory. There is no stable download manifest
for this beta. Check the file hashes against the digests on GitHub.
The checks below compare the archive and inventory with a separately
trusted source checkout containing the tag. They run no downloaded code.
The files are unsigned. These checks cannot independently prove who
published them.

Use Bash in the checkout. The example assumes a sibling directory named
`downloads`. On Linux x86_64, set `target=x86_64-unknown-linux-gnu`.

```bash
(
  set -e
  version=1.4.0-beta.1
  target=aarch64-apple-darwin
  revision="$(git rev-parse --verify "refs/tags/v$version^{commit}")"
  base="../downloads/maverick-$version-pilot-$target"
  expected=(--expected-version "$version" --expected-revision "$revision" --expected-target "$target")
  ./scripts/verify-pilot-artifact.sh --archive "$base.tar.gz" "${expected[@]}" --verification-level static
  ./scripts/verify-cyclonedx-sbom.sh --sbom "$base.cdx.json" "${expected[@]}" --verification-level structural --source-root .
)
```

Stop on any error. For the dependency graph check, use `full` in place of
`structural` with a local Cargo cache. Extract a checked archive into an
empty directory. Follow its [START_HERE.txt](releases/v1.4.0-beta.1-START_HERE.txt)
for the two local smoke tests, configuration exercise and rollback.
The remaining deployment examples use 1.15.0.

### Extract the checked archive

For example, on Linux run the following in the download directory. Extract
into an empty directory after the first check succeeds.

```sh
sha256sum -c maverick-1.15.0-pilot-x86_64-unknown-linux-gnu.tar.gz.sha256 &&
mkdir maverick-1.15.0 &&
tar -xzf maverick-1.15.0-pilot-x86_64-unknown-linux-gnu.tar.gz -C maverick-1.15.0 &&
cd maverick-1.15.0/maverick-pilot &&
sha256sum -c SHA256SUMS
```

On macOS use the Apple Silicon filename and `shasum -a 256 -c` for both checks.
In `SOURCE.txt`, check the target and version (`1.15.0`). Compare the full
`git_revision` to the output of `git rev-parse 'v1.15.0^{commit}'` in a source
checkout containing the release tag. Use that commit for SDK clients.

For a local source-build check on Linux x86_64, run:

```sh
cargo build --locked --release -p maverick-cli --no-default-features --features experimental-h3 --target-dir target &&
./target/release/maverick version &&
./target/release/maverick user-smoke &&
./target/release/maverick user-smoke --quiche-h3
```

Both smoke variants exercise TCP plus persistent UDP, authentication rejection,
port continuity and independent replies on loopback. Keep source identity,
features, digest and results with the binary. These do not validate deployment
certificates, a real intermediary or network. `build-pilot.sh`, native artifact,
SBOM and rollback gates check the release build; immutable Beta/RC.2 archives
keep their older H2-only verification profile. Do not overwrite those releases.

## Prepare private configuration

The 1.10.0 CLI introduced [offline pair preparation, preflight and private handoff](OPERATOR.md).
Run `server-check` from the service working directory. With `--client`,
the check resolves client CA files relative to the handoff itself.
The service template checks configuration permissions, listener overlap
and TLS key matching on each start. Run the full CLI's broader
`server-check` before installation and upgrades. It also checks private
key permissions, certificate dates, enabled accounts and the fallback
configuration. Keep the matching unit for a rollback to a binary that
predates these options.

Generate credentials/configuration in a private directory using one recipe:

| Purpose | Generator |
|---|---|
| Direct dual/auto, reliable-compatible UDP | `maverick gen-config` |
| Fixed H2 | `maverick gen-config --h2` |
| Protected H2 intermediary | `maverick gen-config --relay --origin-name origin.example.invalid --origin-cert origin.pem` (add `--origin-ca ca.pem` for private roots) |
| Explicit H3 TCP/native UDP | `maverick gen-config --quiche-h3` |
| Auto with native-required UDP | `maverick gen-config --udp-policy native_required` |

Replace template endpoints and paths. Deploy the certificate matching the
owner-verified origin pin; keep its private key solely at the origin. H3/dual
and protected intermediary H2 are separate configurations. The source does not
promise real-provider streaming compatibility. Deliver client credentials and
the origin pin through a trusted channel. Leave server egress restrictions in
place; the loopback allowance used by tests is not a deployment setting.

The service template uses this public layout, with actual values kept private:

```text
/opt/maverick/releases/<reviewed-build>/maverick
/opt/maverick/current -> releases/<reviewed-build>
/etc/maverick/server.yaml
/etc/maverick/certs/fullchain.pem
/etc/maverick/certs/privkey.pem
/etc/maverick/public/index.html
```

Create a dedicated unprivileged `maverick` system account. Keep installation
directories, executable, unit and `current` symlink root-owned. Keep
`/etc/maverick` root-owned and readable/traversable only by root and the service
group. The configuration must be owned by `maverick` and mode 0600; the CLI
rejects broader permissions. Give only that account read access to the private
key (for example owner `maverick`, mode 0400). Public certificate/static content
can be root-owned and readable by the service. Do not use loose-permission
overrides. Resolve relative YAML paths from `/etc/maverick`, or use absolute
paths within that directory. The template protects home directories and makes
the filesystem read-only for the service.

No host package, kernel, firewall, routing, DNS or proxy changes are performed
by Maverick or this template. If using the separately authorized Ubuntu test
origin policy, follow [test-server preparation](TEST_SERVER_PREPARATION.md)
first; provisioning stays separate from service startup. H2 uses TCP on the
configured listen port; H3 uses UDP; dual uses both on the same port. Any later
host/provider access-rule changes require their own authorized operator action.

## Install and operate the prepared unit

After the preceding private files/account/binary are ready on the authorized
host, install the reviewed [maverick.service](../deploy/maverick.service) at
`/etc/systemd/system/maverick.service`. Use the following block for a
first installation with the full CLI. The service account enters the
restricted directory. A failed preflight or unit check stops the sequence
before enabling the service.

```sh
sudo -u maverick -- /bin/sh -c '
  cd /etc/maverick &&
  exec /opt/maverick/current/maverick server-check -c server.yaml
' &&
sudo systemd-analyze verify /etc/systemd/system/maverick.service &&
sudo systemctl daemon-reload &&
sudo systemctl enable --now maverick.service &&
sudo systemctl status maverick.service &&
sudo journalctl -u maverick.service --since '5 minutes ago'
```

Review warnings before relying on the service. A minimal build needs
a matching client for date checks. The compatibility example in
`examples/systemd` uses a different executable location and writable
directories. Only that example requires `/var/lib/maverick` and
`/var/log/maverick` before startup. Create missing directories with the
service account as owner and mode `0700`. Check existing ownership and
contents before making any changes. Choose a single unit and verify
its actual paths.

In 1.2.5, use `check-config --check-local`
with the staged YAML before stopping the running service. Check client and
server separately. If the file mode is rejected, restrict the private YAML
to the service account and run the check as that account. For a listener
overlap, change one TCP listen address or port, or disable the optional
listener if it is unused. A running process can still occupy a selected
port. Stop a foreground client with Control-C. Confirm listener readiness
after restart, then check a target reply.
[Local startup checks](../CONFIG.md#check-local-cli-startup-settings-before-restarting).

Plain `check-config` validates the YAML and its policy. Version 1.2.3 also supports `--check-tls` to load the configured server chain
and key before a restart. Run it as the service user from the unit's
`WorkingDirectory` (`/etc/maverick`). Server startup loads the TLS identity
before announcing listener readiness. [Offline file check](../CONFIG.md#check-server-certificate-files-before-restarting).
`Type=exec` confirms process execution, not successful proxy forwarding; verify
the expected Maverick listening message, and only perform a real client test
when field verification is authorized. Metrics should remain bound to loopback.
Do not paste private logs, endpoint details or configuration into public reports.

The unit grants only the low-port bind capability, uses `NoNewPrivileges`, and
lets systemd send SIGTERM on stop. The CLI also accepts SIGINT. These signals
use the same shutdown path as the embedded server handle: active transfers end,
pending setup is cancelled, H3 peers receive best-effort close, and listeners
are released. They do not drain every active application transfer to completion.
A forced kill or lost close packet can still require peer timeout detection.

To leave the service stopped, use `sudo systemctl stop maverick.service`.
For a planned restart after successful checks, use
`sudo systemctl restart maverick.service`.

### Check an upgrade before stopping the service

There is no live configuration or certificate reload. Preserve the
working binary, unit, private configuration, TLS identity and trust files
together. Stage the verified candidate in its own release directory.
Keep the current link and active files unchanged. Replace `REVIEWED-BUILD`
and `server.next.yaml` below with the staged names. Make the candidate
refer to the intended certificate, key and site before checking it.

```sh
sudo -u maverick -- /bin/sh -c '
  cd /etc/maverick &&
  exec /opt/maverick/releases/REVIEWED-BUILD/maverick server-check -c server.next.yaml
'
```

If the check fails, leave the working service in place for a routine
upgrade. For exposed credentials follow the [emergency procedure](OPERATOR.md#5-replace-exposed-access)
and keep affected services stopped. Review any warnings. When a matching
client is available privately, also check the pair with `--client`.

After successful checks, stop the service, install the reviewed
configuration and point the root-owned `current` link at the new build.
Repeat the service-account preflight with the installed paths. Verify
any changed unit and reload systemd before starting the service. Confirm
listener readiness and a fresh application reply when authorized.

For rollback, check the former binary with its matching unit and a
still-authorized configuration. After emergency replacement, keep the safe
configuration even if you return to an older executable. If the former
binary cannot use it, keep the service stopped. Recheck the installed files
and fresh replies after recovery.

For a manual CLI upgrade or rollback on macOS, stop the process and copy the
verified executable to a fresh file in the installation directory. Then
rename it over the live path (for example, `mv -f maverick.incoming maverick`).
Overwriting a previously executed file in place can cause macOS to terminate
the replacement during code-signature verification. [Apple’s guidance on updating signed executables](https://developer.apple.com/documentation/security/updating-mac-software).

Older RC.2 does not understand the new protection/H3 settings; never weaken
the configuration to make an old binary appear compatible.

### Rotate and restore a user credential

For a new device, [issue an independent credential](OPERATOR.md#give-a-second-device-independent-access).
If a device and its private files are lost, [review removal against the
previous server file](OPERATOR.md#remove-a-user-when-the-client-file-is-lost).
For a new certificate, [check all known handoffs](OPERATOR.md#review-several-handoffs).

For routine changes, start with [offline rotation preparation](OPERATOR.md#3-prepare-a-routine-credential-rotation),
available since 1.10.0. For a simultaneous certificate change, follow
the [joint renewal steps](OPERATOR.md#4-renew-a-certificate-during-a-credential-change).

**If a credential was exposed**, stop affected services and close existing
sessions. Follow the [emergency replacement steps](OPERATOR.md#5-replace-exposed-access).
In 1.11.0, `rotate-credential --prepare` accepts `--no-overlap` for a
replacement without a grace period. Preparing the files cannot revoke live
access. The manual steps below apply only to routine changes.

For a routine rotation, save the working private client and server YAML before
editing either file. Generate a fresh secret and assign a distinct new
credential ID. If `maverick gen-user --help` lists `--output`, use
`maverick gen-user --output new-user.yaml` in a private directory.
It writes a new owner-only YAML entry on Unix. The requested filename
is published only after the data has been written and synced. Existing
files stay in place. This applies to a single file. Always check that a
multi-file handoff succeeded before using any part of it. The file contains a
plaintext secret. Keep it outside the public site and out of logs.
Without `--output`, the secret goes to standard output. This implicit
behavior is deprecated in development builds. Use a private file or
follow the [private pipe guidance](../SECURITY.md#credentials-and-configs).
Exchange the new client material through the same private channel used for the
original handoff. Keep the server's user settings (including limits)
with that user.

1. Stage the server with the **new** ID and secret as the active user. Put
   the **old** ID and secret in that user's `rotation.previous` with explicit
   `not_before` and `not_after` times. The old client must be inside this
   window when the server switches. A server `rotation.next` entry records
   a plan; it does not install the new secret.
2. Stage a client with the original `server.credential_id` and secret plus
   `auth.rotation.auto_switch: true` and a complete `auth.rotation.next`.
   Choose a switch time inside the server overlap. Wherever both files are
   already held privately, run `maverick check-pair --client client.yaml
   --server staged-server.yaml --at 2030-04-01T00:30:00Z`, substituting the
   intended time. Check the staged client and an unchanged client at the
   start, switch and end. Each running peer uses its own clock.
3. Install the staged server first and restart it. During overlap, freshly
   opened connections with either credential should reach the target. Install
   the staged client and restart it. Verify TCP contents in both directions
   and independent UDP replies. At or after `not_after`, fresh opens with
   the old credential must fail and the switched client must still transfer.
4. Once the new credential works and the old window has closed, finish
   the switch in **separate private copies**. Promote the verified
   `auth.rotation.next.id` and `auth.rotation.next.secret` to `server.credential_id`
   and `server.secret` in the client. Remove the completed `next` and
   `next_credential_id` fields and disable `auto_switch`. On the server,
   keep the new active user, remove the retired `previous` entry and clear
   any corresponding `next` reminder. Preserve unrelated entries and
   limits. A remaining schedule blocks the next rotation for that user.
5. Recheck the completed files with `server-check --client` and
   `doctor --relative-to-config` from the service working directory.
   Use `check-retired` with the **original client before scheduling**.
   A scheduled copy also contains the new active secret. Resolve any
   other references to the old secret before declaring it retired.
   Restart with the checked copies to end old sessions, then verify a
   fresh login and reply. Use this pair for the next rotation.
6. To reverse a routine change while the original credential is still trusted,
   coordinate a restart using the saved server and client YAML. Compare both
   files with their backups, verify fresh transfers, and check that the
   replacement credential is rejected. If a credential may be compromised,
   keep it retired and issue fresh material.

| Fixed-H2 loopback phase | Unchanged client | Client selecting the replacement |
|---|---|---|
| Original configuration | Active, TCP and UDP pass | Rejected |
| Overlap | Previous, TCP and UDP pass | Active, TCP and UDP pass |
| Old window expired | Rejected | Active, TCP and UDP pass |
| Original files restored | Active, TCP and UDP pass | Rejected |

The packaged drill uses a past switch time, then stages an expired window
to exercise retirement without changing the clock. Each cell opens fresh
connections. A rejected cell checks server authentication counters and
the TCP and UDP targets. The drill makes no claim about already-open
sessions. A separate local drill starts a replacement without an
overlap and then issues another from that completed pair. Both old
credentials must fail with the new trusted certificate. When exercising
an earlier binary, keep the replacement configuration in place.
[Rotation field examples](../CONFIG.md#auth-v2-and-rotation).

### Rotate the origin certificate for a protected H2 intermediary

The client pins the SHA-256 digest of the complete origin leaf certificate.
A renewed leaf normally has a different pin even if its public key is reused.
The procedure below assumes the same origin hostname and trusted CA. The
outer endpoint and its trust settings stay fixed throughout.

1. While the original pair works, save the origin certificate chain, its
   matching private key, and the working client and server YAML as a set.
   Preserve the private file permissions. Keep the key and its backup at the
   origin. Verify a fresh TCP transfer and independent reliable UDP replies.
2. Obtain the replacement leaf through the owner's trusted channel. Verify
   its hostname, certificate chain and matching key. Run
   `maverick pin-cert --cert replacement-chain.pem` on the verified public
   file, with the leaf first. Stage the new client YAML by changing only
   `advanced.end_to_end.cert_pin`. The outer `server.cert_pin` identifies a
   different TLS endpoint. Run `check-config` on the staged files. With the
   1.2.3 CLI, also run `check-config --kind server --check-tls -c staged-server.yaml`
   against the replacement files before stopping the running origin. On the
   client, run `maverick check-config --kind client -c staged-client.yaml --origin-cert replacement-chain.pem`
   to verify the public chain with the staged inner CA, hostname and pin. Keep
   the server private key at the origin.
3. Coordinate the restart. Stop the origin, install the replacement chain
   and key together, and start it on the original listener. Restart clients
   with the staged YAML to force fresh handshakes. Test TCP bytes in both
   directions and independent UDP replies through the same intermediary.
   In a controlled rehearsal, also try one client with the old pin before
   applying the new one. Its opens must fail before the target is reached.
4. To roll back a routine renewal while the original identity is still valid
   and trusted, stop the service, restore the backed-up chain, key and server
   YAML, then restart it. Restore the matching client YAML and restart the
   client. Recheck the restored files, TCP contents and UDP replies.

Run the [regression](../crates/maverick-tests/tests/support/origin_rotation.rs)
locally with `cargo test --locked -p maverick-tests --test end_to_end protected_h2_origin_certificate_rotation_and_rollback`.
The coordinated restart interrupts service until clients and the origin
have matching credentials again.

## Evidence boundary

The [field acceptance plan](../ROADMAP.md#proposed-field-acceptance--discussion-only)
lists the test client, evidence of the actual H2/H3 session and pass criteria
for direct H2, direct H3, automatic selection and the protected H2 intermediary.

CI parses the shipped unit with native `systemd-analyze verify` on Linux,
substituting only its test executable/working directory without installing or
starting a system service. Ordinary CLI loopback tests send SIGTERM/SIGINT,
verify successful process exit, active peer cleanup and same-port restart for
H2, H3 and dual listeners. This is not a real-host installation or a substitute
for the deferred field trial/rollback qualification.

Unit semantics follow the primary
[systemd service manual](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html)
and [execution manual](https://www.freedesktop.org/software/systemd/man/latest/systemd.exec.html).
