# Agent code-reading CLI upgrade (`sharp trace`, `sharp search`, `sharp graph`, `sharp read`)

## Request

> if those approaches reduced token count in testing, sure
> but for verification, run them on sonnet agents vs without them on a number of tasks & make sure that token cost & price for implementation goes down with no loss of quality (ideally a small gain)
> (Architect, 01-02)

Combine the proven budgeted/paginated `sharp trace` engine (`origin/goal-code-read-b`) with the horizontal `sharp search`, `sharp graph`, and `sharp read` orientation wins (`origin/goal-code-read-a`), verified via A/B Sonnet implementation benchmarks proving lower token cost and price with equal or better quality.

## Related requests

- Keep `sharp` inspect commands fast, bounded, and directly composable for coding agents.

## Problem

Agents spend 3 to 6 shell turns hopping from `sharp search` to route/constants files, controllers, DI modules, and callees because search hits omit their enclosing member, `sharp graph` has no project/namespace map, `sharp read` cannot batch a namespace, and long traces silently truncate past 30,000 characters.

## Why

Giving agents a single budgeted, paginated `sharp trace` plus enclosing-member search hits and namespace maps cuts discovery turns, eliminates silent truncation, and lowers total implementation token cost and price.

## Goal

Reduce agent implementation token cost and dollar price on PHP# codebases while preserving or improving implementation quality.

## Current state

`sharp search` prints file:line without enclosing member names; `sharp graph` requires a specific symbol; `sharp read` requires file paths or exact class names; no `sharp trace` command exists; method-read-as-value uses and plain PHP calls are missed by the analyzer.

## Root cause

PHP#'s inspect subcommands were built individually around single-symbol lookups rather than bounded, composable call-graph slicing for agent context windows.

## Solution

