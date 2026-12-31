# Nested Database.transaction uses SQL savepoints

## Request

Make nested `Database.transaction(...)` calls use SQL `SAVEPOINT` / `RELEASE SAVEPOINT` / `ROLLBACK TO SAVEPOINT` so catching a SQL error (such as a unique violation `23505`) inside an open transaction does not abort PostgreSQL with `SQLSTATE 25P02`.

## Related requests

- Transaction management in `Sharp.Data.Database` and `Sharp.Data/Precedent.md`.

## Problem

When a developer catches a SQL constraint violation (e.g., duplicate key `23505`) inside a `Database.transaction`, PostgreSQL marks the entire open transaction as aborted (`SQLSTATE 25P02: current transaction is aborted`), causing every subsequent statement in the outer transaction to fail.

## Why

Recovering from expected constraint races (insert-or-fetch, idempotent retries, nested helper transactions) inside an outer transaction is standard database usage on PostgreSQL, and requires SQL savepoints.

## Goal

A nested `Database.transaction(...)` inside an already-open transaction runs inside a SQL savepoint so a caught failure rolls back only the nested block and leaves the outer transaction healthy on PostgreSQL, MySQL, and SQLite.

## Current state

`Sharp.Data/Precedent.md` lists *"A savepoint. A `transaction` in another runs in the open one."* under `Left out`. Nested `Database.transaction(...)` calls execute directly in the outer transaction without issuing `SAVEPOINT`, so any PostgreSQL statement error poisons the outer transaction.

## Root cause

Nested `Database.transaction(...)` calls did not issue `SAVEPOINT` / `ROLLBACK TO SAVEPOINT` / `RELEASE SAVEPOINT`.

## Solution

Move savepoints out of `Left out` in `Sharp.Data/Precedent.md` and make nested `Database.transaction(...)` savepoint-backed across the whole transaction lifecycle (`Database`, `TransactionScope`, `Events`, and `TransactionParticipant` / `DbContext`), with zero new public API:

1. **Single owner (`Database` + `TransactionScope`):**
   - `Database` adds `protected virtual async void savepoint(string name)`, `releaseSavepoint(string name)`, and `rollbackToSavepoint(string name)` (defaulting to standard SQL `SAVEPOINT <name>`, `RELEASE SAVEPOINT <name>`, `ROLLBACK TO SAVEPOINT <name>`, supported identically by PostgreSQL, MySQL, and SQLite).
   - `TransactionScope` holds a monotonic `nextSavepoint` counter so sequential and nested savepoints (`sharp_sp_1`, `sharp_sp_2`, ...) never collide.
   - Outermost `Database.transaction(...)` keeps its existing `BEGIN` / `COMMIT` / `ROLLBACK` and `ATTEMPTS = 5` conflict-retry loop. Nested `Database.transaction(...)` never retries conflicts on its own; it rolls back its savepoint and rethrows so only the outermost transaction retries serialization/deadlock conflicts.
2. **Events scoped per savepoint (`Internal.holdEmits`):**
   - Each nested `Database.transaction(...)` opens a nested `Internal.holdEmits()` scope. On `RELEASE SAVEPOINT`, its held dispatches append to the parent scope (still waiting for outer commit); on `ROLLBACK TO SAVEPOINT`, `Internal.dropEmits` discards them so rolled-back nested work never fires events when the outer transaction commits.
3. **`TransactionParticipant` (`DbContext`) scoped per savepoint:**
   - `TransactionParticipant` checkpoints its pending `TransactionChanges` and tracked entity states when a nested savepoint opens, merges on `RELEASE SAVEPOINT`, and restores/discards them on `ROLLBACK TO SAVEPOINT` so `transactionCommitting` and `DbContext` never see rolled-back rows.
   - Because `DbContext.saveChanges()` already wraps its write in `this.database.transaction(...)`, catching a `SaveChangesError` (unique violation `23505`) inside an outer transaction automatically rolls back its savepoint and keeps PostgreSQL healthy.

## Ways

