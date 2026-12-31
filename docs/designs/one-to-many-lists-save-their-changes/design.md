# A one-to-many list saves what the app adds to it and takes out of it

## Request

Adding a new item to a one-to-many list does not save it: `saveChanges` returns without an insert, and the row is lost.

## Related requests

- Many-to-many lists, `docs/designs/many-to-many-and-checked-entity-lists/design.md`, which made `DbContext` read many-to-many lists alone.

## Problem

A PHP# developer adds a `Volume` to a `Shelf`'s `[InverseProperty]` list and calls `saveChanges`. Nothing is written, and no error says so. A new `Shelf` with new `Volume`s in its list saves the shelf alone. A `Volume` in the list and in its own `DbSet` fails with `NOT NULL constraint failed: volumes.shelfId`, because nothing sets its `shelf`.

## Why

Adding to and taking from a parent's list is how Entity Framework Core code changes a one-to-many relation. Code written that way loses rows without a sign today.

## Goal

`saveChanges` writes every change the app made to a loaded or new one-to-many list, on PostgreSQL, MySQL and SQLite, as Entity Framework Core 10 does.

## Current state

The data lane's builder reproduced all four cases on all three databases. In `sharp/composer/library/Sharp/Data/DbContext.sharp`:

- `add` follows reference properties, and a list only when `list.through != null`, which is many-to-many alone (line 203).
- `detectLinks`, which `saveChanges` runs, skips every list with `through == null` (line 223).
- `include` and the end of `saveChanges` keep the stored items of many-to-many lists alone in `entry.links` (lines 424 and 1470), so a one-to-many list has nothing to compare with.

Taking an item out of a loaded one-to-many list changes nothing, by the same skip. That case is read from the code, not run.

## Root cause

The first `DbContext` found new entities through reference properties only, and filled a list only by `include`. Many-to-many added list reading for its own lists. `Precedent.md` names neither a deviation nor a left-out case for it, so the tracker differs from Entity Framework Core 10 by omission.

## Solution

`DbContext` tracks a one-to-many list as Entity Framework Core 10's `DetectChanges` tracks a collection navigation. No public API changes.

1. **Stored items.** `include` and the end of `saveChanges` keep the stored items of every list in `entry.links`, one-to-many as well as many-to-many.
2. **`add`** follows every list. A new parent's new items are added with it.
3. **`detectLinks` reads one-to-many lists.** For each tracked owner that is not deleted, and each one-to-many list it holds:
   - An item that is not among the stored items is added if untracked, and its inverse reference (`list.inverse`, found by `inverseOf`) is set to the owner. A tracked item that points at another owner moves, as its reference changes.
   - A stored item that is gone from the list is an orphan. When its inverse reference is nullable, that reference becomes `null` and the item is saved as changed. When it is not nullable, the item is deleted. This is Entity Framework Core 10's default: a required relation deletes the orphan, and an optional one sets null.
4. References and lists are read before the save plans its inserts, as today, so a parent is inserted before its items.

## Ways

- **Current (many-to-many lists alone):** loses rows without an error. Rejected.
- **Shape A (refuse at build time to add to a one-to-many list):** loses nothing, but takes away the way Entity Framework Core code changes a relation. Rejected.
- **Shape B (read added items, ignore removed ones):** saves new items, and still drops a removal without a sign. Rejected.
- **Shape C (track added and removed items, with Entity Framework Core 10's orphan rule, picked):** one way to change a relation, the Precedent's behavior whole, and no new API.

## User's perspective

A developer loads a shelf with its volumes, adds one, takes one out, and saves.

## UX

```sharp
const shelf = await data.shelves.include(s => s.volumes).first(s => s.id == 7);
shelf.volumes.add(new Volume("Dune"));
shelf.volumes.removeAt(0);
await data.saveChanges();
```

Today `saveChanges` returns `0`. After the change it returns `2`: one `INSERT` of `Dune` with `shelfId = 7`, and one `DELETE` of the volume taken out, since `Volume.shelf` is not nullable. With `Shelf? shelf`, the volume taken out is updated to `shelfId = NULL` instead.

## Architecture

All of it stays inside `DbContext`. `detectLinks` gets a one-to-many branch beside the many-to-many one, using the `EntityRelation` that `inverseOf` already returns, whose `isNullable` picks between setting null and deleting.

## Sharp.Data, `sharp/composer/library/Sharp/Data`

### Capabilities

No line changes. The first line covers this case, and works again for one-to-many lists.

```diff
  # Sharp.Data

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
```

### Precedent

No line changes. Entity Framework Core 10 already names this behavior.

### API

No call changes.

```diff
  - Sharp.Data.DbContext.saveChanges
```

### Depends on

Nothing new.

## Related work

None.

## Overlaps

Owned by `sharp/composer/library/Sharp/Data`.

## Verification

Each test runs on PostgreSQL, MySQL and SQLite, and fails first on the development branch:

1. `anItemAddedToALoadedListIsSaved`: `saveChanges` returns `1`, and the row reads back with its shelf.
2. `theItemsOfANewParentAreSaved`: `saveChanges` returns `2`.
3. `anItemWithItsReferenceSetIsSavedFromTheList`: returns `1`.
4. `anItemAlsoAddedToItsSetTakesTheParentOfItsList`: saves with `shelfId` set, with no `NOT NULL` error.
5. `anItemTakenOutOfARequiredListIsDeleted`: the row is gone.
6. `anItemTakenOutOfAnOptionalListLosesItsParent`: the row reads back with `shelfId` `NULL`.
7. `anItemMovedToAnotherListChangesItsParent`: the row reads back with the second shelf.

## Done when

All seven tests pass on the three databases, and every existing `Sharp.Data` test passes.

## Revisions

- 1: First revision.
