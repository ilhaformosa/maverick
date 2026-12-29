# Security Policy

Maverick is experimental software provided without warranty. A
point-in-time audit does not make it production-ready, anonymous,
censorship-resistant, or browser-identical. Current audit status is recorded
only in `STATUS.md`; future formal audits are optional rather than release or
usage gates. Open-source users are responsible for evaluating whether Maverick
and its threat model fit their use.

## Reporting a Vulnerability

Use GitHub private vulnerability reporting when available. If it is
unavailable, open a public issue containing only a non-sensitive coordination
request. Never place exploit details, credentials, real endpoints, private
hostnames, account data, infrastructure identifiers, payloads, or private logs
in a public issue.

The maintainer should acknowledge a report within seven calendar days when
possible and coordinate disclosure only after triage and a reasonable update
path.

## Credentials and Configs

Since 1.14.0, use `--output` in an empty private directory
and choose a new filename for the generated user record.

```sh
maverick gen-user --output new-user.yaml
```

The file contains the plaintext credential. On supported Unix builds it
starts with owner-only permissions. Protect it from other processes
running as that user and from unintended copies in backups. A file write
failure never falls back to terminal output.

**Omitting the destination still prints the plaintext credential.**
Version 1.16.0 deprecates that default. Migrate scripts to `--output`.
If an integration must consume the YAML from a private pipe, check
`maverick gen-user --help` for `--stdout` before using it. Versions through
1.15.0 lack that flag. The explicit stream and file flags are mutually
exclusive. Both the legacy and explicit streams carry the same fields.
Never send either through a terminal recorder, build log or command trace.
Read one complete record through the end of the stream. Check the
generator's exit status and confirm that the recipient accepted the
record. A successful write alone cannot prove receipt. Discard partial
output on failure. Keep the record out of diagnostics.

Keep client/server configs owner-readable only. Do not paste generated secrets,
private keys, bearer tokens, HMAC material, or real endpoint details into logs,
screenshots, issues, commits, or chat.

`SecretString` redacts ordinary formatting and serialization, but it cannot
protect against a compromised process, crash dump, swap, or copied plaintext.

