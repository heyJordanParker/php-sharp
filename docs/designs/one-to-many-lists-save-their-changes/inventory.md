# Sharp.Data Drizzle Migration Inventory (Every File, Capability, Compiler Hook, Doc, and Test)

## 1. All 100 Files in `sharp/composer/library/Sharp/Data/`

Summary: **65 KEEP**, **16 MODIFY**, **17 DELETE**, **2 MD** (`Precedent.md` modified, `Capabilities.md` kept unchanged) = **100 files**, plus **8 NEW** stateless files.

### Deleted files (17 — stateful EF Core change tracker removed)
1. `Bind.sharp` — DELETE: late-bound PK links inside `DbContext.saveChanges` `SavePlan`.
2. `ContextSnapshot.sharp` — DELETE: clones/restores `DbContext` tracked entries on rollback (removed on top of savepoints).
3. `ContextTransaction.sharp` — DELETE: `TransactionParticipant` bridging `DbContext` to `Database.transaction`.
4. `DbContext.sharp` — DELETE: 1,724-line EF Core change tracker; stateless codecs/queries/writes move to `EntityCodec`, `TableQuery`, and `Database`.
5. `DbSet.sharp` — DELETE: replaced by stateless `TableQuery<T>`.
6. `EntityEntry.sharp` — DELETE: EF Core change-tracker entry (`EntityState`, `reload`, `PropertyEntry`).
7. `EntityState.sharp` — DELETE: EF Core change-tracker enum (`Added`/`Unchanged`/`Modified`/`Deleted`).
8. `Interceptor.sharp` — DELETE: marker interface used only by `SaveChangesInterceptor` / `DbTransactionInterceptor`.
9. `PropertyEntry.sharp` — DELETE: change-tracker per-property wrapper; replaced by `RowChange<T>` (`before` and `after` rows).
10. `PropertyValue.sharp` — DELETE: property snapshot entry used only by `ContextSnapshot`.
11. `SaveChangesError.sharp` — DELETE: EF Core `saveChanges` exception.
12. `SaveChangesInterceptor.sharp` — DELETE: replaced by `DbStatementInterceptor`.
13. `SavePlan.sharp` — DELETE: topological insert/update/delete plan builder used only by `DbContext.saveChanges`.
14. `Step.sharp` — DELETE: single tracked write step inside `SavePlan`.
15. `StepKind.sharp` — DELETE: `Insert`/`Update`/`Delete` enum used only by `Step`.
16. `TrackedEntry.sharp` — DELETE: change-tracker entry (`original`, `current`, `state`, `links`, `isLink`).
17. `TransactionParticipant.sharp` — DELETE: internal interface implemented only by `ContextTransaction`.

