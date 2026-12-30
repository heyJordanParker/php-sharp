# Speed request noise floor and pinned release drift

## Request

Stop failing unrelated branch CI runs on sub-part-per-million instruction variance while still catching real speed regressions and cumulative drift on `master`.

## Related requests

- Consolidating speed counts into `sharp-perf` and fixing random hash seeds.

## Problem

`SPEED_REQUEST` rejects a branch on any instruction increase above `bar = 1.0` with `floor = 0.0`. Even with fixed seeds, one build varies by roughly 1,000 instructions run to run (and up to 9,060 on an occasional run) from `libxml2`'s clock-seeded hash. Unrelated test-only commits fail CI over 2,797 instructions out of 4.235 billion (+0.000066%), stalling merges and keeping builders chasing sub-ppm noise.

## Why

Filtering out measured run-to-run jitter per branch while checking `master` against a pinned release baseline keeps CI green on unrelated changes and still catches both single-commit regressions and slow cumulative creep.

## Goal

Deterministic-enough per-branch speed checks that never block unrelated merges on sub-10k instruction jitter, paired with release-baseline drift tracking on `master`.

## Current state

`benchmark/sharp-perf/src/compare.rs` already supports both `bar: Option<f64>` and `floor: f64` (`growth > bar.max(noise) && metric.value - base > metric.floor`). However, `collector/cli.rs` sets `bar = Some(1.0)` and `floor = 0.0`, and `compare` only compares a commit against its immediate base commit. `collector/request.rs` counts ~40,000 instructions per request and has no measured `libxml2` jitter, so it keeps its existing bar unchanged.

## Root cause

`bar = 1.0` with `floor = 0.0` treats any 1-instruction variance as a regression, even when a linked C library (`libxml2`) introduces 1,000 to 9,060 instructions of clock-seeded hash jitter between identical builds.

## Solution

Update `benchmark/sharp-perf/` with two small changes:

1. **Per-branch noise floor on `cli`:** Set `bar = Some(1.0005)` (0.05%) and `floor = 10_000.0` (10,000 instructions) on instruction-count metrics in `collector/cli.rs` only (`collector/request.rs` stays at its existing bar so its ~40,000-instruction count is never masked by a 10,000-instruction floor). A branch rise is flagged only when `growth > bar.max(noise)` and `value - base > floor`.
2. **Pinned release baseline on `master`:** Record the last release commit in `history` (updated on each release). On `master` runs, compare against both the previous commit and the pinned release baseline using the same `0.05%` bar so twenty small sub-floor rises cannot accumulate unnoticed.

## Ways

- **CURRENT (`bar = 1.0`, `floor = 0.0`):** Fails unrelated commits on +2,797 / 4.235B (+0.000066%) jitter. Rejected.
- **Noise floor only (no release baseline):** Stops false reds, but allows slow cumulative drift across many commits. Rejected.
- **Per-branch noise floor (`max(0.05%, 10k)`) + pinned release baseline on `master` (picked):** Absorbs `libxml2` jitter (1,000 to 9,060 instructions) on branches and still flags cumulative drift above 0.05% on `master`.

## User's perspective

Builders see green `SPEED_REQUEST` on unrelated commits when instruction counts jitter by a few thousand instructions, and still get an immediate `Speed rise:` failure with function diffs on real regressions or when `master` drifts more than 0.05% past the last release.

## UX

```text
cli  4,235,394,523 words_instructions  base 4,235,391,726  +0.0%  within noise
cli  4,240,000,000 words_instructions  base 4,235,391,726  +0.1%  rise
Speed rise: cli.words_instructions: 4,240,000,000 is 1.0011 times the 4,235,391,726 the commit it builds on counted.
```

## Architecture

`benchmark/sharp-perf/src/collector/cli.rs` sets `bar = Some(1.0005)` and `floor = 10_000.0` on CLI instruction metrics (`collector/request.rs` is unchanged). `benchmark/sharp-perf/src/compare.rs` and `history.rs` add an optional `--release-base <sha>` (or stored pinned release commit) checked on `master` runs.

## sharp-perf, `benchmark/sharp-perf`

### Capabilities

```diff
+ - A CI speed check ignores sub-10k / 0.05% run-to-run instruction jitter on branches while flagging cumulative drift above 0.05% against the last release on master.
```

### Precedent

```diff
+ - Noise floor + release-baseline drift tracking: rustc-perf compare threshold with release anchor.
```

### API

```diff
  - sharp-perf collect <suite>
  - sharp-perf compare <suite> --base <sha> [--release-base <sha>]
  - sharp-perf history
```

### Depends on

Existing `benchmark/sharp-perf` SQLite history and `compare::rises` logic.

## Related work

Uses the `bar` and `floor` fields already defined on `Metric` in `benchmark/sharp-perf/src/result.rs`.

## Overlaps

Owned by `benchmark/sharp-perf/` and CI workflow calls to `sharp-perf compare`.

## Verification

1. Failing-first unit tests in `benchmark/sharp-perf/tests/`:
   - A rise of +9,060 instructions on a 4.235B count is reported as `within noise` and exits 0.
   - A rise of +0.1% (> 10,000 instructions) is reported as `rise` and exits non-zero.
   - Cumulative rises of +0.03% across two commits pass per-branch against their base, then fail against the pinned release baseline on `master` once total drift exceeds 0.05%.
2. Full `cargo test` in `benchmark/sharp-perf` and green `SPEED_REQUEST` on CI.

## Done when

1. `sharp-perf` uses `bar = Some(1.0005)` and `floor = 10_000.0` on `cli` instruction metrics (`request` unchanged) and checks `master` against the pinned release baseline.
2. Unit tests and CI `SPEED_REQUEST` pass with no false rise on sub-10k jitter.

## Revisions

- 1: First revision.
- 2: Scope the 10,000-instruction floor and 0.05% bar to `collector/cli.rs` only; keep `collector/request.rs` at its existing bar since a 10,000-instruction floor would mask ~25% of a ~40,000-instruction request count.
