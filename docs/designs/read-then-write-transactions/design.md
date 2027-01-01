# Enforce read-then-write inside Database.transaction at compile time

## Request
> 2027-01-01: "I want to make a high % of those mistakes impossible in php#. We want agents to have one way to write code – the correct way."
> 2027-01-01: "is this clean? or a symptom for a larger issue? /shift-left"
- Compile-time transaction boundary: eliminates read-then-write races by requiring any method that both reads and writes the database to enclose both inside `Database.transaction(...)` (already `IsolationLevel.Serializable` + 5x auto-retry), plus closing three transaction-scope leaks (`readTransaction` effects, `Async.parallel` with `Database` inside `transaction()`, and catching DB errors inside `transaction()` without a nested savepoint). Zero new public concurrency primitives.

## Related requests
> 2027-01-01: `sharp/mago/Capabilities.md` unbuilt capability: "A PHP# developer can trust that no method reads a table and then writes it outside a transaction."

## Problem
`DbContext.saveChanges()` wraps only the write in `Database.transaction(...)`, not the prior read. A method that loads an entity, checks a condition, mutates it, and calls `saveChanges()` compiles silently and races under concurrent requests. Meanwhile, `Database.readTransaction()` allows external effects (`Http`/`Mail`), `Async.parallel` inside `transaction()` can interleave queries on one connection, and catching a DB error inside `transaction()` without a nested `transaction()` leaves Postgres transactions poisoned (`25P02`).

## Why
Every read-then-write automatically inherits PHP#'s `SERIALIZABLE` isolation and 5x serialization-failure retry without adding manual `[Version]`, `FOR UPDATE`, or advisory-lock boilerplate.

## Goal
Make read-then-write races and transaction-scope leaks compile errors with zero new concurrency APIs.

## Current state
- `sharp/composer/library/Sharp/Data/Database.sharp:39-42` restricts `Database.transaction` to `uses Database, Events, Clock`, defaulting to `IsolationLevel.Serializable` with 5x auto-retry (`Database.sharp:59-84`), but `Database.readTransaction` (`Database.sharp:134`) takes an unrestricted `Function<Async<T>()>`.
- `sharp/mago/crates/analyzer/src/effects/` tracks transaction bodies (`transaction_bodies_count_nothing`) but does not enforce read-then-write inside `transaction()`, nor forbid `Async.parallel` with `Database` or bare `catch` around `Database` inside `transaction()`.

## Root cause
Reads and writes could occur in the same method outside `Database.transaction()`, defeating PHP#'s `SERIALIZABLE`-by-default guarantee.

## Solution
Extend `sharp/mago/crates/analyzer/src/effects/` and `sharp/composer/library/Sharp/Data/Database.sharp` (CockroachDB / FoundationDB `SERIALIZABLE` transaction-boundary precedent):
1. **Compile-time read-then-write check:** Any method that performs both a DB read (`DbSet` query / `Database.{query, queryFirst, scalar, page}`) and a DB write (`DbContext.saveChanges`, `DbSet.{executeUpdate, executeDelete, executeUpsert}`, `Database.execute`) without enclosing both inside `Database.transaction(...)` fails `sharp check` with a clear diagnostic pointing to `this.db.transaction(...)`.
2. **Restrict `Database.readTransaction` effects:** Change `readTransaction`'s callback signature from `Function<Async<T>()>` to `Function<Async<T>() uses Database, Clock>` so external I/O (`Http`, `Mail`, `Files`, `Process`) cannot hold a DB snapshot/connection open.
3. **Forbid `Async.parallel` with `Database` inside `transaction()`:** Reject `Async.parallel(...)` inside a `Database.transaction(...)` body when any branch uses `Database`.
4. **Forbid bare `catch` around `Database` inside `transaction()`:** Reject `try { ... } catch` enclosing a `Database`-effect call inside `Database.transaction(...)` unless wrapped in a nested `Database.transaction(...)` (which creates a SQL `SAVEPOINT`).

## Ways
| Requirement / Capability | CURRENT | A: Add `[Version]`, `forUpdate()`, `Database.lock()`, `idempotentTransaction()` | B: Enforce read-then-write inside `Database.transaction()` (picked) |
| --- | --- | --- | --- |
| Prevents read-then-write & quota races | no | partial (manual opt-in) | yes (compile-time + `SERIALIZABLE`) |
| Zero new concurrency APIs/attributes | yes | no (5 new primitives) | yes |
| Prevents external I/O in `readTransaction`, parallel tx queries, poisoned `catch` | no | no | yes |

- `CURRENT` fails: read -> mutate -> `saveChanges()` outside `transaction()` compiles and races.
- Way A fails: adds 5 manual concurrency primitives that duplicate what `SERIALIZABLE` + auto-retry already guarantees.

## User's perspective
If a developer writes a read followed by `saveChanges()` or `execute()` outside `this.db.transaction(...)`, `sharp check` rejects it and shows the `this.db.transaction(...)` wrapper. No `[Version]`, `forUpdate()`, or manual locks needed.

## UX
```sharp
// Compile error outside transaction(); one right way:
await this.db.transaction(async () => {
    const order = await this.db.orders.first(o => o.id == orderId);
    if (order.status != OrderStatus.Open) { return; }
    order.status = OrderStatus.Paid;
    await this.db.saveChanges();
});
```
UX.md diff: none.

