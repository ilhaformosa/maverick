# Maverick Roadmap

Date: 2026-12-23

Use [status](STATUS.md) for current capabilities, [the development guide](docs/DEVELOPMENT.md)
for checks and the [historical plan](docs/archive/history/through-1.9.0/ROADMAP.md)
for earlier decisions.

## Next delivery

Use the [1.10.0 evidence](docs/ACCEPTANCE_1_10.md) as the baseline.

1. Measure [CI delivery checks](docs/DEVELOPMENT.md#reviewing-elapsed-time-and-failures)
   and native recovery after separating offline fixtures.
2. Distinguish target replies from local delivery. Help a Mac user confirm
   new traffic, compare trust changes and recover one profile at a time.
3. Support temporary use without keeping additional credentials. Evaluate
   isolated storage, denial, identity changes and recovery before migration.
4. Compare shared and independent H3 traffic with balanced controls.
   Investigate the 64 MiB upload observation before changing the runtime.
5. Verify rotation and recovery with the independent SDK consumer and
   installed programs. Qualify the next release on both native platforms.

There is no scheduled runtime migration, deployment, broader performance
study or public desktop distribution.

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
