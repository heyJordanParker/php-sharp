# Zero-option non-blocking, tamper-proof migrations and engine parity

## Request
> 2027-01-01: "I want to make a high % of those mistakes impossible in php#. We want agents to have one way to write code – the correct way."
> 2027-01-01: "we want code with fewer options & correct by default, not more boilerplate"
- Zero-option non-blocking migrations: moves all online DDL safety (`CONCURRENTLY`/`INPLACE`, two-step `NOT VALID` + `VALIDATE`, `5s` `lock_timeout`, crash-idempotent retry, `sharp_migrations` checksums, forward-only migrations, `sharp migrations script`, SQLite rebuild constraint preservation, and test/prod engine parity) into `Migrations.migrate`, `SchemaWriter`, and `sharp check` with zero new flags on `MigrationBuilder`.

## Related requests
> 2027-01-01: Portable `Sharp.Data` abstraction across Postgres, MySQL, and SQLite.

## Problem
`Migrations.sharp` wraps every migration unconditionally in a single transaction, `SchemaWriter.sharp` emits blocking `CREATE INDEX` and blocking `ALTER TABLE ... ADD CONSTRAINT` with no `lock_timeout`, `sharp_migrations` stores no content checksum, `SchemaWriter.rebuild()` on SQLite drops table-level `CHECK` constraints and triggers, there is no SQL preview command, and test modules can silently substitute SQLite when production binds Postgres or MySQL.

## Why
Every migration written with `MigrationBuilder` runs without blocking production writes, recovers idempotently after a mid-migration crash, rejects edited applied migrations, and is tested against the same database engine production uses, with zero extra boilerplate or flags.

## Goal
One safe, zero-option migration runner across Postgres, MySQL, and SQLite.

## Current state
- `sharp/composer/library/Sharp/Data/Migrations.sharp:83-98` wraps every migration in `this.database.transaction(...)` with no `lock_timeout` and no checksum column.
- `sharp/composer/library/Sharp/Data/SchemaWriter.sharp:57-71` emits blocking `CREATE INDEX` and blocking `ADD CONSTRAINT FOREIGN KEY`.
- `sharp/composer/library/Sharp/Data/SchemaWriter.sharp:204-289` drops table-level `CHECK` constraints and triggers during SQLite table rebuilds.
- `sharp/mago/src/commands/project.rs:149-154` has `sharp migrations add` but no `sharp migrations script`.
- `sharp/mago/crates/analyzer/src/statement/module.rs` allows test modules to bind `SystemSqliteDatabase` when production binds `SystemPostgresDatabase` or `SystemMySqlDatabase`.

## Root cause
`Migrations.migrate` treated every migration as one opaque SQL transaction instead of dispatching each typed `SchemaOperation` with its engine's safest online execution strategy.

## Solution
Update `Migrations.sharp`, `SchemaWriter.sharp`, `Migration.sharp`, `sharp/mago/src/commands/project.rs`, and `sharp/mago/crates/analyzer/src/statement/module.rs` (copying Prisma Migrate / Atlas forward-only online DDL):
- **Automatic non-blocking step execution (zero new `MigrationBuilder` options):** `Migrations.migrate` inspects each `SchemaOperation`:
  - `CreateIndex` on an existing table runs outside a transaction with `CONCURRENTLY` (Postgres) / `ALGORITHM=INPLACE, LOCK=NONE` (MySQL).
  - `AddForeignKey` and `AddCheckConstraint` on an existing table run as two steps: Step 1 `ADD CONSTRAINT ... NOT VALID` (Postgres) under `SET LOCAL lock_timeout = '5s'`, Step 2 `VALIDATE CONSTRAINT` in a separate transaction (no write lock).
  - All transactional DDL steps set `lock_timeout` (`5s`) automatically.
