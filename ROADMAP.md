# Maverick Roadmap

Date: 2026-12-24

Use [status](STATUS.md) for current capabilities, [the development guide](docs/DEVELOPMENT.md)
for checks and the [historical plan](docs/archive/history/through-1.9.0/ROADMAP.md)
for earlier decisions.

## After 1.12.0

Use the [1.12.0 record](docs/ACCEPTANCE_1_12.md) and local Menu 1.3.1
as the baseline. Preserve a compatible app and independent library
backup. An earlier app can ignore a newer port preference.

1. Keep verifying startup, recovery and the difference between observed
   traffic and a reply in the receiving application.
2. Keep native credential storage disabled pending stable signing and
   authorized tests of both access and refusal across versions.
3. Use the [retained H3 controls](docs/H3_RECOVERY.md) for congestion
   involving several clients. Check actual replies and the slowest
   client before adopting a scheduling change.
4. Measure end-to-end delivery and Swift source coverage together.
   Preserve all required analyses and historical versions.

No new routing mode, real credential migration, deployment, broad
performance rewrite or public desktop distribution is scheduled.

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
