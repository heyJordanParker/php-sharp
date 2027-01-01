# Compile-time literal-string SQL and automatic [TenantScoped] entities

## Request
> 2027-01-01: "I want to make a high % of those mistakes impossible in php#. We want agents to have one way to write code – the correct way."
> 2027-01-01: "question raw SQL, how are we using this, how do we achieve maximum speed, and how other systems have solved this"
- `literal-string` raw SQL: requires compile-time constant SQL templates on `Database.{query, queryFirst, scalar, execute, page}`, `DbSet.fromSql`, and `MigrationBuilder.sql`, making SQL injection a compile error and enabling static prepared-statement caching.
- `[TenantScoped]` entities: one attribute automating `DbContext` tenant scoping, insert stamping, composite `(tenant_id, parent_id)` FKs, Postgres initPlan RLS (`ENABLE` + `FORCE` + `WITH CHECK` + `NULLIF`), and non-superuser role checks.

## Related requests
> 2027-01-01: Complete first-party multi-tenancy in `docs/designs/sharp-net-tenants/design.md`.

## Problem
Raw SQL entry points (`Database.query`, `Database.execute`, `DbSet.fromSql`, `MigrationBuilder.sql`) accept plain `string`, allowing runtime string interpolation (SQL injection) and preventing static prepared-statement identity caching. Meanwhile, multi-tenant entities require manual `hasQueryFilter`, manual composite tenant FKs, and manual RLS migrations that agents easily forget or misconfigure (forgetting `FORCE ROW LEVEL SECURITY`, `WITH CHECK`, `NULLIF`, or scalar initPlan wrapping).

## Why
SQL injection fails at compile time, static SQL templates reuse prepared statements at native speed, and a single `[TenantScoped]` attribute eliminates cross-tenant data leaks at both the ORM and database-engine layers with near-zero RLS overhead.

## Goal
Make raw SQL injection and cross-tenant data leaks unrepresentable with zero boilerplate.

## Current state
- `sharp/mago/crates/analyzer/` already implements `literal-string` analysis (allowing literals, constants, compile-time joins, and string-backed enum `.value`), but `Database.sharp`, `DbSet.sharp`, and `MigrationBuilder.sharp` still declare `string sql`.
- `Sharp.Net.Tenants` (`docs/designs/sharp-net-tenants/design.md`) provides `Tenants.require<TTenant>()`, `TenantInfo`, and `TenantDatabasePool`, but `DbContext`, `ModelSchema`, and `SchemaWriter` do not automate tenant scoping, composite tenant FKs, or hardened RLS.

## Root cause
`literal-string` was never applied to `Sharp.Data`'s raw SQL entry points, and tenant isolation was split across four manual steps instead of derived from one entity declaration.

## Solution
1. **Compile-time `literal-string` SQL (Rust `sqlx::query!` / Go `sqlc` precedent):**
   - Change `sql` from `string` to `literal-string` on `Database.{query, queryFirst, scalar, execute, page}`, `DbSet.fromSql`, and `MigrationBuilder.sql`.
   - Cache prepared statements in the native database driver keyed by static SQL template identity.
2. **One `[TenantScoped]` attribute on entities (EF Core + Supabase/Postgres RLS precedent):**
   - `DbContext` / `query_lambda.rs` automatically appends `tenant_id = ?` (bound to `Tenants.require<TTenant>().tenantId`) at compile time on every read/update/delete of a `[TenantScoped]` `DbSet` and stamps `tenant_id` on insert.
   - `ModelSchema` / `SchemaWriter` automatically adds `tenant_id`, emits composite `(tenant_id, parent_id)` FKs between `[TenantScoped]` entities (with `ON DELETE SET NULL (parent_id)` on Postgres 15+ when nullable), and emits hardened Postgres RLS (`ENABLE ROW LEVEL SECURITY`, `FORCE ROW LEVEL SECURITY`, `USING` and `WITH CHECK` comparing `tenant_id = (SELECT NULLIF(current_setting('app.tenant_id', true), ''))` so Postgres evaluates the setting once per query via initPlan and uses the `(tenant_id, ...)` index).
   - `TenantDatabasePool` verifies once per pool that the connected DB role has `rolsuper = false AND rolbypassrls = false`.