- **Idempotent retry after crash:** Before running an auto-split `CreateIndex`, Postgres drops any `INVALID` index of the same name left by a crashed deploy and uses `IF NOT EXISTS`; `VALIDATE CONSTRAINT` skips constraints already validated.
- **Tamper-proof forward-only history:** Add `checksum VARCHAR(64)` to `sharp_migrations` hashing each migration's compiled `SchemaOperation` list; fail immediately if an already-applied migration was modified. Remove `down()` boilerplate from `Migration` scaffolding (forward-only migrations).
- **SQL preview & SQLite rebuild fidelity:** Add `sharp migrations script` (inferring dialect from the app's `Module.sharp` `Database` binding) to print pending SQL before deploy. Update SQLite `SchemaWriter.read()`/`rebuild()` to preserve table-level `CHECK` constraints and triggers from `sqlite_master`.
- **Engine parity in tests:** In `sharp check` (`module.rs`), reject test modules that bind a different `Database` engine than the app's production `Module`.

## Ways
| Requirement / Capability | CURRENT | A: Manual flags (`transactional`, `notValid`, `concurrently`) | B: Zero-option automatic runner (picked) |
| --- | --- | --- | --- |
| Non-blocking indexes & constraints | no | yes (error-prone) | yes |
| Zero boilerplate flags on `MigrationBuilder` | yes | no | yes |
| Crash-idempotent retry for online DDL | no | no | yes |
| Tamper-proof `sharp_migrations` checksum | no | yes | yes |
| Production/test engine parity | no | yes | yes |

- `CURRENT` fails: blocks writes on live tables, no checksum, SQLite rebuild drops `CHECK`/triggers, no engine parity check.
- Way A fails: forces developers to remember and pair multiple flags on every migration.

## User's perspective
Developers write plain `schema.createIndex(...)` and `schema.addForeignKey(...)` in `up(MigrationBuilder schema)` with zero flags. `sharp database update` executes online non-blocking DDL automatically, recovers cleanly on retry, refuses modified historical migrations, and `sharp migrations script` previews exact pending SQL.

## UX
```sharp
public override void up(MigrationBuilder schema)
{
    schema.createIndex("orders", ["customer_id"]);
    schema.addForeignKey("orders", ["customer_id"], "customers", ["id"]);
}
```
UX.md diff: none.

## Architecture
Before:
```
Migration.up() -> single Database.transaction() -> blocking CREATE INDEX / ADD CONSTRAINT (no lock_timeout, no checksum)
```
After:
```
Migration.up() -> List<SchemaOperation>
  -> Migrations.migrate():
     - computes SHA-256 checksum against sharp_migrations (fails on tamper)
     - groups transactional DDL with automatic 5s lock_timeout
     - runs CreateIndex on existing tables outside tx (CONCURRENTLY / INPLACE, crash-idempotent)
     - splits AddForeignKey/AddCheckConstraint into NOT VALID + VALIDATE CONSTRAINT
```

Boundary rule: `Migrations.migrate` and `SchemaWriter` own online DDL strategy, locking timeouts, and checksum integrity; developers declare only what schema change they want.

Refusal checks: `sharp check` (`module.rs`) rejects test modules binding a different `Database` engine than production; `Migrations.migrate` rejects any applied migration whose checksum changed.

Five Architect questions:
1. Precedent: Prisma Migrate / Atlas forward-only versioned migrations + Postgres/MySQL online DDL.
2. Whole-system precedent: holds across `Sharp.Data` and `sharp` CLI.
3. First principles: each `SchemaOperation` already encodes whether it creates a new table or alters an existing one, so the runner has all facts needed to choose online execution without user flags.
4. Today's architecture: `MigrationBuilder` already collects `List<SchemaOperation>` before execution, making per-operation step splitting clean.
5. One simple call: `schema.createIndex(...)`, `schema.addForeignKey(...)`, `sharp migrations script`, and `sharp database update` require zero extra flags.

Files changed: `sharp/composer/library/Sharp/Data/Migrations.sharp`, `sharp/composer/library/Sharp/Data/SchemaWriter.sharp`, `sharp/composer/library/Sharp/Data/Migration.sharp`, `sharp/composer/library/Sharp/Data/MigrationSource.sharp`, `sharp/mago/src/commands/project.rs`, `sharp/mago/crates/analyzer/src/statement/module.rs`.
Decisions added/replaced: none.

### Breadboard
| Place | Affordance | Wired to |
| --- | --- | --- |
| `Sharp.Data.Migrations` | `migrate()` | checksum verify + per-operation online/transactional execution |
| `sharp` CLI | `sharp migrations script` | infers dialect from `Module.sharp`, prints pending SQL |
| `sharp check` | `module.rs` DB parity check | rejects cross-engine test `Database` substitution |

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
  - A PHP# developer can run SQL of their own.
- - A PHP# developer can change a database's tables with migrations.
+ - A PHP# developer can change a database's tables with non-blocking, checksum-verified, crash-idempotent forward-only migrations and preview pending SQL.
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
EF Core Migrations + Prisma Migrate / Atlas forward-only online DDL. Deviations: none.
### API
```diff
  - `MigrationBuilder`: `createTable`, `createIndex`, `addForeignKey`, `addColumn`, `alterColumn`, `dropColumn`, `renameColumn`, `sql` (unchanged signatures; online execution is automatic)
+ - `sharp migrations script` (prints pending SQL for the project's bound `Database` dialect)
```
### Depends on
`Sharp.Data.Database`, `Sharp.Security.Hash`.

## Related work
Decisions: none.
Designs: complements `docs/designs/database-driver-tls-and-timeouts/design.md`.
Other projects: none.

## Overlaps
none.

## Verification
- Postgres integration test: `createIndex` on an existing table runs `CREATE INDEX CONCURRENTLY` outside a transaction, drops a pre-existing `INVALID` index on retry, `addForeignKey` runs `NOT VALID` then `VALIDATE CONSTRAINT`, and `lock_timeout` is active.
- Checksum test: editing an applied migration causes `Migrations.migrate()` to fail before running any SQL.
- SQLite rebuild test: `alterColumn` on a table with `CHECK` and trigger preserves both.
- Analyzer test: test module binding `SystemSqliteDatabase` when production binds `SystemPostgresDatabase` fails `sharp check`.

## Done when
- All Postgres, MySQL, and SQLite migration tests, `sharp migrations script` test, and `sharp check` engine-parity test pass.

## Revisions
- rev 1: Initial design following approved zero-option shift-left proposal.
