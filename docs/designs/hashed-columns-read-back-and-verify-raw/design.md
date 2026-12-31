# Hashed<T> columns read back from DbContext and verify raw passwords

## Request

Fix `Hashed<string>` columns in `DbContext` so saved rows read back without throwing and verify both PHP#-created hashes and existing standard bcrypt/argon2id hashes.

## Related requests

- Value-type column mapping in `Sharp.Data` (`DbContext.fromCell` / `structOf`).

## Problem

1. A `Hashed<string>` column saves to the database, but reading the row back throws `createInstance cannot create Sharp\Security\Hashed: its parameter value takes string, and was given null` at `DbContext.sharp:1444`.
2. `Hashed<string>.verify(password)` checks the JSON-encoded text of `password` (`"\"secret\""`), so standard bcrypt (`$2y$12$`) and argon2id hashes of the raw password string never match.
3. Broader architectural gap: `DbContext.structOf` (`DbContext.sharp:1429-1436`) silently passes `null` for any struct whose constructor parameter names do not match its stored property names, so any transforming or opaque struct compiles, saves, and crashes only when read back.

## Why

Apps migrating existing user tables or authenticating users with `Hashed<string>` in `DbContext` cannot read password rows back or verify existing bcrypt/argon2id hashes.

## Goal

`Hashed<string>` columns round-trip cleanly through `DbContext` on PostgreSQL, MySQL, and SQLite, and produce and verify standard raw-string password hashes (one verification path).

## Current state

- `DbContext.structOf` (`sharp/composer/library/Sharp/Data/DbContext.sharp:1427-1444`) reconstructs every struct by matching constructor parameter names to stored field names. `Hashed<T>` takes constructor parameter `value` and stores private property `hash`, so `structOf` passes `null` for `value`.
- `Internal.hashValue` and `Internal.verifyHash` always JSON-encode `value`, even when `value` is `string`.

## Root cause

`DbContext` treats `Hashed<T>` as an ordinary multi-field struct instead of a single-column opaque hash value, and `Internal.hashValue`/`Internal.verifyHash` JSON-encode `string` inputs before passing them to `password_hash`/`password_verify`.

## Solution

Follow Entity Framework Core 10's built-in `ValueConverter` precedent for `Hashed<T>`, and close the broader `structOf` gap at compile time:

1. **Hydrate `Hashed<T>` directly in `DbContext` without re-hashing (EF Core 10 built-in `ValueConverter`):**
   - Map `Hashed<T>` as a single-column value in `DbContext.toCell` / `DbContext.fromCell` / `EntityModel`, storing and hydrating the PHC hash string directly into `Hashed<T>`'s `hash` field (the same way `Json.decode` hydrates `{"hashed": stored}`), never calling `new Hashed(value)` via `structOf` and preserving `Hashed<T>`'s encapsulation (`private string hash`, `toString() => "**********"`).
2. **Hash and verify `string` raw in `Internal.hashValue` / `Internal.verifyHash` (one way only, no JSON fallback):**
   - When `value` is `string`, `Internal.hashValue(value)` hashes the raw UTF-8 string bytes directly and `Internal.verifyHash(hash, value)` checks `password_verify(value, hash)` directly.
   - No legacy JSON fallback is kept: no project has ever been able to read a `Hashed<string>` row back through `DbContext`, so keeping a second verification path would add dead complexity with no stored rows needing it.
   - Non-string `T` values keep JSON serialization.
3. **Shift-left compile-time guard in `lower/mapping.rs` for all non-backed structs:**
   - When an entity declares a struct column that is neither a backed struct (`: string` / `: int`) nor a built-in converted type (`Hashed<T>`), verify at build time that every required constructor parameter matches a stored property name. Refuse the build if not, instead of letting `DbContext.structOf` silently pass `null` at runtime.

## Ways

