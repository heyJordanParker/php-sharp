# Minimal Z3 law counterexamples (`sharp-laws`)

## Request

> Approve
> (Architect, 01-02)

Slice 4 of 4 for deterministic verification: when a `law` fails verification in `sharp build`, report the smallest breaking value tried (`counterexample: ...`) using an exact-integer small-value evaluator seeded from `when`/claim boundary constants plus Z3 model fallback for sparse predicates.

## Related requests

- Sequence directly with the Z3 law-prover migration (`sharp-laws`).

## Problem

When a `law` is false or missing a `when` precondition, `sharp build` prints `error[law-unproven]` with remaining proof obligations but does not reliably show the smallest concrete input that breaks the law (especially when `when` guards exclude `0, 1, -1` or when Z3 picks large arbitrary model integers like `-1849201`).

## Why

Showing the smallest concrete counterexample (`paid = 10, refunded = 11`) tells the developer immediately whether the implementation has a bug or the `law`'s `when` clause is too loose.

## Goal

Print a verified, minimal concrete counterexample directly inside `error[law-unproven]` for false laws, preserving spec exact-integer semantics on every case.

## Current state

`sharp-lean` runs a naive `0, 1, -1` search that misses `when paid >= 10`; raw Z3 `sat` models produce arbitrary large values or fabricated values for uninterpreted functions.

## Root cause

Counterexample reporting lacked a size-ordered exact-integer concrete evaluator seeded with boundary literals and a filter suppressing fabricated uninterpreted-function models.

## Solution

1. **Exact-integer small-value evaluator (`solve/small.rs`):** Harvest integer and string boundary literals from the `law`'s `when` clause and claim (e.g. `paid >= 10` seeds `9, 10, 11`), then run size-ordered iterative deepening (`|int|`, string/list/map length, constructor depth) using exact arbitrary-precision integers (matching spec law semantics, never 64-bit runtime overflow).
2. **Z3 model fallback + validation:** If small-value search finds no hit (sparse predicate like `x == 42_000_000`), extract Z3's `sat` model, validate it against the exact evaluator, and shrink integers toward 0 / simplify collections while preserving `when == true && claim == false`. Suppress fabricated counterexamples when Z3 guessed an uninterpreted function value.
3. **Diagnostic format:** Print `counterexample: <param> = <value>, ...` (formatting empty maps as `[:]`) directly under `error[law-unproven]`.

## Ways

| Requirement / Capability | CURRENT | Exact-int `solve/small.rs` + validated Z3 fallback (picked) | Raw Z3 `sat` model only | Runtime 64-bit PHP evaluation |
|---|---|---|---|---|
| Minimal human-readable values (`10, 11` not `-1849201`) | no | yes | no | yes |
| Handles `when` boundaries (`when paid >= 10`) | no | yes | yes | partial |
| Preserves exact-integer law semantics (no 64-bit overflow mismatch) | yes | yes | yes | no |
| Suppresses fabricated uninterpreted-function models | no | yes | no | n/a |

## User's perspective

A broken `law` fails `sharp build` with the smallest concrete breaking values right in the compiler diagnostic.

## UX

```text
error[law-unproven]: law neverNegative is not proven
  counterexample: paid = 10, refunded = 11
  when paid >= 10 && refunded >= 0, still to show: paid - refunded >= 0
```

- No `UX.md` changes.

## Architecture

- **`solve/small.rs` (harvested from `origin/goal-law-speed` `5ed351f45f4` + `bd1ecfdc79b`):** Exact-integer concrete evaluator over translated law IR with boundary-literal seeding, size-ordered iterative deepening, and empty-map `[:]` formatting.
- **Z3 model extraction & shrinking:** Only invoked when `solve/small.rs` finds no small hit; validates against the exact evaluator (rejecting models relying on guessed uninterpreted functions) and shrinks toward minimal values.
- **Zero new syntax:** Enriches existing `error[law-unproven]` diagnostics automatically.

### Architect's five questions

1. **One Precedent:** Yes. Dafny / Z3 counterexamples paired with SmallCheck size-ordered search.
2. **Module Precedent holds:** Yes. Lives inside `sharp-laws` beside Z3 solving.
3. **First principles:** Evaluating laws in exact integers inside the prover guarantees 100% fidelity to law semantics while size-ordered search guarantees minimal human-readable counterexamples.
4. **Architecture support:** Yes. Directly integrates `goal-law-speed`'s proven `solve/small.rs` (40/40 minimal counterexamples) into `sharp-laws`.
5. **Simple, consistent API:** Zero new syntax; every unproven `law` prints `counterexample: ...` when falsified.

### Breadboard

none

## sharp-laws, `sharp/mago/crates/sharp-lean`

### Capabilities

none (fulfills "A PHP# developer can see the smallest value tried that breaks a law" in `sharp/mago/Capabilities.md`).

### Precedent

Dafny / Z3 counterexamples + SmallCheck size-ordered search.

### API

```diff
  - `error[law-unproven]` diagnostic on `sharp build`.
+ - Includes verified minimal `counterexample: ...` when a law is falsified.
```

### Depends on

Z3 law-prover backend (`sharp-laws`).

## Related work

- Decisions: none.
- Designs: Slice 4 of 4 for deterministic verification; ships alongside the Z3 law-prover migration (harvesting `origin/goal-law-speed` `5ed351f45f4` and `bd1ecfdc79b`).
- Other projects: none.

## Overlaps

none.

## Verification

1. 40+ false-law regression tests (including `when` boundary guards like `paid >= 10`, lists, maps formatted as `[:]`, structs, enums, and overflow cases) all print minimal verified counterexamples.
2. Regression test proving uninterpreted-function Z3 guesses do not print fabricated counterexamples.
3. `sharp/bin/pre-land` passes on macOS and arm64 Linux.

## Done when

All 40+ false-law counterexample tests pass with minimal verified values, fabricated uninterpreted-function models are suppressed, and `sharp/bin/pre-land` passes.

## Revisions

- 1: Initial design after Architect approval of the deterministic verification proposal (Slice 4 of 4).