## Architecture
Before:
```
method() { db.query(); db.saveChanges(); } -> compiles outside tx (races!)
db.readTransaction(() => http.send())      -> compiles (holds DB snapshot over HTTP!)
db.transaction(() => Async.parallel(db..)) -> compiles (interleaves on 1 conn!)
```
After:
```
sharp check (effects/check.rs + effects/summary.rs):
  - read + write in same method -> must share Database.transaction()
  - Database.readTransaction -> uses Database, Clock
  - Async.parallel with Database inside transaction() -> compile error
  - try/catch around Database inside transaction() without nested transaction() -> compile error
```

Boundary rule: `Database.transaction()` is the one atomic, `SERIALIZABLE`, auto-retried unit of work; external I/O (`Http`, `Mail`) stays outside it.

Refusal checks: `sharp check` refuses (1) read-then-write outside `Database.transaction()`, (2) external effects inside `Database.readTransaction()`, (3) `Async.parallel` with `Database` inside `transaction()`, and (4) bare `catch` around `Database` inside `transaction()` without nested `transaction()`.

Five Architect questions:
1. Precedent: CockroachDB / FoundationDB `SERIALIZABLE` transactions with automatic retry + PHP#'s existing effect system.
2. Whole-system precedent: holds across `Sharp.Data` and `sharp/mago` analyzer.
3. First principles: `SERIALIZABLE` already prevents all read-then-write anomalies as long as the read and write execute in the same transaction on one connection.
4. Today's architecture: `Database.transaction` already defaults to `SERIALIZABLE` + 5x retry, and `effects/check.rs` already analyzes transaction bodies.
5. One simple call: `Database.transaction(...)` is the sole concurrency primitive; zero new public APIs added.

Files changed: `sharp/composer/library/Sharp/Data/Database.sharp`, `sharp/mago/crates/analyzer/src/effects/check.rs`, `sharp/mago/crates/analyzer/src/effects/summary.rs`, `sharp/mago/crates/analyzer/tests/sharp.rs`.
Decisions added/replaced: none.

### Breadboard
none

## Sharp.Data, `sharp/composer/library/Sharp/Data`
### Capabilities
```diff
  - A PHP# developer can store an app's objects in a database.
  - A PHP# developer can find stored objects by a condition the build checks.
  - A PHP# developer can load an object's related objects with it.
  - A PHP# developer can define, load, and save many-to-many relations between entities, and the build refuses unmapped entity lists.
  - A PHP# developer can read a list one page at a time.
- - A PHP# developer can change several things together or not at all.
+ - A PHP# developer can change several things together or not at all, and the build rejects read-then-write outside a transaction, external effects in `readTransaction`, parallel DB calls inside a transaction, and bare catches around DB calls inside a transaction.
  - A PHP# developer can recover from a caught statement error inside an open transaction via nested `Database.transaction` savepoints.
  - A PHP# developer can run SQL of their own.
  - A PHP# developer can change a database's tables with migrations.
  - A PHP# developer can keep a value in a cache that several servers share.
  - A PHP# developer can let one process at a time do a job.
  - A PHP# developer can wait for a notification from PostgreSQL.
  - A PHP# developer can let an app's user pick the columns a list searches and sorts by.
  - A PHP# developer can find objects by their related objects.
  - A PHP# developer can change or delete every row that meets a condition.
  - A PHP# developer can add rows, and change the ones that are there, in one statement.
  - A PHP# developer can put a condition on every read of a class.
  - A PHP# developer can store a list or an object inside a row.
  - A PHP# developer can store which case an object is in, with that case's own values.
  - A PHP# developer can store several classes in one table, and read each row as its own class.
  - A PHP# developer can store a value type in one column.
  - A PHP# developer can store and read back `Hashed<string>` columns and verify standard bcrypt and argon2id hashes.
  - A PHP# developer can keep a property of a row out of its table.
  - A PHP# developer can set a value on the connection of each request.
  - A PHP# developer can pick how much a transaction sees of the others.
  - A PHP# developer can have many reads see the database at one moment.
  - A PHP# developer can have the database compute a column of a row.
  - A PHP# developer can run a rule on every save, and refuse the save.
  - A PHP# developer can run a rule on the stored rows after a save.
  - A PHP# developer can check the final state of a transaction, and refuse the commit.
  - A PHP# developer can start a checked query from SQL of their own.
  - A PHP# developer can see what a save changes.
```
### Precedent
CockroachDB / FoundationDB `SERIALIZABLE` transactions + PHP# effect system. Deviations: none.
### API
```diff
- - `Database.readTransaction<T>(Function<Async<T>()> body)`
+ - `Database.readTransaction<T>(Function<Async<T>() uses Database, Clock> body)`
```
### Depends on
`sharp/mago` effect analyzer.

## Related work
Decisions: none.
Designs: builds on `docs/designs/nested-transactions-use-savepoints/design.md`.
Other projects: none.

## Overlaps
none.

## Verification
- `cargo test -p mago-analyzer`: verifies all 4 compile-time errors (read-then-write outside `transaction()`, `Http` inside `readTransaction()`, `Async.parallel` with `Database` inside `transaction()`, bare `catch` around `Database` inside `transaction()` without nested `transaction()`) and verifies valid wrapped code passes.

## Done when
- All 4 analyzer rules and `Database.readTransaction` effect signature pass in `mago-analyzer` tests and `sharp/bin/spec`.

## Revisions
- rev 1: Initial design following approved shift-left proposal (zero new concurrency primitives).
