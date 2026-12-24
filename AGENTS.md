# Maverick Agent Guide

## Highest-priority rule

This rule takes precedence over all other guidance in this document.

> Before adding complexity for a speculative or vanishingly unlikely race or security edge case, explain the concrete failure mode, likelihood, and complexity cost to the user and get their buy-in. Do not silently expand scope for theoretical robustness.

## Project

Maverick is an experimental Rust privacy proxy. Product code and Rust
integration tests live under `crates/`.

- `STATUS.md`: current product state and authorization.
- `ROADMAP.md`: execution order.
- `docs/archive/` and `scripts/archive/`: historical reference, not active work.

## Working approach

- Solve the current problem with the smallest clear implementation.
- Reuse existing code and tools. Add abstractions, dependencies, retries,
  fallbacks, or extra validation only for a concrete requirement or observed
  problem.
- Keep changes focused on the requested outcome. Avoid unrelated refactors
  and new coordination frameworks.
- Make routine technical decisions within the user's existing authorization.
- Balance quality and delivery time. Parallelize independent tasks and use
  as many subagents as useful when that improves review or shortens delivery.
  Keep closely coupled work together. Match the main session's model and
  speed, and prefer the same reasoning effort unless a task warrants a change.
  Assign clear ownership, keep performance measurements isolated and have
  the lead review and verify the integrated result.
- Keep `scripts/user-smoke.sh` short and readable.
- Update `STATUS.md` when product state changes and `ROADMAP.md` when execution
  order changes. Do not routinely update archived documents.

## Verification

Test the behavior that changed.

- Use `./scripts/user-smoke.sh` for end-to-end product changes.
- Use `./scripts/local-harness.sh` for cross-component or security-sensitive
  changes.
- For documentation-only changes, review the diff; runtime tests are unnecessary.
- Do not repeat passing checks without relevant changes or failures.
- For changes spanning the product variants, run `./scripts/check.sh`.
  Use `./scripts/check.sh quick` for feedback while editing. Use the
  manual `load` check only when the changed behavior calls for it.
  Follow the current total time limit in STATUS.md.
- When dependencies or target features change, also run
  `./scripts/security-dependency-inventory.sh --offline` and
  `./scripts/test-cyclonedx-sbom.sh` with the pinned tools on the commit
  to be pushed. Review each platform's component and dependency changes.

- Review generated credentials, key derivation, deterministic test vectors,
  redaction and diagnostic output before committing. Follow the
  [code scanning review](SECURITY.md#code-scanning-review) on the exact
  pull request and main revisions. Fix real findings and require another
  scan. Record evidence for individual false positives.

## Delivery to main

- The owner authorizes delivery of completed Maverick code changes to
  this repository's main branch. Respect narrower instructions for a task,
  including inspection-only, local-only and draft-only requests.
- Group related work into a reviewable change. Check the current base,
  staged diff, generated files, attribution and complete outgoing history
  for unintended changes and private data before pushing.
- Reuse the task branch and pull request. Push after local verification,
  mark the pull request ready, and squash into main only after the required
  checks pass on the reviewed head. Recheck conflicts and changed scope
  when the base advances. Never bypass protection or force-push main.
- Verify the merged files and main checks, then report the pull request,
  commit and remaining limits. Tags, releases and deployments need
  separate authorization.

## Practical boundaries

- Do not change this Mac's network settings. Local tests use `127.0.0.1`
  and OS-assigned ephemeral ports.
- Use the latest Ubuntu LTS for Linux builds, CI and test-server preparation.
- Real-network trials require a named owner-controlled environment and
  explicit user authorization.
- Keep credentials and private infrastructure details out of git. Preserve
  authorized attribution.
- Preserve the Maverick name, experimental status and accurate release
  channel. Follow the [stable release rules](docs/V1_2_RC_STABLE_RELEASE_CONTRACT.md#stable-release-policy).
  Disclose untested field conditions. Lack of a separate device or real
  network alone does not require a prerelease.
