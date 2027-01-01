# Automate Continuous Delivery on green master and de-serialize submit

## Request

> see what's up & why is our php# pipeline stalling
> I want a proposal to fix that in a new thread
> Approve
> (Architect, 01-01)

This design replaces PHP#'s manual release trigger, `board-check release` coupling, manual `PUBLISH` approval, slow unscoped `ADVISORIES` hard-block, and `sharp/bin/submit` exact-tree lock with automated Continuous Delivery on green `master` (`astral-sh/uv` and `cargo-dist` precedent).

## Related requests

- A finished thread reaches `master` by rebase, squash, and fast-forward.
- Consumer projects receive newest finished `PHP#` releases daily without manual orchestrator babysitting.

## Problem

`origin/production` stayed stuck on `v0.24.255` for 5 days (37 first-parent / 166 total commits behind `origin/master`), even while `origin/master` (`b4e5105dbb7`) was 100% green for 7 hours (`PHP#` run `53101944747` and `Advisories` run `53146144849`). Release `0.24.273` failed at `03:00Z` on `RUSTSEC-2026-0752` (`zbus 6.11.0`, optional Linux desktop keyring) after burning 18 minutes of builds and sat unnoticed for 11 hours. Meanwhile `board-check release` stalled releases three consecutive times in 48 hours over already-landed commits whose threads still stood at `stage=build`, and 7 of 15 `master` `PHP#` runs failed (47%) while `sharp/bin/submit` invalidated all 9 `pre-land` notes on any concurrent push.

## Why

Every green `master` commit ships to users automatically without waiting on an orchestrator, `board-check` bookkeeping deadlocks, or non-applicable transitive advisories, and concurrent builders stop thrashing `pre-land` on unrelated commits.

## Goal

Keep `php-sharp`'s release and submit pipeline continuously flowing with zero manual bottlenecks.

## Current state

- `.github/workflows/release.yml` triggers only on `workflow_dispatch` with a required `run` ID and temporary `release/<run-id>` branch, runs `ADVISORIES` in parallel with 18-minute `build` jobs using `ignore = []`, and pauses `PUBLISH` on manual `environment: production` approval.
- `sharp/bin/release` runs `board-check release <commit>`, which hard-fails if any commit in `origin/production..HEAD` belongs to an unclosed Board thread.
- `sharp/bin/submit` rejects pushes unless `git merge-tree origin/master HEAD == HEAD^{tree}`, invalidating all 9 `pre-land` notes whenever another builder lands.

## Root cause

Coupling release publication to manual orchestrator triggers, manual `PUBLISH` approval, `board-check release` thread-state checks across `origin/production..HEAD`, and zero-ignore transitive RustSec hard-blocks (`zbus`), compounded by exact-tree `submit` locking and `LINUX (1/2)` `Test PHP#` flakiness.

## Solution

1. **Automated Continuous Delivery in `.github/workflows/release.yml`:**
   - Add `workflow_run` (`workflows: ["PHP#"]`, `types: [completed]`, `branches: [master]`, `if: conclusion == 'success'`) and a daily `schedule` fallback alongside optional `workflow_dispatch` (defaulting to the newest green `master` `PHP#` run when `run` is omitted).
   - Keep `concurrency: { group: release, cancel-in-progress: false }` so bursts coalesce into at most one running and one queued release.
   - Delete the temporary `release/<run-id>` branch check and remove `board-check release` from the release path; derive release notes directly from git history.
   - Replace manual `environment: production` approval with an automated `VERIFY_DRAFT` job (macOS + Linux archive smoke + `BOOT`) gating `PUBLISH` directly.
2. **Fail-fast scoped RustSec policy:**
   - Order `ADVISORIES` before `build` (30s fail-fast instead of wasting 18 minutes).
   - Allow documented, expiring `deny.toml` ignores for non-applicable transitive crates (or drop `zbus-secret-service-keyring-store` in favor of file/env credentials), while daily `advisories.yml` continues tracking all advisories.
3. **De-serialize `sharp/bin/submit` and fix `LINUX (1/2)` flakiness:**
   - Update `sharp/bin/submit` to accept a clean, conflict-free disjoint `git merge-tree origin/master HEAD` without invalidating valid `pre-land` notes on unrelated commits.
   - Fix the recurring `LINUX (1/2)` `Test PHP#` flake so `master` stays >95% green.

