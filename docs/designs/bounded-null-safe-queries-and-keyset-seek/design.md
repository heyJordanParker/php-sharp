# Keyset seek pagination, auto-split includes, null-safe equality, and N+1 prevention

## Request
> 2027-01-01: "I want to make a high % of those mistakes impossible in php#. We want agents to have one way to write code – the correct way."
- Bounded, null-safe, N+1-free queries: eliminates `dbdeslop.com` Rules 29, 30, 31, and 33 across Postgres, MySQL, and SQLite via auto-split `.include()` queries, keyset `DbSet.seek` replacing offset `page`, bounded `toList()` everywhere, null-safe column equality, and compile-time `query-inside-loop` + raw-SQL trap checks.

## Related requests
> 2027-01-01: Compile-time `literal-string` SQL in `docs/designs/literal-sql-and-tenant-scoped-entities/design.md`.

## Problem
`DbSet.toList()` has no required bound (risking OOM on large tables), `DbSet.page()` uses O(N) `OFFSET` pagination that drifts on inserts, multi-list `.include()` fails syntactically or explodes Cartesian `LEFT JOIN`s when split across a local variable, nullable column-to-column `==` compiles to SQL `=` (yielding `UNKNOWN` on `null == null`), and `Database` queries inside loops compile silently as N+1 bugs.

## Why
Every list query is bounded and O(1)-paginated, multi-collection eager loads never explode Cartesian rows, SQL `==` matches PHP# `==` on nullable columns, and N+1 loops fail at compile time.

## Goal
Give agents one safe, O(1), N+1-free way to query and paginate data in `Sharp.Data`.

## Current state
- `DbSet.sharp` exposes unbounded `toList()` and offset-based `page(index, size)`.
- `DbContext.sharp:345-413` executes `.include()` as a single `LEFT JOIN` (with a syntactic `check_include_chain` error that can be bypassed via a local variable).
- Nullable column-to-column equality emits `col1 = col2` instead of null-safe equality.
- `sharp check` has no `query-inside-loop` rule and no lint for `NOT IN (SELECT`, timestamp `BETWEEN`, or unescaped `LIKE` in `literal-string` raw SQL.

## Root cause
`Sharp.Data` exposed unbounded reads, offset pagination, single-query `LEFT JOIN` collection includes, and unchecked loop queries instead of making the fast, bounded path the only path.

## Solution
Update `DbSet.sharp`, `DbContext.sharp`, `Query.sharp`, `sharp/mago` query lowering, and `sharp/mago/crates/analyzer/` (EF Core `AsSplitQuery` + Relay/Stripe keyset pagination precedent):
1. **Auto-split multi-list `.include()` (zero new API):**
   - `DbContext` executes each included collection as its own `WHERE fk IN (...)` query (1 query per included list, zero Cartesian `LEFT JOIN` explosion, zero local-variable bypass). Remove the `check_include_chain` restriction.
2. **One pagination API (`DbSet.seek`) and bounded lists everywhere:**
   - Replace offset `DbSet.page(index, size)` / `Database.page(...)` with keyset `DbSet.seek(string? cursor, int size) -> KeysetPage<T>` (`items`, `nextCursor`, `hasMore`), verifying a unique tiebreaker at compile time (`[Key]` or unique `[Index]`), enforcing an explicit `NULLS LAST` policy, and emitting O(1) indexed tuple seek (`WHERE (sort_col, id) < (?, ?) LIMIT size + 1`).
   - Require `.take(N)` or `.seek(cursor, size)` before `.toList()` everywhere (routes, jobs, CLIs); add `.all()` only for intentionally small unbounded tables.
3. **Null-safe column comparisons (zero new API):**
   - Lower nullable column-to-column `==` / `!=` to `IS NOT DISTINCT FROM` / `IS DISTINCT FROM` (Postgres/SQLite) or `<=>` / `NOT (... <=> ...)` (MySQL).
4. **Compile-time N+1 & raw-SQL trap checks (zero new API):**
   - Add `query-inside-loop` in `sharp check` rejecting `Database`-effect calls inside `for`/`while`/`foreach` and `Async.parallel(items.map(...))`, suggesting `.include(...)` or `ids.contains(...)`.
   - Flag `NOT IN (SELECT`, `BETWEEN` on timestamp columns, and unescaped `LIKE` in `literal-string` raw SQL.

## Ways
| Requirement / Capability | CURRENT | A: Keep `page()` + ban multi-`include` + route-only limit | B: Keyset `seek` + auto-split `include` + bounded everywhere (picked) |
| --- | --- | --- | --- |
| Zero Cartesian joins without manual query splitting | no | no | yes |
| O(1) drift-free pagination with one API | no | no | yes |
| Bounded lists across routes, jobs, and CLIs | no | partial | yes |
| Null-safe column `==` and compile-time N+1 rejection | no | yes | yes |

- `CURRENT` fails: unbounded `toList()`, O(N) `OFFSET`, Cartesian bypass, SQL `NULL` trap, silent N+1 loops.
- Way A fails: keeps two pagination APIs, forces manual `.include()` splitting, and leaves jobs/CLIs unbounded.

## User's perspective
Developers paginate with `.seek(cursor, size: 50)`, chain any number of `.include(...)` calls without Cartesian explosions, bound lists with `.take(N)` (or `.all()`), get exact PHP# `==` semantics on nullable columns, and catch N+1 loops at compile time.

