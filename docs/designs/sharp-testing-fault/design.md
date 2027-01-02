# External-service fault injection (`Sharp.Testing.Fault`)

## Request

> Approve
> (Architect, 01-02)

Slice 1 of 4 for deterministic verification: add `Sharp.Testing.Fault` so any test can make an outside service (`FakeHttp`, `FakeDatabase`, `FakePostgresDatabase`, `FakeCache`, `FakeDns`, `FakeFiles`, `FakeMail`, `FakeProcess`, `FakeRateLimits`) fail with a transport, timeout, or conflict exception without modifying existing `Fake*` constructors.

## Related requests

- Wire `FakeDatabase.conflicted` / `FakePostgresDatabase.conflicted` so transaction retry paths are testable.
- Support `ChoiceTape`-driven `Fault.maybe` once the `ChoiceTape` property-testing engine lands.

## Problem

`FakeHttp` can return HTTP 4xx/5xx responses, but cannot throw transport or timeout exceptions (`IoException`, `TimedOut`), and `FakeDatabase`, `FakeCache`, `FakeDns`, `FakeFiles`, `FakeMail`, `FakeProcess`, and `FakeRateLimits` cannot fail at all. `FakeDatabase.conflicted` hardcodes `false`, leaving transaction retry loops untestable.

## Why

Developers need to verify retry logic, circuit breakers, partial-failure handling, and database serialization-conflict retries deterministically in unit tests without spinning up real failing servers.

## Goal

Give every `Fake<Effect>` uniform, composable fault injection through one `Sharp.Testing.Fault` class with zero breaking changes to existing fakes.

## Current state

Nine `Fake*` classes in `sharp/composer/library/Sharp/Testing/` share no common base class (each extends its own effect class) and have no fault-injection mechanism.

## Root cause

`Sharp.Testing` fakes only modeled happy-path canned return values (`FakeAnswers`), omitting failure injection.

## Solution

Add one `Sharp.Testing.Fault` static class backed by `WeakMap<Object, FaultPlan>` and add a one-line `Fault.check(this);` call at the entry of each `Fake*` effect method (after recording the attempted call in `sent`/`ran`/`asked` and before consuming any queued answer). Support `Fault.on(fake, error, onCall: 1)`, `Fault.always(fake, error)`, `Fault.clear(fake)`, and `Fault.conflict()` recognized by `FakeDatabase.conflicted` / `FakePostgresDatabase.conflicted`.

## Ways

| Requirement / Capability | CURRENT | Single `Sharp.Testing.Fault` + `WeakMap` (picked) | Add 4 methods to all 9 `Fake*` classes |
|---|---|---|---|
| Zero breaking changes to existing `Fake*` constructors | yes | yes | yes |
| Single uniform API across all 9 fakes | no | yes | no (36 duplicated methods) |
| Records attempted call without consuming queued answer | no | yes | yes |
| Composes with `ChoiceTape` chaos (`Fault.maybe`) | no | yes | awkward |

## User's perspective

Tests inject one-shot, Nth-call, always-on, or DB-conflict faults onto any fake effect with one line (`Fault.on(this.http, new IoException("connection reset"))`) and assert retry counts normally.

## UX

```sharp
import Sharp.Testing.Fault;

Fault.on(this.http, new IoException("connection reset"));
Fault.on(this.db, new IoException("lost"), onCall: 2);
Fault.always(this.cache, new IoException("down"));
Fault.clear(this.cache);
```

- No `UX.md` changes.

## Architecture

- `sharp/composer/library/Sharp/Testing/Fault.sharp`: static class storing per-fake `FaultPlan` in `WeakMap<Object, FaultPlan>` (automatic cleanup when a fake is garbage collected).
- Each `Fake*` (`FakeHttp`, `FakeDatabase`, `FakePostgresDatabase`, `FakeCache`, `FakeDns`, `FakeFiles`, `FakeMail`, `FakeProcess`, `FakeRateLimits`) records the attempted call, then calls `Fault.check(this);` before consuming a queued answer.
- `FakeDatabase.conflicted(Throwable)` and `FakePostgresDatabase.conflicted(Throwable)` return `true` when given a fault created by `Fault.conflict()`.

### Architect's five questions

1. **One Precedent:** Yes. Tower / Polly fault injection adapted to PHP#'s `Fake<Effect>` model.
2. **Module Precedent holds:** Yes. Lives in `Sharp.Testing` beside `FakeAnswers`.
3. **First principles:** Fault injection is orthogonal to which effect is being faked; a `WeakMap`-keyed plan avoids duplicating 4 methods across 9 unrelated effect subclasses.
4. **Architecture support:** Yes. Pure `Sharp.Testing` library code, zero compiler or C runtime changes.
5. **Simple, consistent API:** Four static methods on `Sharp.Testing.Fault` (`on`, `always`, `clear`, `conflict`).

### Breadboard

none

## Sharp.Testing, `sharp/composer/library/Sharp/Testing`

### Capabilities

none (fulfills "A PHP# developer can make an outside service fail in a test" in `sharp/mago/Capabilities.md`).

### Precedent

Tower / Polly fault injection adapted to `Fake<Effect>`.

### API

```diff
+ - `Sharp.Testing.Fault`: `on(Object fake, Throwable error, int onCall = 1)`, `always(Object fake, Throwable error)`, `clear(Object fake)`, `conflict(string message = "serialization conflict") -> Throwable`.
```

### Depends on

`Sharp.WeakMap`, `Sharp.Testing.Fake*`.

## Related work

- Decisions: none.
- Designs: Slice 1 of 4 for deterministic verification (`property-testing-with-when` adds `Fault.maybe`).
- Other projects: none.

## Overlaps

none.

## Verification

1. Unit tests across all 9 `Fake*` classes proving `Fault.on` (call 1 and `onCall: 2`), `Fault.always`, `Fault.clear`, recording attempted calls before throwing without consuming queued answers, and `FakeDatabase.conflicted(Fault.conflict())` triggering `Database.transaction` retries.
2. Tests pass on both PHP engine (`master`) and native branch (`sharp/bin/pre-land`).

## Done when

All 9 `Fake*` classes support `Sharp.Testing.Fault`, transaction conflict retry tests pass, and `sharp/bin/pre-land` is green on macOS and arm64 Linux.

## Revisions

- 1: Initial design after Architect approval of the deterministic verification proposal (Slice 1 of 4).
