# Maverick Roadmap

Date: 2026-12-27

Use [status](STATUS.md) for current capabilities, [the development guide](docs/DEVELOPMENT.md)
for checks and the [historical plan](docs/archive/history/through-1.9.0/ROADMAP.md)
for earlier decisions.

## After 1.15.0

Use the [acceptance record](docs/ACCEPTANCE_1_15.md) for the CLI and
the [separate local app guide](apps/macos/README.md) for Menu. Keep
the full native compatibility matrix and review each failed attempt.

1. Keep everyday recovery first. Check new replies after idle,
   cancellation, stop, restart and profile switching. Preserve a
   working library when the index or credentials cannot be read.
   Exercise visible focus, keyboard recovery, assistive navigation
   and interruption on a suitable isolated desktop before claiming
   that experience.
2. Trace a repeatable [late short request](docs/H3_RECOVERY.md#which-part-of-the-request-was-late)
   before changing service order. For four clients, locate per-input
   backlog before the transport accepts a packet. Require a change
   in numbered application delivery and verify both directions
   before adopting an input preference. Preserve the weakest
   individual transfer as well as aggregate throughput.
3. Reconsider worker placement on Linux when comparable measurements
   can explain migration or wakeup costs. Control for the receiving
   application's socket. Preserve the user's chosen limits, short
   waits and simultaneous client capacity. Reopen broader performance
   work only on a reproducible regression or a measured reduction in
   end-to-end cost. Retain the [cost study](docs/TRANSPORT_COSTS.md).
4. Keep checking revocation, certificate changes and the independent
   client against each supported release. Prepare replacement access
   on a safe copy. Rehearse rollback with compatible files that do
   not restore revoked access. Review security and release evidence
   before expanding any compatibility commitment.

Keep the combined one-hour limit for every validation, including
preparation, retries and cleanup. Compare the same executable in
both positions and retain controls that disagree. Keep timing work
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