## Ways
| Requirement / Capability | CURRENT | A: Manual `hasQueryFilter` + composite FK + RLS + lints | B: `literal-string` SQL + one `[TenantScoped]` attribute (picked) |
| --- | --- | --- | --- |
| Compile-time SQL injection prevention + static prepared statements | no | yes | yes |
| Zero-boilerplate tenant scoping, composite FKs, and hardened RLS | no | no (4 manual steps) | yes |
| Zero per-row RLS overhead (Postgres initPlan subquery) | no | no | yes |

- `CURRENT` fails: raw SQL accepts interpolated `string`; tenancy requires manual filters, FKs, and RLS.
- Way A fails: forces 4 manual declarations per tenant table plus lints to catch forgotten halves.

## User's perspective
Developers pass compile-time SQL strings + bound params to `Database.query` (runtime interpolation fails `sharp check`), and mark multi-tenant entities with `[TenantScoped]` to get automatic query scoping, insert stamping, composite tenant FKs, and initPlan RLS with zero manual plumbing.

## UX
```sharp
[Table("invoices"), TenantScoped]
public class Invoice
{
    [Key] public int id { get; init; }
    [ForeignKey("customerId")] public int customerId { get; init; }
    public Decimal total { get; set; }
}
```
UX.md diff: none.

## Architecture
Before:
```
Database.query(string sql) -> runtime string allowed, no static stmt identity
Tenant entity -> manual hasQueryFilter + single-column FK + manual RLS SQL
```
After:
```
Database.query(literal-string sql) -> compile-time SQL safety + static prepared-statement cache
[TenantScoped] entity -> compile-time tenant_id filter + insert stamp + composite (tenant_id, parent_id) FK + initPlan RLS + non-superuser pool check
```

Boundary rule: the compiler enforces `literal-string` on raw SQL; `Sharp.Data` (`DbContext`, `ModelSchema`, `SchemaWriter`) derives all tenant isolation artifacts from `[TenantScoped]`.

Refusal checks: `sharp check` rejects non-`literal-string` arguments to `Database.{query, queryFirst, scalar, execute, page}`, `DbSet.fromSql`, and `MigrationBuilder.sql`; `TenantDatabasePool` refuses connecting as a superuser or `BYPASSRLS` role when RLS is active.

Five Architect questions:
1. Precedent: Rust `sqlx::query!` / Go `sqlc` (`literal-string` static SQL) and EF Core + Postgres initPlan RLS (`[TenantScoped]`).
2. Whole-system precedent: holds across `Sharp.Data` and `Sharp.Net.Tenants`.
3. First principles: SQL structure is compile-time code and values are runtime parameters; tenant ownership is one fact on the entity from which query filters, composite FKs, and RLS policies derive.
4. Today's architecture: `mago` already implements `literal-string`, `query_lambda.rs` already injects query filters, and `Sharp.Net.Tenants` already provides `Tenants.require` and `TenantDatabasePool`.
5. One simple call: zero new raw-SQL APIs, and one `[TenantScoped]` attribute replaces all manual tenancy plumbing.

Files added: `sharp/composer/library/Sharp/Data/TenantScoped.sharp`.
Files changed: `sharp/composer/library/Sharp/Data/Database.sharp`, `sharp/composer/library/Sharp/Data/DbSet.sharp`, `sharp/composer/library/Sharp/Data/MigrationBuilder.sharp`, `sharp/composer/library/Sharp/Data/DbContext.sharp`, `sharp/composer/library/Sharp/Data/ModelSchema.sharp`, `sharp/composer/library/Sharp/Data/SchemaWriter.sharp`, `sharp/mago/crates/sharp-bridge/src/lower/query_lambda.rs`, `sharp/composer/library/Sharp/Net/TenantDatabasePool.sharp`.
Decisions added/replaced: none.

