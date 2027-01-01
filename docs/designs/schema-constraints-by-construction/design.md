# Schema constraints by construction across all databases in Sharp.Data

## Request
> 2027-01-01: "I want to make a high % of those mistakes impossible in php#. We want agents to have one way to write code – the correct way."
> 2027-01-01: "another part of making things correct is to REMOVE choices categorically, not force various choice pairs."
- Schema constraints by construction: removes manual choice pairs by automating SQL constraints from PHP# types across Postgres, MySQL, and SQLite (auto `CHECK` on enums/`[Tag]` families, auto-indexed FKs with `ON DELETE RESTRICT` default, `NULLS NOT DISTINCT` default on nullable unique indexes, `snake_case` columns, strict dialect types including SQLite `STRICT`, one `[SoftDelete]` attribute, and typed lambda `entity.hasCheck` / `entity.hasIndex(..., where:)` with zero raw SQL strings).

## Related requests
> 2027-01-01: Portable `Sharp.Data` abstraction across Postgres, MySQL, and SQLite.

## Problem
`Sharp.Data` currently leaves backed enums and `[Tag]` entity families unconstrained in SQL, defaults `[ForeignKey]` to `NoAction` without indexing the FK column, emits nullable `UNIQUE` indexes that silently allow duplicate `NULL`s, uses mixed-case quoted column names, omits SQLite `STRICT`, and forces manual `deletedAt` + `hasQueryFilter` + partial-index wiring for soft deletes.

## Why
Every PHP# entity gets airtight SQL invariants, indexed foreign keys, safe `RESTRICT` delete behavior, consistent `NULL` uniqueness, and refactor-safe typed `CHECK`/partial-index predicates automatically across Postgres, MySQL, and SQLite with zero boilerplate.

## Goal
Make weak schemas impossible by default while keeping entity declarations minimal.

## Current state
- `ColumnDefinition.ofType` (`sharp/composer/library/Sharp/Data/ColumnDefinition.sharp`) unwraps backed enums into bare `TEXT`/`BIGINT` with no `CHECK`.
- `ModelSchema.sharp` emits no `CHECK` for `[Tag]` families, defaults `[ForeignKey]` to `ReferentialAction.NoAction`, and does not auto-index FK columns.
- `SchemaWriter.sharp` omits `NULLS NOT DISTINCT` on nullable unique indexes and omits `STRICT` on SQLite `CREATE TABLE`.
- `sharp/mago/crates/sharp-bridge/src/lower/mapping.rs` defaults column names to camelCase property names.
- `EntityTypeBuilder.sharp` has `hasQueryFilter` but no `hasCheck` or filtered `hasIndex`.

## Root cause
`Sharp.Data` inherited SQL's permissive legacy defaults instead of compiling PHP#'s richer type information directly into strict SQL constraints.

## Solution
Update `ModelSchema.sharp`, `SchemaWriter.sharp`, `EntityTypeBuilder.sharp`, `Index.sharp`, and `mapping.rs` (EF Core Fluent API precedent, zero raw SQL strings):
1. **Five automatic defaults (zero new API):**
   - Backed enums emit `CHECK (col IN (...))`; `[Tag]` entity families and sealed-interface columns emit `CHECK` constraints for valid tag values and per-variant column exclusivity.
   - Every `[ForeignKey]` defaults to `ON DELETE RESTRICT` (explicit `[OnDelete(Cascade | SetNull)]` only when deletion should propagate) and auto-scaffolds an index on the FK column unless already covered by the PK or leading `[Index]` column.
   - Unique `[Index]` on nullable columns emits `NULLS NOT DISTINCT` (Postgres 15+, with equivalent unique enforcement on MySQL/SQLite) by default, matching PHP# `null == null`.
   - Default property-to-column mapping uses `snake_case` (overridable via `[Column]`), and SQLite `CREATE TABLE` emits `STRICT`.
