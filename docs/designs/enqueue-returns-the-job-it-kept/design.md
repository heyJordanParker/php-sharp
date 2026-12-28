# Enqueue returns the job it kept

## Request

> ## One internal change worth making
> sure that too
> <cite>the language owner, 12-28</cite>

"The internal change" is that `Jobs.storeUnique` decides once under the producer lock and returns the matching ID it saw, or the ID it inserted. This design does that.

> Continue the independent JobId correctness fix.
> <cite>the language owner's direction, relayed by an agent, 12-28</cite>

The same direction dropped a new uniqueness mode, `UniqueUntil.Start`, which is not in this design. `[UniqueFor(seconds)]` keeps its behavior.

## Related requests

none

## Problem

A developer enqueues an event that carries `[Sharp.Jobs.UniqueFor(seconds)]` and keeps the `JobId` that `Jobs.enqueue` returns, to chain a job after it with `continueWith`. When a matching `queued` or `running` row exists, that ID should name it. On PostgreSQL and MySQL, a worker that finishes the row at the wrong moment makes `enqueue` return `JobId(0)`, which names no job. No project has reported it yet; an agent found it reading the code.

## Why

A `JobId` that `enqueue` returns always names a real job, so `continueWith(job, id)` chains onto the right one.

## Goal

none

## Current state

`Jobs.storeUnique` decides in one statement and looks up the ID in a second:

```sharp
const id = await this.insert(`INSERT INTO sharp_jobs (...) SELECT ... WHERE NOT EXISTS (SELECT 1 FROM sharp_jobs WHERE ${pending})`, ...);
return id != 0 ? id : global.intval(await this.database.scalar(`SELECT MIN(id) FROM sharp_jobs WHERE ${pending}`, ...));
```

## Root cause

The choice to find the kept row with a second `SELECT MIN(id)` after the conditional `INSERT`. On PostgreSQL and MySQL each statement reads committed rows anew. The producer lock (`pg_advisory_xact_lock`, `GET_LOCK`) keeps other producers out, and no worker. A worker that deletes the row between the two statements leaves `MIN(id)` with nothing to find, and `intval(null)` is 0.

On SQLite the `INSERT` takes the one write lock even when it inserts nothing, and holds it to commit, so no worker writes between the two statements.

## Solution

`storeUnique` reads the row it decides on first, under a lock it holds until commit, and returns that row's ID, or inserts and returns the new ID.

## Ways

| What is wanted | CURRENT | A: lock the row, then insert | B: one unique index |
|---|---|---|---|
| `enqueue` returns the ID of the row it kept | no | yes | yes |
| `[UniqueFor(seconds)]` keeps its window and behavior | yes | yes | no |
| No schema change | yes | yes | no |
| A row stored inside an outer transaction commits or rolls back with it | yes | yes | yes |

B needs a unique index on event and payload, and a window in seconds can't be a unique index: an older row of the same payload must stay while a new one is stored. A is picked.

## User's perspective

The developer gets a real ID every time. Nothing they write changes.

## UX

```sharp
const first = await this.jobs.enqueue(new StylesheetChanged(site));   // JobId(41)
const second = await this.jobs.enqueue(new StylesheetChanged(site));  // JobId(41)
```

Today `second` is `JobId(0)` when a worker finishes job 41 between the two statements. After the change it is 41, and a worker that finishes 41 waits for the second `enqueue` to commit. No UX.md changes.

## Architecture

```mermaid
flowchart TB
  enqueue["Jobs.enqueue"] --> store["Jobs.store: producer lock"]
  store --> unique["Jobs.storeUnique"]
  unique -->|PostgreSQL, MySQL| read["SELECT id ... ORDER BY id LIMIT 1 FOR UPDATE, then INSERT if none"]
  unique -->|SQLite| write["conditional INSERT, then SELECT id ... ORDER BY id LIMIT 1 if none"]
  read --> id["JobId of the kept or new row"]
  write --> id
```

- PostgreSQL and MySQL: `SELECT id FROM sharp_jobs WHERE ${pending} ORDER BY id LIMIT 1 FOR UPDATE` comes first. A found row's ID is returned, and the row lock makes a worker's `DELETE` or `UPDATE` of it wait for the producer's commit. With none found, a plain `INSERT` stores the job.
- SQLite: the conditional `INSERT` stays first, because a `SELECT` takes no write lock, and two producers that both read first fail with `SQLITE_BUSY` on the insert. With nothing inserted, `SELECT id ... ORDER BY id LIMIT 1` reads under the write lock the `INSERT` holds.
- `MIN(id)` goes. The producer locks, the table, `[UniqueFor(seconds)]` and `JobId` stay.

The rule in both branches is one: take the lock that stops a worker before the statement that decides.

1. It copies `Jobs.storeContinuation` in the same file, which reads its parent row with `FOR UPDATE` (none on SQLite) before it inserts, and Hangfire's SQL storage, which `Sharp.Jobs` follows.
2. Yes: the standard library's Precedent, .NET and Rust, is untouched.
3. One fact: whether a pending row of the event and payload exists. It is read once, and the ID returned is the ID of that read.
4. Yes: the producer lock and the row lock exist today. Only the order of the statements changes.
5. `enqueue` stays the one call.

No data, files or Decisions are added.

### Breadboard

none

## Standard library, `sharp/composer/library/Sharp`

### Capabilities

The folder has no Capabilities.md. `docs/spec.md`'s Jobs section changes:

```diff
-The check and the insert run in one transaction that holds a lock on the event and its payload, so two workers that enqueue one payload at once store one row:
+The check and the insert run in one transaction that holds a lock on the event and its payload, so two workers that enqueue one payload at once store one row, and `enqueue` returns the ID of the row it stored or of the matching row it found:
```

### Precedent

.NET's base class library and Rust's standard library, from `Precedent.md`. No deviation.

### API

The folder has no Module.md. `Jobs.enqueue(event)` keeps its signature. No call changes.

### Depends on

`Sharp.Data` (`Database`, `PostgresDatabase`, `SystemMySqlDatabase`, `SystemSqliteDatabase`), unchanged.

## Related work

Decisions: none
Designs: none
Other projects: none

## Overlaps

none

## Verification

Tests in `sharp/composer/tests/Library/Jobs/JobsTests.sharp`, each on SQLite, PostgreSQL and MySQL:

1. Two producers enqueue one payload at once: one row, and both get its ID.
2. A worker claims the row, then a producer enqueues: it gets the running row's ID.
3. A producer holds the row inside its transaction while a worker finishes it: the worker waits, and the producer gets the row's ID, never 0.
4. A retried row, queued again with attempts above 0, inside the window: the producer gets its ID.
5. A row older than `seconds`: the producer stores a new job and gets its ID.
6. Enqueue inside an outer `Database.transaction` that commits, then one that rolls back: the row commits with it or is gone, and MySQL keeps the protection through the outer commit.

## Done when

- The six tests pass on all three databases in the land run.
- `docs/spec.md`'s Jobs section says what `enqueue` returns.

## Revisions

rev1: first revision. The new uniqueness mode was dropped by the language owner's direction before it was designed.
