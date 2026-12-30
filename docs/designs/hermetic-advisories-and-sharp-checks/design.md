# Keep land checks hermetic, scan advisories on schedule and release, and rename MAGO CI jobs to SHARP

## Request

> take this into account & design a solution for this based on what we talked about, cleaning up surrounding mago debt accordingly
> then give it to php# for execution (it is approved)
> <cite>the language owner, 12-30</cite>

## Related requests

> Every land run fails MAGO_CHECKS on new RustSec advisories

## Problem

`sharp/bin/check` runs `cargo deny check advisories` against the live external RustSec database inside `MAGO_CHECKS` on every land run. Whenever an upstream maintainer publishes a new advisory, every unrelated feature and bugfix land freezes immediately. In addition, `MAGO_CHECKS`, `MAGO`, and `BUILD_MAGO_ENGINE` still carry Mago naming debt, and `MAGO_CHECKS` bundles 14 `land` and `pre-land` script tests beside static compiler checks.

## Why

Per-PR land gates must be hermetic so an external feed never halts unrelated engineering work, while new advisories must still be caught daily and must block shipping a vulnerable release. CI job names and boundaries should match the `sharp` product.

## Goal

Unrelated lands never fail on newly published external advisories, no PR can introduce a new vulnerability, daily scans report newly discovered vulnerabilities on `master`, no release publishes with an open vulnerability, and CI jobs use `SHARP_*` names with tooling tests in `WORKFLOWS`.

## Current state

- `sharp/bin/check` defines `advisories()` (lines 2383 to 2393) as an internal step called only from `gate_mago_checks()` (line 3035). Running `sharp/bin/check advisories` directly prints the usage screen.
- `.github/workflows/sharp.yml` names its compiler jobs `MAGO_CHECKS`, `MAGO`, and `BUILD_MAGO_ENGINE`. `MAGO_CHECKS` runs `sharp/bin/check mago-checks`, which executes `advisories`, Rust hygiene checks, 14 `land`/`pre-land` script tests, release `sharp` self-checks, and the grammar check.
- `.github/workflows/release.yml` runs no dedicated advisory gate before publishing, and no daily scheduled advisory workflow exists.

## Root cause

Two different concerns were combined into one job: hermetic presubmit verification (does this commit break the codebase?) and continuous external vulnerability monitoring (did an external database publish a new CVE today?). Separately, CI job names and `gate_mago_checks` kept legacy Mago names and accumulated unrelated `land`/`pre-land` script tests.

## Solution

Expose one shared scanner (`sharp/bin/check advisories`) and separate the three advisory decisions by what each one proves, while cleaning up the surrounding `MAGO_*` CI debt:

1. **One scanner (`sharp/bin/check advisories`)**: expose `advisories` as a first-class subcommand of `sharp/bin/check`, supporting both a full scan (`sharp/bin/check advisories`) and a base-vs-candidate diff (`sharp/bin/check advisories --base <sha>`) against the same fetched RustSec database so pre-existing findings are never blamed on an unrelated dependency update.
2. **Land gate (`SHARP_CHECKS`)**: remove unconditional `step advisories` from `gate_sharp_checks()`. Run `sharp/bin/check advisories --base <merge-base>` in `SHARP_CHECKS` only when the land modifies any `Cargo.toml`, `Cargo.lock`, or `deny.toml`, failing only on findings newly introduced by the candidate (and keeping `deny.toml` policy edits visible).
3. **Daily scan (`.github/workflows/advisories.yml`)**: run `sharp/bin/check advisories` daily on `schedule` and `workflow_dispatch` across all three lockfiles (`sharp/mago`, `ext/sharp`, `sapi/http`), opening or updating an issue per unresolved finding and reporting scanner failures separately.
4. **Release gate (`.github/workflows/release.yml`)**: require a full `sharp/bin/check advisories` scan to pass before publishing a release so no release ships with an open vulnerability.
5. **Mago CI debt cleanup**: rename `MAGO_CHECKS` to `SHARP_CHECKS`, `MAGO` to `SHARP_TESTS`, `BUILD_MAGO_ENGINE` to `BUILD_ENGINE`, and `sharp/bin/check mago-checks` (`gate_mago_checks`) to `sharp/bin/check sharp-checks` (`gate_sharp_checks`). Move the 14 `land` and `pre-land` script tests out of `gate_sharp_checks` into `WORKFLOWS`.

## Ways

| Wanted | CURRENT | A: 3-way split (diff on land, daily cron, full on release) + SHARP rename (chosen) | B: File-filtered full scan on land + daily cron | C: Pin offline RustSec DB in git |
| --- | --- | --- | --- | --- |
| Unrelated lands never freeze on external CVEs | no | yes | yes | yes |
| Dependency PRs cannot be frozen by an unrelated crate's CVE | no | yes | no | yes |
| No PR can introduce a new vulnerability | yes | yes | yes | no |
| New CVEs on master surface within 24h | yes | yes | yes | no |
| No release ships with an open vulnerability | yes | yes | no | no |

B fails when an unrelated dependency PR hits another crate's CVE and fails to block releases when no manifest changed. C misses new CVEs until manually bumped. A satisfies every requirement.

## User's perspective

Builders land unrelated changes without external RustSec freezes, dependency PRs fail only on vulnerabilities they introduce, new CVEs on `master` surface daily, releases stay clean, and CI jobs are named `SHARP_CHECKS`, `SHARP_TESTS`, and `BUILD_ENGINE`.

## UX

```text
$ sharp/bin/check advisories
$ sharp/bin/check advisories --base <sha>
$ sharp/bin/check sharp-checks
```

