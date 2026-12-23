# Maverick Status

Date: 2026-12-23

This is the current product-state record. [ROADMAP.md](ROADMAP.md) gives the
next deliverables. Git, pull requests, Actions and release records retain
historical evidence; a result applies to its tested revision and workload.

**Temporary validation limit, effective 2026-12-12.** Routine endurance
work has one hour in total. Every verification task must finish within
one hour, including all its stages, repeated attempts and cleanup.
Count elapsed time and shorten or stop work as needed. Do not reset
the clock by splitting or restarting tasks. This remains in force until
the owner explicitly changes it. Runs over two hours can be reconsidered
only when an independent device and real-network conditions exist.
No 24–72 hour tests are scheduled.

## Maverick 1.10.0

[Maverick 1.10.0](https://github.com/ilhaformosa/maverick/releases/tag/v1.10.0) is Stable and Latest.
The [main run](https://github.com/ilhaformosa/maverick/actions/runs/50884063266) qualified
[`a68e509`](https://github.com/ilhaformosa/maverick/commit/a68e509288d6057a68e869c5dbb3573e6ce70048) with
630 interoperability, upgrade and recovery cases on each native
platform against 21 previous releases. The [publication run](https://github.com/ilhaformosa/maverick/actions/runs/50888311061)
used those artifacts. All six downloads matched the qualified files
and the verified GitHub statement. The one-commit approval was retired.

Check the [release notes](docs/releases/v1.10.0.md), [unsigned manifest](docs/releases/v1.10.0.manifest)
and [acceptance record](docs/ACCEPTANCE_1_10.md). The current recovery
matrix includes 1.10.0 as the 22nd release, with 660 cases per platform.
Keep the 1.9.0 executables, original configuration and matching trust
materials for recovery. Keep the Mac app and its private library together.

## Qualifying 1.11.0

The [candidate notes](docs/releases/v1.11.0.md) describe the intended
packages. Check [GitHub Releases](https://github.com/ilhaformosa/maverick/releases)
for the published channel and files.

The current source records UDP target replies and first successful local
sends independently. [Menu 1.2.0 development builds](apps/macos/README.md#first-use)
offer an optional local activity check, trial revisions, private certificate
pin review and address comparisons across revisions. The menu and
dashboard show overdue status even during a stalled read. A local send does
not identify the app or confirm a read. Review and one-time use avoid a
new on-disk credential copy. Explicitly saving creates a separate private
plaintext profile. A [rebuilt test app](docs/LOCAL_VALIDATION.md#one-time-sessions-and-credential-storage)
could not read the original build’s synthetic Keychain items. Native
storage stays disabled.

The [operator tools](docs/OPERATOR.md) report credential windows and
certificate lifetime at the selected instant. They can prepare replacement
files without retaining an exposed key. Preparation leaves running access
unchanged. The [consumer check](docs/INTEGRATION.md#verify-from-a-separate-application)
can build earlier application source with the current SDK. These changes
are outside the published 1.10.0 packages.

## Independent SDK checks

The [detached source check](docs/INTEGRATION.md#verify-from-a-separate-application)
tests the independent consumer and its lock outside the source tree.
The [workflow evidence](docs/LOCAL_VALIDATION.md#sdk-and-workflow-checks)
includes cancellation, explicit closure, failed writes and agreement on
local refusals. Public connector calls remain available.

## Shared connection checks

[Native pressure evidence](docs/LOCAL_VALIDATION.md#shared-h3-delivery-and-recovery)
now distinguishes delivery boundaries, planned and actual delay,
short-request progress, host observations and post-load replies. The
[post-release checks](docs/ACCEPTANCE_1_10.md#after-publication) show
two more localized gaps. The underlying cause remains open.
There is no change to UDP delivery semantics or automatic selection.

## Server and operator

[Offline operator commands](docs/OPERATOR.md) prepare a pinned direct
handoff, check the server and optional client, and write separate
overlap and retirement copies. The server can save aggregate counters
on shutdown. [Local checks](docs/LOCAL_VALIDATION.md#operator-checks-in-development)
used generated data. No server was deployed.

## Desktop client

[Maverick Menu 1.1.0](apps/macos/README.md) adds application setup,
per-route local practice, separate read and reply times, a shared daily
menu and explicit recovery. A new revision can change local ports without
modifying its predecessor. A past reply is distinct from selection.
[Recovery and credential trials](docs/LOCAL_VALIDATION.md#desktop-recovery-and-credential-experiment)
cover interrupted saves and practice with generated data. Installed
credentials remain in private plaintext files. This is a local build
without a public desktop release.

## Local and profile checks

The [1.10.0 CLI](CONFIG.md#check-local-paths-and-compare-revisions)
checks real local proxy entrances, reports local refusals and compares a
new profile with an earlier private copy. New ports apply to a separate
revision. A portable link can list required CA files before pairing.
The [trust tests](docs/LOCAL_VALIDATION.md#local-trust-and-listener-checks)
distinguish additive browser H2 trust from the file-only behavior of
rustls H2 and H3. Existing trust, authentication and automatic selection
remain unchanged.

## Previous release

[1.9.0](docs/releases/v1.9.0.md) remains available with its
[manifest](docs/releases/v1.9.0.manifest), [original guide](crates/maverick-tests/fixtures/release/START_HERE.1.9.0.txt)
and [qualification evidence](docs/LOCAL_VALIDATION.md#published-190-packages).
Preserve the original private files and never reuse revoked credentials.

## Supported surface

The stable product paths are the Rust CLI with explicit application
listeners, the server and the documented [Rust SDK calls](docs/INTEGRATION.md#connector-compatibility-boundary).
The Mac user interface is a local build with a private child process.
A [standalone consumer](examples/connector-client/README.md) checks the
public API from a separate workspace. Runtime YAML stays at version 1.
The portable link and stored SDK profile have their own formats.

## Explicit H3 TCP

The product uses the upstream H3 backend for fixed H3 or eligible
automatic connections. Direct H2 remains available. Protected intermediary
mode uses H2 with mandatory origin checks. Authentication, per-flow
admission, replay handling and egress limits remain active. Automatic
fallback is limited to eligible new opens. A trust or authentication
failure cannot select a weaker path. See [transport details](docs/TRANSPORT_ARCHITECTURE.md),
[the original research decisions](docs/archive/history/through-1.9.0/STATUS.md#explicit-h3-tcp-and-native-udp)
and [current limits](THREAT_MODEL.md). The alternate QUIC backend stays
outside the product graph.

## Local evidence and limits

- [Single-flow throughput and low-rate CPU costs](docs/TRANSPORT_COSTS.md)
  remain open. The [first small upload](docs/SHORT_TRANSFERS.md) can cost
  more than a reused connection. No broad performance rewrite is planned.
- Read local startup, actual application requests, target admission and
  first replies separately. Host pressure and UDP loss still require
  per-stage evidence. There is no general delivery guarantee.
- Private files and backups require local protection. Native credential
  migration, developer signing and public distribution of the desktop
  bundle remain outside the released surface.
- Real network performance, independent devices, ordinary-user acceptance,
  long-term use and external security review remain unverified.

## Authorization and deferred scope

Preserve the [main delivery workflow](AGENTS.md#delivery-to-main) and
[stable release policy](docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md#stable-release-policy).
No real-network trials, deployment, host network changes or production
credential access are part of routine qualification. Performance-based
automatic scoring, active probes, new providers and system routing stay
out of scope. Active-session migration and seamless cross-carrier
continuation are excluded. Experimental packet adapters, configuration
policies and research builds do not expand supported product behavior.

For detailed prior results, use the [historical status](docs/archive/history/through-1.9.0/STATUS.md)
and [local evidence](docs/LOCAL_VALIDATION.md). For outstanding work
see the [roadmap](ROADMAP.md).
