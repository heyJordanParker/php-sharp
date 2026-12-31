# Explicit many-to-many relations and build-time checks for all entity lists

## Request

Support explicit many-to-many skip-navigations in `Sharp.Data` and refuse every undeclared or invalid entity `List<T>` at build time so there is one explicit way to declare each relation and zero silent data loss.

## Related requests

- `Sharp.Data` entity mapping in `sharp/mago/crates/sharp-bridge/src/lower/mapping.rs`, `sharp/mago/crates/analyzer/src/expression/call/entity_type.rs`, `DbContext`, and `sharp migrations add`.

## Problem

1. Declaring an entity `List<T>` without `[InverseProperty]` (whether intended as one-to-many or many-to-many) passes `sharp build`, silently drops related rows on `saveChanges`, and throws `Post.labels is no relation.` at runtime on `include`.
2. `[InverseProperty]` does not validate at compile time that the named property exists and is a single-entity reference back to the declaring entity.
3. Relying on implicit "by convention" inference for inverse properties or join-table names creates hidden magic and multiple ways to write the same relation.

## Why

PHP# aims to make the correct way to write code the only way. Requiring an explicit attribute on every entity `List<T>` and checking every relation target at compile time eliminates silent drops and hidden conventions across the whole relation system.

## Goal

Every entity `List<T>` has exactly one explicit, compiler-checked declaration (`[InverseProperty]`, `[JoinTable]`, or `[ToJson]`), and any undeclared or invalid entity list is refused at build time with a message naming what to write.

## Current state

`entity_mapping` in `sharp/mago/crates/sharp-bridge/src/lower/mapping.rs` only maps a `List<T>` when `[InverseProperty]` is present and silently skips all other entity lists. `check_entity_type_argument` in `entity_type.rs` checks `[Table]`, keys, `[ToJson]`, and `[ForeignKey]`, but never checks `List<Entity>` or `[InverseProperty]`. `Sharp.Data/Precedent.md` lists many-to-many under `Left out`.

## Root cause

`check_entity_type_argument` omitted validation for entity `List<T>` properties and `[InverseProperty]` targets, and `Sharp.Data` lacked an explicit many-to-many mapping attribute.

## Solution