- **CURRENT (nested `transaction` runs directly in outer transaction):** Any caught SQL error aborts PostgreSQL with `SQLSTATE 25P02`. Rejected.
- **Shape A (SQL `SAVEPOINT` only, without scoping `holdEmits` or `TransactionParticipant`):** Fixes `SQLSTATE 25P02`, but events emitted or `DbContext` changes recorded inside a rolled-back nested transaction leak into the outer commit. Rejected.
- **Shape B (add a separate `Database.savepoint(...)` method):** Forces callers to know whether a transaction is already open and breaks composable helpers (including `DbContext.saveChanges()`) that call `Database.transaction(...)`. Rejected.
- **Shape C (nested `Database.transaction(...)` uses SQL `SAVEPOINT` with scoped `holdEmits` and `TransactionParticipant` checkpoints, picked):** Keeps one composable transaction API, fixes `25P02` on raw SQL and `DbContext.saveChanges()`, and keeps events and `DbContext` change tracking consistent with SQL rollback across PostgreSQL, MySQL, and SQLite.

## User's perspective

A developer wraps a fallible write (like an insert that may hit a unique constraint) in a nested `Database.transaction(...)` inside an outer transaction, catches the duplicate error, and continues the outer transaction normally.

## UX

```sharp
await db.transaction(async () => {
    await db.execute("INSERT INTO items (code) VALUES (?)", ["a"]);
    try {
        await db.transaction(async () => {
            await db.execute("INSERT INTO items (code) VALUES (?)", ["a"]);
        });
    } catch (DatabaseException) {
        // Savepoint rolled back; outer transaction stays healthy on PostgreSQL.
    }
    await db.execute("INSERT INTO items (code) VALUES (?)", ["b"]);
});
```

## Architecture

`Sharp.Data.Database` increments its per-connection transaction depth counter on entering `transaction(...)`. At `depth > 0`, it emits `SAVEPOINT sharp_sp_<depth>`, `RELEASE SAVEPOINT sharp_sp_<depth>` on success, and `ROLLBACK TO SAVEPOINT sharp_sp_<depth>` + `RELEASE SAVEPOINT sharp_sp_<depth>` on throw (PostgreSQL, MySQL, and SQLite all support standard SQL `SAVEPOINT` / `RELEASE SAVEPOINT` / `ROLLBACK TO SAVEPOINT`).

## Sharp.Data, `sharp/composer/library/Sharp/Data`

### Capabilities

```diff
  # Sharp.Data

  - A PHP# developer can store an app's objects in a database.
  - A PHP# developer can find stored objects by a condition the build checks.
  - A PHP# developer can load an object's related objects with it.
  - A PHP# developer can read a list one page at a time.
  - A PHP# developer can change several things together or not at all.
+ - A PHP# developer can recover from a caught statement error inside an open transaction via nested `Database.transaction` savepoints.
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

```diff
  Entity Framework Core 10, for `DbContext` and everything it reaches.
- - A savepoint. A `transaction` in another runs in the open one.
```

### API

```diff
  - Sharp.Data.Database.transaction
```

### Depends on

`Sharp.Data.Database` transaction lifecycle on PostgreSQL, MySQL, and SQLite.

## Related work

Updates `sharp/composer/library/Sharp/Data/Precedent.md` to move savepoints out of `Left out`.

## Overlaps

Owned by `sharp/composer/library/Sharp/Data`.

## Verification

1. Failing-first test `savepointKeepsTheTransactionAfterACaughtDuplicate` on PostgreSQL, MySQL, and SQLite:
   - Outer `transaction` inserts row `"a"`, nested `transaction` inserts duplicate `"a"` (throws constraint violation), outer catches it and inserts row `"b"`, outer commits.
   - Assert both `"a"` and `"b"` exist in the table and no `SQLSTATE 25P02` is thrown.
2. Nested savepoint rollback test: an inner `transaction` that writes row `"c"` and emits an event, then throws, rolls back `"c"`, drops the emitted event, and discards its `DbContext` `TransactionChanges` while keeping outer row `"a"`.
3. Caught `DbContext.saveChanges()` duplicate inside an outer `Database.transaction(...)` recovers cleanly on PostgreSQL without `SQLSTATE 25P02`.

## Done when

1. Nested `Database.transaction(...)` uses SQL savepoints with scoped `holdEmits` and `TransactionParticipant` checkpoints, and all three verification tests pass on PostgreSQL, MySQL, and SQLite.

## Revisions

- 1: First revision.
- 2: Shifted left across the whole `Database` / `TransactionScope` / `Events` / `DbContext` transaction architecture: added savepoint-scoped `Internal.holdEmits` (so rolled-back nested work never emits events on outer commit), `TransactionParticipant` savepoint checkpoints (so `DbContext` / `transactionCommitting` never see rolled-back changes), monotonic savepoint names on `TransactionScope`, and confirmed `DbContext.saveChanges()` becomes savepoint-safe automatically without retrying conflicts inside a savepoint.
