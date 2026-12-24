# Maverick Roadmap

Date: 2026-12-24

Use [status](STATUS.md) for current capabilities, [the development guide](docs/DEVELOPMENT.md)
for checks and the [historical plan](docs/archive/history/through-1.9.0/ROADMAP.md)
for earlier decisions.

## After 1.12.0

Use the [1.12.0 record](docs/ACCEPTANCE_1_12.md) and local Menu 1.3.1
as the baseline. Preserve a compatible app and independent library
backup. An earlier app can ignore a newer port preference.

1. Check TCP completion independently of first reply. Report abnormal
   endings, cancellation and the listener affected by a failed request.
2. Recover readable profile indexes before offering a repair. Preserve
   history and port preferences. Keep temporary use available and
   keep native storage disabled pending an authorized identity trial.
3. Align handoff checks and verify replacement, retirement and rollback
   with the default automatic policy and an independent SDK application.
4. Trace shared UDP loss at the sending and receiving applications,
   measure connection delays and check recovery when a replacement
   connection also fails. Keep the [H3 controls](docs/H3_RECOVERY.md).
5. Measure end-to-end delivery and Swift source coverage throughout.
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
