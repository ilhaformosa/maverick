# Maverick Roadmap

Date: 2026-12-25

Use [status](STATUS.md) for current capabilities, [the development guide](docs/DEVELOPMENT.md)
for checks and the [historical plan](docs/archive/history/through-1.9.0/ROADMAP.md)
for earlier decisions.

## After 1.13.0

Use the [1.13.0 evidence](docs/ACCEPTANCE_1_13.md) for the CLI and the
[Mac guide](apps/macos/README.md) for the separate local app. Distinguish
a build made from current source from the earlier Menu 1.3.1 with the
1.12.0 helper. Retain matching backups, including revision history.

1. Retain the interrupted-transfer, final-write and recovery tests.
   Check incoming reports against relay ends, per-listener results and
   user-confirmed delivery. Treat missing fields as unknown.
2. Prioritize verified first-use and update failures in Menu. Keep
   temporary use available. Require an authorized identity, upgrade
   and rollback trial before enabling native credential storage.
3. Use the [H3 controls](docs/H3_RECOVERY.md) to resolve slow setup,
   delayed replies or new queue losses when they recur. Preserve the
   [concurrent failure case](docs/ACCEPTANCE_1_13.md#what-happens-when-an-existing-connection-falls-silent)
   before reconsidering the automatic policy. Never replay application traffic.
4. Track first-attempt delivery times, worker time and time awaiting
   code analysis as the published matrix grows. Preserve the required
   checks, all historical versions and a single validation deadline.

No deployment, new routing mode, large performance rewrite or public
desktop release is scheduled.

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
