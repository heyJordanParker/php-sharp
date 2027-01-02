# `when`-guided property testing with `ChoiceTape` shrinking

## Request

> Approve
> (Architect, 01-02)

Slice 2 of 4 for deterministic verification: any `[Test]` method with parameters and no `arguments:` list runs as a property test over inputs satisfying its `when` clause, backed by a Hypothesis/Conjecture-style `ChoiceTape` shrinker that reports the smallest failing arguments and replay seed.

## Related requests

- Provide the shared `ChoiceTape` engine reused by Slice 3 (`[Test(everyOrder: true)]`) and `Fault.maybe`.

## Problem

Today `[Test]` methods either take zero parameters or a fixed literal `arguments:` list. Developers cannot automatically explore edge cases across `when`-constrained inputs or shrink failing cases to minimal reproductions.

## Why

Automatic type-directed generation + `ChoiceTape` shrinking catches boundary, overflow, empty-collection, and invariant bugs without requiring hand-written `Arbitrary<T>` or `Shrink<T>` boilerplate for every struct and enum.

## Goal

Run parameterized `[Test]` methods across 100 deterministic inputs satisfying `when` by default, shrinking any failure to the smallest failing input with a replayable seed.

## Current state

The analyzer rejects `[Test]` methods that declare parameters without `arguments:`; `Sharp.Testing` has no property runner or shrinker.

## Root cause

`sharp test` only supported fixed zero-arg or explicit-table test dispatch, lacking a choice-stream generator and shrinker.

## Solution

1. **Zero new syntax:** A `[Test]` method with parameters and no `arguments:` list is a property test; optional `[Test(cases: 100, seed: ...)]` controls count/seed.
2. **`ChoiceTape` engine (`Sharp.Testing.ChoiceTape`):** A recorded sequence of bounded integer draws backed by a seeded PRNG. Type-directed value synthesis reads draws from the tape for `int`, `float`, `bool`, `string`, `List<T>`, `Map<K, V>`, `Set<T>`, `T?`, enums, and structs/classes with a public generatable constructor. Shrinking the tape (deleting chunks, zeroing, binary-searching draws toward 0) shrinks all composite types automatically while discarding shrunk tapes that violate `when`.
3. **`when` guard integration:** Compile `[Test]`'s `when` clause as a distinct guard check (separating precondition rejection from test failure), extract simple linear bounds/equalities (`x >= lo && x <= hi`, `x == y`) as generator hints, and fail loudly if fewer than `cases` valid inputs are found within the draw budget.
4. **Add `Fault.maybe(fake, error)`:** Wire `ChoiceTape` into `Sharp.Testing.Fault` so chaos failures shrink to the exact failing call.

## Ways

| Requirement / Capability | CURRENT | `ChoiceTape` + parameterized `[Test]` + `when` (picked) | Separate `Arbitrary<T>` / `Shrink<T>` interfaces |
|---|---|---|---|
| Zero new keywords or shrinker boilerplate | yes | yes | no |
| Automatically shrinks user structs, enums, collections | no | yes | no |
| Preserves `when` invariants during shrinking | no | yes | manual |
| Reused directly by concurrency interleavings & `Fault.maybe` | no | yes | no |

## User's perspective

Write `[Test] public void foo(int a, int b) when a >= 0 && b <= a { ... }`; `sharp test` generates 100 valid cases, shrinks failures to the smallest `(a, b)`, and prints a replay seed (`sharp test --seed <N>`).

## UX

```text
failed DiscountTests.percentageNeverExceedsTotal (seed: 4819204, shrunk in 14 steps)
  arguments: cents = 1, percent = 100
```

- No `UX.md` changes.

## Architecture

- **Analyzer (`crates/analyzer`):** Allow `[Test]` with parameters and no `arguments:` when all parameter types are generatable; emit a clear compile error naming any ungeneratable parameter type (e.g., open interface or effect).
- **Lowering (`crates/sharp-bridge` / `crates/native`):** Lower `[Test]` `when` guard separately so `PropertyRunner` distinguishes `when` rejection from assertion failure, and emit simple linear-bound/equality hints for the generator.
- **Runtime (`Sharp.Testing.ChoiceTape`, `Sharp.Testing.PropertyRunner`):** Seeded draw buffer, type-directed value synthesizer, tape shrinker (chunk delete, zero, binary-search toward 0, plus pairwise delta reduction for relational `when` predicates like `a < b`), and `Fault.maybe(fake, error)`.
- **CLI (`sharp test --seed <N>`):** Replays an exact failing seed deterministically.

### Architect's five questions

1. **One Precedent:** Yes. Hypothesis (Conjecture internal test-case reduction) + CsCheck.
2. **Module Precedent holds:** Yes. Extends `[Test]` and `when` without adding a parallel testing DSL.
3. **First principles:** Separating value generation from shrinking forces O(N) shrinkers per type; shrinking the underlying integer choice tape gives universal shrinking for O(1) code.
4. **Architecture support:** Yes. Uses existing `[Test]` attribute, `when` lowering, and `Sharp.Testing` reflection metadata.
5. **Simple, consistent API:** Zero new attributes; reuses `[Test(cases:, seed:)]`, `when`, and `sharp test --seed`.

### Breadboard

none

## Sharp.Testing, `sharp/composer/library/Sharp/Testing`

### Capabilities

none (fulfills "A PHP# developer can have a test with a parameter run on many values that meet its `when` condition, and see the smallest value that fails" in `sharp/mago/Capabilities.md`).

### Precedent

Hypothesis (Conjecture choice-tape shrinking) + CsCheck.

### API

```diff
  - `[Test(arguments: ...)]`
+ - `[Test(cases: int = 100, seed: int? = null)]` (parameterized `[Test]` without `arguments:` runs as a property test respecting `when`).
+ - `Sharp.Testing.Fault.maybe(Object fake, Throwable error)`.
```

### Depends on

`Sharp.Testing.Fault`, `crates/analyzer`, `crates/sharp-bridge`, `crates/native`.

## Related work

- Decisions: none.
- Designs: Slice 2 of 4 for deterministic verification; provides `ChoiceTape` for Slice 3 (`deterministic-async-interleavings`).
- Other projects: none.

## Overlaps

none.

## Verification

1. Tests proving `int`, `float`, `string`, `List<T>`, `Map<K, V>`, structs, and enums generate, respect `when` bounds/equalities, shrink to minimal counterexamples, and replay identically via `--seed`.
2. Negative tests proving sparse unfillable `when` fails loudly (never silently passes 0 cases) and ungeneratable parameter types produce a compile error.
3. `sharp/bin/pre-land` passes on macOS and arm64 Linux.

## Done when

Parameterized `[Test]` with `when` and `ChoiceTape` shrinking works on both PHP engine and native targets, `--seed` replays deterministically, and `sharp/bin/pre-land` passes.

## Revisions

- 1: Initial design after Architect approval of the deterministic verification proposal (Slice 2 of 4).
