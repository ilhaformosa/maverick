# Prepare a server and hand off access

With the 1.16.0 CLI you can [prepare a second user](#prepare-b-offline)
without changing the running service. If a device was lost, first
[remove its access](#remove-a-user-when-the-client-file-is-lost).
Version 1.15.0 introduced [batch review](#review-several-handoffs) and the
lost-device check. Use its [original guide](../crates/maverick-tests/fixtures/release/START_HERE.1.15.0.txt)
with that version. Check one client at a time on older versions.
The original offline retirement check is available since 1.13.0.
Since 1.12.0 the CLI supports client-relative CA paths and a portable starter
port choice. Credential windows and certificate lifetime checks have
been available since 1.10.0. Version 1.11.0 distinguishes scheduled
credentials from those due for activation and adds
[replacement without overlap](#5-replace-exposed-access). Preparation,
preflight and routine rotation are also available in 1.10.0.
For emergency replacement, check for `--no-overlap` under `rotate-credential --help`.
For older tools see the [manual workflow](DEPLOYMENT.md#prepare-private-configuration).
Use the absolute path of the [verified executable](DEPLOYMENT.md#extract-the-checked-archive)
where these examples show `maverick`. Check its version before changing
directories. Work in a private directory as the future service account. Keep the
working server, matching client, TLS identity and public roots together
in a protected backup. Retain the previous executable and service unit.

These commands inspect local files. They never start a proxy, change
network settings, deploy files or contact the endpoint.

For any handoff, require a successful exit and a complete report.
A closed pipe or full output file can interrupt confirmation even after
the private files were written. Keep that attempt private and unused.
Check the available space and the recipient, then repeat in a fresh
directory. A successful write alone cannot confirm receipt by someone
else. Never restore retired access to retry an operation.

When automating a review, read the report to the end and check the
command's exit status. A route description can precede a later error.
Even the last line of `check-pair` can appear before the command rejects
the pair. In a batch, a pass for one file says nothing about the rest.
If a read-only report breaks off, repeat the check on the same files
with a working output destination.

## 1. Choose a starting point

* Have a working configuration? Go to [preflight](#2-check-the-pair).
* Need to [add another device](#give-a-second-device-independent-access)
  or [retire one](#remove-a-user-when-the-client-file-is-lost)?
  Give each device its own credential.
* Need templates, a protected intermediary or a manual certificate
  workflow? Use [gen-config](../CONFIG.md#generating-a-configuration-pair).
* Have a public certificate chain, matching key, static fallback page
  and a direct endpoint? Use the command below. Supply your own host,
  certificate name and an explicit service bind address. This example
  uses placeholders and is offline.

```sh
umask 077
maverick prepare-pair \
  --address proxy.example.invalid:443 --name proxy.example.invalid \
  --listen 127.0.0.1:443 --transport auto \
  --cert certs/fullchain.pem --key certs/privkey.pem \
  --ca-cert certs/issuer.pem --public-dir public --output initial
```

The sample listener accepts connections on the same host only. The output
must be new and outside the public site. Keep the key outside the site too.
Use an existing, nonempty `index.html` under the public directory. The key
and both private configurations require owner-only access. Omit `--ca-cert`
for a chain accepted by the built-in public roots. Supply certificates
only in a PEM bundle. Verify the chain independently before use.

The full build defaults to automatic TCP with native UDP preferred and
reliable H2 fallback permitted under the existing rules. Use `--transport
h2` for H2 only, `--transport h3` for fixed H3, or `--udp-policy
native_required` to prohibit reliable UDP. Keep the default restrictions
on private destinations. By default this recipe adds no DNS or HTTP listener.
SOCKS5 uses a fresh local port per start unless you set `--socks-port`.

| Output | Who needs it |
|---|---|
| `initial/server.yaml` | Operator only. The TLS files and static content stay at their absolute paths. The key is never copied. |
| `initial/client/` | One recipient, through an authenticated private channel. Include the YAML and any public PEM files together. |
| `initial/README.txt` | Operator instructions. Discard incomplete results if the command failed. |

The generated client requires both a valid chain and that specific leaf
certificate. Plan to reissue it when the leaf changes. Review the
[trust policy by route](../CONFIG.md#which-issuers-are-trusted). An
additional CA does not remove browser H2 default trust paths.

### When the recipient needs HTTP CONNECT

Agree on the extra local listener with the recipient first. If
`maverick prepare-pair --help` lists `--http-port`, add `--http-port 0`
to the preparation command above. This enables HTTP CONNECT on loopback
and requests a fresh port on each start. For a fixed port, choose one
different from the SOCKS5 port. Keep the whole private `initial/client/`
directory. Run [the pair check](#2-check-the-pair) and
`maverick doctor -c initial/client/client.yaml --relative-to-config`.
Use the actual HTTP CONNECT address printed when the client starts.
A portable link cannot preserve this listener, even with `--use-starter-port`.

For an existing handoff or a tool without that option, make a separate
private copy of the generated `initial/client/` directory, including
its issuer file if present. The generated
`client.yaml` uses JSON syntax. In the copy, under `local`, replace the
existing `http_connect` value with this object. Leave SOCKS5 unchanged.

```json
{ "enabled": true, "listen": "127.0.0.1:0" }
```

For a copy called `client-http`, keep owner-only permissions and check
both sides from the service working directory.

```sh
maverick server-check -c initial/server.yaml --client client-http/client.yaml &&
maverick doctor -c client-http/client.yaml --relative-to-config
```

After both checks pass, deliver only the private client directory.
Neither offline check opens a listener.

### Choose the handoff format

The private client directory preserves all settings, including automatic
port assignment. Choose it when the recipient needs the exact profile.

A portable v2 link or QR imports with SOCKS5 port 1080. It carries no
local port setting. Keep the source file intact. If the recipient agrees
to that port, check `maverick config-uri export --help` for **both**
options below. The 1.11.0 and earlier exporters lack these options.
They can still export a supported starter with its original port 1080
from the client directory. For other ports send only `initial/client/`.

```sh
maverick config-uri export --client initial/client/client.yaml \
  --portable --relative-to-config --use-starter-port \
  --credential-file transfer.credential --output transfer.uri
```

Without `--use-starter-port` a different SOCKS5 port blocks export.
Nothing else can be discarded with this option. If any other setting
cannot be preserved, deliver the private client directory. Keep both
outputs private. Send the matching credential separately. Include the
required public CA files. Use PEM files containing public certificates
only. Starting with 1.13.0 the CLI checks their contents and exact bytes on export and
paired import. Older tools can match the bytes of an unusable file.
Run `doctor` on the delivered client before starting. Confirm the expected
address, certificate names and any pins with the recipient independently.
An existing v2 reader can import the result.
See [recipient instructions](CLIENT_SETUP.md#choose-one-delivery-method)
for changing the local port before startup.

## 2. Check the pair

```sh
maverick server-check -c initial/server.yaml --client initial/client/client.yaml
```

Run the check from the actual **service working directory**. Moving
a YAML file alone does not move the resources it references.

| Operation | Base for relative file references |
|---|---|
| `server`, `server-check` or `rotate-credential` reading a server | Current working directory of the command, including TLS files and the static site |
| `server-check --client`, `rotate-credential --client`, Mac import or `doctor --relative-to-config` | Directory containing the client YAML, for both public CA files |
| `client` or `config-uri export --portable` with `--relative-to-config` when available | Directory containing the client YAML for server and origin CA files. Output paths remain relative to the working directory. |
| CLI `client`, `doctor -c` or portable export without that flag | Current working directory of the command. Start in the delivered client directory |

Absolute references still require the named files on the machine doing
the check. A prepared handoff keeps public certificates beside the YAML
and leaves the service key with the operator.

The full CLI can also run without `--client`. It checks file access, TCP
listener conflicts, compiled transports, TLS key matching, dates of all
offered certificates, enabled users, credential windows and the static
index or HTTP upstream syntax. Review any warnings about expiry within
30 days, forwarded ports and allowed destination classes. It never fetches
an upstream page. The minimal rustls build needs a direct or protected
client to check dates as part of chain validation. Use the full CLI for
standalone date checks and the 30-day warning.

With a client, the command also checks [pair compatibility](../CONFIG.md#compare-a-client-and-server-configuration-offline),
the certificate name, chain and any pin at the selected time. The offline
direct check uses the supplied CA file alone or the built-in WebPKI
roots. A successful check cannot establish the exact trust store used by a
different executable, machine or launch environment. A protected intermediary
checks the inner origin only. An unprotected intermediary cannot establish
an endpoint's public TLS identity from the server files.

Before restoring service, compare the complete account list with the
latest approved records. Check the selected account, disabled entries,
limits, trust files and both sides of any scheduled credential change.
Two valid client files can refer to different accounts. A successful
pair check cannot tell which one you intended to restore. Keep revoked
access out of every software rollback.

Read the listener policy separately. An operator may check a pair that
explicitly permits non-loopback listeners. Stop a normal
handoff if `server-check` prints **operator-only listener policy**.
A pair can pass that check even though `doctor` and Maverick Menu reject
it. For ordinary recipients use a loopback-only handoff and review the
[identity on the receiving machine](CLIENT_SETUP.md#check-the-client-and-start).

Check the deployment copy again after any path changes. A static pass
cannot prove port availability, DNS routing, a live handshake or a working
destination. Obtain a fresh reply through an authorized client before
retiring an older installation. See [deployment and recovery](DEPLOYMENT.md).

### Give a second device independent access

Keep A's working pair. Give B a separate account so you can revoke one
device without replacing the other's credential. If a device was lost,
[retire its access](#remove-a-user-when-the-client-file-is-lost) before
issuing a replacement. Adding B leaves existing access in place.

#### Prepare B offline

Check `maverick --help` for `prepare-user`. This command supports direct
H2, H3 and automatic starter profiles from `prepare-pair` with the server's
leaf certificate pinned. Supply an enabled account's current credential.
An older credential in an overlap window or a client already using a
scheduled key cannot serve as the template. The 1.15.0 CLI and earlier
versions lack this command. For older tools or custom settings that the
starter cannot preserve, use the [manual steps](#add-b-manually).

Run from the original service working directory. Use the current server
file and A's active client. Choose a private parent directory outside
the public site for the output. Here `initial` contains the working
pair and `second` must not exist.

```sh
umask 077
maverick prepare-user --server initial/server.yaml \
  --client initial/client/client.yaml --output second &&
maverick server-check -c second/server.yaml \
  --client initial/client/client.yaml --client second/client/client.yaml
```

Require both commands to succeed. The server copy is written last.
Writing the final status can still fail after all files exist. A partial
message or a complete directory cannot confirm success. If preparation
or either client check fails, keep the entire output private. Do not
install the server copy or send any of the client files. Correct the
cause, repeat from the original working pair in a fresh directory and
discard the failed output securely. Both YAML files contain plaintext
credentials. Keep them out of logs.

* Keep `second/server.yaml` and `second/README.txt` with the operator.
  The server copy preserves existing users, limits, rotation history,
  schedules and TLS file references. Relative server paths still resolve
  from the original service working directory.
* B receives a fresh random ID and secret. Review B's per-account
  `rate_limit` and `max_concurrent_flows` settings, inherited from A.
  B starts without A's name, old credentials or rotation plan.
* **Deliver only `second/client/` to B** over an authenticated private
  channel. Keep `client.yaml` and any `server.pem` together. At each
  start the OS assigns B a local SOCKS5 port and, if A had HTTP CONNECT
  enabled, a port for that listener too. A's port settings stay unchanged.

#### Add B manually

In a private staging directory, use the 1.14.0 CLI or later to run
`maverick gen-user --output new-user.yaml`. This file contains a
plaintext credential. Keep it outside the public site and any logs.
Omitting the destination prints the secret. If a tool reads records
directly, review the [output transition](../SECURITY.md#credentials-and-configs).

1. Copy the working service configuration to `both.yaml`. Add B as a
   separate entry in `users`. The generated record is one YAML mapping.
   Files created by `prepare-pair` use JSON syntax, so copy the fields
   into a new object in the array, keeping the surrounding syntax.
   Preserve A's limits, keys and history. Set B's limits explicitly if needed.
2. Prepare B's own private client directory with the same verified route,
   TLS policy and public certificates. Set `server.credential_id` and
   `server.secret` from B's new `id` and `secret`. Exclude all of A's
   private material, including any scheduled credential. Keep the
   required authentication epoch and policy. Check privately that A
   and B have different IDs and secrets.
3. Check both pairs before installing anything. Deliver only B's client
   directory to B over an authenticated private channel.

```sh
maverick server-check -c both.yaml --client a/client.yaml &&
maverick server-check -c both.yaml --client b/client.yaml
```

#### Confirm both devices

For either method, keep a private record of which account belongs to
each device. Review both accounts and the certificate before installing
the server copy. Preparation leaves the running service unchanged.
After an authorized installation, verify fresh replies through both clients.

## 3. Prepare a routine credential rotation

For routine replacement of an active credential, replace all example
UTC times below. Choose a whole-second window with a future end **inside
the certificate validity period**. Use the same start and end for the
checks. Choose a fresh output path. The `update` directory must not
already exist. If a credential may be exposed, do not grant it an overlap.

```sh
maverick rotate-credential --server initial/server.yaml \
  --client initial/client/client.yaml --prepare update \
  --not-before 2030-04-01T00:00:00Z --not-after 2030-04-01T02:00:00Z &&
maverick server-check -c update/overlap.yaml \
  --client initial/client/client.yaml --at 2030-04-01T00:00:00Z &&
maverick server-check -c update/retired.yaml \
  --client update/client/client.yaml --at 2030-04-01T02:00:00Z
```

Read the result at the chosen UTC instant. A client may select its next
credential automatically on a new login. A scheduled or due `next` entry
on the **server** is only a reminder. Activate the matching credential
before relying on the switch.

| Installed server files | Original handoff | Replacement handoff |
|---|---|---|
| Original | Accepted while enabled | Refused |
| `overlap.yaml` | Accepted from the start second through the second before the end | Active immediately |
| `retired.yaml` | Refused | Active immediately |

The table describes new logins with matching TLS materials. Existing
connections can outlive the window.

The matching active client identifies one enabled user. The tool refuses
conflicting schedules for that user, unsupported document versions, a
mismatched pair or a certificate that will fail verification at either
boundary. Other users and their limits remain in the new server copies.
Use `rotate-credential --server FILE --dry-run` for the existing local
schedule inspection. Keep its output private.

For existing files with fractional timestamps, the 1.16.0 dry run
uses the same whole seconds as new logins. The start second counts
and the end second does not. An `empty_window` warning means the previous
credential cannot be used at any time. Check the intended boundaries with
the owner before preparing another window. Extending the end could grant
access that was never available.

Check whether the account is enabled before interpreting the times.
A disabled account cannot log in, even during an `active_overlap`.
A `ready_for_promotion` reminder never grants access. Check the
intended handoff with `server-check` at the planned time.

1. Keep all originals. Read `update/RECOVERY.txt` before making changes.
   Run both new servers from the original working directory, one at a time.
2. Only install `overlap.yaml` inside the window. **The new key is active
   immediately when that file is used.** The old key is accepted from
   the start instant up to, but excluding, the end.
3. Deliver only `update/client/`. Check that new connections receive real
   replies. The old secret is absent from this new handoff.
4. Retire the old key using `retired.yaml`. Restart the service to close
   sessions established earlier. Expiry alone affects new authentication.
   For the next rotation, start from the verified `retired.yaml` and
   `update/client/client.yaml`. An expired entry in `overlap.yaml` still
   blocks a new plan. For a manually scheduled client, follow the
   [manual completion steps](DEPLOYMENT.md#rotate-and-restore-a-user-credential).
5. To undo a routine change, stop, restore the working original pair and
   its original TLS material, then recheck. Never restore revoked or
   exposed material. A compromised key requires fresh access.

## 4. Renew a certificate during a credential change

Watch the shortest lifetime in the offered chain. Replacing a pinned
leaf requires a new pin even when its hostname and issuer remain the
same. A credential overlap never grants trust in a new certificate.

1. **Operator.** When possible, finish a routine credential change while
   the current certificate is valid. For a combined change, stage a new
   copy of the replacement server and client. Point the server copy at
   the verified new chain and matching private key. Keep the key private.
2. **Issuer of the handoff.** Verify the new leaf independently. Compute
   `maverick pin-cert --cert replacement-chain.pem` on the public chain,
   leaf first. Update the direct client’s `server.cert_pin` and replace
   its public roots only if required. For a protected origin follow the
   [separate origin procedure](DEPLOYMENT.md#rotate-the-origin-certificate-for-a-protected-h2-intermediary).
3. **Operator and recipient.** Check the staged pair at the planned
   change time with `server-check --client`. Coordinate service restart
   and client selection. Deliver the complete client directory privately.
   Confirm a fresh TCP response and any required UDP replies in the
   application. A local listener alone provides no such evidence.
4. **Recovery.** If a routine change fails, restore only a still-valid,
   authorized identity and matching client. A stale pin requires a new
   verified handoff. A rejected credential still needs replacement even
   with the correct pin. Never remove pin checks to make a test pass.

### Review several handoffs

When `server-check --help` says to repeat `--client`, supply each known
handoff in a fixed order. Replace the example time with the planned
cutover. On older versions run one check per file.

```sh
maverick server-check -c renewed.yaml --at 2030-04-01T00:00:00Z \
  --client a/client.yaml --client b/client.yaml
```

Resolve any server preflight failure first. With at least two `--client`
arguments, the command numbers the handoffs in order. For a locally
valid direct client it reports the server leaf pin status. With a
TLS-terminating intermediary, verify the outer service independently.
If the client uses end-to-end protection the offline comparison covers
the protected origin pin. Otherwise the command flags the intermediary
certificate for separate review.

With one file the command runs the ordinary pair check. Any failure
makes the command fail, even if a later check passes. Missing
handoffs remain unverified.

| Observation | Action |
|---|---|
| Leaf pin differs | Verify the replacement independently and reissue the affected handoff. In a batch review, a direct or protected origin pin can differ even if issuer verification or credential pairing also fails. |
| Custom CA configured | Check the public root beside that client. An unchanged name or a matching pin cannot substitute for a trusted chain. |
| No pin configured | Verify the chain and name. Private issuers may still require updated roots. |
| Protected origin or intermediary | Verify the outer service separately. The origin files cannot establish its identity. |
| Credential switch due | Repeat the review on both sides of the switch. A server reminder cannot authorize a login. |

Check the proposed rollback configuration at the same time. Recheck any
[retired access](#check-a-candidate-for-old-credential-material)
independently. Successful current logins cannot rule out an old key in
another slot or a future window.

## 5. Replace exposed access

**Stop affected services and close existing sessions.** Keep them stopped
until exposed access is excluded. An offline preparation command cannot
revoke running access. Avoid a routine overlap in this situation.

If one active user is affected and the original pair still checks out,
prepare a replacement without a time window in a fresh private directory.

```sh
maverick rotate-credential --server initial/server.yaml \
  --client initial/client/client.yaml --prepare emergency --no-overlap &&
maverick server-check -c emergency/retired.yaml \
  --client emergency/client/client.yaml
```

Preparation creates `retired.yaml`, the new client directory and private
recovery notes. Originals remain intact and no overlap file is created. The check
with the **old** client must now fail against `emergency/retired.yaml`.
Other users and their limits are preserved. If another account still
contains the exposed secret, even in a previous entry, preparation stops
before creating the directory. Follow the [shared credential procedure](#recover-a-shared-credential).
A conflicting rotation, an expired identity or
a compromised service key needs separate remediation. Keep the service
stopped if the replacement cannot be verified.

### Check a candidate for old credential material

With 1.13.0 or later, supply the **old** client file and the proposed
**new** server file for this offline check.

```sh
maverick check-retired --server emergency/retired.yaml --client initial/client/client.yaml
```

Require success for every affected old handoff. The command compares
the current and any preloaded next secret in the supplied client with
all active and previous entries, including disabled accounts and expired
or future windows. Changing the ID alone cannot pass the check. A server
`next` entry contains a reminder only. This checks parsed credential slots.
It does not search comments or unrelated fields. Review separately stored credentials
and any planned access outside these two files.

The command reads only the two private files. Each match identifies
the client slot (current or scheduled) and server slot (current or
previous, enabled or disabled). It prints no IDs, secrets,
digests or file paths. A mismatch in file permissions or an unreadable
file leaves the result unresolved. With an older tool, compare every
entry privately or keep the service stopped until the check is possible.
This check cannot identify the installed configuration or close a session.

When checking access in an isolated exercise, a client can reject a
certificate pin after the server has allocated the first H3 channel.
Closing that channel can increase `unauthenticated_rejections` even if the
client sent no authentication message. Check `rejected_client_hellos`
separately, together with the client failure category and successful
sessions. A TLS failure alone cannot demonstrate credential revocation.
Shared server totals cannot identify a particular client.

Install only a checked configuration that excludes the exposed credential.
Recheck the recipient’s identity before private delivery. If reverting
to an older executable, keep the safe replacement files and repeat the
checks. Never restore a backup that would reauthorize exposed access.

### Remove a user when the client file is lost

**Stop the affected service and close existing sessions.** This also
disconnects other users. A file change alone leaves live access in place.
Identify the lost device from the protected inventory and the exact
server file that granted access. If the mapping is uncertain, keep the
service stopped.

If no authorized account will remain enabled, use the
[last-account procedure](#when-the-last-enabled-account-is-lost).
Otherwise continue below.

For a device with its own account, copy the original server file. Remove
its entire user entry from the copy, including all previous keys and the
next reminder. Cancel any separately staged delivery or future activation.
Preserve the other entries in order. Check that `check-retired --help`
lists `--previous-server`. In this example B was the **second** entry in
`both.yaml`, counting from one and including disabled entries.

```sh
maverick check-retired --server safe.yaml --previous-server both.yaml --removed-user 2 &&
maverick server-check -c safe.yaml --client a/client.yaml
```

The first check requires exactly that removal. All other parsed service
settings, limits, accounts and credential values must match. It rejects
the removed account's known secrets or IDs retained elsewhere, including
previous windows and scheduled IDs. It checks neither comments nor file
contents referenced by a path. Use the second check to verify the
remaining handoff and service files. On older tools, compare the records
privately and keep access stopped if you cannot establish the result.

A server reminder contains no secret. No check on these two files can
exclude other secrets on the lost device. Review prior handoffs, any
shared access and backups separately. Where an old client file exists,
also use [the client check](#check-a-candidate-for-old-credential-material).
Resolve shared material before restarting.

After an authorized restart, confirm a new reply for A. Roll back only
to a compatible executable with the safe configuration. Repeat both checks
and the fresh exchange. Never reinstall the original authorization file.

For an authorized replacement, start from that verified safe copy.
Keep the removal record. If the CLI offers [prepare-user](#prepare-b-offline),
use a new directory. Here `safe.yaml` retains only A, so the newly
appended C is entry 2. Count disabled entries too. Require every
command to succeed.

```sh
maverick prepare-user --server safe.yaml --client a/client.yaml --output replacement &&
maverick check-retired --server safe.yaml --previous-server replacement/server.yaml --removed-user 2 &&
maverick check-retired --server both.yaml --client replacement/client/client.yaml &&
maverick server-check -c replacement/server.yaml --client a/client.yaml --client replacement/client/client.yaml
```

The first comparison deliberately uses the larger file as
`--previous-server`. It checks that setting C aside leaves exactly
the verified settings and accounts. It changes no files. The second
compares C's secrets with the known credential values in the original A+B records.
Review previous and scheduled IDs separately, including grants outside
those records.
Two passing handoffs alone can belong to the same account.

For [manual preparation](#add-b-manually), supply the actual path to
C and count its position in the candidate before using these comparisons.
Review C's limits and separately staged grants. Install only a verified
candidate. After restarting, confirm fresh replies through A and C.
If a controlled copy of B's handoff exists, verify that the service
rejects its credential. A failed connection alone cannot prove removal.

### When the last enabled account is lost

**Keep the service stopped.** Check every place that accepted the
credential. Close old sessions, cancel pending deliveries and review
shared values and future activations. If the device cannot be mapped to
its grants, do not guess. Resolve the affected set before proceeding.

1. Preserve the original as restricted evidence. Work on a copy.
   Exclude the lost entry, its entire rotation record and any other
   grants that share exposed material. Never use the original for rollback.
2. If removal would leave an empty list, the result is invalid. Keep
   only a private record of the removal. If untouched disabled entries
   remain, preserve them. For a single removal, `check-retired` with
   `--previous-server` can confirm that exact difference. The 1.16.0 CLI
   warns when no enabled users remain. Even a successful comparison
   gives no permission to start. `server-check` rejects this configuration.
   In development builds, `check-config --kind server` and `server` print a
   warning on standard error when all accounts are disabled.
   A successful configuration check, including the service template's
   file and TLS checks, can still leave the server with no usable account.
3. Prepare a separate, fresh grant and handoff in a new private directory.
   For a supported direct route, use [prepare-pair](#1-choose-a-starting-point)
   with the verified TLS identity. Carry the new user record into the
   candidate while retaining service policy, limits, unaffected disabled
   entries and their order. Do not restore old credential IDs, secrets,
   windows or scheduled keys. Review the difference privately. A replacement
   changes more than one removal, so the exact removal check must reject it.
4. Check the new handoff with the candidate from the service working
   directory. Check any available old handoffs separately. Without them,
   the server files alone cannot rule out a client-only scheduled secret.
   Resolve those grants from the protected inventory before restarting.

```sh
maverick server-check -c restored.yaml --client fresh/client/client.yaml
```

After an authorized restart, verify a new reply. For automatic clients,
check the selected transport and any permitted H2 fallback. A certificate
failure, timeout or connection refusal cannot prove that old access was
revoked. If an old test handoff exists, confirm a credential rejection at
the service. Roll back only the executable with a verified safe file.
If the older executable cannot use that file, keep the service stopped.

### Recover a shared credential

Keep affected services stopped. If two active accounts share an
exposed value, either one blocks an isolated replacement on the original
server file. The same refusal applies when the value remains in a previous
entry. Disabling a user still leaves its value in the file.

Work only with authorized, owner-only copies outside the public site.
Keep the original service working directory for relative server paths.
The following manual drill covers active accounts A and B with matching
original clients and no pending rotations of their own. Keep originals
and intermediate files isolated. **Never install a draft.**

1. Identify all affected active and previous entries privately. In a
   separate copy, exclude both affected accounts and remove every affected
   previous entry, including one on an otherwise unaffected account.
   Preserve unaffected keys, account settings and limits. If the inventory
   is uncertain, keep the service stopped.
2. Make `one.yaml` from that copy. Include just A's original record
   among the affected accounts, with its original restrictions. Run the
   first command below. Only continue after successful preparation.
3. Make `two.yaml` from the new `one/retired.yaml`. Include B's original
   record, keeping A's replacement. Run the second command. Use a fresh
   output directory for each account. Do not merge independent drafts.

```sh
maverick rotate-credential --server one.yaml --client a.yaml \
  --prepare one --no-overlap
```

```sh
maverick rotate-credential --server two.yaml --client b.yaml \
  --prepare two --no-overlap
```

Only the final `two/retired.yaml` is a candidate. Check every replacement
against it, including `one/client/client.yaml` and `two/client/client.yaml`.
Check an unaffected client and compare its account restrictions. Confirm
the exposed material is absent from **all** slots. A failed login at one
time cannot exclude a future acceptance window.

Use the [offline retirement check](#check-a-candidate-for-old-credential-material)
on the final file. Include any separate handoff for a previous credential.

```sh
maverick check-retired --server two/retired.yaml --client a.yaml &&
maverick check-retired --server two/retired.yaml --client b.yaml
```

| Question | Evidence |
|---|---|
| Is the candidate ready offline? | Run `server-check -c two/retired.yaml --client FILE` for each handoff. Require success for each new client. Check each old one for the expected credential rejection. A file, policy or certificate error cannot prove retirement. |
| Have old sessions ended? | Confirm each affected service has stopped and its existing sessions have closed. Changing files does not end a session. |
| Is the correct service running? | Install only the reviewed final configuration when authorized. Confirm the selected service files and successful startup. |
| Does replacement access work? | Verify each recipient before private delivery. Confirm fresh TCP and any required UDP replies through each new handoff. |

Stop on any unresolved account, conflicting schedule, missing input,
or unverified result. Do not restore exposed material. The [synthetic
drill](../crates/maverick-cli/tests/support/shared_recovery.rs) uses
separate local copies and fresh loopback requests.

## 6. Diagnose a failed connection

When running a server interactively, `maverick server -c server.yaml
--report summary.json` writes a new owner-only JSON file on successful
shutdown. No additional listener is required. Choose a new file in a
private writable folder. The hardened service template has a read-only
filesystem and does not enable this option.

| Counter group | What to investigate |
|---|---|
| Rejected client hellos, unauthenticated rejections | Check the pair, time and credentials. An isolated rejection cannot identify a client or prove a bad secret. |
| Pre-authentication, rate or flow limit rejections | Check load and configured limits before changing capacity. |
| Target resolution and connection failures or timeouts | Check destination policy, name resolution and reachability separately. |
| Fallback requests or overload | Check the public page, intermediary and admission pressure. |
| H2 resets or stalls, H3 drops or loss | Inspect aggregate delivery and endpoint load. These counters cannot locate a specific user's request. |

After an unexpected client exit, a server can finish the last application
request while an H3 connection still occupies a global or per-source slot.
At a limit of one, this can affect another account. Compare active connections
with active flows and admission rejections. A refused TCP connection can
appear to the client as a TLS failure. Keep certificate checks enabled.
Check the source and global limits before changing credentials. Confirm
the original transfer with the recipient before sending anything again.

Counters use the [local metrics definitions](../CONFIG.md#metrics). Some
include finished connections only. A crash can prevent report creation.
No usernames, credentials, addresses, paths, destinations or raw logs are
included. Aggregate usage and timing are still private. Nothing is uploaded.