## Architecture

```mermaid
flowchart TB
  scanner["sharp/bin/check advisories (one cargo-deny scanner)"]
  land["SHARP_CHECKS (on Cargo/deny change)"] -->|"--base <merge-base>: fail on new findings only"| scanner
  daily["advisories.yml (daily schedule)"] -->|"full scan: report unresolved findings"| scanner
  release["release.yml (before publish)"] -->|"full scan: block release on any finding"| scanner
  workflows["WORKFLOWS"] -->|"runs 14 land/pre-land script tests"| scripts["sharp/bin/land & pre-land tests"]
```

- **A1 (`sharp/bin/check`)**:
  - Expose `advisories` as a CLI subcommand (`sharp/bin/check advisories [--base <sha>]`).
  - Full mode runs `cargo deny check --warn unmaintained advisories` across `sharp/mago`, `ext/sharp`, and `sapi/http` (using each folder's `deny.toml`).
  - `--base <sha>` mode fetches the RustSec DB once (`--fetch` once, then `--disable-fetch` for both base and candidate) and compares structured JSON findings (`cargo deny --format json check advisories`) between `<sha>` and `HEAD`, exiting non-zero only if `HEAD` contains an advisory ID + crate not present in `<sha>`.
  - Rename `gate_mago_checks` / `mago-checks` to `gate_sharp_checks` / `sharp-checks`, remove unconditional `step advisories`, and move the 14 `land` / `pre-land` tests (`pre_land_*`, `land_*`, `thread_merges_*`, `speed_rises_*`) into the `workflows` gate.
- **A2 (`.github/workflows/sharp.yml` and `sharp/bin/*`)**:
  - Rename jobs `MAGO_CHECKS` to `SHARP_CHECKS`, `MAGO` to `SHARP_TESTS`, and `BUILD_MAGO_ENGINE` to `BUILD_ENGINE`, updating all `needs:` references and any references in `sharp/bin/check`, `sharp/bin/land`, `sharp/bin/pre-land`, and branch/required-check lists.
  - Add a `CHANGES` output (`cargo_deps`: true when any `**/Cargo.toml`, `**/Cargo.lock`, or `**/deny.toml` changed) and run `sharp/bin/check advisories --base <merge-base>` in `SHARP_CHECKS` only when `cargo_deps == 'true'`.
  - Run the 14 moved `land` / `pre-land` tests inside `WORKFLOWS`.
- **A3 (`.github/workflows/advisories.yml`)**:
  - New daily scheduled workflow (`schedule` cron + `workflow_dispatch`) running `sharp/bin/check advisories` on `master`.
  - On advisory findings, open or update one tracking issue per unresolved finding; on scanner/network failure, fail the job distinctly without blaming dependencies.
- **A4 (`.github/workflows/release.yml`)**:
  - Add a pre-publish `ADVISORIES` check running `sharp/bin/check advisories` (full scan, must exit 0) as a prerequisite before publishing release artifacts.

### Breadboard

none

## CI and tooling (`sharp/bin`, `.github/workflows`)

### Capabilities

Unchanged for PHP# users. For builders of PHP#:
- Unrelated lands stay hermetic and pass even when an external RustSec advisory is published.
- Lands that edit Cargo manifests or lockfiles fail only on newly introduced advisories.
- Daily scans detect newly published advisories on `master`.
- Releases cannot publish with an open advisory.

### Precedent

Google hermetic presubmit checks combined with GitHub Dependabot / RustSec scheduled advisory monitoring.

### API

- `sharp/bin/check advisories [--base <sha>]` (new)
- `sharp/bin/check sharp-checks` (renamed from `mago-checks`)
- `.github/workflows/advisories.yml` (new)
- CI jobs renamed: `SHARP_CHECKS`, `SHARP_TESTS`, `BUILD_ENGINE`

### Depends on

`cargo-deny 0.20.2`, `sharp/mago/deny.toml`, `ext/sharp/deny.toml`, `sapi/http/deny.toml`.

## Related work

Decisions: none.
Designs: none.
Other projects: none.

## Overlaps

Stale `mago` names inside Rust source code stay in their own work. This design covers CI job names (`MAGO_CHECKS`, `MAGO`, `BUILD_MAGO_ENGINE`), `sharp/bin/check sharp-checks`, and moving the `land`/`pre-land` tests into `WORKFLOWS`.

## Verification

1. `sharp/bin/check advisories` exits 0 on clean lockfiles and exits non-zero when a vulnerable crate is present.
2. `sharp/bin/check advisories --base <sha>` exits 0 when an advisory already exists on `<sha>` (even if `HEAD` touches an unrelated crate in `Cargo.lock`), and exits non-zero when `HEAD` introduces a new vulnerable crate.
3. A land run that changes no Cargo/deny file skips `advisories` in `SHARP_CHECKS` and passes.
4. `WORKFLOWS` runs and passes all 14 moved `land` and `pre-land` tests.
5. `SHARP_CHECKS`, `SHARP_TESTS`, and `BUILD_ENGINE` pass in `.github/workflows/sharp.yml`, and `grep -n 'MAGO_CHECKS\|BUILD_MAGO_ENGINE' .github/workflows/ sharp/bin/` returns nothing.
6. `.github/workflows/advisories.yml` passes via `workflow_dispatch`, and `.github/workflows/release.yml` requires `ADVISORIES` before publishing.

## Done when

- All six verification checks pass on CI.
- No unrelated land run can be blocked by a newly published external RustSec advisory.

## Revisions

- rev 1: incorporates Astra's three-way split (land diff, daily scan, release gate) and the `SHARP_*` CI cleanup.
