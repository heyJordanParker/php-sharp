# Shaping: Sharp.Data system precedent (Stateless Drizzle vs Ecto vs EF Core 10)

## Frame
- **Symptom:** Adding or removing an item on a one-to-many `[InverseProperty]` `List<T>` silently does nothing on `saveChanges()`.
- **System-level root cause:** `Sharp.Data` adopted Entity Framework Core 10's stateful `DbContext` change tracker. That single decision caused a recurring class of bugs: savepoints needed `ContextSnapshot` (which still cannot uninitialize `late` properties), many-to-many needed `detectLinks()`/`owner.links`, and one-to-many now needs `loadedLists`/`loadedRefs`/bidirectional fixup/conflict detection (~2,000+ lines in `DbContext.sharp`). Meanwhile `Precedent.md` already has 15+ deviations from EF Core 10 and drops `AsNoTracking`, `Attach`, `Update`, `Clear`, `Find`, `Select`, `GroupBy`, and `Join`.
- **Who has it:** Dent and every PHP# developer and AI agent using `Sharp.Data`.

## Spike (Real Usage)
- `sharp/composer/library/Sharp/Data/` is 6,348 lines total (`DbContext.sharp` alone is 1,724 lines).
- `/Users/jordan/Developer/dent` has **0 uses** of `DbContext`, `DbSet`, or `saveChanges()` in `dent/app` and `dent/tests` (Dent only uses `Database`, `Migrations`, `Cache`, `Locks`). Right now — before Dent migrates its Eloquent models — is the last cheap moment to set `Sharp.Data`'s system precedent cleanly.

## Requirements (R)
- **R0:** One coherent, sensible data-access system with zero random limitations that makes AI agents write correct database code every time across PostgreSQL, MySQL, and SQLite. (Source: Architect 12-31.)
- **R1:** Zero silent lost writes (`saveChanges()` returning `0`), zero surprise deletes (`removeAt(0)` issuing `SQL DELETE`), and zero reference-vs-list contradictions. (Source: thread Problem + first principles.)
- **R2:** Fits PHP#'s copy-on-write value-type `List<T>` and value structs naturally, without hidden identity-map proxies or snapshot diffing. (Source: first principles.)
- **R3:** Covers all core data capabilities in `Sharp.Data/Capabilities.md`: typed queries, relation preloading (`include`/`with`), pagination, explicit inserts/updates/deletes/upserts, transactions + savepoints, raw SQL, migrations, `[Tag]` TPH, `[ToJson]`, `Hashed<string>`, value-type columns, computed columns, global filters, `Cache`, `Locks`, PG `LISTEN/NOTIFY`. (Source: `Capabilities.md`.)
- **R4:** Familiar, modern system precedent that AI agents already know cold and that feels native in C#/PHP syntax. (Source: `precedent/SKILL.md`.)
- **R5:** Errors fail loudly at compile time (wrong column, wrong table, wrong relation) rather than silently at runtime. (Source: Architect 12-31.)

## Shaping questions
1. **Remove & replace:** Deletes the 1,724-line stateful change tracker (`DbContext`, `TrackedEntry`, `ContextSnapshot`, `EntityState`, `SavePlan`, `detectLinks`, `identity`) and replaces it with stateless explicit typed queries and writes (`select`/`query`, `insert`, `update`, `delete`, `transaction`), keeping `EntityModel`, `QueryWriter`, `SchemaWriter`, `Migrations`, `Database`, `Cache`, `Locks`, and all column codecs (`[ToJson]`, `Hashed<string>`, `[Tag]`).
2. **One Precedent:** Drizzle ORM (stateless typed SQL & relational queries), replacing Entity Framework Core 10.
3. **Owner:** `sharp/composer/library/Sharp/Data` and `sharp/mago/crates/analyzer` (`entity_type.rs`, `query_lambda.rs`).

## Competing System Shapes
- **CURRENT (Partial EF Core 10):** Stateful `DbContext` with M:N `detectLinks` only. Fails R0, R1, R2, R5.
- **Shape E (Complete EF Core 10 — Shape A from earlier):** Add `loadedLists`/`loadedRefs`/bidirectional `detectChanges()` + `entity_type.rs` guards (~2,000+ lines in `DbContext.sharp`). Still fights PHP#'s value-type `List<T>`, keeps `removeAt` -> `DELETE`, keeps `ContextSnapshot`/`late` rollback bugs, lacks `AsNoTracking`/`Attach`/`Update`/`Clear`, and causes cold agents to guess dropped EF Core methods.
- **Shape K (Stateless Repo + Changesets — Ecto Precedent):** Stateless `Repo` + `Query` + `Changeset` + `Multi`. Clean value-type fit and zero hidden tracker, but `Changeset.cast`/`Multi`/`castAssoc` is Elixir-idiomatic and adds heavy ceremony in C#/PHP syntax.
- **Shape D (Stateless Explicit-Write — Drizzle Precedent — PICKED):**
  - **D1 (`Database` / typed tables):** Queries (`db.query<Shelf>().filter(...).include(s => s.volumes).toList()`) return plain values with zero tracking or identity map.
  - **D2 (Explicit writes):** Every write is explicit and table-scoped: `db.insert(new Volume(...))` / `.returning()`, `db.update<Volume>().set(...).where(...)`, `db.delete<Volume>().where(...)`, `db.upsert(...)`. One-to-many and many-to-many (`PostLabel`) both write through the exact table they modify — zero hidden SQL.
  - **D3 (Transactions & savepoints):** Nested `db.transaction(tx => ...)` uses SQL `SAVEPOINT` with zero `ContextSnapshot` cloning.
  - **D4 (Keep existing core):** Keep `[Table]`, `[Key]`, `[ForeignKey]`, `[InverseProperty]`, `[UsingEntity]` (for typed `include` / relation queries), `[ToJson]`, `[Tag]`, `Hashed<string>`, `[ComputedColumnSql]`, `Migrations`, `Cache`, `Locks`, PG `LISTEN/NOTIFY`, and compile-time checks in `entity_type.rs` / `query_lambda.rs`.
  - **D5 (Delete change tracker):** Delete `DbContext` tracking (`TrackedEntry`, `ContextSnapshot`, `EntityState`, `SavePlan`, `detectLinks`, `identity`, `EntityEntry`, `PropertyEntry`). Replace tracker-based save interceptors with explicit statement/transaction hooks on `Database`.

## Fit Check
| Requirement | CURRENT | Shape E (EF Core 10) | Shape K (Ecto) | Shape D (Drizzle) |
| --- | --- | --- | --- | --- |
| R0 Coherent, no random limits | ❌ | ❌ | ✅ | ✅ |
| R1 Zero silent loss / surprise deletes | ❌ | ❌ | ✅ | ✅ |
| R2 Natural fit for value-type `List<T>` | ❌ | ❌ | ✅ | ✅ |
| R3 Covers `Capabilities.md` | ✅ | ✅ | ✅ | ✅ |
| R4 Agents know cold + native C#/PHP feel | ❌ | ❌ | ❌ | ✅ |
| R5 Compile-time errors over runtime tracker bugs | ❌ | ❌ | ✅ | ✅ |

## Picked Shape
**Shape D (Drizzle Precedent)** — passes every R (R0–R5), deletes ~1,700 lines of stateful change-tracker complexity, eliminates the entire class of tracker/snapshot/fixup bugs permanently, fits PHP#'s value-type `List<T>` natively, and costs **zero** Dent app rewrites today.