Add budgeted, paginated `sharp trace` (28,000-char default limit, `--page N`, route/error/`file:line`/no-arg/`[Test]` entry points, static-field read filtering, AST-backed lambda route slicing, `Complete:` guarantee, `.sharphtml` view tracing) and upgrade `sharp search` (enclosing member per hit), `sharp graph` (project and namespace maps), and `sharp read` (namespace batching, inherited members, PHP#-first ranking, weighted nearest-name suggestions), plus the two analyzer use-tracking fixes.

## Ways

| Requirement / Capability | CURRENT | Combined B `trace` + A CLI wins (picked) | A only (unbounded compacted `trace`) | B only (`trace` without `search`/`graph`/`read` upgrades) |
|---|---|---|---|---|
| Fits under 30k-char shell limit with `--page N` | no | yes | no | yes |
| Route, error, `file:line`, `main`, and `[Test]` entry points | no | yes | partial | partial (no `[Test]`) |
| 80-90% noise cuts on routes & static fields | no | yes | no | yes |
| Enclosing member on `sharp search`, `graph` maps, `read <Namespace>` | no | yes | yes | no |
| Exact line numbers preserved for edits | yes | yes | no | yes |

## User's perspective

An agent finds a hit with `sharp search` (seeing `path:line in Class.member`), traces a route (`sharp trace "/orders/7"`), error (`sharp trace "the cart is empty"`), or symbol in one bounded call, and fetches additional pages in parallel (`--page 2`, `--page 3`) with a `Complete:` guarantee.

## UX

```text
$ sharp search "refund"
app/Shop/Checkout.sharp:9 in Checkout.pay: ...

$ sharp trace "/orders/7"
# OrderController.show, route GET /orders/{id} (guard: RequireAuth)
...
Complete: all called project methods and bound modules shown.
```

- No `UX.md` changes.

## Architecture

- **Split `trace` into focused modules** (`entry.rs`, `slice.rs`, `page.rs`, `format.rs`) inside the commands folder rather than one monolithic file.
- **Entry resolution (`entry.rs`):** Supports `Method`, `Class`, inherited member, `file:line`, quoted route path (matching route patterns + group guards via AST spans, not regexes), quoted error message, zero-arg `main`, and `[Test]` methods (resolving fakes from `ModuleKind::Test` over `ModuleKind::Base`).
- **Slicing & filtering (`slice.rs`):** BFS with intra-class 0-hop, multi-override +1-hop, static-field read filtering (only printing statics read by traced code), AST-backed lambda route slicing, `.sharphtml` view tracing, symbol-resolved utility helper summarization (never short-name regex matching), and shared `mago_analyzer::reach::called_by_the_library` + offset-bearing `resolved_names`.
- **Pagination (`page.rs`):** Default `--limit 28000`, deterministic `--page N`, printing `Page 1 of N` with parallel follow-up commands and `Complete:` on the final page.
- **Horizontal CLI (`search.rs`, `graph.rs`, `read.rs`):** Enclosing member on `.sharp` search hits via `outline::members`; `sharp graph` no-arg project map and `<Namespace>` API map; `sharp read <Namespace>` and inherited members with PHP#-before-stub priority and weighted nearest-name suggestions.
- **Analyzer fixes:** Record method-read-as-value as a use and track calls in plain PHP files.

### Architect's five questions

1. **One Precedent:** Yes. Sourcegraph / Roslyn symbol-resolved call-graph slicing adapted for bounded agent context windows.
2. **Module Precedent holds:** Yes. Extends `sharp`'s existing inspect command family (`show`, `graph`, `read`, `search`).
3. **First principles:** Agents pay per token and per turn; every inspect command should answer the whole question in one bounded, exact-line call without silent truncation.
4. **Architecture support:** Yes. Reuses Mago's codex, `outline::members`, `ReferenceGraph`, and `called_by_the_library` with zero duplicate symbol tables.
5. **Simple, consistent API:** One new `sharp trace` command plus natural extensions to `sharp search`, `sharp graph`, and `sharp read`.

### Breadboard

none

## sharp CLI commands, `sharp/mago/src/commands`

### Capabilities

none (extends existing Inspect capabilities: `sharp graph`, `sharp read`, `sharp search`, plus `sharp trace`).

### Precedent

No change to existing `sharp/mago/Precedent.md` entries.

### API

```diff
  - The commands `sharp --help` lists.
    `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
+   `sharp trace [SYMBOL|PATH|TEXT]... [--limit N] [--page N]` prints a bounded, paginated call-graph slice with route, error, `file:line`, `main`, and `[Test]` entry points.
+   `sharp search` includes the enclosing member on `.sharp` hits; `sharp graph` accepts no args or a `<Namespace>`; `sharp read` accepts a `<Namespace>` and inherited members.
  - sharp.toml, the project's settings.
    - `cores` and `limit` of a task.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

`crates/codex`, `crates/analyzer`, `crates/orchestrator`, `crates/syntax`.

## Related work

- Decisions: none.
- Designs: harvests from `origin/goal-code-read-a` and `origin/goal-code-read-b`.
- Other projects: none.

## Overlaps

none.

## Verification

1. Unit & integration tests covering `sharp trace` (route, error, `file:line`, `main`, `[Test]` test-module fakes, `.sharphtml` views, static-field filtering, lambda slicing, `--limit`/`--page`, `Complete:`), `sharp search` enclosing members, `sharp graph` project/namespace maps, `sharp read <Namespace>`, and both analyzer fixes.
2. **A/B Sonnet agent benchmark (required by Architect):** Run a representative suite of real implementation tasks on Sonnet agents **with** these upgraded `sharp` CLI tools vs **without** them (baseline `sharp`), measuring total input/output tokens, dollar price, turn count, and task pass/quality rate. Confirm token cost and dollar price decrease with zero loss of quality (ideally a small quality gain).

## Done when

All unit/integration tests pass, `sharp/bin/pre-land` passes, and the A/B Sonnet benchmark proves lower token cost and dollar price with equal or better implementation quality.

## Revisions

- 1: Initial design after Architect approval, combining `goal-code-read-b`'s budgeted/paginated `sharp trace` engine with `goal-code-read-a`'s horizontal `search`/`graph`/`read` upgrades and adding the required A/B Sonnet token/price/quality verification gate.