- **CURRENT (`structOf` + JSON-only verify):** Throws on read-back, rejects all standard bcrypt/argon2id hashes, and silently allows unhydratable structs to compile. Rejected.
- **Shape A (special-case `Hashed<T>` in `DbContext.fromCell` only):** Fixes `Hashed<string>`, but leaves `DbContext.structOf` silently crashing at runtime on any other transforming/opaque struct. Rejected.
- **Shape B (make `Hashed<T>` a `: string` backed struct like `Decimal : string`, `Instant : string`):** Reuses backed-struct `parse` automatically, but weakens `Hashed<T>`'s security encapsulation by exposing the raw hash string as its backing value. Rejected.
- **Shape C (EF Core 10 built-in `ValueConverter` for `Hashed<T>` in `ONE_COLUMN` / `DbContext.toCell` & `fromCell` + raw-string hash/verify + compile-time struct-constructor guard in `lower/mapping.rs`, picked):** Preserves `Hashed<T>` encapsulation, interoperates with standard bcrypt/argon2id hashes with one clean verification path, and closes the entire class of `structOf` read-back crashes at compile time.

## User's perspective

A developer declares `public Hashed<string> password { get; set; }` on an entity, saves and queries it through `DbContext`, and calls `account.password.verify(input)` against both newly created and migrated bcrypt/argon2id hashes.

## UX

```sharp
const account = await db.accounts.filter(a => a.email == email).first();
const ok = account.password.verify(plainPassword);
```

## Architecture

`sharp/composer/library/Sharp/Data/DbContext.sharp` handles `Hashed<T>` in `fromCell` by constructing the struct with its stored `hash` string directly (listed in `ONE_COLUMN` in `sharp/mago/crates/sharp-bridge/src/lower/mapping.rs`). The runtime implementation of `Internal.hashValue` and `Internal.verifyHash` passes `string` values raw to `password_hash`/`password_verify` with no JSON fallback.

## Sharp.Data, `sharp/composer/library/Sharp/Data`

### Capabilities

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
+ - A PHP# developer can store and read back `Hashed<string>` columns and verify standard bcrypt and argon2id hashes.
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
```

### API

```diff
  - Sharp.Security.Hashed<T>
  - Sharp.Data.DbContext
```

### Depends on

`Sharp.Security.Hashed<T>`, `Internal.hashValue`, `Internal.verifyHash`, and `DbContext.fromCell`.

## Related work

Complements `Secret<T>` column mapping.

## Overlaps

Owned by `sharp/composer/library/Sharp/Data/DbContext.sharp` and `Sharp.Security.Hashed`.

## Verification

1. Failing-first tests on PostgreSQL, MySQL, and SQLite:
   - `aSavedHashReadsBack`: save an entity with `new Hashed<string>("secret")`, read it back through `DbContext`, assert `verify("secret") == true` and `verify("wrong") == false`.
   - `aLaravelPasswordHashVerifies`: insert raw bcrypt (`$2y$12$`) and argon2id hashes into the column, read back through `DbContext`, assert `verify("secret") == true` and `verify("wrong") == false`.
2. Failing-first compile test: an entity with a non-backed struct whose required constructor parameter does not match any stored property is refused at build time.

## Done when

1. `aSavedHashReadsBack` and `aLaravelPasswordHashVerifies` pass on PostgreSQL, MySQL, and SQLite.
2. The compile-time guard refuses unhydratable non-backed structs on entities.

## Revisions

- 1: First revision.
- 2: Explored all 3 shapes (including `: string` backed struct, rejected to preserve `Hashed<T>` encapsulation), anchored on EF Core 10's built-in `ValueConverter` precedent, and shifted left to add a compile-time check in `lower/mapping.rs` refusing any non-backed struct whose required constructor parameters do not match its stored properties.
- 3: Dropped the legacy JSON fallback in `Internal.verifyHash` (no stored `DbContext` table holds a JSON-encoded `Hashed<string>`, so one raw verification path is cleaner) and named `ONE_COLUMN` in `sharp/mago/crates/sharp-bridge/src/lower/mapping.rs`.
- 4: Removed the two remaining stale mentions of the legacy JSON fallback in `## Goal` and `## Architecture` so the whole document states the single raw-string verification path consistently.
