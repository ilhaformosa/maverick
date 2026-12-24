# Use a client someone prepared for you

These steps cover the 1.11.0 CLI and note newer options. For 1.10.0 use its
[original guide](../crates/maverick-tests/fixtures/release/START_HERE.1.10.0.txt).
Maverick is experimental.

Using the separate [Maverick Menu 1.2.0 local build](../apps/macos/README.md#first-use)?
After reviewing the handoff, choose **Use Once** and **Start Once** to
try it without saving a profile. Keep the original files. For repeat use,
**Save on This Mac** and **Save Profile** create an owner-only copy with
plaintext credentials. The app does not use Keychain. The remaining steps
use the CLI.

## Try the program first

After [checking your download](DEPLOYMENT.md#check-downloaded-files-before-extraction)
and extracting it into a new directory, open the `maverick-pilot` folder
inside that directory in Terminal.

```sh
./maverick doctor
```

The temporary server uses a new identity on this computer. The check
requires a rejected login plus real TCP and UDP replies for every route it
tries. A full build tries H2, H3 and automatic selection. An H2 build tries H2.
Look for SOCKS5 TCP and UDP, HTTP CONNECT, H2 DNS and port release.
The full CLI runs 19 checks. The command closes its services on exit.
No real account is needed. A pass confirms local operation only.

## Choose one delivery method

Keep the executable path in this terminal with `cli="$PWD/maverick"`.
Change to the private directory containing the handoff. The CLI resolves
relative CA paths from the working directory for the commands below.
Confirm the source and the expected server name independently before import.

* **Private YAML.** Keep the original file, its matching public CA
  certificates and their relative locations together. Treat the YAML
  like a password. On Unix restrict it with `chmod 600 client.yaml`.
  Continue with the check below.
* **Portable link.** Save the link in `transfer.uri` and the separate,
  matching credential in `transfer.credential`. For a QR code, decode
  it locally into the link file. Avoid websites, shell arguments and
  shared clipboards. Keep both files private. Use the command below in
  a new directory. The preview does not create a client.

```sh
chmod 600 transfer.credential transfer.uri &&
"$cli" config-uri import --uri - --dry-run < transfer.uri
```

If the preview requires trust files, get their public certificates
from the operator. Append `--ca-cert server.pem` for the outer certificate
authority or `--origin-ca origin.pem` for an inner authority to the
following import command. Include only the requested options.

```sh
"$cli" config-uri import --uri - --credential-file transfer.credential \
  --output client.yaml < transfer.uri
```

Each credential file pairs with one export. A match checks consistency.
It cannot identify the sender. Never accept a server private key. For
legacy links, see the [format limits](../CONFIG.md#portable-client-handoff).

A v2 import uses the starter SOCKS5 port 1080, even if the sender
used automatic ports before export. If you want automatic assignment,
stage an independent private copy before starting. The new copy also
contains the credential. Keep it private.

```sh
"$cli" doctor -c client.yaml --stage local --socks-port 0 &&
cd local
```

Only continue in `local` if the command succeeded. To keep every original
setting, ask for the full private YAML and matching public certificates.

## Check the client and start

```sh
"$cli" doctor -c client.yaml &&
"$cli" client -c client.yaml
```

On a build that lists `--relative-to-config` in **client** help, you can
run both commands from a parent directory. Both use the YAML directory
for relative server and origin CA files. Absolute paths stay unchanged.
A missing file never triggers a search in the other directory.

```sh
"$cli" doctor -c handoff/client.yaml --relative-to-config &&
"$cli" client -c handoff/client.yaml --relative-to-config
```

In 1.11.0 only `doctor` accepts that option. Start the client in the
handoff directory with the original commands above.

Checking a file uses no network. Starting the client opens local listeners.
Neither action establishes server access. Leave the client running. In the
one app you want to use, choose SOCKS5 and enter the printed host and port.
For `127.0.0.1:1080` the host is `127.0.0.1` and the port is `1080`.
Use the actual port shown at startup. If the app has no explicit proxy
option, this workflow cannot route it. Leave system network settings alone.

For examples, see [Firefox and curl](../apps/macos/README.md#two-application-examples).
Try a destination you are authorized to use. Look for a reply in that app.
A first reply confirms data on a flow. It does not cover every app or
destination. Server access can later fail. For UDP, sending a packet does
not guarantee delivery. See [troubleshooting](QUICKSTART.md#diagnose-an-authorized-connection).

Only connections sent to the proxy can use it. Where supported, ask the
app to forward names through SOCKS5. Lookups already made on the device
stay outside the proxy. The server sees destinations and any plaintext
content. An intermediary terminating TLS can also read contents unless
inner protection is configured. Use HTTPS. Restore the app's previous
setting before stopping the client with Control-C.

## Keep the previous setup

Before an upgrade, keep the old program, private client, trust files
and matching credentials together. Check the replacement in its own
directory. To [compare private revisions](../CONFIG.md#check-local-paths-and-compare-revisions)
from the new directory, replace the old path in this example. Keep the
output private. It includes endpoint and certificate names.

```sh
"$cli" doctor -c client.yaml --json --private-preview --compare-with ../previous/client.yaml
```

Check new addresses, trust files, pins and credential changes with the
operator. For an independent local copy, run this beside the new YAML.

```sh
"$cli" doctor -c client.yaml --stage next &&
(cd next && "$cli" doctor -c client.yaml)
```

Staging creates a new owner-only directory, checks certificate files and
retains credential rotation. An existing destination is rejected. A failed
write can leave a partial private directory. Keep it private and leave it
unselected. No automatic cleanup removes old credentials.

Stop the old client before trying the new one on the same port.
Run `(cd next && "$cli" client -c client.yaml)` and verify a reply.
If it fails, stop the replacement, return to the previous directory and
start the old program with its matching client. The server must still
accept the old credential and trust chain. Ask the operator about
overlap before a planned rotation. Never restore a revoked or exposed
credential or bypass a certificate warning.

Operators can use [deployment and handoff](DEPLOYMENT.md).
Applications embedding Rust can use the [SDK guide](INTEGRATION.md).