[Maverick Menu](apps/macos/README.md#private-files-and-diagnostics)
keeps checked credentials in memory for **Use Once**. Explicitly saved
profiles contain plaintext credentials in owner-only files. Changing a
revision's local ports with **Ports Only** leaves that file untouched.
Keychain storage is disabled. Protect the original handoff and any backups.

If a device is lost, stop affected services and close existing sessions.
[Compare the removal](docs/OPERATOR.md#remove-a-user-when-the-client-file-is-lost)
with the original server file and check every remaining user. An offline
check cannot revoke live access or identify unknown copies.

## TLS

The supported default client build uses the BoringSSL-backed browser-like H2
path. It includes exporter channel binding, GREASE, extension permutation, and
pinned browser-reference settings, but measured differences remain. It is not
an exact browser-equivalence claim.

Without `advanced.end_to_end`, the legacy CDN-fronted H2 carrier keeps the
browser-like client TLS profile but
terminates TLS at the provider edge. Maverick therefore disables exporter
channel binding for fronted H2 and WebSocket; client-edge and edge-origin TLS
exporters cannot match. The provider can observe authentication and tunnel
payload. Set `trusted_tls_terminating_provider: true` only after accepting that
tradeoff. Loopback tests do not prove real-provider behavior.

The origin-pinned end-to-end H2 option instead puts Maverick sessions inside
TLS 1.3 to the origin and binds authentication to its inner exporter. Its
mandatory origin pin must be obtained independently of the intermediary;
normal CA and hostname checks still apply. Keep the origin private key out of
the intermediary's control. There is no 0-RTT or unprotected fallback. This
protects content, not timing, volume, origin SNI or availability. See
[the protection contract](docs/END_TO_END_PROTECTION.md).

`--no-default-features` builds retain the explicit rustls fallback for
development and compatibility checks. A client config may also explicitly set
`advanced.stealth.tls_fingerprint: rustls_default`; that path is distinguishable
and is rejected in `private` mode.

Use valid server certificates. Optional `cert_pin` verifies the leaf
certificate SHA-256 after normal CA and hostname validation; it is not a
replacement for them.

## Network and Logging Limits

Client listeners bind to loopback by default. Keep server egress blocks for
loopback, private, link-local, multicast, shared, and unspecified ranges unless
a separate deployment has its own isolation and review.

Ordinary logs must not include credentials, HMAC tags, payload bytes, TLS
keying material, or full target domains in private mode.

## Local Safety

Local tests and demos use `127.0.0.1` and OS-assigned ephemeral ports. They must
not change system proxy, DNS, routes, firewall, VPN, interfaces, or network
services. A real-network pilot requires separately named owner-controlled
systems and explicit authorization.

## Code scanning review

Before committing, check the source of any new credential bytes, their
lifetime and all output destinations. Use the existing random generator,
key derivation and redaction helpers. A zeroed derivation buffer must be
filled successfully before use. Keep deterministic vectors in clearly
identified tests. Restrict public certificate fingerprint output to the
explicitly requested command. Normal logs and reports must stay redacted.

After CodeQL finishes, run these read-only checks with alert-read access
from a trusted checkout. Use the full pull request head and the actual
squash commit respectively.

```sh
./scripts/check-code-scanning.sh "$head_sha" "$pr_number"
./scripts/check-code-scanning.sh "$main_sha"
```

Check the current remote reference and the newest Rust, Swift and Actions
analysis for that exact commit. An older commit's results can arrive later.
A new failure for the requested commit still blocks qualification.
The product gate uses `--wait` for up to forty-eight 10-second intervals when
an analysis has not arrived. It checks the live reference again on every
poll. A reported failure, moved reference or unavailable API stops the
check immediately. Manual and publication checks do not wait. Review
the [open alert inventory](https://docs.github.com/en/rest/code-scanning/code-scanning#list-code-scanning-alerts-for-a-repository)
for its ref. Review every open ID. CI performs this check for same-repository
code changes and for stable publication. For forks, use the trusted script
separately without exposing a token to pull request code. Missing analyses,
unavailable evidence or open high and critical alerts block qualification.
A passing workflow alone cannot clear a risk. Fix confirmed issues, rescan
and check the exact revision again. Dismiss a false positive or a test-only
finding individually after tracing the data and recording why. Reopen it
if that evidence changes. Never auto-dismiss alerts, exclude whole test
directories or turn off a rule to reduce counts.

The [Swift coverage review](docs/DEVELOPMENT.md#reviewing-swift-coverage)
checks the exact published analysis source archive. Swift package tests
and type-checking the separate utilities supplement the review. They
cannot substitute for CodeQL.

## Dependency Gate

The supply-chain workflow checks the workspace, both H3 fixtures, the independent
Rust consumer and fuzz harness for advisories daily at 03:17 UTC and on relevant pull
requests. To assess a new advisory against the public CLI, check the
platform-specific `.cdx.json` files attached to the latest release.

Before publishing a binary or accepting a security-sensitive change, run:

```sh
./scripts/local-harness.sh
./scripts/security-dependency-inventory.sh
```

Review the actual Rust diff and dependency output. A passing tool is supporting
evidence, not a security sign-off.

For local development without network access use
`./scripts/security-dependency-inventory.sh --offline`. It checks the same
five lockfiles and four dependency policies with cached advisory data.
An offline result covers the available local database. Refresh before
release. The release audit always fetches a fresh database and refuses
the offline switch.

## Download verification

The [offline verifier](docs/DEPLOYMENT.md#check-downloaded-files-before-extraction)
uses a versioned manifest added after checking the public downloads.
For 1.16.0 see the unsigned [manifest](docs/releases/v1.16.0.manifest)
and [acceptance record](docs/ACCEPTANCE_1_16.md). The previous
[1.15.0 manifest](docs/releases/v1.15.0.manifest) and
[acceptance record](docs/ACCEPTANCE_1_15.md) remain available.

Earlier unsigned [1.14.0](docs/releases/v1.14.0.manifest),
[1.13.0](docs/releases/v1.13.0.manifest),
[1.12.0](docs/releases/v1.12.0.manifest),
[1.11.0](docs/releases/v1.11.0.manifest),
[1.10.0](docs/releases/v1.10.0.manifest),
[1.9.0](docs/releases/v1.9.0.manifest),
[1.8.0](docs/releases/v1.8.0.manifest),
[1.7.0](docs/releases/v1.7.0.manifest),
[1.6.2](docs/releases/v1.6.2.manifest),
[1.6.1](docs/releases/v1.6.1.manifest),
[1.6.0](docs/releases/v1.6.0.manifest),
[1.5.0](docs/releases/v1.5.0.manifest),
[1.4.0](docs/releases/v1.4.0.manifest),
[1.3.3](docs/releases/v1.3.3.manifest) and [1.3.2](docs/releases/v1.3.2.manifest)
records use the same format as the signature trial.
Each set was generated from retained release downloads
after comparing all six files byte-for-byte with the retained qualified
builds. Both platform archives passed static inspection. The inventories
matched the locked runtime dependencies at their respective Git tags.

These records give a second comparison point when this checkout is already
trusted. They do not provide a signature, an independent builder attestation
or proof that the release workflow itself was trustworthy. Never execute
verification code from an untrusted package to establish its own origin.
No production signing key is managed here.

For releases with [GitHub immutable release attestations](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases),
`verify-download.sh --github` checks GitHub's release statement in addition
to the offline checks. The signed release binds a tag object and the asset
digests. Its tag points to a source commit. It does not independently attest
the compiler, the build instructions or a reproducible build. Check the
matching native job artifacts and the published files separately. A distinct
build attestation would need a reviewed publisher identity, workflow and
permissions. Current checks do not request that authority.

The [1.4.0-beta.1 preview check](docs/DEPLOYMENT.md#check-the-140-beta1-preview)
uses the annotated source tag, archive checks and software inventory.
This beta has no separately recorded stable manifest. A checksum shipped
with an archive alone cannot prove its origin.

## Archived Material

Former audit packages, release gates, incident playbooks, evidence ledgers, and
their checkers are retained under `docs/archive/` and `scripts/archive/`.
They are historical references only and must not be presented as current audit
or production approval.

## Offline release-signature trial

The trial signs a canonical manifest with pure ML-DSA-65. The manifest binds
the exact version and tagged commit to SHA-256 digests of both native archives,
both checksum sidecars and both CycloneDX inventories. Use a local copy of
the six published files and OpenSSL 3.5 with ML-DSA enabled. Set `OPENSSL`
to that executable if the system default is older. To reproduce the trial:

```sh
scripts/test-pq-release-manifest.sh 1.2.8 c0c065964623346588c382e43c33c41499567e4e ./published
```

The test generates temporary keys in a private directory and removes them
on exit. To verify a detached trial signature, supply a public key trusted
independently of the asset directory:

```sh
scripts/pq-release-manifest.sh verify "$version" "$commit" ./published trusted-public.pem manifest signature
```

The signing input is the exact stdout of `scripts/pq-release-manifest.sh
create "$version" "$commit" ./published`. OpenSSL signs it with `pkeyutl
-sign -rawin`. The verifier rebuilds the manifest from local bytes, checks
the key algorithm and verifies the signature.

Production signing awaits an owner-held key, protected recovery copy and
separately authenticated distribution of the public-key fingerprint. For a
planned rotation, authenticate the replacement with the old key and confirm
through the independent channel. If the old key is compromised, use the
independent channel to revoke it and distribute the replacement. The 1.2.8
release retains its original verification instructions. [NIST signature
standard](https://csrc.nist.gov/pubs/fips/204/final) and [OpenSSL ML-DSA
support](https://docs.openssl.org/3.5/man7/EVP_PKEY-ML-DSA/).
