# Maverick Roadmap

Date: 2026-12-29

Use [status](STATUS.md) for current capabilities, [the development guide](docs/DEVELOPMENT.md)
for checks and the [historical plan](docs/archive/history/through-1.9.0/ROADMAP.md)
for earlier decisions.

## After 1.16.0

See the [CLI acceptance record](docs/ACCEPTANCE_1_16.md) and the
[local Mac guide](apps/macos/README.md). Maintain both native targets,
the installed upgrade and recovery matrix and the independent Rust client.

1. Keep everyday recovery first. Verify receipt before exit, a fresh
   connection after cancellation, authorization after account replacement
   and safe recovery from an unreadable profile. Keep the Mac selection,
   review, trial and stored preference consistent. Check keyboard focus,
   assistive navigation and interruption on an isolated desktop before
   claiming that experience.
2. Investigate the [incomplete 32-stream Mac checks](docs/H3_RECOVERY.md#mac-stress-checks-with-1160)
   before the next release decision. Record the last successful handoff
   and check whether the sender, receiver and measurement tasks still
   make progress. Compare automatic and fixed H3, with and without UDP.
   Preserve the first failure and verify shutdown independently.
   Retain consecutive uploads and mixed versions as separate controls.
3. On Linux, protect the slowest upload and download separately. A
   [larger read on paced downloads](https://github.com/ilhaformosa/maverick/pull/310)
   improved total throughput in some cases but delayed uploads and
   short requests on a shared account. Keep both directions within
   the same account budget. Check simultaneous H2 and H3 service and
   other users before changing the worker count.
4. Trace application writes and the next client read during rare
   [H2 upload stalls](https://github.com/ilhaformosa/maverick/pull/311).
   Direct local forwarding also had stalls over 100 ms. Keep normal
   idle recovery separate and compare equal delivered work and pacing.
   Keep the [cost study](docs/TRANSPORT_COSTS.md) and require an independent
   check with the shipping program for any performance change.

Use the [overall validation budget](STATUS.md), including preparation,
retries and cleanup. Compare the same executable in both positions
and retain controls that disagree. Keep timing work
isolated from other heavy local workloads.

New platforms, system routing, credential migration and distribution
changes each require a separate decision.

## What would justify more work?

| Decision | Evidence needed |
|---|---|
| Distribute Maverick Menu publicly | A supported signing and update chain, a public system API build that passes delivery and cost checks, an independent installation and rollback trial and separate distribution approval. |
| Offer native credential storage | An approved stable identity, cross-build and reinstall access, denial for the wrong reader and tested recovery of both credential slots. [Test the full sequence](docs/LOCAL_VALIDATION.md#choosing-an-application-identity) before offering new saves. An earlier rebuilt test app was denied access. Migration requires separate approval. |
| Extend SDK compatibility | An independent application that needs the proposed feature, tests for failure and shutdown and a verified path from an earlier supported client. |
| Automate server maintenance | A recurring operator error that offline validation cannot prevent. Demonstrate safe revocation and rollback before considering remote changes. |
| Run field trials | A named, authorized environment with a separate device, test accounts, an owner and an agreed stop and recovery path. |
| Start an iOS client | A demonstrated mobile use case, a stable desktop workflow and a plan for suspension, permissions, storage and updates. |
| Add a Windows or Linux desktop UI | Sustained demand on that platform and a way to test real installation, assistive access and upgrades. |
| Introduce system routing | A concrete requirement beyond application proxies and tested designs for permission, coexistence, crash recovery and removal. |
| Change automatic selection | Repeated benefits across authorized independent environments while preserving explicit policies, trust checks and submitted data. |
| Replace transport architecture | A reproducible bottleneck, a plausible way to reduce work and independent evidence of better interactive and bulk delivery without shifting cost or loss. |

Keep the [documented SDK](docs/INTEGRATION.md#connector-compatibility-boundary)
and explicit application listeners as the integration boundary. Retain packet
adapters as testable integration experiments while a consumer can verify packet
ownership, limits and shutdown. Treat configuration policies outside runtime
YAML as offline validation tools. A new policy needs an actual caller and a
compatibility plan before it can select a live path. Keep the alternate QUIC
candidate isolated while its independent protocol tests answer a specific
compatibility question. Prefer the upstream backend. Retire experiments when
no reproducible use case or independent check remains, after reviewing any
remaining consumers and security coverage.

## Proposed Field Acceptance — Discussion Only

The [retained field plan](docs/archive/history/through-1.9.0/ROADMAP.md#proposed-field-acceptance--discussion-only)
lists candidate tasks. Field tests, independent participants, changes
to system networking and deployments remain deferred. Real-network
work requires a named, owner-controlled environment and explicit
authorization. Its absence alone does not change release eligibility.
