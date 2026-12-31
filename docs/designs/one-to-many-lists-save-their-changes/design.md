# Sharp.Data switches to Drizzle: stateless typed queries and explicit writes

## Request
> okay, review EVERY part of the system & design this completely
(2026-12-31)

- All 100 files in `sharp/composer/library/Sharp/Data/`, all 31 lines of `Capabilities.md`, `sharp/mago`, `docs/spec.md`, `Precedent.md`, tests, and open designs are itemized in `docs/designs/one-to-many-lists-save-their-changes/inventory.md`.
- Cross-language code (PHP#, TypeScript Drizzle, C# EF Core 10, Rust SQLx) stands in `docs/designs/one-to-many-lists-save-their-changes/examples.md`.

## Related requests
- `docs/designs/one-to-many-lists-save-their-changes/shaping.md`, `docs/designs/nested-transactions-use-savepoints/design.md`, `docs/designs/many-to-many-and-checked-entity-lists/design.md`, `docs/designs/hashed-columns-read-back-and-verify-raw/design.md`.

## Problem
`Sharp.Data`'s stateful `DbContext` tracker causes recurring silent bugs: one-to-many `[InverseProperty]` list edits return 0 on `saveChanges()`, savepoints need `ContextSnapshot` (which cannot uninitialize `late` properties), many-to-many needed a `detectLinks()` sidecar, and value-type `List<T>` fights mutable reference proxies.

## Why
Switching to Drizzle deletes 18 stateful tracker files (including 1,724-line `DbContext.sharp`), fits value-type `List<T>` natively, turns silent tracker bugs into compile-time errors, and costs zero downstream app rewrites today.

## Goal
Give PHP# developers and AI agents one coherent data layer with zero random limitations and zero hidden change-tracker bugs across PostgreSQL, MySQL, and SQLite.

## Current state
`DbContext.sharp` mixes stateful change tracking with stateless SQL generation, codecs, and bulk ops (`executeUpdate`, `executeDelete`, `executeUpsert`, `include`, `fromSql`). `sharp migrations add` (`project.rs`) scans `extends DbContext` and `rename.rs` scans `DbSet<T>`.

## Root cause
Adopting EF Core 10's stateful identity-map change tracker forced mutable graph diffing onto a language with value-type collections and explicit attributes.

## Solution
Replace `DbContext` and `DbSet` with stateless typed query and write builders on `Database`, backed by `EntityCodec` and `EntityModel`:

```sharp
const shelf = await db.from<Shelf>().include(s => s.volumes).first();
const added = await db.insert(new Volume("Dune", shelf.id)).returningOne();
await db.update<Volume>().set(v => v.title, "Dune Messiah").filter(v => v.id == added.id).execute();
await db.deleteRow(added).execute();
await db.insert(new PostLabel(post.id, label.id)).execute();
```

1. **Delete 18 stateful tracker files** (`DbContext`, `DbSet`, `TrackedEntry`, `EntityEntry`, `PropertyEntry`, `EntityState`, `ContextSnapshot`, `ContextTransaction`, `SavePlan`, `Step`, `StepKind`, `Bind`, `PropertyValue`, `SaveChangesError`, `SaveChangesInterceptor`, `TransactionChanges`, `TransactionParticipant`, `Interceptor`).
2. **Add 7 stateless files** (`EntityCodec`, `TableQuery<T>`, `InsertBuilder<T>`, `UpdateBuilder<T>`, `DeleteBuilder<T>`, `DbStatement`, `DbStatementInterceptor`).
3. **Cross-dialect `.returning()`:** PostgreSQL and SQLite append `RETURNING <cols>`; MySQL wraps `.returning()` in an implicit transaction using `LAST_INSERT_ID()` / `FOR UPDATE` + `SELECT`.
4. **Savepoints & hooks:** Nested `Database.transaction(...)` runs SQL `SAVEPOINT sp_N` / `RELEASE` / `ROLLBACK TO` with zero `ContextSnapshot`. `DbStatementInterceptor.before(DbStatement)` / `after(DbStatement, int)` run around every explicit write; `DbTransactionInterceptor.committing(Database)` runs before outermost `COMMIT`.
5. **Compiler & CLI:** `entity_type.rs` drops `saveChanges` wording and enforces `late` without `= []` on entity lists plus matching FK nullability; `query_lambda.rs` retargets `DB_SET` to `TABLE_QUERY` and `Database.upsert`; `sharp-bridge/src/lower/mapping.rs` drops `lazy`; `project.rs` (`sharp migrations add`) and `rename.rs` scan `[Table]` classes directly instead of `DbContext`/`DbSet`.

## Ways
| Requirement | CURRENT | Complete EF Core 10 | Ecto | Drizzle (Picked) |
| --- | --- | --- | --- | --- |
| Zero silent loss or surprise `removeAt` deletes | no | no | yes | yes |
| Natural fit for value-type `List<T>` | no | no | yes | yes |
| Zero `ContextSnapshot` / `late` rollback hazards | no | no | yes | yes |
| Familiar C#/TS-style syntax agents know cold | no | no | no | yes |
| Covers all 31 `Capabilities.md` lines | yes | yes | yes | yes |

## User's perspective
Developers read plain values with `db.from<T>()` and `.include(...)`, write explicitly with `db.insert`/`update`/`delete`/`upsert` (with `.returning()` when needed), and nest `db.transaction(...)` with SQL savepoints. Every write maps 1:1 to SQL.

## UX
See `docs/designs/one-to-many-lists-save-their-changes/examples.md` for side-by-side PHP#, TypeScript (Drizzle), C# (EF Core 10), and Rust (SQLx) code.

## Architecture
Before: `App -> DbContext (tracker + identity + detectLinks) -> Database`; `project.rs`/`rename.rs` scan `DbContext`/`DbSet`.
After: `App -> Database (from/insert/update/delete/upsert/transaction + SAVEPOINT) -> TableQuery/Builders -> EntityCodec + QueryWriter + DbStatementInterceptor`; `project.rs`/`rename.rs` scan `[Table]` directly.

Five architecture questions:
1. Precedent: Drizzle ORM whole for stateless typed queries, explicit writes, `.returning()`, and savepoints.
2. Module precedent: `Sharp.Data/Precedent.md` updates to Drizzle with explicit deviations (attributes, global filters, hooks, `Cache`, `Locks`, PG `LISTEN/NOTIFY`).
3. First principles: each table row has one owner and one explicit write path; queries return plain values.
4. Architecture supports this cleanly via `EntityCodec` + `TableQuery` + `[Table]` discovery.
5. Every action has one consistent call on `Database` (`from<T>`, `insert`/`insertAll`, `update`/`updateRow`, `delete`/`deleteRow`, `upsert`, `transaction`, `readTransaction`).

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
- Drizzle ORM (stateless typed SQL, relational `include`, explicit `insert`/`update`/`delete`/`upsert` with `.returning()`, nested savepoints, schema-diff migrations).
- Deviations: `[Table]`/`[Key]`/`[ForeignKey]`/`[InverseProperty]`/`[UsingEntity]`/`[ToJson]`/`[Tag]` attributes; global query filters (`hasQueryFilter`), `DbStatementInterceptor`/`DbTransactionInterceptor`, `Cache`, `Locks`, PG `LISTEN/NOTIFY`.

### API
```diff
- Sharp.Data.DbContext
- Sharp.Data.DbSet
- Sharp.Data.EntityEntry
- Sharp.Data.PropertyEntry
- Sharp.Data.EntityState
- Sharp.Data.SaveChangesInterceptor
- Sharp.Data.TransactionChanges
+ Sharp.Data.Database.from<T>
+ Sharp.Data.Database.insert<T>
+ Sharp.Data.Database.insertAll<T>
+ Sharp.Data.Database.update<T>
+ Sharp.Data.Database.updateRow<T>
+ Sharp.Data.Database.delete<T>
+ Sharp.Data.Database.deleteRow<T>
+ Sharp.Data.Database.upsert<T>
+ Sharp.Data.TableQuery<T>
+ Sharp.Data.InsertBuilder<T>
+ Sharp.Data.UpdateBuilder<T>
+ Sharp.Data.DeleteBuilder<T>
+ Sharp.Data.DbStatement
+ Sharp.Data.DbStatementInterceptor
+ Sharp.Data.DbTransactionInterceptor.committing(Database)
```

### Depends on
- `sharp/mago` analyzer (`entity_type.rs`, `query_lambda.rs`) and `sharp-bridge` (`lower/mapping.rs`).

## Related work
Decisions: none.
Designs: `docs/designs/one-to-many-lists-save-their-changes/shaping.md`, `inventory.md`, `examples.md`, `docs/designs/nested-transactions-use-savepoints/design.md`, `docs/designs/many-to-many-and-checked-entity-lists/design.md`, `docs/designs/hashed-columns-read-back-and-verify-raw/design.md`, `docs/designs/a-static-lives-as-long-as-its-app/design.md`.
Other projects: downstream app repo has 0 code uses of `DbContext`/`DbSet`/`saveChanges`; its 6 design docs update separately.

## Overlaps
none

## Verification
- PG, MySQL, and SQLite tests in `sharp/composer/tests/Library/Data/` pass for 1:N, M:N, `.returning()` (including MySQL + `[ComputedColumnSql]`), nested savepoints, `Hashed<string>`, `[ToJson]`, `[Tag]`, global filters, and `DbStatementInterceptor`/`DbTransactionInterceptor`.
- `cargo test --manifest-path sharp/mago/Cargo.toml` and `sharp/language-tests/tests/Command/DatabaseTests.sharp` pass; `sharp migrations add` scaffolds from `[Table]`; `sharp new` and frozen project build cleanly.

## Done when
- All 18 tracker files deleted, 7 stateless files added, 15 modified per `inventory.md`; compiler, CLI, `docs/spec.md`, `Precedent.md`, and all 3-dialect tests pass.

## Revisions
- rev 2: Complete Drizzle redesign with 100-file inventory (`inventory.md`) and 4-language comparison (`examples.md`).
- rev 1: Initial `detectLinks` patch design (superseded).
