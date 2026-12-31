# Many-to-many relations and compile-time checks for entity lists

## Request

Support EF Core 10 many-to-many skip-navigations and one-to-many by convention in `Sharp.Data`, and refuse unmapped entity `List<T>` properties at build time so no relation silently drops rows.

## Related requests

- `Sharp.Data` entity mapping in `lower/mapping.rs`, `DbContext`, and `sharp migrations add`.

## Problem

1. Declaring a many-to-many pair (`Post` with `List<Label> labels`, `Label` with `List<Post> posts`) or a one-to-many `List<Book> books` without `[InverseProperty]` passes `sharp build`, silently drops related rows on `saveChanges`, and throws `Post.labels is no relation.` at runtime on `include`.
2. `[InverseProperty]` does not validate at compile time that the named property exists and is a valid inverse navigation.

## Why

Silent data loss on save and runtime-only errors violate PHP#'s build-time guarantee, and real apps need standard EF Core 10 one-to-many and many-to-many relations without forcing boilerplate join entities for every pivot table.

## Goal

Every entity `List<T>` is either mapped cleanly at compile time (one-to-many by convention/inverse or many-to-many via join table) or refused by the build with an actionable error.

## Current state

`entity_mapping` in `lower/mapping.rs` only maps a `List<T>` when `[InverseProperty]` is present, silently skips all other entity lists, and never checks that `[InverseProperty]` points to a reference property. `Sharp.Data/Precedent.md` lists many-to-many under `Left out`.

## Root cause

`entity_mapping` treated unannotated entity lists as non-relations instead of resolving EF Core conventions or refusing unmapped lists, and omitted skip-navigation support.

## Solution

Follow Entity Framework Core 10's relation mapping rules:

1. **One-to-many by convention:** When entity `A` has `List<B>` and entity `B` has a single reference property of type `A` (or `A?`), map the one-to-many relation automatically without requiring `[InverseProperty]`.
2. **Many-to-many skip-navigations (moves out of `Left out` in `Sharp.Data/Precedent.md`):**
   - When entity `A` has `List<B>` and entity `B` has `List<A>` (and no single-reference inverse is named), map it as a many-to-many skip-navigation backed by a join table (default name: alphabetically ordered `<tableA>_<tableB>`, or explicit `[JoinTable("name")]` for existing tables, with composite primary key `(<fkA>, <fkB>)` and foreign keys to both tables).
   - `DbContext.include` loads the related `List<B>` through the join table.
   - `DbContext.saveChanges` inserts and deletes join-table rows as items are added to or removed from the list.
   - `sharp migrations add` generates the join table with composite primary key and foreign keys.
3. **Compile-time refusal of unmapped or ambiguous entity lists:**
   - If an entity declares `List<T>` where `T` is an entity class and neither one-to-many nor many-to-many resolves unambiguously (or `[InverseProperty]` names a missing/wrong-typed property), the build refuses it with a clear diagnostic instead of silently dropping data.

## Ways

- **CURRENT (silently skip unannotated entity lists):** Drops data on save and throws at runtime on `include`. Rejected.
- **Refuse many-to-many at compile time only (keep join-entity boilerplate):** Stops silent data loss, but forces every pivot table to become an explicit join class even when it carries no payload columns. Rejected.
- **EF Core 10 one-to-many convention + many-to-many skip-navigations + compile-time refusal of unmapped lists (picked):** Matches `Sharp.Data`'s EF Core 10 precedent, supports existing pivot tables via `[JoinTable]`, and makes silent relation drops impossible at compile time.

## User's perspective

A developer declares `List<Label> labels` on `Post` and `List<Post> posts` on `Label`, loads them with `include(p => p.labels)`, adds/removes links and calls `saveChanges`, and gets a compile error if an entity list cannot be mapped.

## UX

```sharp
internal class Post
{
    public int id { get; set; }
    public late List<Label> labels { get; set; }
}

internal class Label
{
    public int id { get; set; }
    public late List<Post> posts { get; set; }
}

const posts = await db.posts.include(p => p.labels).toList();
```

## Architecture

`lower/mapping.rs` resolves one-to-many by convention, resolves symmetric `List<T>` pairs as skip-navigations (recording join table and FK metadata in `EntityModel`), validates `[InverseProperty]`, and emits a compile error for any unmapped or ambiguous entity list. `DbContext` (`include` and `saveChanges`) and `sharp migrations add` read the skip-navigation metadata to query, mutate, and migrate join tables.

## Sharp.Data, `sharp/composer/library/Sharp/Data`

### Capabilities

```diff
  # Sharp.Data

  - A PHP# developer can store an app's objects in a database.
  - A PHP# developer can find stored objects by a condition the build checks.
  - A PHP# developer can load an object's related objects with it.
+ - A PHP# developer can define, load, and save many-to-many relations between entities, and the build refuses unmapped entity lists.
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

```diff
  Entity Framework Core 10, for `DbContext` and everything it reaches.
- - A relation of many to many. The table between is a class with two relations.
```

### API

```diff
  - Sharp.Data.DbContext
  - Sharp.Data.JoinTable
```

### Depends on

`lower/mapping.rs`, `Sharp.Data.DbContext`, `Sharp.Data.EntityModel`, and `sharp migrations add`.

## Related work

Updates `sharp/composer/library/Sharp/Data/Precedent.md` to move many-to-many out of `Left out`.

## Overlaps

Owned by `sharp/mago` (entity mapping lowering) and `sharp/composer/library/Sharp/Data`.

## Verification

1. Failing-first compile tests:
   - Unmapped entity `List<T>` (no matching inverse on `T`) is refused at build time.
   - Invalid `[InverseProperty]` pointing at a missing or wrong-typed property is refused at build time.
   - One-to-many `List<Book>` without `[InverseProperty]` maps by convention when `Book` has a single `Author` reference.
2. Failing-first runtime tests on PostgreSQL, MySQL, and SQLite:
   - `aManyToManyListLoads`: create `Post` and `Label`, link via `post.labels`, `saveChanges`, reload with `include(p => p.labels)`, verify links load, remove a link and save, verify link is removed.

## Done when

1. Compile-time checks refuse unmapped/invalid entity lists and map one-to-many by convention.
2. `aManyToManyListLoads` passes on PostgreSQL, MySQL, and SQLite.

## Revisions

- 1: First revision.