2. **One `[SoftDelete]` attribute:**
   - Automatically adds `deleted_at` (`TIMESTAMPTZ` / `DATETIME(6)` / ISO-8601 `TEXT`), registers the `deleted_at IS NULL` query filter on `DbContext`, and scopes every unique index on the entity to `WHERE deleted_at IS NULL`.
3. **Typed lambdas on `EntityTypeBuilder` (zero raw SQL strings):**
   - `entity.hasCheck(i => i.dueAt >= i.issuedAt)` compiles via PHP#'s existing `query_lambda.rs` into dialect-portable `CHECK (...)` SQL.
   - `entity.hasIndex(i => i.externalId, isUnique: true, where: i => i.status == InvoiceStatus.Open)` compiles via `query_lambda.rs` into a dialect-portable partial index.

## Ways
| Requirement / Capability | CURRENT | A: Force `[OnDelete]` + `nullsNotDistinct` flags + raw SQL `[Check("...")]` | B: Automatic defaults + `[SoftDelete]` + typed `hasCheck`/`hasIndex` lambdas (picked) |
| --- | --- | --- | --- |
| Zero choice-pair boilerplate on normal entities | yes | no | yes |
| Auto `CHECK` on enums & `[Tag]` families, auto FK indexes, `RESTRICT` default | no | partial | yes |
| Type-checked, refactor-safe, dialect-portable `CHECK` and partial indexes | no | no (raw SQL strings) | yes |

- `CURRENT` fails: unconstrained enums/tags, unindexed FKs, silent duplicate `NULL`s, manual soft-delete wiring.
- Way A fails: forces boilerplate choice pairs and uses brittle raw SQL strings.

## User's perspective
Developers write clean entities with zero `[OnDelete]` or `NULLS NOT DISTINCT` boilerplate; enums, `[Tag]` families, FK indexes, `RESTRICT`, `snake_case`, and SQLite `STRICT` happen automatically; `[SoftDelete]` wires soft-delete completely in one attribute; cross-column invariants use typed `entity.hasCheck(i => ...)` lambdas.

## UX
```sharp
[Table("invoices"), SoftDelete]
public class Invoice
{
    [Key] public int id { get; init; }
    [ForeignKey("customerId")] public int customerId { get; init; } // auto-indexed, ON DELETE RESTRICT
    [Index(isUnique: true)] public string? externalId { get; init; } // NULLS NOT DISTINCT + WHERE deleted_at IS NULL
    public InvoiceStatus status { get; set; } // auto CHECK (status IN (...))
    public Instant issuedAt { get; init; }
    public Instant dueAt { get; init; }
}
```
UX.md diff: none.

## Architecture
Before:
```
Entity -> bare columns, NoAction FKs, unindexed FKs, plain UNIQUE, camelCase, no SQLite STRICT
```
After:
```
Entity + EntityTypeBuilder (hasCheck / hasIndex(..., where:))
  -> query_lambda.rs (typed SQL expressions) + ModelSchema (auto enum/tag CHECK, auto FK index, RESTRICT default, [SoftDelete])
  -> SchemaWriter (Postgres / MySQL / SQLite STRICT + snake_case + NULLS NOT DISTINCT)
```

Boundary rule: `ModelSchema` and `SchemaWriter` derive all schema invariants from PHP# types and typed `EntityTypeBuilder` lambdas so no raw SQL strings are needed for constraints or partial indexes.

Refusal checks: none.

Five Architect questions:
1. Precedent: EF Core Fluent API (`EntityTypeBuilder.hasQueryFilter` + `hasCheck` + `hasIndex`) with strict SQL defaults.
2. Whole-system precedent: holds across `Sharp.Data` and `sharp/mago`.
3. First principles: types, enums, tags, FKs, and soft-delete already express the schema invariants; compiling them directly to SQL removes duplicate manual declarations.
4. Today's architecture: `query_lambda.rs`, `ModelSchema.sharp`, `SchemaWriter.sharp`, and `EntityTypeBuilder.sharp` already hold every lowering hook needed.
5. One simple call: zero new flags for the 5 automatic defaults, one `[SoftDelete]` attribute, and two typed lambda methods (`hasCheck`, `hasIndex`) beside `hasQueryFilter`.