### Modified files (16 `.sharp` + 1 `.md` modified + 1 `.md` unchanged)
1. `ColumnDefinition.sharp` — MODIFY: replace `DbContext.isHashed()` with `EntityCodec.isHashed()`.
2. `Database.sharp` — MODIFY: add `from<T>()`, `insert<T>(T)`, `insertAll<T>(List<T>)`, `update<T>()`, `updateRow<T>(T)`, `delete<T>()`, `deleteRow<T>(T)`, `upsert<T>(...)`, `DbStatementInterceptor` / `DbTransactionInterceptor` dispatch, and remove `TransactionParticipant` / `SaveChangesError` coupling (building on top of landed SQL `SAVEPOINT` support).
3. `DbTransactionInterceptor.sharp` — MODIFY: `committing(Database, TransactionChanges)` receiving the transaction's coalesced `RowChange<T>` list (insert + delete of the same `(table, pk)` cancels out).
4. `EntityModel.sharp` — MODIFY: replace `DbContext.shortName()` with `EntityCodec.shortName()`.
5. `MigrationsScaffolder.sharp` — MODIFY: accept `List<Class<Object>> entities` (`[Table]` classes) instead of `DbContext` subclasses.
6. `ModelBuilder.sharp` — MODIFY: hold global query filters (`hasQueryFilter`) on `Database`/model config without static per-`DbContext`-class cache.
7. `ModelSchema.sharp` — MODIFY: discover `[Table]` classes directly instead of scanning `DbSet<T>` properties on `DbContext`; replace `DbContext.columnOf()` with `EntityCodec.columnOf()`.
8. `Query.sharp` — MODIFY: update `"DbSet.…"` error messages to `"TableQuery.…"`; support `RETURNING` clause generation.
9. `QueryFilter.sharp` — MODIFY: bind filter closures without requiring a `DbContext` instance.
10. `QueryWriter.sharp` — MODIFY: take stateless `Dialect`, `EntityModel` resolver, and active filters instead of `DbContext`.
11. `TransactionChanges.sharp` — MODIFY: hold coalesced `List<RowChange<Object>>` (with `entries<T>(): List<RowChange<T>>`) accumulated from executed statements in `TransactionScope`, rolled back cleanly on nested savepoint rollback.
12. `TransactionScope.sharp` — MODIFY: store statement-level `RowChange` checkpoints per savepoint depth; remove `TransactionParticipant` list.
13. `UpsertUpdateBuilder.sharp` — MODIFY: rename `"DbSet.executeUpsert: ..."` messages to `"Database.upsert: ..."`.
14. `SystemMySqlDatabase.sharp` — MODIFY: pass `DbStatementInterceptor` and `DbTransactionInterceptor` lists to `Database` base constructor.
15. `SystemPostgresDatabase.sharp` — MODIFY: pass `DbStatementInterceptor` and `DbTransactionInterceptor` lists to `Database` base constructor.
16. `SystemSqliteDatabase.sharp` — MODIFY: pass `DbStatementInterceptor` and `DbTransactionInterceptor` lists to `Database` base constructor.
17. `Precedent.md` — MODIFY: switch Precedent from Entity Framework Core 10 to Drizzle ORM, listing each Sharp deviation explicitly (including MySQL `.returning()` emulation and `insertAll` non-auto-increment key rule).
18. `Capabilities.md` — KEEP UNCHANGED: all 31 capability lines hold with zero capability loss.

### Kept unchanged (65 `.sharp` files)
`Cache.sharp`, `Clause.sharp`, `Column.sharp`, `ColumnCase.sharp`, `ColumnField.sharp`, `ColumnKind.sharp`, `ComputedColumnSql.sharp`, `Conflict.sharp`, `DatabaseTurn.sharp`, `DbConnectionInterceptor.sharp`, `DeleteBehavior.sharp`, `Dialect.sharp`, `DriverConnection.sharp`, `EntityColumn.sharp`, `EntityLink.sharp`, `EntityList.sharp`, `EntityProperty.sharp`, `EntityRelation.sharp`, `EntityTypeBuilder.sharp`, `Expression.sharp`, `ForeignKey.sharp`, `HeldDispatches.sharp`, `IncludeJoin.sharp`, `Index.sharp`, `InverseProperty.sharp`, `IsolationLevel.sharp`, `Key.sharp`, `LockTakenError.sharp`, `Locks.sharp`, `MaxLength.sharp`, `MigrateOptions.sharp`, `Migration.sharp`, `MigrationBuilder.sharp`, `MigrationChanges.sharp`, `MigrationSource.sharp`, `Migrations.sharp`, `ModelTable.sharp`, `NotMapped.sharp`, `Notification.sharp`, `OnDelete.sharp`, `OperationKind.sharp`, `Page.sharp`, `PostgresDatabase.sharp`, `PrimaryKey.sharp`, `QueryTemplate.sharp`, `QueryText.sharp`, `RedisCache.sharp`, `RedisConnection.sharp`, `RedisLocks.sharp`, `ReferentialAction.sharp`, `SchemaOperation.sharp`, `SchemaWriter.sharp`, `ShapeColumn.sharp`, `Snapshot.sharp`, `SystemCache.sharp`, `SystemLocks.sharp`, `Table.sharp`, `TableBuilder.sharp`, `TableShape.sharp`, `ToJson.sharp`, `UpdateSetters.sharp`, `Upsert.sharp`, `UpsertBuilder.sharp`, `UpsertMatchBuilder.sharp`, `UsingEntity.sharp`.

