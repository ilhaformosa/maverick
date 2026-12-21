# Maverick Roadmap

Date: 2026-12-21

Use [status](STATUS.md) for current capabilities, [the development guide](docs/DEVELOPMENT.md)
for checks and the [historical plan](docs/archive/history/through-1.9.0/ROADMAP.md)
for earlier decisions.

## Next decisions

Review the [1.10.0 evidence](docs/ACCEPTANCE_1_10.md) before choosing
the next milestone. The following items are open questions.

1. Check whether people can complete a private handoff, identify the
   application that needs proxy settings and recover from a failed update.
   Local scripted success leaves independent usability open.
2. Separate missing UDP handoffs from slow replies using the existing
   counters and matched controls. Preserve outcome, timing and scheduling
   data for all cases. If the [64 MiB H3 uploads](docs/ACCEPTANCE_1_10.md#checking-h3-upload-results)
   remain slower, isolate startup time and CPU per transfer on the same
   machine. Change transport behavior only for a repeatable cause.
3. Revisit native credential storage only with separate approval for an
   isolated store, a stable application identity and recovery trials.
   Preserve the existing private files.
4. For the next product change, compare native setup and recovery times
   with the current records. Keep the coverage and improve the slowest
   measured step. Publish a core release for a useful milestone.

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
