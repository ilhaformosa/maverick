# Prepare a server and hand off access

Use this procedure with the 1.10.0 CLI. The published 1.9.0 tools
support the [manual workflow](DEPLOYMENT.md#prepare-private-configuration).
Work in a private directory as the future service account. Keep the
working server, matching client, TLS identity and public roots together
in a protected backup. Retain the previous executable and service unit.

These commands inspect local files. They never start a proxy, change
network settings, deploy files or contact the endpoint.

## 1. Choose a starting point

* Have a working configuration? Go to [preflight](#2-check-the-pair).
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
on private destinations. This recipe adds no DNS or HTTP listener.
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

## 2. Check the pair

```sh
maverick server-check -c initial/server.yaml --client initial/client/client.yaml
```

Start in the original **server working directory**. Relative server paths
keep their service semantics. Client CA paths in this command resolve
relative to the **client file**. The CLI client itself uses the current
working directory, so launch it from the delivered client folder. The Mac
app takes `client.yaml` directly with the PEM files beside it.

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

Check the deployment copy again after any path changes. A static pass
cannot prove port availability, DNS routing, a live handshake or a working
destination. Obtain a fresh reply through an authorized client before
retiring an older installation. See [deployment and recovery](DEPLOYMENT.md).

## 3. Prepare a routine credential rotation

For routine replacement of an active credential, replace all example
UTC times below. Choose a whole-second window with a future end **inside
the certificate validity period**. Use the same start and end for the
checks. If a credential may be exposed, do not grant it an overlap.

```sh
maverick rotate-credential --server initial/server.yaml \
  --client initial/client/client.yaml --prepare update \
  --not-before 2030-04-01T00:00:00Z --not-after 2030-04-01T02:00:00Z
maverick server-check -c update/overlap.yaml \
  --client initial/client/client.yaml --at 2030-04-01T00:00:00Z
maverick server-check -c update/retired.yaml \
  --client update/client/client.yaml --at 2030-04-01T02:00:00Z
```

The matching active client identifies one enabled user. The tool refuses
conflicting schedules for that user, unsupported document versions, a
mismatched pair or a certificate that will fail verification at either
boundary. Other users and their limits remain in the new server copies.
Use `rotate-credential --server FILE --dry-run` for the existing local
schedule inspection. Keep its output private.

1. Keep all originals. Read `update/RECOVERY.txt` before making changes.
   Run both new servers from the original working directory, one at a time.
2. Only install `overlap.yaml` inside the window. **The new key is active
   immediately when that file is used.** The old key is accepted from
   the start instant up to, but excluding, the end.
3. Deliver only `update/client/`. Check that new connections receive real
   replies. The old secret is absent from this new handoff.
4. Retire the old key using `retired.yaml`. Restart the service to close
   sessions established earlier. Expiry alone affects new authentication.
5. To undo a routine change, stop, restore the working original pair and
   its original TLS material, then recheck. Never restore revoked or
   exposed material. A compromised key requires fresh access.

## 4. Diagnose a failed connection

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

Counters use the [local metrics definitions](../CONFIG.md#metrics). Some
include finished connections only. A crash can prevent report creation.
No usernames, credentials, addresses, paths, destinations or raw logs are
included. Aggregate usage and timing are still private. Nothing is uploaded.
