# Maverick for Mac

Maverick Menu 1.0.0 is an experimental reference client for Apple Silicon
and macOS 14 or later. It starts a private copy of the full command-line
client. Only applications you point at its local proxy can use it. There
is no VPN, system proxy, DNS setting change, sign-in or remote health check.

This is a local build. The six Stable downloads cover the two CLI packages,
their checksums and bills of materials. They do not contain a signed and
notarized desktop product. Leave system security protections enabled.

## First use

1. Open **Maverick**. Choose **Run Local Check** to try a temporary server
   on this Mac. A pass exercises TCP and UDP and rejects a bad login on
   each route. The check closes its services. It cannot verify your server.
2. Choose **Import Profile** (Command-I). Use files from a trusted operator.
   For a client YAML file, keep its matching public certificates in their
   original relative locations. Keep the file private to your user.
3. For a portable v2 handoff, choose **Portable Link or QR**, then supply
   a link file, a Maverick text QR, one clear QR image or a pasted link.
   Choose the separate matching credential file from that export. Add the
   public CA files if required. A CA file holds public certificates.
   Never import a private server key. QR detection runs locally. Legacy v1
   links use the [CLI procedure](../../CONFIG.md#portable-client-handoff).
4. Choose **Review**. Compare the displayed address, certificate name and
   trust method with the operator's instructions. Check any intermediary.
   These details are private. Cancel if unsure. Name the profile and use
   **Save Profile**. The app checks the configuration offline.
5. Choose **Start Proxy** (Command-Return). Copy the SOCKS5 address into
   the app you want to use. If it asks for separate values, enter the host
   and port displayed by Maverick. Use HTTP CONNECT only if it is shown.
   No ordinary step requires editing YAML or entering a shell command.
6. Send a request from the chosen app. Look for the reply there. In
   **Overview**, compare TCP connections with a reply and UDP replies
   from targets. **Listening** confirms local startup only. The first
   successful open is indirect evidence of admission through the proxy.
   Receiving data is separate evidence. The totals combine applications.

For DNS, ask the chosen app to send names through SOCKS5. Requests resolved
before they reach Maverick can take a different path. A local DNS relay
address only means a listener is available. Maverick cannot verify a
specific app's DNS use. The server can see targets and plaintext. Use
end-to-end encryption such as HTTPS.

## Everyday use and recovery

* **Activity** shows the latest event of each kind, most recent first,
  with ages relative to the sample. A first reply applies to a flow.
  It cannot prove that a newer open succeeded. Silence after a UDP send
  has no single explanation. Some H3 totals require a finished connection.
  Check the observed routes separately from the configured preference.
* If a local port is busy, stop the conflicting client or choose **Use Free
  Ports Once**. Enter the new addresses in your app. The next start uses
  the original ports. Maverick never changes other applications for you.
* Stop before switching profiles. Import a new revision under a separate
  name. The app rejects duplicate names and flags a matching private copy.
  Select the old entry or use **Restore Previous** if the update fails.
  **Deselect Profile** keeps the files. Nothing here revokes credentials.
* Closing the window leaves the menu and an active proxy running. Use
  **Show Maverick** in the menu bar to return. **Stop Proxy** closes the
  proxy. **Quit Maverick** (Command-Q) also exits the menu app. Reopening
  remembers the selection and starts stopped. If a chosen app still points
  to a stopped proxy, that app may be unable to connect.
* Run the local check again with Command-K while stopped. A configuration
  check, a port conflict, an unreachable server, and a target failure
  require different actions. Check the on-screen guidance first.

## Private files and diagnostics

The app stores each imported copy under **Application Support → Maverick Menu**.
The private folder contains owner-only plaintext client credentials and
any public certificates. Protect the account and its backups. Use
**Options → Show Profiles in Finder** to locate the library. Do not share it.
An interrupted save can leave an unselected private directory. Keep the
original handoff and any previous working copy. This version never
automatically prunes installed credentials.

**Export Summary** (Shift-Command-E) writes a new owner-only JSON file at
a location you choose. It records the core version, allowed policy, counters,
relative times and error categories. `final_sample` means a shutdown summary
arrived. An earlier observation can lack final totals. Review the file before
sharing. It excludes profile names, addresses, paths, certificate names,
secrets and raw logs. No diagnostic upload runs in the background.
Shift-Command-C copies the active SOCKS address only.

## Build from a trusted source checkout

For local development use the project's pinned Rust toolchain, the
[CLI prerequisites](../../docs/QUICKSTART.md), Swift 6 and the macOS SDK.
Run these commands from the repository root on Apple Silicon.

```sh
./script/build_and_run.sh
./scripts/check.sh macos
./script/build_and_run.sh --package
```

The first command builds a development app with separate profiles below
`target/macos`. Use `--build` to skip launch or `--verify` to confirm launch.
The package command creates `dist/Maverick.app` and `dist/Maverick-Mac-1.0.0.zip`.
Use a new absolute `MAVERICK_MAC_OUTPUT` directory if either file exists.
The local signature uses no developer identity. No certificate enrollment,
notarization, automatic update service or public app upload is performed.

By default the build compiles the CLI from the checkout. Set
`MAVERICK_MAC_ARCHIVE` to an absolute path to the matching full Stable
Mac archive to use a published core. This requires the matching source tag,
a trusted checkout containing the published manifest, and all three Mac
files in one directory. The build checks them before extraction. See
[download verification](../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction).
The wrapper and the core have independent version numbers.

## Design and limits

The native SwiftUI window and menu share one model and at most one running
proxy child. The [private pipe](../../CONFIG.md#read-status-from-a-child-process)
reports real bound addresses and typed status. EOF releases the child even
if the parent disappears. App startup creates no control listener.
The window does not parse ordinary log lines. Core versions and interface
versions must match. Short-lived helpers check profiles and run practice
without passing link text on the command line.

This design reuses the tested CLI and avoids a new Swift-to-Rust binary
interface. Its costs include one extra process, private files and a small
status exchange while running. It has no packet capture or system helper.
Revisit a direct library integration if measured overhead or failures of
this boundary justify maintaining a second integration path.

Native tests use a temporary library, generated identities, loopback
listeners and a private test pasteboard. They cover restoration, failure
messages, actual port reuse, typed reports and child termination. They do
not establish field connectivity, sleep or network-change behavior,
independent usability, public distribution readiness or third-party demand.
