# Maverick Roadmap

Date: 2026-12-23

Use [status](STATUS.md) for current capabilities, [the development guide](docs/DEVELOPMENT.md)
for checks and the [historical plan](docs/archive/history/through-1.9.0/ROADMAP.md)
for earlier decisions.

## After 1.11.0

Use the [1.11.0 acceptance record](docs/ACCEPTANCE_1_11.md) and Menu
1.2.0 as the comparison point. Retain the [1.10.0 evidence](docs/ACCEPTANCE_1_10.md)
and an independent copy of the earlier Mac library for recovery.

1. When maintaining the client, check the first import, one-time use,
   a saved update and a stopped restore. Compare the application’s
   actual reply with the socket evidence. Keep Keychain storage off
   until the identity and recovery requirements below are met.
2. For a new H3 incident, locate the last matching send and receive
   counts. Preserve actual send times, per-client bursts and new
   requests on the original connections after pressure ends.
3. Keep every published version in both native installation checks.
   Review first attempts, queueing and complete delivery time as normal
   changes land. Use the [release procedure](docs/STABLE_RELEASE_TOOLING.md#preparing-a-stable-update)
   before promoting a new baseline.

There is no scheduled credential migration, deployment, broader
performance study or public desktop distribution.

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