### New stateless files (8 `.sharp` files)
1. `EntityCodec.sharp` — internal stateless row hydration, cell encoding (`[ToJson]`, `Hashed<string>`, `[Tag]`, backed value types, `[ComputedColumnSql]`), and constraint-error formatting.
2. `TableQuery.sharp` — stateless typed query builder (`filter`, `sortedBy`, `sortedByDescending`, `include`, `take`, `skip`, `ignoreQueryFilters`, `fromSql`, `toList`, `first`, `firstOrNull`, `count`, `any`, `page`).
3. `InsertBuilder.sharp` — explicit insert builder (`execute`, `returning`, `returningOne`).
4. `UpdateBuilder.sharp` — explicit update builder (`set`, `filter`, `ignoreQueryFilters`, `execute`, `returning`).
5. `DeleteBuilder.sharp` — explicit delete builder (`filter`, `ignoreQueryFilters`, `execute`, `returning`).
6. `RowChange.sharp` — struct (`kind`, `before: T?`, `after: T?`) holding old and new row values for audit/interceptor rules.
7. `DbStatement.sharp` — struct (`kind`, `table`, `sql`, `parameters`, `changes: List<RowChange<Object>>`) passed to `DbStatementInterceptor`.
8. `DbStatementInterceptor.sharp` — interface (`before(DbStatement)` and `after(DbStatement, int affected)`) replacing `SaveChangesInterceptor`.

## 2. All 31 Lines of `Sharp.Data/Capabilities.md` (Zero Capability Loss)
1. Store an app's objects -> `db.insert(row).returningOne()`, `db.updateRow(row).execute()`, `db.deleteRow(row).execute()`, `db.from<T>().toList()`.
2. Find by checked condition -> `db.from<T>().filter(x => ...).toList()`.
3. Load related objects -> `db.from<Shelf>().include(s => s.volumes).toList()`.
4. Define, load, and save M:N relations (build refuses unmapped entity lists) -> `[UsingEntity(typeof(PostLabel))]` checked in `entity_type.rs` (must be `late List<T> { get; }`); load via `.include(p => p.labels)`; save explicitly via `db.insert(new PostLabel(post.id, label.id))` / `db.delete<PostLabel>().filter(...)`.
5. Read one page at a time -> `db.from<T>().page(index, size)`.
6. Change several things together or not at all -> `db.transaction(async () => { ... })` with nested SQL `SAVEPOINT`s and scoped `Events` holding.
7. Run raw SQL -> `db.query`, `db.queryFirst`, `db.scalar`, `db.execute`.
8. Migrations -> `Migrations`, `MigrationBuilder`, `MigrationsScaffolder`, `sharp migrations add`, `sharp database update`.
9. Shared cache -> `Cache` (`RedisCache`, `SystemCache`).
10. Distributed lock -> `Locks` (`RedisLocks`, `SystemLocks`).
11. PostgreSQL notifications -> `PostgresDatabase.listen` / `wait`.
12. User-picked search/sort columns -> `property.get(entity)` in `QueryWriter.column()`.
13. Find by related objects -> `db.from<Post>().filter(p => p.labels.any(l => l.name == "a"))`.
14. Bulk update/delete -> `db.update<T>().set(...).filter(...).execute()`, `db.delete<T>().filter(...).execute()`.
15. Upsert in one statement -> `db.upsert(rows, match).whenMatched(...).execute()`.
16. Global query filters -> `ModelBuilder.entity<T>().hasQueryFilter(...)` + `.ignoreQueryFilters(...)`.
17. JSON columns -> `[ToJson]` + `UpdateBuilder.set` nested `json_set`/`jsonb_set`.
18. Case/union columns -> `EntityColumn` / `ColumnCase` / `ColumnField` in `EntityCodec`.
19. Single-table inheritance -> `[Tag]` + `[Key]` family dispatch in `EntityCodec` and `TableQuery`.
20. Value-type column -> backed struct codec in `EntityCodec`.
21. `Hashed<string>` columns -> raw-string hash/verify codec in `EntityCodec`.
22. Unmapped property -> `[NotMapped]`.
23. Connection-opened hook -> `DbConnectionInterceptor.connectionOpened(Database)`.
24. Transaction isolation -> `db.transaction(body, IsolationLevel.Serializable)`.
25. Read-only snapshot transaction -> `db.readTransaction(body)`.
26. Computed columns -> `[ComputedColumnSql("...")]` omitted on write, hydrated on `.returning()`.
27. Rule on every save that can refuse it -> `DbStatementInterceptor.before(DbStatement)` (throwing aborts the statement).
28. Rule on stored rows after a save -> `DbStatementInterceptor.after(DbStatement, int affected)` (runs inside the same transaction with `before`/`after` rows in `DbStatement.changes`).
29. Check final state of a transaction and refuse commit -> `DbTransactionInterceptor.committing(Database, TransactionChanges)` (receives coalesced `RowChange`s where insert+delete of same row cancels out; throwing rolls back).
30. Checked query from raw SQL -> `db.from<T>().fromSql(sql, params).filter(...)`.
31. See what a save changes -> `DbStatement.changes` / `TransactionChanges.entries<T>()` (`RowChange<T>` with `before` and `after` rows, captured via uniform `SELECT ... FOR UPDATE` on PG 17/MySQL and `SELECT` on SQLite when interceptors are registered) plus `.returning()` / `.returningOne()`.

