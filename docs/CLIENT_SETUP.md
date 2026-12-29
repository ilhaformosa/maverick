# Use a client someone prepared for you

These steps describe the [1.16.0 CLI](https://github.com/ilhaformosa/maverick/releases/tag/v1.16.0)
and its [verified downloads](ACCEPTANCE_1_16.md#release-identity). Use the
[1.15.0 guide](../crates/maverick-tests/fixtures/release/START_HERE.1.15.0.txt)
with the [published 1.15.0 CLI](https://github.com/ilhaformosa/maverick/releases/tag/v1.15.0).
Maverick is experimental.

Using a separate [local Menu build](../apps/macos/README.md#first-use)?
Installing the CLI leaves the app and its bundled core unchanged. Check
both versions in **About Maverick**. The earlier Menu 1.3.1 uses core
1.12.0. Keep each app and its own helper together. Review the handoff, then choose **Use Once** and
**Start Once** to try it without saving a profile. Keep the original
files. For repeat use,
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
Confirm the source independently before import. Ask the operator for the
expected address, certificate names and any certificate fingerprints
through a trusted channel. You will compare them before connecting.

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

Require a successful exit and a complete report. If confirmation
fails, keep any new files private and unused. Repeat with a fresh name
once you have resolved the output problem.

Import preserves the CA paths you supply. Resolve relative paths from
the directory where you ran the import. Choosing a different output
folder leaves the certificates in place. Before moving the profile,
run these commands in the import directory with a new destination.

```sh
"$cli" doctor -c client.yaml --stage handoff &&
"$cli" doctor -c handoff/client.yaml --relative-to-config
```

Replace `client.yaml` in the first command with the path you wrote.
Move the entire private `handoff/` folder. Start from that folder or
use `--relative-to-config` with the staged client. A readable certificate
can still belong to a different issuer. Verify the expected identity
and confirm a fresh reply after starting.

Each credential file pairs with one export. A match checks consistency.
It cannot identify the sender. Never accept a server private key. For
legacy links, see the [format limits](../CONFIG.md#portable-client-handoff).

A v2 import uses the starter SOCKS5 port 1080, even if the sender
used automatic ports before export. Since 1.15.0, you can keep the original and
choose [temporary ports](#check-the-client-and-start) for one run. For
a permanent change or a CLI through 1.14.0, you can stage an independent
copy. That copy also contains the credential. Keep it private.

```sh
"$cli" doctor -c client.yaml --stage local --socks-port 0 &&
cd local
```

Only continue in `local` if the command succeeded. To keep every original
setting, ask for the full private YAML and matching public certificates.

## Check the client and start

First review the identity in a **private terminal**. This command reads
the local files without contacting the server. The result includes
private addresses and names. Keep it off shared screens and out of reports.

```sh
"$cli" doctor -c client.yaml --json --private-preview --show-certificate-pins
```

Look under `private`. Compare `address` and `name` with the operator's
details. Compare the entire `server_pin` fingerprint if one is expected.
For a protected intermediary, also check the separate `origin` and
`origin_pin`. A `null` pin means the profile has no pin for that endpoint.
If a name or fingerprint differs, or an expected pin is missing, stop
and request a verified handoff. A local check cannot verify the sender
or the certificate a live server will offer.

Once the review passes, start in the same directory.

```sh
"$cli" doctor -c client.yaml &&
"$cli" client -c client.yaml
```

Since 1.15.0, you can request free ports for one run if a loopback port is busy.
After a successful file check, replace the start command above with this one.

```sh
"$cli" client -c client.yaml --ephemeral-ports
```

All enabled listeners get automatic ports. Copy the new addresses from
the startup lines into your app. The client announces them even with quiet
logging and omits them from the saved summary. The next ordinary start
uses your original settings. No second credential file is needed.
In 1.14.0 this flag requires a controller. Do not add `--control-stdio`
to a foreground session.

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
If your app requires HTTP CONNECT, use its separate printed address.
An ordinary generated pair or portable link leaves HTTP CONNECT off.
Ask the operator for [a private directory with HTTP CONNECT](OPERATOR.md#when-the-recipient-needs-http-connect)
if that address is absent. The SOCKS5 port cannot serve HTTP CONNECT.
For `127.0.0.1:1080` the host is `127.0.0.1` and the port is `1080`.
Use the actual port shown at startup. It may change the next time you
start the client. Versions since 1.15.0 announce each loopback listener once
even with quiet logging. In older versions, a log filter can hide
the address. Check your log settings privately if it is missing. A printed
address confirms a local listener only. If the app has no explicit proxy
option, this workflow cannot route it. Leave system network settings alone.

For examples, see [Firefox and curl](../apps/macos/README.md#two-application-examples).
Try a destination you are authorized to use. Look for a reply in that app.
An early reply can precede an interruption. For a file, verify its size
and expected digest in your application. With a private client report,
check [how the relay ended](QUICKSTART.md#diagnose-an-authorized-connection).
Server access can later fail. For UDP, sending a packet does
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
"$cli" doctor -c client.yaml --json --private-preview --show-certificate-pins \
  --compare-with ../previous/client.yaml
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