### Breadboard
| Place | Affordance | Wired to |
| --- | --- | --- |
| `Sharp.Data.Database` | `query`/`execute`(`literal-string`) | `mago` `literal-string` check + static prepared-statement cache |
| `Sharp.Data.TenantScoped` | `[TenantScoped]` on entity | `query_lambda.rs` filter + `ModelSchema` composite FK + `SchemaWriter` initPlan RLS |

## Sharp.Data, `sharp/composer/library/Sharp/Data`
### Capabilities
```diff
  - A PHP# developer can store an app's objects in a database.
  - A PHP# developer can find stored objects by a condition the build checks.
  - A PHP# developer can load an object's related objects with it.
  - A PHP# developer can define, load, and save many-to-many relations between entities, and the build refuses unmapped entity lists.
  - A PHP# developer can read a list one page at a time.
  - A PHP# developer can change several things together or not at all.
  - A PHP# developer can recover from a caught statement error inside an open transaction via nested `Database.transaction` savepoints.
- - A PHP# developer can run SQL of their own.
+ - A PHP# developer can run compile-time checked `literal-string` SQL of their own with static prepared-statement caching.
  - A PHP# developer can change a database's tables with migrations.
  - A PHP# developer can keep a value in a cache that several servers share.
  - A PHP# developer can let one process at a time do a job.
  - A PHP# developer can wait for a notification from PostgreSQL.
  - A PHP# developer can let an app's user pick the columns a list searches and sorts by.
  - A PHP# developer can find objects by their related objects.
  - A PHP# developer can change or delete every row that meets a condition.
  - A PHP# developer can add rows, and change the ones that are there, in one statement.
- - A PHP# developer can put a condition on every read of a class.
+ - A PHP# developer can put a condition on every read of a class, and mark multi-tenant entities `[TenantScoped]` for automatic query scoping, composite tenant FKs, and hardened Postgres initPlan RLS.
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
Rust `sqlx::query!` / Go `sqlc` (`literal-string`) and EF Core + Supabase/Postgres initPlan RLS (`[TenantScoped]`). Deviations: none.
### API
```diff
- - `Database.{query, queryFirst, scalar, execute, page}(string sql, ...)`
+ - `Database.{query, queryFirst, scalar, execute, page}(literal-string sql, ...)`
- - `DbSet.fromSql(string sql, ...)` / `MigrationBuilder.sql(string sql)`
+ - `DbSet.fromSql(literal-string sql, ...)` / `MigrationBuilder.sql(literal-string sql)`
+ - `[TenantScoped]` entity attribute
```
### Depends on
`Sharp.Net.Tenants`, `sharp/mago` `literal-string` analysis.

## Related work
Decisions: none.
Designs: builds on `docs/designs/sharp-net-tenants/design.md`.
Other projects: none.

## Overlaps
none.

## Verification
- Analyzer test: `db.query(\`SELECT * FROM users WHERE id = ${id}\`, [])` fails `sharp check`; `db.query("SELECT * FROM users WHERE id = ?", [id])` and string-backed enum `ORDER BY ${sort.value}` pass.
- Postgres RLS test: `[TenantScoped]` migration emits `ENABLE` + `FORCE ROW LEVEL SECURITY` + initPlan `USING`/`WITH CHECK` policy and composite `(tenant_id, parent_id)` FK; cross-tenant read/write via both `DbSet` and raw `Database.query` fails closed; superuser/BYPASSRLS role is rejected by `TenantDatabasePool`.

## Done when
- `literal-string` analyzer tests and `[TenantScoped]` end-to-end isolation + Postgres `EXPLAIN` initPlan tests pass.

## Revisions
- rev 1: Initial design following approved shift-left proposal (`literal-string` SQL + `[TenantScoped]` entities + initPlan RLS).