Adopt EF Core 10's skip-navigation model with PHP#'s explicit-declaration deviation (recorded in `Sharp.Data/Precedent.md`, matching how PHP# already uses explicit `[ToJson]` and `[ForeignKey]` attributes rather than implicit conventions):

1. **One explicit declaration for every `List<T>` where `T` is an entity (zero "by convention" guessing):**
   - **`[InverseProperty(nameof(Child.parent))]`** for one-to-many: `check_entity_type_argument` verifies that `Child.parent` exists on `Child` and is a single reference to the declaring entity (or nullable reference).
   - **`[UsingEntity(typeof(PostLabel))]`** for many-to-many skip-navigation (lifted verbatim from EF Core 10's `.UsingEntity<PostLabel>()`, matching how PHP# already lifts `ToJson()`, `HasComputedColumnSql()`, and `OnDelete()` into `[ToJson]`, `[ComputedColumnSql]`, and `[OnDelete]`, and moving many-to-many out of `Left out` in `Sharp.Data/Precedent.md`): points to the join entity class `PostLabel`, which is the single source of truth for `[Table("post_labels")]`, `[Column]`, `[ForeignKey]`, `[OnDelete]`, and `[Index]` using existing `Sharp.Data` attributes. The build verifies `PostLabel` is a `[Table]` entity holding references to both `Post` and `Label`. `DbContext.include`, `saveChanges`, and `sharp migrations add` load, insert/delete, and migrate through `PostLabel`.
   - **`[ToJson]`** for JSON-serialized list columns.
   - **No attribute (or conflicting attributes) on `List<Entity>`:** refused at build time with an error naming `[InverseProperty]`, `[UsingEntity]`, or `[ToJson]`.
2. **Whole relation system check in `entity_type.rs`:**
   - Every `[ForeignKey]` (existing) and every `List<Entity>` / `[InverseProperty]` / `[UsingEntity]` (new) is validated in `check_entity_type_argument`, so no relation can pass `sharp build` and fail at runtime on `include` or silently drop rows on `saveChanges`.

## Ways

- **CURRENT (silently skip unannotated entity lists):** Drops data on save and throws at runtime on `include`. Rejected.
- **Shape A (EF Core implicit "by convention" for one-to-many and alphabetical join-table names):** Works without attributes, but introduces hidden naming conventions and two ways to write the same relation. Rejected.
- **Shape B (`[JoinTable("post_labels")]`):** JPA/Hibernate name (not EF Core 10), duplicates the table name on both classes, and cannot express custom FK column names, `[OnDelete]`, or indexes without inventing more JPA attributes. Rejected.
- **Shape C (`[UsingEntity(typeof(PostLabel))]` + `[InverseProperty]` + `[ToJson]`, with compile-time refusal of every undeclared or invalid entity list, picked):** Verbatim EF Core 10 precedent, single source of truth (`PostLabel` uses existing `[Table]`, `[ForeignKey]`, `[Column]`, `[OnDelete]`, `[Index]` attributes), zero "by convention" magic, and full compile-time verification.

## User's perspective

A developer declares `[UsingEntity(typeof(PostLabel))]` on `Post.labels` (and optionally `Label.posts`), loads them with `include(p => p.labels)`, adds/removes links and calls `saveChanges`, and gets an immediate build error telling them what to write if they forget the attribute or point at an invalid type/property.

## UX

```sharp
[Table("post_labels")]
internal class PostLabel
{
    public int postId { get; set; }
    [ForeignKey(nameof(postId))]
    public late Post post { get; set; }

    public int labelId { get; set; }
    [ForeignKey(nameof(labelId))]
    public late Label label { get; set; }
}

internal class Post
{
    public int id { get; set; }

    [UsingEntity(typeof(PostLabel))]
    public late List<Label> labels { get; set; }
}

const posts = await db.posts.include(p => p.labels).toList();
```

## Architecture

`sharp/mago/crates/analyzer/src/expression/call/entity_type.rs` validates every `List<Entity>`, `[InverseProperty]`, and `[UsingEntity]` at compile time. `sharp/mago/crates/sharp-bridge/src/lower/mapping.rs` emits explicit skip-navigation metadata for `[UsingEntity]` lists into `__sharpMapping()`, reading table and FK column names from the referenced join entity. `DbContext` (`include` and `saveChanges`) and `sharp migrations add` consume that metadata.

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
  - Sharp.Data.UsingEntity
```

### Depends on

`lower/mapping.rs`, `Sharp.Data.DbContext`, `Sharp.Data.EntityModel`, and `sharp migrations add`.

## Related work

Updates `sharp/composer/library/Sharp/Data/Precedent.md` to move many-to-many out of `Left out`.

## Overlaps

Owned by `sharp/mago` (entity mapping lowering) and `sharp/composer/library/Sharp/Data`.

## Verification

1. Failing-first compile tests:
   - Unannotated entity `List<T>` (both one-to-many without `[InverseProperty]` and many-to-many without `[UsingEntity]`) is refused at build time with a message naming `[InverseProperty]`, `[UsingEntity]`, or `[ToJson]`.
   - Invalid `[InverseProperty]` pointing at a missing or non-reference property (including another `List<T>`) is refused at build time.
   - Invalid `[UsingEntity]` pointing at a class that is not a `[Table]` entity or lacks foreign keys to both sides is refused at build time.
2. Failing-first runtime tests on PostgreSQL, MySQL, and SQLite:
   - `aManyToManyListLoads`: create `Post` and `Label` with `[UsingEntity(typeof(PostLabel))]`, link via `post.labels`, `saveChanges`, reload with `include(p => p.labels)`, verify links load, remove a link and save, verify link is removed.

## Done when

1. Compile-time checks in `entity_type.rs` refuse every unannotated or invalid entity list (zero "by convention" inference).
2. `aManyToManyListLoads` passes on PostgreSQL, MySQL, and SQLite.

## Revisions

- 1: First revision.
- 2: Removed all "by convention" inference (both one-to-many and implicit alphabetical join-table names); every entity `List<T>` must explicitly declare `[InverseProperty]`, `[JoinTable("name")]`, or `[ToJson]`, validated across the whole relation system in `entity_type.rs`.
- 3: Replaced JPA-style `[JoinTable("name")]` with EF Core 10's `[UsingEntity(typeof(JoinEntity))]` so the join entity is the single source of truth for `[Table]`, `[ForeignKey]`, `[Column]`, `[OnDelete]`, and `[Index]`, matching `[ToJson]`, `[ComputedColumnSql]`, and `[OnDelete]`.
