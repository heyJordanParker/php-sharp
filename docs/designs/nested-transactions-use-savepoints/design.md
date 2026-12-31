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

Move savepoints out of `Left out` in `Sharp.Data/Precedent.md` and implement savepoint-backed nested transactions directly in `Database.transaction(...)` (no new public method required):

1. Track nesting depth (`depth`) on the connection/session:
   - **`depth == 0` (outermost transaction):** Keep existing `BEGIN` / `COMMIT` / `ROLLBACK` behavior (including isolation level and conflict retry).
   - **`depth > 0` (nested transaction):**
     - Issue `SAVEPOINT sharp_sp_<depth>` before running the body.
     - On normal return, issue `RELEASE SAVEPOINT sharp_sp_<depth>`.
     - On any thrown exception, issue `ROLLBACK TO SAVEPOINT sharp_sp_<depth>` followed by `RELEASE SAVEPOINT sharp_sp_<depth>`, then rethrow the exception.
2. Because `ROLLBACK TO SAVEPOINT` restores PostgreSQL's transaction state to before the failed statement, the outer transaction can catch the exception and continue issuing queries and commit cleanly.

## Ways

- **CURRENT (nested `transaction` runs directly in outer transaction):** Any caught SQL error aborts PostgreSQL with `SQLSTATE 25P02`. Rejected.
- **Add a separate `Database.savepoint(...)` method:** Forces callers to know whether they are already inside a transaction and breaks composable helpers that call `Database.transaction(...)`. Rejected.
- **Nested `Database.transaction(...)` uses SQL `SAVEPOINT` automatically (picked):** Composable across helpers, zero new public API surface, matches Laravel `DB::transaction`, Django `transaction.atomic`, and EF Core savepoints across PostgreSQL, MySQL, and SQLite.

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
2. Nested savepoint rollback test: an inner `transaction` that writes row `"c"` then throws rolls back `"c"` while keeping outer row `"a"`.

## Done when

1. Nested `Database.transaction(...)` uses SQL savepoints and `savepointKeepsTheTransactionAfterACaughtDuplicate` passes on PostgreSQL, MySQL, and SQLite.

## Revisions

- 1: First revision.
