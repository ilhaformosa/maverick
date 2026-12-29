# Maverick

Maverick is an experimental Rust privacy proxy for TCP and UDP. Start
a local proxy for selected applications, operate a server you control
or integrate the Rust SDK directly. System routing and DNS stay unchanged.

[Get started](docs/QUICKSTART.md) · [Mac app](apps/macos/README.md) · [Operator guide](docs/OPERATOR.md) · [Rust SDK](docs/INTEGRATION.md) · [Status](STATUS.md)

## Choose your task

| I want to… | Start here |
|---|---|
| Try Maverick without a server | [Verify the download](docs/DEPLOYMENT.md#check-downloaded-files-before-extraction), then run `./maverick doctor` inside the extracted `maverick-pilot` directory. |
| Use a profile someone gave me | [Choose the correct files](docs/CLIENT_SETUP.md#choose-one-delivery-method) and keep credentials private. |
| Use the native Mac client | [Install a trusted local build](apps/macos/README.md#install-and-upgrade-a-local-build). Review a profile, choose **Use Once** or **Save on This Mac**, then follow [the setup steps](apps/macos/README.md#first-use). |
| Understand a failed request | Check the proxy type, current port and [activity](apps/macos/README.md#read-a-session). Confirm a reply in the application. |
| Update or restore access | [Keep the previous setup](docs/CLIENT_SETUP.md#keep-the-previous-setup) or [recover a Mac revision](apps/macos/README.md#update-or-recover-a-profile). |
| Operate a server | [Prepare a handoff](docs/OPERATOR.md), [verify the service](docs/DEPLOYMENT.md) and [plan rotation](docs/OPERATOR.md#3-prepare-a-routine-credential-rotation). |
| Add a second device | [Give it independent access](docs/OPERATOR.md#give-a-second-device-independent-access) so either device can be retired separately. |
| Integrate the SDK | Run the [independent client](examples/connector-client/README.md) and review [supported calls](docs/INTEGRATION.md#connector-compatibility-boundary). |

## Which version do I have?

[Maverick 1.16.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.16.0)
is the current Stable CLI. Check `./maverick version` before following a
guide. See the [installation guide](docs/STABLE_START_HERE.txt),
[release notes](docs/releases/v1.16.0.md), [unsigned manifest](docs/releases/v1.16.0.manifest)
and [acceptance record](docs/ACCEPTANCE_1_16.md).

For 1.15.0 use its [release](https://github.com/ilhaformosa/maverick/releases/tag/v1.15.0),
[original guide](crates/maverick-tests/fixtures/release/START_HERE.1.15.0.txt),
[manifest](docs/releases/v1.15.0.manifest) and [acceptance record](docs/ACCEPTANCE_1_15.md).

For 1.14.0 use its [release](https://github.com/ilhaformosa/maverick/releases/tag/v1.14.0),
[original guide](crates/maverick-tests/fixtures/release/START_HERE.1.14.0.txt),
[manifest](docs/releases/v1.14.0.manifest) and [acceptance record](docs/ACCEPTANCE_1_14.md).

For 1.13.0 use its [release](https://github.com/ilhaformosa/maverick/releases/tag/v1.13.0),
[original guide](crates/maverick-tests/fixtures/release/START_HERE.1.13.0.txt),
[manifest](docs/releases/v1.13.0.manifest) and [acceptance record](docs/ACCEPTANCE_1_13.md).

For 1.12.0 use its [release](https://github.com/ilhaformosa/maverick/releases/tag/v1.12.0),
[original guide](crates/maverick-tests/fixtures/release/START_HERE.1.12.0.txt),
[manifest](docs/releases/v1.12.0.manifest) and [acceptance record](docs/ACCEPTANCE_1_12.md).

For 1.11.0 use its [release](https://github.com/ilhaformosa/maverick/releases/tag/v1.11.0),
[original guide](crates/maverick-tests/fixtures/release/START_HERE.1.11.0.txt),
[manifest](docs/releases/v1.11.0.manifest) and [acceptance record](docs/ACCEPTANCE_1_11.md).

For 1.10.0 use the [original guide](crates/maverick-tests/fixtures/release/START_HERE.1.10.0.txt)
and [manifest](docs/releases/v1.10.0.manifest).

Choose `aarch64-apple-darwin` for Apple Silicon macOS or
`x86_64-unknown-linux-gnu` for Linux x86_64. Download the archive,
checksum and software bill of materials for that platform. Verify them
before extracting into a new directory. Keep the old executable and
private files together for rollback. The six downloadable files cover
the CLI. [Maverick Menu](apps/macos/README.md) is a separate local
Mac build. It leaves system networking unchanged. **Use Once** avoids
saving another credential copy. Explicitly saved profiles contain
plaintext credentials in owner-only files. Keychain storage is disabled.

## Choosing a transport

New direct pairs prefer H3 with an eligible H2 fallback for new
connections. Existing files retain their behavior. H2 works on TCP
and can carry reliable UDP sessions. H3 uses QUIC, supports native
datagrams and can share one connection across multiple targets. Each
open still requires authentication, capacity and destination checks.
Use `native_required` if reliable UDP is unsuitable. Review the
[transport choices](CONFIG.md#transport) and
[protected H2 intermediary](docs/END_TO_END_PROTECTION.md) before changing
policy. No automatic change migrates an active flow.

## Who can see what?

Only applications configured to use a listener send traffic through it.
A listener is ready locally before there is evidence of a working remote
connection. A successful request in one application says nothing about
other apps or their DNS choices.

| Participant | What remains visible |
|---|---|
| Application | Destinations, account and application data. It can perform local DNS lookups. |
| Local network | Proxy or intermediary address, timing, volume, visible TLS metadata and any local DNS traffic. |
| Intermediary with pinned inner TLS | Outer connection, origin name, timing and volume. |
| Legacy intermediary without inner TLS | Authentication, requested targets and tunnel contents. Application encryption still applies. |
| Maverick server | Destinations and any application data sent without its own encryption. |
| Destination | Server egress address and whatever the application shares. |

Use HTTPS. Review [DNS behavior](CONFIG.md#dns),
[trusted issuers](CONFIG.md#which-issuers-are-trusted), the
[threat model](THREAT_MODEL.md) and [security reporting](SECURITY.md).
Maverick makes no guarantee of anonymity, browser equivalence, censorship
resistance or production readiness. Real networks, independent devices
and field rollback remain unverified.

## Build and Configure

Use Rust 1.100.0 with the [build prerequisites](docs/DEVELOPMENT.md#build-and-configure).
From a trusted checkout, try this local exercise with generated data.

```sh
cargo run --locked -p maverick-cli --features experimental-h3 -- doctor
```

See the [configuration reference](CONFIG.md), [development checks](docs/DEVELOPMENT.md#local-product-checks)
and [project workflow](AGENTS.md#delivery-to-main). For earlier releases
use the corresponding tagged source and [installation history](docs/archive/history/through-1.9.0/README.md#which-version-do-i-have).

## Engineering and evidence

[Architecture](docs/TRANSPORT_ARCHITECTURE.md) · [Measurements and limits](docs/LOCAL_VALIDATION.md) · [Transport costs](docs/TRANSPORT_COSTS.md) · [Release verification](docs/STABLE_RELEASE_TOOLING.md) · [Roadmap](ROADMAP.md) · [License](LICENSE)