## 3. Compiler, Bridge, CLI, Docs, Tests, and Open Designs
- **Analyzer (`sharp/mago/crates/analyzer/`):**
  - `expression/call/entity_type.rs`: require `[InverseProperty]` and `[UsingEntity]` lists to be read-only `late List<T> { get; }` with no default `= []` (error: ``{written} is a loaded relation list. Declare it `late List<{element}> { get; }` (read-only); write rows through `Database.insert` and `Database.delete`.``), so `shelf.volumes.add(v)` fails at compile time via `method_call.rs:984` (`property_assignment::analyze(..., PropertyWriteKind::Mutation)` -> `report_get_only_write` in `visibility/mod.rs`, `IssueCode::InvalidPropertyWrite`); require `[ForeignKey]` reference nullability to match its FK column; update `[Key]` message (`insert` instead of `saveChanges`).
  - `expression/call/query_lambda.rs` & `method_call.rs`: replace `DB_SET` with `TABLE_QUERY` (`Sharp\Data\TableQuery`) for `check_include_chain`, and retarget `check_upsert_key` to `Database::upsert` / `UpsertBuilder`.
- **Bridge (`sharp/mago/crates/sharp-bridge/`):**
  - `lower/mapping.rs`: delete `lazy` change-tracking flag; keep `__sharpMapping` and `__sharpRow`.
- **Names & Prelude:**
  - `crates/names/src/lib.rs`: replace `DB_SET` with `TABLE_QUERY`; update `ENTITY_TYPE` doc comment.
  - `crates/prelude/assets/extensions/sharp.php`: update `EntityType`, `fill`, `readProperty` comments.
- **CLI Commands (`sharp/mago/src/commands/`):**
  - `project.rs` (`sharp migrations add`): discover `[Table]` classes directly instead of scanning `extends DbContext`; pass them to `MigrationsScaffolder`.
  - `rename.rs` (`stored_name`): check `codebase.table_class(metadata).is_some()` instead of scanning `DbSet<T>` properties.
  - `run.rs` (`sharp database update`): update doc comment (`Migrations` already has zero `DbContext` dependency).
  - `sharp new` web template: verified 0 `DbContext`/`DbSet` references.
- **Docs & Tests:**
  - `docs/spec.md` (L1666, L10657–10929): rewrite Data section for Drizzle API.
  - `sharp/composer/tests/Library/Data/`: update `HashedColumnTests.sharp`, `ManyToManyTests.sharp`; add `OneToManyTests.sharp`, `SavepointTests.sharp`, `ReturningTests.sharp`, `StatementInterceptorTests.sharp` (including before/after audit rule and coalesced `TransactionChanges`).
  - `sharp/mago/tests/sharp_command.rs` (L394–453), `sharp/mago/tests/compile.rs` (L7826–7851), `sharp/language-tests/tests/Command/DatabaseTests.sharp` (L173–181, L494–501).
  - Frozen app repo: 0 code uses of `DbContext`/`DbSet`/`saveChanges` (only 6 design docs in its `docs/designs/`).
- **Four Open Designs & Ordering:**
  - `docs/designs/nested-transactions-use-savepoints/design.md` -> **lands first** (downstream app needs it now); this Drizzle design then removes `ContextSnapshot` and `TransactionParticipant` on top of it.
  - `docs/designs/many-to-many-and-checked-entity-lists/design.md` -> superseded (`[UsingEntity]` kept for `include` + read-only `late List<T> { get; }` check; writes explicit via `db.insert`/`db.delete`).
  - `docs/designs/hashed-columns-read-back-and-verify-raw/design.md` -> kept, retargeted to `EntityCodec` + `db.insert`/`db.from<T>()`.
  - `docs/designs/a-static-lives-as-long-as-its-app/design.md` -> simplified (no static `DbContext.models` cache).
