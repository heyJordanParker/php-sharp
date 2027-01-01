# Sharp.Data switches to Drizzle: stateless typed queries and explicit writes

## Request
> shape this & give me the best solution here - at ANY level of the system. I want a coherent & sensible system without random limitations that gets agents to write correct code, always
(2026-12-31)
> okay, this is fine but is this at the right level and is this the right SYSTEM precedent? shift left
(2026-12-31)
> okay, run /shapingproperly on the right level then
(2026-12-31)
> okay, review EVERY part of the system & design this completely
(2026-12-31)

Full 100-file and 31-capability inventory: `docs/designs/one-to-many-lists-save-their-changes/inventory.md`.
Cross-language writes, audit, and transaction-check code: `docs/designs/one-to-many-lists-save-their-changes/examples.md`.

## Related requests
`shaping.md`, `docs/designs/nested-transactions-use-savepoints/design.md` (lands first; this design removes `ContextSnapshot` on top of it), `docs/designs/many-to-many-and-checked-entity-lists/design.md`, `docs/designs/hashed-columns-read-back-and-verify-raw/design.md`.

## Problem
`DbContext`'s stateful change tracker causes recurring silent bugs: one-to-many `[InverseProperty]` list edits return 0 on `saveChanges()`, savepoints need `ContextSnapshot` (which cannot uninitialize `late` properties), many-to-many needed `detectLinks()`, and value-type `List<T>` fights mutable reference proxies.

## Why
Switching to Drizzle deletes 17 stateful tracker files (`DbContext.sharp` is 1,724 lines), fits value-type `List<T>` natively, makes `shelf.volumes.add(v)` a compile-time error, preserves before/after audit and transaction-commit checks without a tracker, and costs zero downstream app rewrites today.

## Goal
One coherent data layer with zero random limitations and zero hidden change-tracker bugs across PostgreSQL, MySQL, and SQLite.

## Current state
`DbContext.sharp` mixes stateful tracking with stateless SQL generation, codecs, and bulk ops. `project.rs` (`sharp migrations add`) scans `extends DbContext` and `rename.rs` scans `DbSet<T>`.

## Root cause
EF Core 10's stateful identity-map change tracker forced mutable graph diffing onto a language with value-type collections.

## Solution
Replace `DbContext`/`DbSet` with stateless typed query and write builders on `Database`, backed by `EntityCodec` and `EntityModel`:

```sharp
const shelf = await db.from<Shelf>().include(s => s.volumes).first();
const added = await db.insert(new Volume("Dune", shelf.id)).returningOne();
await db.update<Volume>().set(v => v.title, "Dune Messiah").filter(v => v.id == added.id).execute();
await db.deleteRow(added).execute();
await db.insert(new PostLabel(post.id, label.id)).execute();
```

1. **Files (`inventory.md`):** delete 18 tracker files, add 11 stateless files (`EntityCodec`, `TableQuery<T>`, `InsertBuilder<T>`, `UpdateBuilder<T>`, `DeleteBuilder<T>`, `RowWrite<T>`, `RowChange<T>`, `ChangeKind`, `DbStatement`, `DbStatementInterceptor`, `DbModel`), modify 16 `.sharp` + `Precedent.md`, keep 65 `.sharp` + `Capabilities.md`.
2. **Compile-time refusal (`entity_type.rs`):** `[InverseProperty]` and `[UsingEntity]` lists must be read-only `late List<T> { get; }` without `= []` (error: ``{written} is a loaded relation list. Declare it `late List<{element}> { get; }` (read-only); write rows through `Database.insert` and `Database.delete`.``). Because mutating `List<T>` methods take their receiver by `ref`, `method_call.rs:984` runs `property_assignment::analyze(..., PropertyWriteKind::Mutation)`, and `visibility/mod.rs` refuses the write (`IssueCode::InvalidPropertyWrite`), so `shelf.volumes.add(v)` fails at compile time: "Cannot initialize readonly property `Shelf.volumes` from within `Library`." A `late` get-only property is `readonly`, so the message is that of `report_readonly_write_scope_issue`, not of `report_get_only_write`. `[ForeignKey]` reference nullability must match its FK column.
3. **Cross-dialect `.returning()`:** PostgreSQL/SQLite use `RETURNING <cols>`. MySQL wraps `.returning()` in an implicit transaction using `LAST_INSERT_ID()` for auto-increment keys, caller key values in `WHERE pk IN (...)` for non-auto-increment `insertAll`, and `FOR UPDATE` + `SELECT` for `update`/`delete`.
4. **Before/after audit and transaction checks:** `DbStatement` carries `changes: List<RowChange<Object>>` (`before: T?`, `after: T?`). When interceptors are registered, `update`/`delete` capture old rows via one uniform `SELECT ... FOR UPDATE` (plain `SELECT` on SQLite) before the write across PostgreSQL 17, MySQL, and SQLite (zero extra query without interceptors). `TransactionScope` accumulates `RowChange`s per savepoint depth, coalescing by `(table, pk)` so insert + delete cancels out, and passes `TransactionChanges` to `DbTransactionInterceptor.committing(Database, TransactionChanges)`.
5. **Compiler & CLI:** `query_lambda.rs` retargets `DB_SET` to `TABLE_QUERY` and `Database.upsert`; `sharp-bridge/src/lower/mapping.rs` drops `lazy`; `project.rs` and `rename.rs` scan `[Table]` classes directly.

