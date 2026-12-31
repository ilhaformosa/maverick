# Try Maverick locally

The built-in smoke check starts a client, server and target on loopback,
checks TCP, UDP and rejected credentials, then closes them. You can do
this without a remote server or changes to your system proxy, DNS or
routes. Maverick is experimental. A local pass says nothing about field
connectivity or anonymity.

Already have a verified client program? [Use a prepared profile](CLIENT_SETUP.md).
[Maverick Menu](../apps/macos/README.md#first-use) is a separate
local Mac build. It runs the same checks and offers **Use Once** to try
a profile without saving credentials. The downloads below cover the CLI.

## Choose the right files

For an older version, use the [matching release and guide](../README.md#which-version-do-i-have)
or select that exact version from [all releases](https://github.com/ilhaformosa/maverick/releases).
Some older source tags describe the preceding download. Verify the files
against the selected release, using its own [manifest](releases/) when
available. Follow `START_HERE.txt` inside the verified archive.

Open the [1.16.0 release](https://github.com/ilhaformosa/maverick/releases/tag/v1.16.0).
For the previous version, use the [1.15.0 guide](../crates/maverick-tests/fixtures/release/START_HERE.1.15.0.txt)
with the [1.15.0 downloads](https://github.com/ilhaformosa/maverick/releases/tag/v1.15.0).

The commands below are for 1.16.0.

Download the archive, checksum and software inventory for **one** target
into an empty directory. Leave their names unchanged. The source archives
are for building from source.

| System | Target in all three filenames |
|---|---|
| Apple Silicon Mac | `aarch64-apple-darwin` |
| Linux on x86-64 | `x86_64-unknown-linux-gnu` |

From the download directory, calculate the three hashes before extracting.

```sh
case "$(uname -sm)" in
  "Darwin arm64") target=aarch64-apple-darwin ;;
  "Linux x86_64") target=x86_64-unknown-linux-gnu ;;
  *) target= ;;
esac
if [ -n "$target" ]; then
  base="maverick-1.16.0-pilot-$target"
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$base.tar.gz" "$base.tar.gz.sha256" "$base.cdx.json"
  else
    sha256sum "$base.tar.gz" "$base.tar.gz.sha256" "$base.cdx.json"
  fi
else
  echo "No prebuilt archive for this platform"
fi
```

Compare each full 64-character SHA-256 digest with its corresponding
release asset. Stop if a file or digest is missing or differs. These
hashes establish agreement with the release page. For stronger local
checks, use a separately trusted checkout containing the
[1.16.0 manifest](releases/v1.16.0.manifest) to
[verify the package and inventory](DEPLOYMENT.md#check-downloaded-files-before-extraction).

Extract into a fresh directory. Keep the old installation and its matching
private configuration for recovery. If the OS blocks execution, stop and
keep its protections in place.

```sh
mkdir -m 700 maverick-1.16.0 &&
tar -xzf "$base.tar.gz" -C maverick-1.16.0 &&
cd maverick-1.16.0/maverick-pilot &&
./maverick version
```

Expect `maverick 1.16.0` on the first line. From that directory, save
the executable path for the next steps in this terminal.

```sh
cli="$PWD/maverick"
```

If building from a checkout instead, run this in the repository root.
The offline command requires the build tools and dependencies already
in your cache.

```sh
cargo build --offline --locked --release --target-dir target -p maverick-cli --features experimental-h3 &&
cli="$PWD/target/release/maverick"
```

## Check the executable

```sh
"$cli" doctor
```

The full CLI runs 19 checks on H2, H3 and automatic selection. Each
route must reject an invalid login, return TCP and UDP data through
the local entrances and release its listeners. HTTP CONNECT and the
H2 DNS relay use temporary responders. Your own account is outside
this check. A build without H3 checks H2 only.

For individual H2 or H3 details, use `"$cli" user-smoke` or
`"$cli" user-smoke --quiche-h3`. Each separate test reports three checks.

| Output | What the test observed |
|---|---|
| `wrong_credential_rejected` | The server rejected incorrect credentials. |
| `correct_credential_roundtrip` | The authenticated TCP payload returned intact. |
| `udp_session_roundtrip` | The UDP session exchanged packets, including an independent target reply. |

Stop here if any check fails or if you only need a local smoke test.

## Practice with a private configuration

Create a new private directory. The commands stop if it already exists.
Even practice files contain real random credentials. Keep the server file
on the server side. The template addresses and certificate paths are
placeholders. These offline checks neither start a service nor contact
the example address.

```sh
mkdir -m 700 "$HOME/maverick-practice" &&
cd "$HOME/maverick-practice" &&
"$cli" gen-config &&
"$cli" check-config --kind client -c client.generated.yaml --check-local --explain --privacy &&
"$cli" check-config --kind server -c server.generated.yaml --check-local --explain &&
"$cli" check-pair --client client.generated.yaml --server server.generated.yaml
```

| Choice | When to use it |
|---|---|
| Default automatic selection | New connections prefer H3 with eligible fallback to H2. Authentication and certificate failures stop the attempt. |
| `gen-config --h2` | Repeated TCP requests, large files or an H2-only service. UDP uses a reliable transport. |
| `gen-config --quiche-h3` | Both ends support H3 and the application needs native UDP. Packets may be lost or reordered. |
| [Protected H2](../CONFIG.md#origin-pinned-end-to-end-h2) | An intermediary terminates outer TLS. Verify the origin name, chain and fingerprint independently. |

The default local entry point is SOCKS. HTTP CONNECT and local DNS
forwarding start disabled. Only names handed to the proxy are resolved
by the server. Local lookups may escape that path. Use HTTPS to protect
application content. The server sees destinations and unencrypted content.
Network observers can see timing and volume. See
[who can see what](../README.md#who-can-see-what).

## Rehearse a handoff and recovery

In the same practice directory, preview the import before writing the
restored configuration.

```sh
"$cli" config-uri export --portable --client client.generated.yaml \
  --credential-file transfer.credential --output transfer.uri &&
"$cli" config-uri import --uri - --credential-file transfer.credential \
  --output restored.yaml --dry-run < transfer.uri &&
"$cli" config-uri import --uri - --credential-file transfer.credential \
  --output restored.yaml < transfer.uri &&
"$cli" check-pair --client restored.yaml --server server.generated.yaml
```

The credential file contains plaintext credentials. The link identifies
the server and user. Keep both private, send them separately and verify
the source. Each export pairs with its own credential file. If unsure,
repeat the export with fresh filenames. For a QR code use `--qr` in
place of `--output transfer.uri` and a new credential file. Scan locally.

Transfer custom trust files separately. Keep the original private YAML
for advanced settings such as local listeners, timeouts, connection
limits and rotation. Legacy previews can reveal server and path details.
See [portable handoff](../CONFIG.md#portable-client-handoff).

Record the version, platform, elapsed time, failed step and any assistance
needed. A completed local rehearsal leaves independent installation,
camera scanning and field behavior unverified.

## Diagnose an authorized connection

With permission to connect, work in the directory containing the private
client and its public CA files. Choose a fresh report filename. Direct the
application to the local listener, make a request and check the reply.
Restore the app’s settings before stopping the CLI with Control-C to
write the report.

```sh
"$cli" client -c client.yaml --diagnose-tcp --diagnose-udp --report connection.json
```

| Observation | Next check |
|---|---|
| `doctor -c client.yaml` fails | Review the reported configuration, file access or certificate issue. The offline check makes no connection. |
| A local port is in use | With a loopback profile, use [temporary ports for this run](CLIENT_SETUP.md#check-the-client-and-start) and copy the new addresses into your app. The saved profile stays unchanged. |
| Listener ready but no admissions | Check the application's proxy selection and current port. |
| `local.socks_invalid` or `local.http_invalid` increases | The app may have closed a connection early. If this persists, check for HTTP on a SOCKS5 port or a request without CONNECT on the HTTP port. |
| `local.capacity` increases | Close unused connections and retry. A local refusal can occur before the server sees a request. |
| `tls` | Check the service name, trust chain, validity and pin. Keep verification enabled. Ask the operator to check connection limits too. A server can refuse a connection before the handshake finishes. |
| `handshake` | Check credentials, activation times and the matching configuration. |
| `proxy_timeout` | Selection or transport setup used the time budget. |
| `handshake_timeout` | Transport was ready. Check proxy handshake and capacity limits. |
| `target_timeout` | The proxy handshake completed. The target did not confirm in time. |
| `tcp.idle_timeouts` increases | An established relay went idle beyond its configured deadline. |
| `h3_pool.streams_reused` increases | Requests reused a connection. Check admissions and replies separately. |
| `h3_pool.single_stream_peers` increases | A legacy peer needs one connection per target. |
| `h3_pool.idle_replacements` increases | The client tried to replace an unresponsive connection within the original deadline. Sent application data is never automatically replayed. |
| A later request uses H2 after an H3 timeout | Compare `newest_failure_path` with `newest_admitted_path` on the [same listener](../CONFIG.md#read-status-from-a-child-process). Check `newest_replied_request` before attributing a reply to the later attempt. |
| `tcp.*_admitted` increases | A target was reached. Look for `flows_with_reply` when a reply is expected. |
| A TCP reply arrived but the transfer stopped early | Check `tcp.relay_ends.failures_after_reply`. Compare the `interrupted`, `reset` and `idle_timeouts` counts in the same section. For an incomplete file verify its expected size and digest in the receiving application. |
| An HTTP request still fails after a SOCKS reply | Check the current HTTP CONNECT address and the listener’s `unresolved_failure_request` field. A successful request on the other listener cannot settle this one. |
| UDP queued without replies | Compare `ingress_queue_full` and `session_queue_full`, then `oversize`, `session_limit`, `target_replies` and `delivered_to_socket`. |
| `activity.udp_first_reply` appears without a new `activity.udp_first_delivery` | The proxy saw a target reply. Check for oversized replies and local send errors. Overlapping sessions can contribute different events. Confirm receipt in the app. |
| Local UDP sends succeed but the app misses replies | Compare the app's own message count with `udp.delivered_to_socket` for the same run. Check whether the app keeps reading during bursts and whether its receiving socket reports drops. A successful send cannot confirm receipt. |
| Short requests pause during a large transfer | Check whether the app is opening a new connection or using an existing one. Keep the interval and the selected route with the local report. A [Mac loopback observation](ACCEPTANCE_1_12.md#a-delayed-automatic-connection-on-macos) shows why final counts alone can miss a stall. |
| Upgrade fails | Restore a previous setup only if still authorized. Keep revoked credentials retired. Recheck the pair and a fresh connection. |

Keep reports and logs private. Share only the failing step and redacted
error category. See the [release notes](releases/v1.16.0.md) and
[macOS IPv4 socket behavior](NATIVE_UDP_AND_SELECTION.md#macos-ipv4-server-sockets).
