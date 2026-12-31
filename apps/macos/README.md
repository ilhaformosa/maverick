# Maverick for Mac

Maverick Menu 1.7.1 is an experimental local client for
Apple Silicon and macOS 14 or later. Start a proxy for applications
you choose. The app leaves system proxy, VPN and DNS settings alone. It starts stopped
and makes no background requests to your server.

Use a trusted local build. The six [release files](https://github.com/ilhaformosa/maverick/releases/latest)
cover the two CLI packages, checksums and software inventories. The Mac
app is built separately and has no public download. Leave system security
protections on.

The steps describe a build from this checkout. In the earlier local
1.3.1 build, choose the proxy type again each time you open the guide.
It always opens on SOCKS5. Some newer recovery and activity details
also require the matching core built from these sources.
In current source builds, use **Proxy → Import Profile** (Command-I)
or **Proxy → Manage Profiles** (Command-L) even with the window closed or
the sidebar hidden. These actions are available while stopped.

## First use

1. To try Maverick without a profile, choose **Run Local Check**
   (Command-K). If you already have a handoff, you can go straight
   to step 2. The temporary services on this Mac use fresh credentials.
   Expand the window or scroll to see
   the results. A full check covers 19 steps, including the temporary
   server refusing an incorrect credential. It also covers TCP and UDP
   replies, HTTP CONNECT and port release. The local DNS
   relay is available with H2 only. This exercise leaves your own
   profile untouched. A pass confirms local operation only. If a check
   fails, follow its guidance and choose **Check Again**.
   Choose **Done** to close the check before importing a profile.
2. Choose **Import Profile** (Command-I). Use one of these handoffs
   from a trusted operator.
   * **Client File** takes an owner-only client YAML file. Keep public
     certificates in the relative locations supplied with it.
   * **Portable Link or QR** takes a link file, one QR image, a Maverick
     text QR or a pasted v2 link. The app decodes it locally and shows
     which public CA files are required. After the check, choose the
     credential from that exact export. A file takes priority over pasted
     text. Clear the file to check the pasted link again. **Check Again**
     checks the indicated source locally, including a file you corrected
     at the same path. Replacing or rechecking the link clears credential
     and certificate selections. Choose the matching files again before
     review. Never supply a server private key. For v1 links
     use the [CLI](../../CONFIG.md#portable-client-handoff).
3. Choose **Review** for an offline check. **Connection address** is
   where the proxy will connect. **Certificate name** is the identity
   the certificate must cover. These can differ. Confirm both with the
   operator, along with the trusted issuers, pins and any intermediary.
   Use **Compare certificate pins** on a pinned profile to verify each
   configured value through a trusted channel. A configured pin does
   not establish the identity of a live server.
   [Trust sources differ by route](../../CONFIG.md#which-issuers-are-trusted).
   A custom CA on browser H2 adds trust. On H3 and rustls H2 it supplies
   the only roots. A pin is an additional requirement. Cancel if unsure.
   If a second credential is included, compare the scheduled time and
   automatic switch with the operator. The local clock determines the
   estimate at review. New authentication can use a different slot after
   activation, from the start of the scheduled second. Existing connections
   do not prove later authorization. A switch keeps your preferred revision
   and does not stop the proxy. To make a trial preferred after a switch,
   restart it and confirm a new reply in your app. Even a late reply from
   an earlier connection is insufficient.
4. Choose **Use Once** and **Start Once** (Command-Return) for a temporary session.
   You can request automatic ports if the suggested ones are busy.
   If an automatic switch comes due during one-time use, an open
   connection may still use the old credential. Look for the reminder
   above the active page or in **Use in an App**, even during a 45s check
   or while the latest status is overdue. To check the new credential,
   stop, import the original again and verify a fresh reply.
   For repeat use, choose **Save on This Mac**, name the copy, choose
   **Save Profile**, then **Start Proxy** (Command-Return). Saved
   credentials are plaintext in private files. Listening confirms only
   local startup. A first profile needs no separate preference step.
   **Waiting for your first request** means this run
   has not observed app activity yet. Check the other app’s address
   and port, then make a fresh request there.
5. Open **Use in an App** (Command-U). Each run starts with SOCKS5.
   The guide remembers the proxy type you select. Using Maverick’s
   buttons or menus to copy a proxy host, port or address also
   selects that proxy type for the current run. Copying
   a DNS relay address leaves the choice alone. If HTTP CONNECT is
   off for this profile, use SOCKS5 or ask the operator for a profile
   that offers HTTP CONNECT.

   Record the other app's original settings before changing them.
   In the guide, copy the host (Command-1), port (Command-2) or full
   address (Command-3). Select SOCKS5 without a local login, or
   HTTP CONNECT when offered. An app with no independent proxy setting
   cannot be configured this way.
6. Choose **Start 45s Check**. When the countdown begins, switch
   to your app and open a fresh connection. Confirm the result there.
   This optional check watches local counters and sends no traffic.
   Since core 1.12.0 the check tracks new requests on the chosen TCP listener.
   Other apps can use that listener. A reply to an older request cannot
   confirm a new one. A local connection can open before the check and
   close during it without completing a handshake. The guide shows
   incomplete or invalid handshakes separately, even when a new TCP
   request gets a reply. Check that your app is using the port for
   its chosen proxy type. A local handshake problem alone gives no
   reason to replace a server credential.
   A SOCKS5 UDP send can come from an existing session.
   With matching development builds of the app and core, the guide can
   tell when the newest request ended without a reply. Check your app
   before repeating any action, especially after a partial reply.
   Core 1.11.0 lacks separate TCP reply counts by listener.
   In that case the guide reports that the evidence is unavailable.
   Wait for the final reading after 45 seconds. Changing the guide’s
   proxy type leaves the original check running. To check a different
   listener, choose **End Check**, then start a new check. While a check
   runs, Return no longer closes the guide by default. Choose
   **End Check and Close** (Escape) to leave early. An early end,
   sleep or a gap in status readings leaves the check incomplete.
   Choose **View Activity** for the last check and the session totals.
   The check retains its own result and failure details even if a
   different request fails later. Only the latest check stays in memory
   until you start another or stop the proxy.
7. Restore the other app's settings before stopping the proxy with
   Command-Return. Stopping clears one-time activity. Saved profiles,
   saved reply times, original handoffs and exported summaries stay on disk.

A browser with manual proxy settings can usually take a separate SOCKS5
host and port. Ask it to forward names through SOCKS5 where supported.
For a command-line HTTP client, look for SOCKS5 with remote resolution,
sometimes called SOCKS5h. Name lookups made before reaching Maverick can
bypass it. A DNS relay reply cannot establish an individual app's policy.
The server can see destinations and plaintext. Use HTTPS.

### Two application examples

* In [Firefox connection settings](https://support.mozilla.org/en-US/kb/connection-settings-firefox),
  save your previous selection. Open the manual proxy panel from General,
  paste the host and port into the separate SOCKS fields, choose version 5
  and request proxy-side name resolution when offered. Restore the original
  selection before stopping the local proxy.
* For [curl](https://curl.se/docs/manpage.html#--socks5-hostname), select
  SOCKS5 in the guide and use the displayed `--socks5-hostname HOST:PORT`
  option with one request. The HTTP choice uses CONNECT. Omit the option
  on later calls to resume your usual behavior. Honor application policy
  and check any bypass list. The guide never opens a destination.

## Read a session

| What you see | What to do |
|---|---|
| Waiting for an app | Check the app's own proxy type, host and port. |
| Incomplete or invalid local handshake | An app may have closed the connection early. If this keeps happening, check its proxy type and port. |
| Local handshake timeout | Match SOCKS5 and HTTP to their respective ports. Use CONNECT for HTTP tunnels. |
| Local connection limit | Close unused sessions on this Mac before retrying. |
| Server connection limit | Try a new request later. Ask the operator about your limit if this continues. |
| Timeout waiting for a proxy connection | A connection may be busy or unreachable. Try a new request when traffic eases. Check server access with the operator if needed. |
| Proxy handshake timeout | Setup can stall while waiting for a free stream. Try a new request and check server capacity. A timeout alone cannot identify a bad credential. |
| Secure setup failed | Check the clock, certificate name, issuer, pins and expiry with the operator. Keep verification enabled. Ask the operator to check connection limits too. |
| Destination timeout or refusal | Check the destination and ask the operator about access policy. Other requests may still work. |
| Accepted with no newer reply | The server accepted a TCP destination or a UDP session. Confirm replies in the app. |
| Local connection response failed | The server accepted the destination, but the proxy could not tell the app. Check the local connection and try a new request on that listener. |
| Idle expiry or normal end without a reply | The request has ended. Confirm what the app received and open a new connection if needed. |
| TCP reset or interruption | Check for a partial result in your app before repeating an action. See **Activity → Transport details** for failures after a reply. |
| Some requests failed | Find the affected listener under **Activity → Transport details**. One destination can fail while others still work. |
| UDP · Unavailable for this profile | This profile supports TCP only. Use a profile that allows UDP if your app needs it. |
| UDP · No datagrams yet | The profile allows UDP. Maverick has yet to observe a datagram. |
| No recent events | No recent TCP event or active relay. Check Activity before restarting. |
| Replies sent locally this run | The UDP count covers the whole run. An increase means the local socket accepted more replies. Confirm them in your app. |
| UDP queue drops | Reduce bursts in the sending app. In **Activity**, check input drops separately from drops inside a session. |
| Status unavailable | Refresh (Command-R). Address copying and setup pause until a fresh reading arrives. Activity retains the previous sample. A stalled or lost core closes the client. |

Activity separates the latest status read, local reply and warning.
The event list shows the most recent event of each kind across listeners.
Under **Transport details**, compare the highest TCP request numbers for
admission, a reply and failure on the same listener. Requests can finish
out of order. A reply to #1 does not confirm that #3 received one.
With the 1.15.0 core, automatic route choices appear beside the request
numbers for admission and failure. The published 1.14.0 core omits
these details. The guide reports an open failure only for a new
request on the selected listener during the check.
TCP and UDP are independent. First replies from simultaneous flows cannot
be paired with particular requests. A local UDP send means that a socket
accepted bytes. Some H3 counters only include finished connections.
The app combines traffic across all applications. A listener reminder
can refer to an earlier request than the latest failure shown in Activity.
If a restart of the same saved revision fails before a new status arrives,
**Last session** retains the previous reading for diagnosis. It does not
establish the outcome of the failed restart. Other local processes
with access to a listening port can use it without an app-specific login.
The menu distinguishes recent failures from failures followed by another
reply. Only Activity retains older failures for the session.
History uses the first successful local TCP write or UDP socket send per
flow. A target reply alone cannot establish a local delivery. Earlier
unclassified records remain visible without a delivery claim. A failed
history write gets one more opportunity when the final sample arrives.

Input drops count messages rejected because the queue for a destination
ran out of message slots or space for their contents. Each refusal counts
once. Cores before 1.14.0 lack this breakdown, so those counts show as
**Unknown**. A UDP packet lost after a successful local socket send
does not add to the queue totals.

The H3 counters show new connections, streams on reused connections and
silent connections retired during setup. Retiring a connection does not
guarantee that its replacement worked. In Automatic mode, eligible new
connections can skip H3 for 30 seconds after an availability failure.
Check the route recorded at admission and verify a fresh reply in your
app. A later reply cannot establish the outcome of a previous request.

If an address needs more space, it appears on its own line below the
listener name and copy buttons. **Copy Port** gives you only the number.
Widen the window or hide the sidebar to see more at once.

Use the menu bar or the **Proxy** menu for daily controls. In Maverick,
use Shift-Command-C to copy the SOCKS5 address or Option-Command-C for
HTTP CONNECT when available. Check the port reminder in the window,
menu or **Use in an App** after a restart.
Long menu labels keep both ends of the name. In current builds, read
the revision number and trial or preferred status separately. **Next start**
identifies the saved choice. **Now and on restart** means the running
revision is also selected for the next start. Temporary ports still
apply only to this run. During **One-Time Session**, **Next start** refers
to the saved choice that remains after stopping.
Closing the window keeps the menu and active proxy running. Choose **Show Maverick**
or open the app again to return. **Quit Maverick** (Command-Q) stops the
child too. Reopening after quit restores the selection and starts stopped.

## Update or recover a profile

* **Matching files.** Choosing **Save on This Mac** or **Full Copy**
  checks for an existing copy with matching client and certificate files.
  In current builds, compare any port changes from the incoming handoff
  to the saved copy on this Mac. Choose **Select Saved Copy** and
  **Recheck and Select** to discard the import and use the saved
  settings on the next start. If that copy is already selected, just
  cancel. **Cancel** always keeps your selection. Saving under a new
  name keeps both copies, including their private credentials.
* **Choosing a revision.** Stop the proxy and open **Manage Profiles**.
  Choose **Select** and **Recheck and Select**. The current window stays
  open if the review fails. Check the named revision and restore any
  missing files before retrying. The previous selection stays in place.
  Browsing the sidebar can select an ordinary profile without opening
  its private file. Use **Recheck Profile** for an offline check.
* **Files changed after review.** In builds from current source, the app
  compares the checked configuration and certificate copies again before
  starting, including when using temporary ports. If they changed, the
  proxy stays stopped. Choose **Recheck Profile**, confirm the address
  and trust details with your operator, then start again. If a port is
  still busy you can request temporary ports again. A scheduled credential
  taking effect in an unchanged file does not require another review.
  This check stays in memory for the current selection. It still applies
  if the index or library folder disappears briefly and the same selection
  returns. After a relaunch or a new selection, recheck any restored files
  before starting.
  **Change Ports** also checks the selected files against that review.
  If they changed, cancel the port edit, choose **Recheck Profile** and
  verify the new settings before trying again.
* **Busy port.** Choose **Use Free Ports Once** for this start only.
  In builds from current source, a saved profile keeps this option after
  an offline recheck.
  A one-time import keeps the review open on a bind conflict. Choose
  **Retry with Free Ports** or cancel to discard the pending session.
  The retry keeps your confirmation for that exact review. A new
  review requires its own confirmation, including after a failed start.
  Cancelling a review does not undo a completed save.
  A session reminder stays visible. Compare the previous and new ports
  across revisions and use **Copy Port** for the number alone. To keep
  a new port, stop and choose **Profile → Change Ports**. Use 0 for
  automatic assignment. Select **Review**, then **Ports Only**. Check
  the changes and confirm that you trust the revision. **Save Ports**
  keeps the preference on this Mac for this revision. Select
  **Use Original Ports** to use the ports currently in the file.
  Other revisions do not inherit the override. **Use Once** tries the
  change without saving. **Full Copy** creates another file with
  plaintext credentials. If the profile list changed elsewhere, the
  review offers only **Use Once**. To save, cancel the review, open
  **Manage Profiles**, choose **Check Again** and review the change again.
  Check the host, port and automatic assignment after starting, including
  when opening a library from an earlier release with unknown hosts.
* **New handoff.** Stop and choose **Profile → Import Update**. Compare
  the earlier and proposed settings. If the saved files changed since your
  review, recheck the profile before importing an update, even if the
  incoming files match the new contents on disk. Verify changes to trust, pins,
  credentials or intermediary protection independently before confirming.
  **Use Once** leaves the saved selection and history alone. To keep
  a trial revision, choose **Save on This Mac** and check the profile
  name. After checking the changes, tick the trust checkbox.
  Choose **Save Revision**, then **Start Proxy**. The old files
  remain available. Check for a fresh reply
  in your own app. **Make Preferred** requires both a local
  reply record and your confirmation. It uses the current run or its
  clean final reading while this revision stays selected. A later one-way
  request can end without a reply. Before confirming, check the latest
  result shown for each affected TCP listener. An earlier reply can still
  qualify this revision. Check important uploads with the recipient
  before stopping and avoid repeating an unconfirmed action. A current
  reading with active TCP connections adds a reminder to the window
  and menu. An idle connection can also trigger this reminder.
  While the trial is running, the app requests a fresh status after
  you confirm. If the warning changes or the trial stops, check the
  latest result before trying again.
  A subsequent failed start, failed profile recheck, unresolved failure,
  stale reading or missing history prevents confirmation. After a local
  handshake warning, open a new TCP request on that same listener
  and check its reply before choosing **Make Preferred**. A late UDP
  reply cannot confirm that the handshake issue cleared.
  After a UDP session fails to open, restart the proxy and check a
  fresh request. If TCP also failed, make that request on the affected
  listener after restarting. A first UDP reply can belong to an earlier
  session.
  In development builds the app checks the saved settings, credentials
  and certificates against the materials used for the run. If they
  changed during a run, **Profile** still describes that run. Stop the
  proxy and choose **Recheck Profile** to inspect the saved files for
  the next start. An offline check cannot confirm a new credential.
  If another edit changed the profile list, the app keeps that edit.
  Restore your app's settings and stop the proxy. Choose **Reload Profiles**
  or open **Manage Profiles** (Command-L) and choose **Check Again**.
  Verify the selection, start it and check a new reply. Dismissing
  the warning does not restore the old confirmation.
  Earlier replies stay in history. After a failed
  recheck, restore the file and confirm a new reply. The same rule
  applies if **Import Update** or **Change Ports** cannot read the
  selected copy. Cancelling the review keeps the last activity report
  and the warning about the unreadable copy. Restore the file and
  choose **Recheck Profile** to check it again.
  An invalid new handoff alone leaves the selected copy unchanged.
  After switching revisions or relaunching, check a new request.
  Earlier replies remain history and cannot establish current authorization.
  A scheduled credential change does not select a different revision.
  If an older core cannot tie recovery to the failed listener, restart
  the proxy with the trial and check a fresh reply. Core 1.12.0 can
  confirm an unambiguous later reply. It lacks individual transfer
  endings, so an earlier reply may leave a later admission unconfirmed.
  After several replies, the last reply time can belong to a different
  request or listener. If the outcome is unclear, check it in a new run.
  Core 1.13.0 and later track
  unresolved failures separately for each listener.
  The sidebar shows one revision per profile. A selected trial is the
  next start choice even when a different revision remains preferred.
  **Also saved** identifies another available copy when no preferred
  alternative is available. The **Profile** tab lists earlier revisions.
  Select a trial again from **Manage Profiles** after switching away.
* **Failed update.** In **Manage Profiles** (Command-L), look for the
  most recent local reply, including across failed starts. **Previously
  selected** shows your last choice even if it failed. A selection or
  listener alone never qualifies as a reply. Confirm the older revision remains
  authorized. Recheck and select it, start it and look for a new reply.
  Never activate an exposed or revoked credential.
* **Organize.** In **Manage Profiles**, **Move Profile Up** and
  **Move Profile Down** change the family’s sidebar position. Revisions
  stay in newest-first order within that family. Rename, bookmark and
  archive apply to individual revisions. Archiving removes it from the sidebar and deselects
  it if necessary. Unarchiving leaves the current selection alone.
  Current builds keep an archived family's place when moving visible
  profiles.
  None of these operations deletes credentials or revokes server access.
  Bookmarking a copy creates no separate backup.
* **Restored folder or lost access.** In builds from current source, stop
  the proxy, close any import and open **Manage Profiles** (Command-L)
  or **Review Library**. Restore folder access and choose **Check Again**.
  A readable list returns with its saved choices. The app leaves it on
  disk unchanged and stays stopped. Check which revision is selected.
  If the list changed while the app was open, reload before retrying.
  In Menu 1.3.1, quit and reopen the app after restoring access.
* **Missing or damaged index.** [Back up the whole folder](#back-up-and-restore-the-complete-library).
  For an independent handoff choose **Use a File Once**. Review takes
  place in a fresh temporary directory. Saving and updates stay disabled.
  If the temporary directory cannot be created, the proxy stays stopped.
  Choose **Review Library**. Restore an available index backup or start an
  empty list. Repair retains the damaged index and starts with no selection.
  Restoring an earlier list may bring back archived copies, old preferences
  and earlier replies. Check authorization with the operator before use.
  In current builds, starting empty also keeps the old index backup as
  `profiles.before-repair-<id>.json`. Later saves can rotate the usual backup.
  Review each unlisted installation, interrupted save or older preview
  offline before registering it. In current source builds, compare the
  certificate pins shown in the review with a trusted copy from the
  operator. **Register Copy** checks the profile and certificates again.
  If their contents or the list changed, choose **Check Again** and
  repeat the review. Registration keeps the current selection and
  leaves the proxy stopped. Treat incomplete folders as private.
  If no checked client is available, import the original handoff.
  Registration cannot reconstruct earlier links or authorizations from
  the files alone. Check access and disk space before retrying saves.

### Back up and restore the complete library

1. While stopped, choose **Manage Profiles → Show in Finder**. Quit
   Maverick. Copy the entire private library to a separate protected
   location, including hidden folders, both indexes and every revision
   folder. Keep the matching application and original handoffs. Saved
   copies can contain plaintext credentials. Keep them out of shared
   folders, reports and source control.
2. Keep the backup and damaged library intact. Prepare a separate
   working copy in a new folder. An index holds names, history and
   port preferences. Each saved revision also needs its private
   `client.yaml`, the current credential, any scheduled replacement
   and every referenced public certificate. A bookmark, an index
   backup or a credential reference alone cannot supply those files.
3. With Maverick still closed, set the existing library aside under
   a distinct private name. Put the complete working copy in the
   original location only when it is vacant. Avoid merging directories
   or replacing individual files in the only surviving copy. After
   an interruption, keep all copies and check which folder is complete
   before continuing. If you only have a preserved index, use a copy
   as `profiles.backup.json` in a fresh working folder alongside the
   matching revision folders. Follow the index repair steps above.
4. Reopen Maverick. A complete index can remember a selection. Check
   the revision, local ports and trial or preferred status. Choose
   **Recheck Profile** or **Recheck and Select** for an offline review.
   Confirm the address, certificate name, trust, pins, credential
   schedule and current authorization with the operator. If files
   are missing or invalid, restore the matching private copy or
   request a complete handoff. Older cores may report only an invalid
   configuration when a credential is missing.
5. Only after checking authorization, choose **Start Proxy** and
   confirm a new reply in your application. A saved reply or an
   offline check cannot establish live access. For rollback, use the
   earlier app with a separate copy of its matching library. Keep the
   newer library intact. Never restore revoked or exposed credentials,
   including scheduled ones, to the server's allowed list.

## Private files and diagnostics

Opening the window or browsing the library does not read the installed
client files. **Recheck Profile**, starting, recovery review and comparing
an update read the corresponding file. Only choosing to save a full copy
checks active files for exact duplicates. There is no saved fingerprint.

Review, comparison and one-time use keep the checked credentials in memory.
Only public CA copies go into the private review folder. Cancel, stop or quit
to discard the review. A crash can leave the folder behind. The app never
deletes the original handoff. This does not protect against memory capture
or an exposed original file. After a one-time session ends, import the
original again to retry. The previous saved selection remains stopped.

The private library is in **Application Support → Maverick Menu**.
Debug builds normally use **Maverick Development** instead.
Choose **Options → Show Profiles in Finder** to locate it. If the
welcome screen has no **Options** menu, stop the proxy and choose
**Proxy → Manage Profiles** (Command-L), then **Show in Finder**.
Keep a private backup of the entire library before repair or rollback.

Each revision contains owner-only plaintext credentials in its client configuration and
any public certificates. The index and its backup contain names, revision
relationships, local addresses, port preferences and recent times. Protect the account, original
files and backups. No automatic pruning or Keychain migration runs.

If a one-time connection fails while the proxy is running, choose
**View Activity** and inspect the error before stopping. Choose
**Export Summary** there if you want to keep the reading. This never
registers the profile. The exported file stays on disk after the
session ends. If the helper has already exited, use a new session
for a fresh reading. No private activity history is restored.

**Export Summary** (Shift-Command-E) creates an owner-only JSON file.
The save panel identifies the reading and when it was taken. If the
latest start produced no status, the previous session is labelled in
Overview, Activity and the save panel. The summary uses the reading
from when the panel opened. Its local date stays out of the JSON.
Review it before sharing. It contains policy categories, counters and
relative event ages. A missing final sample can leave incomplete totals.
Names, addresses, certificate names, paths, credentials and raw logs
stay outside the summary. No report is uploaded automatically.

## Identify your build

The welcome screen and sidebar show the Menu version, build number
and embedded core version. Compare the build numbers when two copies
show the same versions. Check the source revisions in **About Maverick**
before choosing which copy to keep.
Installing a newer CLI separately leaves the embedded core unchanged.
Choose **About Maverick** on the welcome screen or in the menu bar.
With a profile, choose **Options → About Maverick** in the dashboard.
No profile or connection is needed. The window lists the
Menu version, numeric build, channel, signing type and source revision.
The embedded core has its own version, origin, revision and program
SHA-256. For a published CLI the packager also checks the included guide
against its original tag. A published core and the app can come from different commits.

* **Local delivery** uses a release build from a clean commit. The build
  number records the UTC packaging time in seconds. Keep the ZIP checksum
  with that specific build.
* **Development** uses a separate app identifier and profile folder.
  A modified checkout shows its base commit with a modified marker.
* **Package rehearsal** is a temporary test of the same assembly steps.
  It uses the checked CLI and a debug Menu build. Its core digest identifies
  the input without assuming it came from the checkout.

These are local ad hoc signatures. They do not establish a developer
identity or guarantee credential access across upgrades.

## Install and upgrade a local build

Keep the old application, zip and original private handoffs. Stop the proxy,
quit the app and copy the entire private library to a protected backup.
Compare the ZIP digest with the value retained by the trusted builder.
From the local delivery folder run `shasum -a 256 -c Maverick-Mac-1.7.1.zip.sha256`.
The adjacent checksum alone cannot establish who supplied the files.
Unpack into a new folder. Leave system protections enabled. Open the new app
without running the old copy alongside it. Check the remembered selection,
run the local check and review the profile. Confirm a fresh reply before
retiring the old version. To roll back, quit, keep the newer folder and
restore the previous app with a copy of its complete pre-upgrade library.
Keep the backup intact. A local rollback cannot restore access that the
server has revoked. Never reuse a revoked or exposed
credential. Menu 1.2.0 uses the ports in the saved handoff. It cannot
apply a newer **Ports Only** preference. Verify the original ports before
starting. Menu 1.2.0 may discard newer port choices, address history
and profile ordering when it rewrites the index. Earlier versions that
predate archiving may also drop archive flags.

## Build from a trusted source checkout

Use the pinned Rust toolchain, [CLI prerequisites](../../docs/QUICKSTART.md),
Swift 6 and the macOS SDK. From the repository root on Apple Silicon,
launch the development build and run the Mac checks.

```sh
./script/build_and_run.sh
./scripts/check.sh macos
```

Development uses a separate profile folder under `target/macos`. Use
`--build` to skip launch or `--verify` to confirm launch. The Mac checks
also assemble, sign and unpack a temporary app without launching it. They
reject a mismatched core, changed revisions and damaged signed resources.

To package both app and core from source, run `./script/build_and_run.sh --package`
from a clean, reviewed commit. This creates `Maverick.app`, its ZIP and a
separate `.zip.sha256` file under `dist/Maverick-Mac-1.7.1/`. For another
build use a fresh absolute `MAVERICK_MAC_OUTPUT` directory. The packager
verifies signatures, compares the embedded program, then unpacks the ZIP
and compares every file. No developer identity, enrollment or upload is required.

To use a published core, the checkout and the archive must have matching
core versions. For this checkout, use the [1.16.0 CLI](https://github.com/ilhaformosa/maverick/releases/tag/v1.16.0)
and the [matching manifest](../../docs/releases/v1.16.0.manifest).
Installing the CLI leaves existing apps and their bundled cores unchanged.
Keep the matching local Git tag. The manifest was added after publication
and is absent at the tag itself.
[Verify all three Mac files](../../docs/DEPLOYMENT.md#check-downloaded-files-before-extraction)
and keep them together. For a sibling `downloads` directory, run

```sh
version="$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)"
MAVERICK_MAC_ARCHIVE="$PWD/../downloads/maverick-$version-pilot-aarch64-apple-darwin.tar.gz" \
  ./script/build_and_run.sh --package
```

To verify an extracted app independently, use the original Menu checkout
and set `app` and `cli` to the extracted app and the separately verified
CLI paths. For an app with a published core, run

```sh
version="$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)" &&
menu="$(git rev-parse --verify HEAD)" &&
core="$(git rev-parse --verify "refs/tags/v$version^{commit}")" &&
./script/verify_macos.sh "$app" "$cli" "$menu" "$core"
```

For a build entirely from source, use the Menu commit for both revisions.

```sh
menu="$(git rev-parse --verify HEAD)" &&
./script/verify_macos.sh "$app" "$cli" "$menu" "$menu"
```

The earlier local builds of Menu 1.3.1 and 1.3.0 use core 1.12.0.
Check **About Maverick** to distinguish a source build with a newer
core. Keep Menu 1.2.0 with core 1.11.0
and Menu 1.1.0 with core 1.10.0.
The [1.2.0 acceptance record](../../docs/ACCEPTANCE_1_11.md#mac-application)
describes earlier Menu changes after the CLI tag.

## Integration and limits

One model owns the SwiftUI window, menus and at most one active proxy
child. A [private pipe](../../CONFIG.md#read-status-from-a-child-process)
carries typed observations after any one-time startup document. Closing
it requests shutdown. After five seconds the app asks a slow child to
terminate. Two seconds later it ends an unresponsive child and reports
the interruption. Offline review uses an anonymous socket pair between
the app and its own helper. No network service or privileged helper is installed. A terminal's trust environment and
the app's minimal child environment can differ.

A [local test with synthetic items](../../docs/LOCAL_VALIDATION.md#one-time-sessions-and-credential-storage)
found that a rebuilt probe could not read the previous build's Keychain
items. Keychain storage is disabled. The
[identity and recovery plan](../../docs/LOCAL_VALIDATION.md#choosing-an-application-identity)
requires successful access after an upgrade and a rollback before any
protected save. Simulated denial of the scheduled credential must leave
both the previous revision and the new record recoverable. Restoring a
file cannot restore server authorization for a retired credential.

Independent usability, sleep or
roaming, real networks and public desktop distribution remain unverified.
