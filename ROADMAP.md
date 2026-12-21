# Maverick Roadmap

Date: 2026-12-21

Use [status](STATUS.md) for current capabilities, [the development guide](docs/DEVELOPMENT.md)
for checks and the [historical plan](docs/archive/history/through-1.9.0/ROADMAP.md)
for earlier decisions.

## Next deliverables

1. Qualify the next combined milestone on both native platforms. Exercise
   local setup, application traffic, a failed update, recovery, credential
   replacement and the independent consumer against verified programs.
2. Check the exact merged revision and its dependencies. Publish the six
   qualified CLI assets only after the [stable policy](docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md#stable-release-policy)
   is satisfied. Check the downloaded bytes and retain the recovery matrix.
3. Deliver the local Mac build separately. Verify an upgrade, rollback,
   fresh replies and shutdown using a disposable library, then publish
   the evidence limits alongside the local handoff instructions.

## What would justify more work?

| Decision | Evidence needed |
|---|---|
| Change transport or resource limits | A repeatable gap at a measured handoff, with controlled scheduling and verified payloads. |
| Reopen broad performance work | A user-visible regression and a plausible reduction in end-to-end work. Retain the [cost study](docs/TRANSPORT_COSTS.md). |
| Change automatic selection | Consistent evidence from independent authorized environments. Preserve authentication and trust requirements. |
| Migrate desktop credentials | A separately authorized test store and evidence that access, recovery and identity survive upgrades. |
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
