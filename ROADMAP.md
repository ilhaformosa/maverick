# Maverick Roadmap

Date: 2026-12-24

Use [status](STATUS.md) for current capabilities, [the development guide](docs/DEVELOPMENT.md)
for checks and the [historical plan](docs/archive/history/through-1.9.0/ROADMAP.md)
for earlier decisions.

## After 1.11.0

Use the [1.11.0 acceptance record](docs/ACCEPTANCE_1_11.md) and local
Menu 1.2.0 as the comparison point. Preserve the old app and an
independent library copy for rollback.

1. Track complete delivery time, first failures and Swift coverage. Keep
   the same admission, security and historical release requirements.
2. Make desktop builds identifiable. Verify the selected local listener
   and the observation interval. Keep new traffic separate from history.
3. Reduce unnecessary credential reads and copies. Exercise replacement,
   denial and rollback with synthetic storage before any native trial.
4. Compare cold and active H3 targets, original and new sessions and
   separate traffic drivers. Require matched evidence before changing
   transport behavior. Keep the synchronized bursts.
5. Check operator handoffs, rotation and SDK recovery. Qualify both
   the CLI and the local app against the same reviewed source.

No migration of real credentials, deployment, broad performance rewrite
or public desktop release is scheduled.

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
