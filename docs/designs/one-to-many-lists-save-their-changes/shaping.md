# Shaping: Coherent relation tracking across one-to-many, many-to-many, and foreign keys

## Frame
- **Problem:** Adding or removing an item on a one-to-many `[InverseProperty]` `List<T>` of a tracked entity silently does nothing on `saveChanges()` (`returns 0`, row lost). Meanwhile many-to-many `[UsingEntity]` lists save through a bespoke `detectLinks()` sidecar in `sharp/composer/library/Sharp/Data/DbContext.sharp`.
- **Who has it:** Dent and any PHP# developer or AI agent using `Sharp.Data` relations.
- **Root cause:** The first `DbContext` tracked only scalar columns and outgoing FK references (`model.relations`). Many-to-many later bolted on a `detectLinks()` sidecar (`if (list.through == null) continue;`) instead of building Entity Framework Core 10's unified `ChangeTracker.DetectChanges` + bidirectional relationship fixup and compile-time `late`/FK invariants.

## Requirements (R)
- **R0:** Modifying a tracked entity's relation in memory — via a one-to-many `[InverseProperty]` list, a many-to-many `[UsingEntity]` list, or a foreign-key reference — persists the exact intended change on `saveChanges()` across PostgreSQL, MySQL, and SQLite, with zero silent data loss, zero random limitations, and zero silent contradictions. (Source: thread Problem + Architect 12-31.)
- **R1:** Adding a new or existing entity to a loaded or new parent's `[InverseProperty]` list saves it with its parent FK set, including new parent + new items and an item also added to its own `DbSet`. (Source: 4 failing tests on PostgreSQL/MySQL/SQLite + `Capabilities.md` line 1.)
- **R2:** Removing an item from a loaded `[InverseProperty]` list deletes the orphan when the FK is required and sets the FK to `NULL` when optional (EF Core 10 default); moving an item between two parents' lists updates its FK without deleting it. (Source: `Precedent.md` EF Core 10.)
- **R3:** Existing many-to-many `[UsingEntity]` list saving (`post.labels = [...]`, `post.labels.add(...)`, `ManyToManyTests.sharp`) continues to work identically. (Source: `Capabilities.md` line 4.)
- **R4:** Unloaded relation lists (`late List<T>` not loaded via `include`) never silently delete existing database rows on `saveChanges()`. (Source: first principles + Architect 12-31.)
- **R5:** Reference-side changes (`volume.shelf = otherShelf` or `null`) and list-side changes (`shelf.volumes.add/remove`) never silently contradict or overwrite each other when both sides are loaded on the same `DbContext`. (Source: first principles + Architect 12-31.)
- **R6:** Recursive graph discovery: new entities attached at any depth through tracked references or lists are discovered and saved in dependency order. (Source: EF Core 10 `DetectChanges`.)
- **R7:** No silent agent traps: mutating an unloaded list or making contradictory ref/list or ref/FK edits raises an explicit, actionable error instead of silently returning `0` or corrupting data. (Source: Architect 12-31.)

## Shaping questions
1. **Refactor/unify:** Replaces the bespoke `detectLinks()` sidecar with one unified `detectChanges()` + relationship fixup pass in `DbContext.sharp`, plus two compile-time invariants in `entity_type.rs`.
2. **One Precedent:** Entity Framework Core 10 whole (`ChangeTracker.DetectChanges` + bidirectional relationship fixup + required/optional orphan rule), matching `sharp/composer/library/Sharp/Data/Precedent.md`.
3. **Owner:** `sharp/composer/library/Sharp/Data` (`DbContext.sharp`, `TrackedEntry.sharp`) and `sharp/mago/crates/analyzer` (`entity_type.rs`). Zero capabilities removed from `Capabilities.md`.

## Boundaries (X)
- X1–X6: Standard defaults (preserve all 30 existing `Sharp.Data` capabilities, PostgreSQL/MySQL/SQLite parity, no unrelated refactors).
- X7: No language/specimen syntax changes and no new collection wrapper types.

