# Enqueue returns the job it kept

## Request

> ## One internal change worth making
> sure that too
> <cite>the language owner, 12-28</cite>

The change is that `Jobs.storeUnique` decides once under the producer lock and returns the matching ID it saw, or the ID it inserted.

> Continue the independent JobId correctness fix.
> <cite>the language owner's direction, relayed by an agent, 12-28</cite>

The same direction dropped `UniqueUntil.Start`, which is not in this design.

## Related requests

none

## Problem

A developer enqueues an event that carries `[UniqueFor(seconds)]` inside their own ReadCommitted `Database.transaction`, and keeps the `JobId` to chain a job with `continueWith`. A spike ran the real `Jobs.enqueue` on PostgreSQL 17 and MySQL 8.4:

- A worker that finishes the matching row while `enqueue` runs makes it return `JobId(0)`, which names no job, on both databases.
- On MySQL, two producers of one payload store 2 rows.

A plain `enqueue`, in its own Serializable transaction, shows neither.

## Why

A `JobId` from `enqueue` always names a real job, and `[UniqueFor]` stores one row per payload in every transaction a developer opens.

## Goal

none

## Current state

`Jobs.store` takes MySQL's `GET_LOCK` around its own `Database.transaction(() => this.storeUnique(...))` and runs `RELEASE_LOCK` in `finally`. `storeUnique` runs a conditional `INSERT ... WHERE NOT EXISTS`, and when it inserts nothing, looks the ID up with `SELECT MIN(id)`. Inside an open transaction, `Database.transaction` joins it, so the row commits with the outer one.

## Root cause

The decision that `storeUnique`'s lock and read last as long as its own call, while the row it stores lasts until the outermost transaction ends.

- At ReadCommitted, `SELECT MIN(id)` reads the newest committed rows, so a worker's `DELETE` between the two statements leaves nothing, and `intval(null)` is 0. At Serializable, PostgreSQL's snapshot still shows the row and MySQL's shared locks make the worker wait.
- MySQL's `GET_LOCK` belongs to the connection, and `Jobs.store` releases it before the outer commit, so a second producer, which can't see the first one's uncommitted row, inserts its own. `docs/spec.md` already says it is "released after the commit", so this is a fault of the build. PostgreSQL's `pg_advisory_xact_lock` lasts to the end already.

SQLite's `INSERT` holds its write lock to commit, so neither fault exists there.

## Solution

Every lock that guards the stored row lasts until the outermost transaction ends: `storeUnique` locks the matching row before it decides, and `Sharp.Data` holds the producer lock to the end.

## Ways

| What is wanted | CURRENT | A: row lock first, lock to the end | B: unique index |
|---|---|---|---|
| A real ID at every isolation | no | yes | yes |
| One row per payload in an outer ReadCommitted on MySQL | no | yes | yes |
| `[UniqueFor(seconds)]` keeps its window | yes | yes | no |
| No schema change | yes | yes | no |

A window in seconds can't be a unique index. A is picked.

## User's perspective

The developer gets a real ID and one row per payload in any transaction. Nothing they write changes.

## UX

```sharp
await this.database.transaction(async () => {
    const first = await this.jobs.enqueue(new StylesheetChanged(site));   // JobId(41)
    const second = await this.jobs.enqueue(new StylesheetChanged(site));  // JobId(41)
}, IsolationLevel.ReadCommitted);
```

Today `second` is `JobId(0)` when a worker finishes 41 in between, and on MySQL another request stores a second row. After the change `second` is 41, the worker waits for the outer commit, and the other request waits for the lock and gets 41. No UX.md changes.

## Architecture

```mermaid
flowchart TB
  store["Jobs.store"] --> tx["Database.transaction, joins an open one"]
  tx --> unique["Jobs.storeUnique"]
  unique --> lock["Sharp.TransactionLock.hold(database, key)"]
  lock -->|PostgreSQL| xact["pg_advisory_xact_lock"]
  lock -->|MySQL| get["GET_LOCK, released after the outermost commit or rollback"]
  lock -->|SQLite| none["nothing"]
  unique -->|PostgreSQL, MySQL| read["SELECT id ... ORDER BY id LIMIT 1 FOR UPDATE, INSERT if none"]
  unique -->|SQLite| write["conditional INSERT, SELECT id ... LIMIT 1 if none"]
```

