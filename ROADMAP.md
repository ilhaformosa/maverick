# Maverick Roadmap

Date: 2026-12-26

Use [status](STATUS.md) for current capabilities, [the development guide](docs/DEVELOPMENT.md)
for checks and the [historical plan](docs/archive/history/through-1.9.0/ROADMAP.md)
for earlier decisions.

## After 1.14.0

Use the [acceptance record](docs/ACCEPTANCE_1_14.md) for the CLI and
the [separate local app guide](apps/macos/README.md) for Menu.
Keep native artifact identity, application delivery, relay completion
and independent recovery visible. Retain the full compatibility matrix.

1. Test the first datagram after idle and cancellation while an upstream
   reply is pending. Verify recovery after a stop or a failed switch.
   Help desktop users distinguish a local check, a listening proxy,
   a new request, a reply and a clean end.
2. Locate delays through the last byte and end of a busy H3 stream.
   Investigate four-client startup separately from receiver overflow.
   Compare client and server scheduling on Linux. Keep the slowest
   stream and client, total throughput, CPU and delivery in the comparison.
3. Preserve one-time use, private file recovery and rollback. Before
   changing desktop identity or credential storage, verify cross-build
   access, interrupted writes, older revisions, upgrade and downgrade.
   Do not migrate saved credentials as part of a routine upgrade.
4. Exercise user revocation, certificate renewal, temporary local
   listeners and independent SDK upgrades. Review the combined results
   before qualifying a release.

Throughout, measure the full delivery path, including failed attempts,
live installation and the last analysis to arrive. Preserve real-time
failure cases and all security and release gates.

A new platform, public app release, deployment, system routing or
large transport rewrite is outside this work.

## What would justify more work?

| Decision | Evidence needed |
|---|---|
| Change transport or resource limits | A repeatable gap at a measured handoff, with controlled scheduling and verified payloads. |
| Reopen broad performance work | A user-visible regression and a plausible reduction in end-to-end work. Retain the [cost study](docs/TRANSPORT_COSTS.md). |
| Change automatic selection | Consistent evidence from independent authorized environments. Preserve authentication and trust requirements. |
| Migrate desktop credentials | Stable app identity and verified access across upgrades and recovery. A rebuilt test app was denied. Migration requires separate approval. |
| Expand SDK compatibility promises | An independent client that needs the proposed surface and can test migration. |
| Add a platform or routing mode | A concrete use case, a recovery design, platform access and separate approval. |

Continue investigating [shared H3 outliers](docs/LOCAL_VALIDATION.md#shared-h3-delivery-and-recovery)
when the new observations identify a repeatable cause. Preserve controls
with the same executable in both positions. Keep the combined one-hour
limit for every validation, including preparation, retries and cleanup.

## Proposed Field Acceptance — Discussion Only

The [retained field plan](docs/archive/history/through-1.9.0/ROADMAP.md#proposed-field-acceptance--discussion-only)
lists candidate tasks. Field tests, independent participants, changes
to system networking and deployments remain deferred. Real-network
work requires a named, owner-controlled environment and explicit
authorization. Its absence alone does not change release eligibility.