## UX
```sharp
const page = await this.db.orders
    .include(o => o.items)
    .include(o => o.payments)
    .sortedByDescending(o => o.createdAt)
    .seek(cursor, size: 50);
```
UX.md diff: none.

## Architecture
Before:
```
DbSet.include(a).include(b) -> syntactic error (or Cartesian LEFT JOIN via variable)
DbSet.page(n, size)         -> O(N) OFFSET + count(*)
DbSet.toList()              -> unbounded SELECT
for (x of xs) db.query()    -> N+1 compiles silently
```
After:
```
DbSet.include(a).include(b) -> DbContext auto-split WHERE fk IN (...) queries
DbSet.seek(cursor, size)    -> O(1) indexed keyset seek + KeysetPage<T>
DbSet.toList()              -> requires .take(N) or .seek(...) (or explicit .all())
sharp check                 -> rejects Database effect in loops + raw SQL traps; null-safe ==
```

Boundary rule: `DbContext` owns split-query execution and keyset cursor encoding/decoding; `sharp check` enforces bounded reads, loop-query rejection, and raw-SQL trap checks.

Refusal checks: `sharp check` refuses unbounded `DbSet.toList()` (without `.take()`/`.seek()`), `Database`-effect calls inside loops / `Async.parallel(items.map(...))`, and `NOT IN (SELECT` / timestamp `BETWEEN` / unescaped `LIKE` in raw SQL.

Five Architect questions:
1. Precedent: EF Core `AsSplitQuery` (default) + Relay/Stripe keyset cursor pagination.
2. Whole-system precedent: holds across `Sharp.Data` and `sharp/mago`.
3. First principles: collection joins are separate indexed lookups, pagination is an indexed range seek, and `==` on nullable columns should match the language's own equality.
4. Today's architecture: `DbSet`, `DbContext.loadIncluding`, query lowering, and `effects/check.rs` hold every hook needed.
5. One simple call: `DbSet.seek(cursor, size)` is the one pagination API; `.include(...)` handles any number of collections automatically.

Files changed: `sharp/composer/library/Sharp/Data/DbSet.sharp`, `sharp/composer/library/Sharp/Data/DbContext.sharp`, `sharp/composer/library/Sharp/Data/Query.sharp`, `sharp/composer/library/Sharp/Data/Database.sharp`, `sharp/mago/crates/analyzer/src/effects/check.rs`, `sharp/mago/crates/analyzer/tests/sharp.rs`.
Decisions added/replaced: none.

### Breadboard
| Place | Affordance | Wired to |
| --- | --- | --- |
| `Sharp.Data.DbSet` | `seek(cursor, size)` / `take(n).toList()` / `all()` | keyset tuple seek -> `KeysetPage<T>` |
| `Sharp.Data.DbContext` | `include(a).include(b)` | auto-split `WHERE fk IN (...)` queries |
| `sharp check` | `query-inside-loop` + unbounded `toList()` | compile-time diagnostic |

## Sharp.Data, `sharp/composer/library/Sharp/Data`
### Capabilities
```diff
  - A PHP# developer can store an app's objects in a database.
- - A PHP# developer can find stored objects by a condition the build checks.
+ - A PHP# developer can find stored objects by a null-safe condition the build checks, with compile-time N+1 loop prevention and bounded list reads.
- - A PHP# developer can load an object's related objects with it.
+ - A PHP# developer can load any number of related object collections with automatic split queries (no Cartesian joins).
  - A PHP# developer can define, load, and save many-to-many relations between entities, and the build refuses unmapped entity lists.
- - A PHP# developer can read a list one page at a time.
+ - A PHP# developer can read a list one O(1) keyset page at a time via `DbSet.seek`.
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
EF Core `AsSplitQuery` + Relay/Stripe keyset cursor pagination. Deviations: none.
### API
```diff
- - `DbSet.page(int index, int size)` / `Database.page(...)`
+ - `DbSet.seek(string? cursor, int size) -> KeysetPage<T>` (`items`, `nextCursor`, `hasMore`)
+ - `DbSet.all() -> List<T>` (explicit opt-in for intentionally unbounded tables)
```
### Depends on
`sharp/mago` query lowering and effect analyzer.

## Related work
Decisions: none.
Designs: complements `docs/designs/literal-sql-and-tenant-scoped-entities/design.md`.
Other projects: none.

## Overlaps
none.

## Verification
- Postgres, MySQL, and SQLite tests: `seek(cursor, size)` pages cleanly across inserts with zero duplicates; multi-list `.include(a).include(b)` executes 3 queries with exact child counts (no Cartesian duplication); nullable `t.assigneeId == t.reviewerId` matches rows where both are `null`.
- Analyzer tests: unbounded `db.orders.toList()`, `Database` call inside `for`/`foreach`/`Async.parallel(items.map(...))`, and raw SQL `NOT IN (SELECT` / timestamp `BETWEEN` / unescaped `LIKE` all fail `sharp check`.

## Done when
- All Postgres, MySQL, SQLite, and `mago-analyzer` tests for `seek`, auto-split `include`, null-safe `==`, bounded `toList()`, and `query-inside-loop` pass.

## Revisions
- rev 1: Initial design following approved shift-left proposal.