- `Sharp.TransactionLock.hold(database, key)` is a new internal call, in `Sharp` because `internal` reaches only its namespace and those below, and both `Sharp.Jobs` and `Sharp.Data` use it. `Database` takes the lock, on MySQL with `GET_LOCK(key, 30)`, keeps the key on the outermost transaction, and runs `RELEASE_LOCK` for each key after commit or rollback.
- `Jobs.store` loses its MySQL branch. How MySQL's lock lasts to the end lives in `Sharp.Data`, which owns transactions.
- PostgreSQL and MySQL: `FOR UPDATE` reads the newest committed row at every isolation and locks it, so a worker's `DELETE` waits for the outermost commit. At Serializable, a row deleted after the snapshot fails PostgreSQL's `FOR UPDATE` with 40001, and `Database.transaction` runs it again, which stores a new job.
- SQLite keeps the `INSERT` first, because a `SELECT` takes no write lock.
- `MIN(id)` goes.

1. The lock copies SQL Server's `sp_getapplock` with `@LockOwner = 'Transaction'`, as Hangfire's SQL Server storage takes it. The row read copies `Jobs.storeContinuation`, which reads its parent `FOR UPDATE` before it inserts.
2. Yes.
3. Two facts, each read once: the pending row, under its row lock, and the keys the outermost transaction holds, on its `TransactionLock`.
4. Yes: the locks exist today, and `store`'s second branch goes.
5. `enqueue` stays the one call, and `TransactionLock.hold` the one lock that lasts a transaction.

No data, files or Decisions are added.

### Breadboard

none

## Standard library jobs, `sharp/composer/library/Sharp/Jobs`

### Capabilities

No Capabilities.md. `docs/spec.md`'s Jobs section changes:

```diff
-The check and the insert run in one transaction that holds a lock on the event and its payload, so two workers that enqueue one payload at once store one row:
+The check and the insert run in one transaction that holds a lock on the event and its payload until the outermost transaction ends, so two workers that enqueue one payload at once store one row, and `enqueue` returns the ID of the row it stored or found:
```

### Precedent

.NET and Rust, from `Precedent.md`. No deviation.

### API

No Module.md. `Jobs.enqueue(event)` keeps its signature.

### Depends on

`Sharp.Data`, and the new internal `Sharp.TransactionLock`.

## Standard library data, `sharp/composer/library/Sharp/Data`

### Capabilities

Unchanged:

- A PHP# developer can store an app's objects in a database.
- A PHP# developer can find stored objects by a condition the build checks.
- A PHP# developer can load an object's related objects with it.
- A PHP# developer can read a list one page at a time.
- A PHP# developer can change several things together or not at all.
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

### Precedent

Entity Framework Core 10. No deviation.

### API

No Module.md, and no public call changes. Added: `Sharp.TransactionLock`, internal, with `static async bool hold(Database database, string key)`.

### Depends on

unchanged

## Related work

Decisions: none
Designs: none
Other projects: none

## Overlaps

none

## Verification

Tests in `sharp/composer/tests/Library/Jobs/JobsTests.sharp`, on SQLite, PostgreSQL and MySQL, ordered by a second client holding a lock the producer waits on:

1. Two producers of one payload: one row, both get its ID.
2. A worker claims the row, then a producer enqueues: the running row's ID.
3. A producer in an outer ReadCommitted transaction while a worker finishes the row: the worker waits for the outer commit, the producer gets the ID, never 0.
4. A retried row inside the window: its ID.
5. A row older than `seconds`: a new job and its ID.
6. Two producers, each in an outer ReadCommitted transaction: one row, both get its ID. One that rolls back: its row is gone and the lock released.

## Done when

- The six tests pass on all three databases in the land run.
- `docs/spec.md`'s Jobs section says what `enqueue` returns and how long its lock lasts.

## Revisions

rev2: the spike showed a plain `enqueue` never returns 0, while an outer ReadCommitted returns 0 on both databases and stores two rows on MySQL. The root cause names both, and `TransactionLock.hold` holds the lock to the end.
rev1: first revision.