## What revision 7 left out
Each is how the code delivers a Capability revision 7 keeps.

### Global query filters are declared in a `DbModel`
Before:
```sharp
public class Shop : DbContext
{
    protected override void onModelCreating(ModelBuilder model) =>
        model.entity<Order>().hasQueryFilter(ShopFilter.Tenant, order => order.tenantId == this.tenant.id);
}
```
After:
```sharp
public class ShopModel : DbModel
{
    public ShopModel(private Tenant tenant) {}

    public void onModelCreating(ModelBuilder model) =>
        model.entity<Order>().hasQueryFilter(ShopFilter.Tenant, order => order.tenantId == this.tenant.id);
}
```
Each driver takes it as `model:`, and one model serves every driver, as EF Core's `UseModel` hands a model to its options.

### Bulk writes keep `fromSql`
Before: `await data.orders.fromSql("select * from orders where total > ?", [10]).executeDelete();`
After: `await db.delete<Order>().fromSql("select * from orders where total > ?", [10]).execute();`

### `SaveChangesError` stays
Before and after: a write that breaks a unique index or a foreign key throws `Sharp.Data.SaveChangesError`, with the same name, fields and message, so no app's `catch` changes. Any other refusal throws the driver's error.

### A rule that writes more rows is a `DbTransactionInterceptor`
Before: `SaveChangesInterceptor.savingChanges` added rows to its context, and `savedChanges` could save again, which ran it again.
After: `committing(database, changes)` writes through `database`, in the same transaction, and runs once.

## Ways
| Requirement | CURRENT | Complete EF Core 10 | Ecto | Drizzle |
| --- | --- | --- | --- | --- |
| Zero silent loss or surprise `removeAt` deletes | no | no | yes | yes |
| Natural fit for value-type `List<T>` | no | no | yes | yes |
| Zero `ContextSnapshot` / `late` rollback hazards | no | no | yes | yes |
| Familiar C#/TS-style syntax agents know cold | no | no | no | yes |
| All 31 `Capabilities.md` lines preserved | yes | yes | yes | yes |

## User's perspective
Plain value reads (`db.from<T>().include(...)`), explicit writes (`db.insert`/`update`/`delete`/`upsert` + `.returning()`), before/after audit via `DbStatementInterceptor` and `DbTransactionInterceptor`, and compile-time refusal of relation-list mutations.

## UX
See `examples.md` for side-by-side PHP#, TypeScript (Drizzle), C# (EF Core 10), and Rust (SQLx) write, audit, and transaction-check code.

## Architecture
Before: `App -> DbContext (tracker + identity + detectLinks) -> Database`; `project.rs`/`rename.rs` scan `DbContext`/`DbSet`.
After: `App -> Database (from/insert/update/delete/upsert/transaction) -> TableQuery/Builders -> EntityCodec + QueryWriter + RowChange/Interceptors`; `project.rs`/`rename.rs` scan `[Table]` directly.