Files changed: `sharp/composer/library/Sharp/Data/ModelSchema.sharp`, `sharp/composer/library/Sharp/Data/SchemaWriter.sharp`, `sharp/composer/library/Sharp/Data/EntityTypeBuilder.sharp`, `sharp/composer/library/Sharp/Data/ColumnDefinition.sharp`, `sharp/composer/library/Sharp/Data/DbContext.sharp`, `sharp/mago/crates/sharp-bridge/src/lower/mapping.rs`.
Decisions added/replaced: none.

### Breadboard
| Place | Affordance | Wired to |
| --- | --- | --- |
| `Sharp.Data.EntityTypeBuilder` | `hasCheck(expr)` / `hasIndex(expr, where: expr)` | `query_lambda.rs` -> `ModelSchema` -> `SchemaWriter` |
| `Sharp.Data.ModelSchema` | `[SoftDelete]` / `[ForeignKey]` / backed enums / `[Tag]` | auto `deleted_at` + filter + partial unique / auto FK index + `RESTRICT` / auto `CHECK` |

## Sharp.Data, `sharp/composer/library/Sharp/Data`
### Capabilities
```diff
- - A PHP# developer can store an app's objects in a database.
+ - A PHP# developer can store an app's objects in a database with automatic enum/`[Tag]` `CHECK` constraints, auto-indexed `ON DELETE RESTRICT` foreign keys, `NULLS NOT DISTINCT` unique indexes, `snake_case` columns, strict dialect types, `[SoftDelete]`, and typed `hasCheck`/`hasIndex` lambdas.
  - A PHP# developer can find stored objects by a condition the build checks.
  - A PHP# developer can load an object's related objects with it.
  - A PHP# developer can define, load, and save many-to-many relations between entities, and the build refuses unmapped entity lists.
  - A PHP# developer can read a list one page at a time.
  - A PHP# developer can change several things together or not at all.
  - A PHP# developer can recover from a caught statement error inside an open transaction via nested `Database.transaction` savepoints.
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
EF Core Fluent API (`EntityTypeBuilder`) with strict SQL defaults. Deviations: none.
### API
```diff
+ - `[SoftDelete]` entity attribute
+ - `EntityTypeBuilder.hasCheck(Expression<Function<bool(T)>> condition)`
+ - `EntityTypeBuilder.hasIndex(Expression<Function<Any?(T)>> key, bool isUnique = false, Expression<Function<bool(T)>>? where = null)`
```
### Depends on
`sharp/mago` expression lowering (`query_lambda.rs`).

## Related work
Decisions: none.
Designs: complements `docs/designs/non-blocking-migrations/design.md`.
Other projects: none.

## Overlaps
none.

## Verification
- Postgres, MySQL, and SQLite schema tests: backed enum rejects invalid string/int at DB level; `[Tag]` family rejects mismatched variant columns; `[ForeignKey]` creates an index and rejects deleting a referenced parent (`RESTRICT`); nullable unique `[Index]` rejects duplicate `NULL`s; `[SoftDelete]` hides deleted rows and allows re-inserting the same unique key; `entity.hasCheck(i => i.dueAt >= i.issuedAt)` rejects `dueAt < issuedAt` at DB level; SQLite `CREATE TABLE` includes `STRICT`.

## Done when
- All schema-constraint, `[SoftDelete]`, `hasCheck`, and `hasIndex` tests pass across Postgres, MySQL, and SQLite.

## Revisions
- rev 1: Initial design following approved second-pass shift-left proposal (zero raw SQL strings, zero choice pairs).
