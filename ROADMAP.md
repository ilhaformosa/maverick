# Maverick Roadmap

Date: 2026-12-23

Use [status](STATUS.md) for current capabilities, [the development guide](docs/DEVELOPMENT.md)
for checks and the [historical plan](docs/archive/history/through-1.9.0/ROADMAP.md)
for earlier decisions.

## Next delivery

Qualify the new CLI against all published versions on both native
platforms. Keep the [1.10.0 record](docs/ACCEPTANCE_1_10.md) as the
comparison baseline and the original Mac profile library for recovery.

1. Check certificate and credential replacement together, including
   previous client and server executables and a separate SDK consumer.
2. Verify mixed load, authenticated recovery, the installed programs,
   artifact identity, software inventories and release eligibility.
3. Check the local Mac package with a synthetic library, a copy for
   upgrade and another independent copy for rollback. Preserve the
   original application. Record the limits of the storage trials.
4. Verify all published downloads and pin them for future comparisons.

There is no scheduled runtime migration, deployment, broader performance
study or public desktop distribution.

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