Five questions:
1. Precedent: Drizzle ORM whole.
2. Module precedent: `Precedent.md` updates to Drizzle with deviations below.
3. First principles: one explicit write path per table; loaded relation lists are read-only projections.
4. Architecture supports this via `EntityCodec`, `TableQuery`, `RowChange`, and `[Table]` discovery.
5. One consistent call per action on `Database`.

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
- Drizzle ORM (stateless typed SQL, relational `include`, explicit `insert`/`update`/`delete`/`upsert`, nested savepoints, schema-diff migrations).
- Deviations:
  - MySQL `.returning()` (Drizzle gives MySQL only `$returningId()`): Sharp emulates full `.returning()` in an implicit transaction using `LAST_INSERT_ID()` for auto-increment keys, caller keys in `WHERE pk IN (...)` for non-auto-increment `insertAll`, and `FOR UPDATE` + `SELECT` for `update`/`delete`.
  - Schema attributes (`[Table]`/`[Key]`/`[ForeignKey]`/`[InverseProperty]`/`[UsingEntity]`/`[ToJson]`/`[Tag]`), global query filters, `DbStatementInterceptor`/`DbTransactionInterceptor` with `RowChange<T>`, `Cache`, `Locks`, PG `LISTEN/NOTIFY`.

### API
```diff
- Sharp.Data.DbContext
- Sharp.Data.DbSet
- Sharp.Data.EntityEntry
- Sharp.Data.PropertyEntry
- Sharp.Data.EntityState
- Sharp.Data.SaveChangesInterceptor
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
+ Sharp.Data.RowChange<T>
+ Sharp.Data.DbStatement
+ Sharp.Data.DbStatementInterceptor
+ Sharp.Data.DbTransactionInterceptor.committing(Database, TransactionChanges)
+ Sharp.Data.DbModel
+ Sharp.Data.ChangeKind
```

### Depends on
- `sharp/mago` analyzer (`entity_type.rs`, `query_lambda.rs`) and `sharp-bridge` (`lower/mapping.rs`).

## Related work
Decisions: none.
Designs: `shaping.md`, `inventory.md`, `examples.md`; `docs/designs/nested-transactions-use-savepoints/design.md` (lands first; this design removes `ContextSnapshot` on top of it); `docs/designs/many-to-many-and-checked-entity-lists/design.md`; `docs/designs/hashed-columns-read-back-and-verify-raw/design.md`; `docs/designs/a-static-lives-as-long-as-its-app/design.md`.
Other projects: downstream app repo has 0 code uses of `DbContext`/`DbSet`/`saveChanges`; its 6 design docs update separately.

## Overlaps
none

## Verification
- PG, MySQL, and SQLite tests in `sharp/composer/tests/Library/Data/` pass for 1:N, M:N, `.returning()` (including MySQL auto-increment + non-auto-increment `insertAll` + `[ComputedColumnSql]`), nested savepoints, `Hashed<string>`, `[ToJson]`, `[Tag]`, global filters, `DbStatementInterceptor` before/after audit rule, and `DbTransactionInterceptor` coalesced `TransactionChanges`.
- `cargo test --manifest-path sharp/mago/Cargo.toml` (including compile-time refusal of mutable `[InverseProperty]`/`[UsingEntity]` list and `shelf.volumes.add(v)`) and `DatabaseTests.sharp` pass; `sharp migrations add` scaffolds from `[Table]`; `sharp new` and frozen project build cleanly.

## Done when
- All 18 tracker files deleted and 11 added, per `inventory.md`; compiler, CLI, `docs/spec.md`, `Precedent.md`, and all 3-dialect tests pass.

## Revisions
- rev 8: Add `DbModel` for global query filters, `fromSql` on `update` and `delete`, and `SaveChangesError` kept, each with its before and after. Name where a rule that writes goes, and the message `add()` is refused with. Correct the file counts in `inventory.md`.
- rev 7: Cite `report_get_only_write` in `visibility/mod.rs` for PHP#'s get-only write refusal.
- rev 6: Cite exact analyzer rule refusing `shelf.volumes.add(v)` on `{ get; }` (`method_call.rs:984` `PropertyWriteKind::Mutation` -> `report_get_only_write`); use uniform `SELECT ... FOR UPDATE` (plain `SELECT` on SQLite) for interceptor before-rows on PostgreSQL 17, MySQL, and SQLite instead of PostgreSQL 18 `RETURNING OLD.*`.
- rev 5: Preserve `RowChange<T>` before/after values and coalesced `TransactionChanges` on `DbTransactionInterceptor.committing`; add compile-time read-only `late List<T> { get; }` check in `entity_type.rs`; fix 17/16/65/2 inventory counts and `Capabilities.md`; document MySQL `.returning()` deviation; add all 4 Architect quotes, savepoints-first order, and audit rule in `examples.md`.
- rev 4: Complete Drizzle redesign with `inventory.md` and `examples.md`.
- rev 1: Initial `detectLinks` patch design (superseded).