## Ways

| Requirement / Capability | CURRENT | Automated CD + fail-fast advisories + disjoint submit (picked) | Keep manual release + add reminder cron |
|---|---|---|---|
| Ships every green `master` without human/orchestrator trigger | no | yes | no |
| Zero `board-check` release deadlocks on already-landed commits | no | yes | no |
| Zero 18m wasted builds on transitive RustSec advisories | no | yes | no |
| Stops concurrent `submit` `pre-land` rebase-thrash | no | yes | no |

- `CURRENT` left `production` 5 days behind `master` with three consecutive `board-check` stalls.
- Adding a reminder cron leaves all four structural bottlenecks intact.

## User's perspective

Consumer projects receive new `PHP#` releases automatically after green `master` runs, and builders land disjoint changes without re-running `pre-land` on every unrelated commit.

## UX

Developers push accepted work via `sharp/bin/submit`; green `master` automatically triggers `release.yml` -> fail-fast `ADVISORIES` -> `build` -> `VERIFY_DRAFT` -> `PUBLISH`. No `UX.md` changes.

## Architecture

```text
BEFORE:
master green -> waits for orchestrator -> board-check release -> release/<id> branch -> release.yml (18m build + ADVISORIES) -> manual PUBLISH

AFTER:
sharp/bin/submit (disjoint clean merge) -> master green -> workflow_run -> release.yml (30s scoped ADVISORIES -> build -> automated VERIFY_DRAFT -> automatic PUBLISH)
```

### Architect's five questions

1. **One Precedent:** Yes. Continuous Delivery on green `main` (`astral-sh/uv` and `cargo-dist`).
2. **Module Precedent holds:** Yes. Keeps `master` CI and automated artifact verification as the single release truth.
3. **First principles:** `master` already enforces review and `pre-land` on submit; releasing a verified `master` commit is a pure function of its green CI run and git history, requiring zero Board-state polling or human clicks.
4. **Architecture support:** Yes. GitHub Actions `workflow_run`, `concurrency`, `VERIFY_DRAFT`, and `git merge-tree` support this directly with zero bespoke scripts.
5. **Simple, consistent API:** One automatic trigger (`workflow_run` on green `master`) and one optional manual override (`workflow_dispatch` with optional `run`).

### Breadboard

none

## release, `.github/workflows`

### Capabilities

```diff
  - A user installs the newest finished PHP#.
+ - Every green master run builds, verifies, and publishes a new PHP# release automatically with no manual approval or board-check deadlock.
```

### Precedent

- Continuous Delivery on green `main` (`astral-sh/uv`, `cargo-dist`).

### API

```diff
- - `sharp/bin/release <run-id>` (manual workflow_dispatch + release/<id> branch + board-check release + manual PUBLISH)
+ - Automatic `release.yml` via `workflow_run` on green `master` (plus daily `schedule` and optional `workflow_dispatch`)
+ - `sharp/bin/submit` accepting clean disjoint `git merge-tree`
```

### Depends on

`.github/workflows/{sharp.yml,release.yml,advisories.yml}`, `sharp/mago/deny.toml`, `sharp/bin/submit`.

## Related work

- Decisions: none.
- Designs: none.
- Other projects: consumer projects consume published releases automatically without waiting on manual release threads.

## Overlaps

none.

## Verification

1. Pushing a commit to `master` whose `PHP#` workflow succeeds automatically triggers `release.yml` via `workflow_run`, runs `ADVISORIES` before `build`, runs `VERIFY_DRAFT` (macOS + Linux archive smoke + `BOOT`), and executes `PUBLISH` without manual approval or a `release/<run-id>` branch.
2. An intentional advisory failure stops `release.yml` in < 60s before `build` starts; a documented expiring `deny.toml` ignore for a non-applicable transitive crate allows release to proceed while `advisories.yml` still logs it.
3. Two concurrent `sharp/bin/submit` runs touching disjoint files both land cleanly without invalidating the second builder's `pre-land` notes.

## Done when

`origin/production` publishes cleanly from green `master` via automated `workflow_run` -> `VERIFY_DRAFT` -> `PUBLISH` with zero manual clicks, zero `board-check release` deadlocks, fail-fast scoped `ADVISORIES`, and disjoint `sharp/bin/submit` passing on CI.

## Revisions

- 1: Initial design after Architect approval of the Continuous Delivery proposal.