## Competing Shapes
- **CURRENT:** `detectLinks()` skips `list.through == null`; no ref/list fixup; no unloaded-list guard.
- **P (Patch `detectLinks`):** Add a 1:N branch inside `detectLinks()`. Still splits graph discovery, fails on ref-vs-list conflicts (`volume.shelf = otherShelf` / `null` leaves stale FK or contradicts loaded list), and fails on unloaded `= []` lists.
- **C (Read-only relation lists):** Require `{ get; }` on `[InverseProperty]`/`[UsingEntity]` lists and delete `detectLinks()`. Removes existing M:N list saving (R3) and blocks R1/R2 — introduces a random limitation.
- **B (Compiler-synthesized `get`/`set` hooks — SwiftData `@Model` style):** Synthesize property hooks on `[Table]` entities in `sharp-bridge` to eagerly fix up inverses. Introduces a second Precedent, pays O(N) list diff per `.add()` (O(N^2) in loops), splits tracking across compiler codegen and `DbContext`, and adds hidden `__sharpContext` state onto plain entity classes.
- **A (Unified `detectChanges()` + bidirectional fixup in `DbContext.sharp` + compile-time `late` & FK-nullability checks in `entity_type.rs` — PICKED):**
  - **A1 (`entity_type.rs`):** Require `[InverseProperty]`/`[UsingEntity]` lists to be `late` with no default `= []`, and require `[ForeignKey]` reference nullability to match its FK column's nullability.
  - **A2 (`TrackedEntry.sharp`, `DbContext.sharp`):** Replace `links` with `loadedLists: Map<string, List<Object>>` and `loadedRefs: Map<string, Object?>`, recorded in `included()`, `add()` (`[]` for new entities), `reload()`, and `settle()`. Assigning to an unloaded tracked entity's relation list throws `InvalidOperationException`.
  - **A3 (`DbContext.sharp`):** Recursive graph discovery in `add()` and `detectChanges()` over both `model.relations` and all `model.lists` (1:N and M:N) to arbitrary depth.
  - **A4 (`DbContext.sharp`):** Bidirectional fixup in `detectChanges()`: diff loaded lists against `loadedLists` and loaded refs/FKs against `loadedRefs`/`original`; process additions before removals so list moves reassign the inverse ref; pure removal clears ref+FK when optional or marks `Deleted` when required; clearing a loaded ref clears its FK instead of reading stale FK in `keyOf()`; contradictory ref/list or ref/FK edits throw `SaveChangesError`.
  - **A5 (`DbContext.sharp`):** Reconcile `[UsingEntity]` join rows from the same `loadedLists` diff, deleting `detectLinks()`.

## Fit Check
| Requirement | CURRENT | P (Patch detectLinks) | C (Read-only lists) | B (Compiler hooks) | A (Unified DetectChanges + entity_type) |
| --- | --- | --- | --- | --- | --- |
| R0 Coherent, zero silent loss or limits | ❌ | ❌ | ❌ | ❌ | ✅ |
| R1 1:N list add saves with FK | ❌ | ✅ | ❌ | ✅ | ✅ |
| R2 1:N remove orphan rule & move | ❌ | ✅ | ❌ | ✅ | ✅ |
| R3 Existing M:N list saving kept | ✅ | ✅ | ❌ | ✅ | ✅ |
| R4 Unloaded list never deletes rows | ❌ | ❌ | ✅ | ✅ | ✅ |
| R5 Ref & list edits never conflict | ❌ | ❌ | ✅ | ✅ | ✅ |
| R6 Recursive graph discovery | ❌ | ❌ | ✅ | ✅ | ✅ |
| R7 No silent agent traps | ❌ | ❌ | ✅ | ❌ | ✅ |

## Spike
Checked all existing `[InverseProperty]` and `[UsingEntity]` declarations in `sharp/composer/tests/Library/Data/` (`Post.sharp`, `Label.sharp`): both already declare `late List<T> { get; set; }` with no default `= []`, so A1 fits existing code with zero breaking changes.

## Picked Shape
**Shape A** — passes every R (R0–R7) under one Precedent (Entity Framework Core 10) with zero random limitations, zero O(N^2) hook overhead, and compile-time guards that prevent unloaded-list and FK-nullability traps before code ever runs.
