# Deterministic concurrency interleavings (`[Test(everyOrder: true)]`)

## Request

> Approve
> (Architect, 01-02)

Slice 3 of 4 for deterministic verification: add `bool everyOrder = false` on `[Test]` so an async test runs its concurrent calls (`Async.parallel`) across every interleaving of `await` and `synchronized` yield points, shrinking any failure to the minimal failing schedule.

## Related requests

- Reuse `Sharp.Testing.ChoiceTape` from `property-testing-with-when` for schedule enumeration, PCT sampling, and shrinking.

## Problem

PHP#'s cooperative async scheduler always steps the first ready task in start order, and synchronous fakes (`FakeHttp`, `FakeDatabase`, `FakeDns`, `FakeMail`, `FakeProcess`) never yield. A test using `Async.parallel(a, b)` therefore exercises only 1 fixed schedule and misses real race conditions, lost updates, and ordering bugs.

## Why

Testing concurrent handlers deterministically across interleavings catches race conditions on every `sharp test` run with zero flakiness and a minimal, replayable failing schedule.

## Goal

Explore every interleaving of concurrent async calls in a `[Test(everyOrder: true)]` test (exhaustive DFS up to 1,000 schedules, seamlessly switching to `ChoiceTape` PCT sampling + shrinking past the cap), printing the minimal failing schedule and replay seed.

## Current state

`sharp_scheduler` (`ext/sharp/sharp_async.c` and native async runtime) deterministically picks index 0 from ready tasks, and `await` on synchronous fakes completes without yielding.

## Root cause

The cooperative async scheduler lacks an exploration mode that yields at `await` boundaries and delegates ready-task selection to `ChoiceTape`.

## Solution

1. **API:** Add `bool everyOrder = false` to `[Test]` (`[Test(everyOrder: true)]`). Replay at the `[Test]` method level (re-running test setup/teardown for each schedule) so every schedule receives fresh `Fake*` instances and respects `Async<T>`'s run-once rule.
2. **Real-effect safety check:** Refuse `[Test(everyOrder: true)]` at compile time if the test reaches any real I/O effect (using PHP#'s existing `real-effect-in-test` tracking), guaranteeing deterministic replay.
3. **Scheduler yield & pick hook:** In `everyOrder` mode, every `await` boundary yields a lightweight `YIELD` to the cooperative scheduler even on synchronous fakes (`FakeHttp`, `FakeDatabase`), and when more than 1 task is ready, the scheduler selects the next task index from `ChoiceTape`.
4. **Exhaustive DFS + PCT fallback + shrinking:** Explore exhaustively up to 1,000 schedules (default budget); past the cap, switch to `ChoiceTape` PCT sampling (bounded context switches) and warn if the space was not exhausted. On failure, shrink the schedule tape to the fewest context switches and print the minimal interleaving trace + replay seed.

## Ways

| Requirement / Capability | CURRENT | `[Test(everyOrder: true)]` + `ChoiceTape` scheduler hook (picked) | Closure helper `Schedule.allOrders(async () => ...)` |
|---|---|---|---|
| Fresh `Fake*` instances on every schedule | n/a | yes (method-level replay) | no (risks leaked fake state) |
| Zero extra closure nesting in tests | yes | yes | no |
| Yields on synchronous fakes (`FakeHttp`, `FakeDatabase`) | no | yes (`YIELD` at `await`) | yes |
| Reuses `ChoiceTape` for PCT + shrinking | no | yes | no |

## User's perspective

Add `everyOrder: true` to an async `[Test]` using `Async.parallel(...)`; `sharp test` explores interleavings deterministically and prints the shortest failing switch sequence + `--seed` on failure.

## UX

```sharp
[Test(everyOrder: true)]
public async void twoWithdrawalsNeverOverdraw()
{
    await Async.parallel(
        this.wallet.withdraw(80),
        this.wallet.withdraw(80),
    );
    Expect.that(this.wallet.balance() >= 0);
}
```

- No `UX.md` changes.

## Architecture

- **Analyzer (`crates/analyzer`):** Validate `everyOrder: true` is only placed on `async` `[Test]` methods that reach no real I/O effects (compile error otherwise).
- **Async scheduler (`sharp/runtime` async runtime + `ext/sharp/sharp_async.c`):** Add exploration flag; yield at `await` boundaries (`claim`) even when the awaited fake completes synchronously; consult `ChoiceTape` when `ready_count > 1`; record `(task_id, file:line)` switch points for failure diagnostics.
- **Test runner (`Sharp.Testing`):** Re-instantiate the test class and its module fakes on each schedule; run exhaustive DFS up to 1,000 schedules, then `ChoiceTape` PCT sampling + shrinking; print minimal switch trace and `--seed`.

### Architect's five questions

1. **One Precedent:** Yes. Rust Loom / Shuttle deterministic async scheduling.
2. **Module Precedent holds:** Yes. Extends `[Test]` and `Async.parallel` with one boolean argument.
3. **First principles:** Cooperative `async`/`await` already serializes execution onto one scheduler loop; yielding at `await` and choosing the ready task from `ChoiceTape` makes every interleaving deterministic without OS thread hooks.
4. **Architecture support:** Yes. Reuses PHP#'s existing `real-effect-in-test` analysis, `__sharpStartTest`/`__sharpEndTest` fixture lifecycle, and `ChoiceTape`.
5. **Simple, consistent API:** One `[Test(everyOrder: true)]` parameter, zero wrapper helpers.

### Breadboard

none

## Sharp.Testing, `sharp/composer/library/Sharp/Testing`

### Capabilities

none (fulfills "A PHP# developer can have a test of two calls at once run in every order the calls can take" in `sharp/mago/Capabilities.md`).

### Precedent

Rust Loom / Shuttle deterministic cooperative scheduling.

### API

```diff
  - `[Test(arguments: ..., cases: int = 100, seed: int? = null)]`
+ - `[Test(everyOrder: bool = false)]` (explores async interleavings deterministically with fresh fakes per schedule).
```

### Depends on

`Sharp.Testing.ChoiceTape`, `sharp/runtime`, `ext/sharp/sharp_async.c`, `crates/analyzer`.

## Related work

- Decisions: none.
- Designs: Slice 3 of 4 for deterministic verification; depends on `property-testing-with-when` (`ChoiceTape`).
- Other projects: none.

## Overlaps

none.

## Verification

1. Test with an intentional read-modify-write race across two `Async.parallel` calls using `FakeDatabase` passes without `everyOrder: true` and deterministically fails with `[Test(everyOrder: true)]`, printing the minimal switch trace and replaying via `--seed`.
2. Fixed version (protected by `synchronized` or transaction) passes all schedules under `[Test(everyOrder: true)]`.
3. Compile-error test proving `[Test(everyOrder: true)]` on a test reaching a real effect is refused.
4. `sharp/bin/pre-land` passes on macOS and arm64 Linux.

## Done when

`[Test(everyOrder: true)]` catches async races deterministically across synchronous fakes, shrinks failing schedules, refuses real effects, and passes `sharp/bin/pre-land`.

## Revisions

- 1: Initial design after Architect approval of the deterministic verification proposal (Slice 3 of 4).
