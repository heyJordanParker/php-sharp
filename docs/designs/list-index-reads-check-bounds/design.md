# A `List` index fails the build unless its bounds are shown, with safe `List` helpers

## Request

From the 12-19 safety features and the 01-01 holistic `List` API review: a `List` read `x[i]` and write `x[i] = v` carry `when 0 <= i && i < x.count()`, paired with the `List` helpers the repository needs (`first()` with `when items.isNotEmpty()`, 0-arg `firstOrNull()`, `singleOrNull()`), matching `when` preconditions on all `List` methods that throw on their input (`last`, `removeFirst`, `removeLast`, `removeAt`, `set`, `insert`, `slice`, `chunked`, `windowed`, `min`, `max`, `minBy`, `maxBy`), and `kotlin.collections` precedent (with departures `insert` and `null` for `-1`). Full details and migration list (~40 library files, including `Codebase.sharp`) stand in `examples.md`.

## Related requests

- Ruling on strictness: adding a compile error enforcing a precondition once `when` exists is more strictness, not a specimen change.
- Precedent (`sharp/mago/Precedent.md`): Ada 2012's `Pre`, shown at each call as SPARK does.

## Problem

A developer writes `this.environment.arguments()[1]` without checking `count()`. Today `sharp build` reports `INFO No issues found.`, and running with no arguments crashes with `ArgumentOutOfRangeException` and exit 101.

## Why

Out-of-range `List` reads and writes fail at build time instead of in production, with help pointing straight to `getOrNull(i)` or the exact guard.

## Goal

none

## Current state

1. `sharp/mago/crates/analyzer/src/expression/array_access.rs` checks that a `List` index is `int` and (`check_constant_list_index`) refuses out-of-range literal indices on class-constant lists inside constant expressions or patterns.
2. `sharp/mago/crates/analyzer/src/facts.rs` checks `when` on `Call` and `Instantiation`, skips bodies when `!context.codebase.has_conditions()`, and never checks `ArrayAccess`.
3. `docs/spec.md` (Section 12) says `x[i]` and `x[i] = v` throw `ArgumentOutOfRangeException` at run time; `sharp/mago/crates/analyzer/tests/sharp.rs` (`a_list_read_takes_any_int_index_under_strict_list_index_checks`) asserts `items[-1]` compiles.

## Root cause

A `List` index carries no compile-time precondition. Spec Section 12 types `x[i]` and `x[i] = v` for any `int`, so no rule asks `facts.rs` to prove `0 <= i && i < x.count()`. At run time, `zend_undefined_offset` in `Zend/zend_execute.c` throws `ArgumentOutOfRangeException` and exits 101 when uncaught.

## Solution

Check `0 <= i && i < x.count()` on every PHP# `List` index read `x[i]` and write `x[i] = v` in `facts.rs` + `facts/proof.rs`. Add monotonic `for`-loop bounds, pure local equalities, and count-preserving `List` element writes to `facts.rs`, and migrate existing unproven `List` accesses in the repository.

## Ways

| Requirement / Capability | CURRENT | A: Check in `facts.rs` (SPARK prover) | B: Separate range tracker in `array_access.rs` |
| --- | --- | --- | --- |
| `arguments()[1]` without count check fails build naming `getOrNull(1)` | no | yes | yes |
| `if (0 <= i && i < x.count())` and `when` preconditions prove `x[i]` | yes | yes | no |
| `for (let i = 0; i < x.count(); i++) { x[i]; }` compiles cleanly | yes | yes | yes |
| `x[i] = v` proves bounds and preserves `x.count()` across writes | no | yes | no |
| Tuples, `Map`, `Set`, and plain PHP keep existing behavior | yes | yes | yes |
| Single precondition prover (Ada 2012 / SPARK precedent) | yes | yes | no |

- CURRENT fails rows 1 and 4: `this.environment.arguments()[1]` compiles and exits 101 at run time.
- B fails rows 2, 4, and 6: `array_access.rs` lacks `when` context, Omega arithmetic, and `facts.rs` invalidation.

## User's perspective

- Unproven `this.environment.arguments()[1]` fails the build naming `1 < this.environment.arguments().count()` and suggesting `this.environment.arguments().getOrNull(1)`.
- Proven reads (`if`, `isNotEmpty()`, `for` loops, `const n = items.count()`, `when`, known-length literals/constants) compile cleanly.
- Tuples (`[A, B]`), `Map`, `Set`, custom indexers, and plain `.php` files are unchanged.

## UX

A developer reads `this.environment.arguments()[1]` and runs `sharp build`.

Before: `INFO No issues found.`, then `ArgumentOutOfRangeException` and exit 101.

After: `IssueCode::UnshownCondition` (`unshown-condition`) names the unproven bound (`1 < this.environment.arguments().count()`) with help naming `this.environment.arguments().getOrNull(1)` for reads, or `if (…)` / `add(…)` for writes (full examples in `examples.md`).

UX change: new compile error on unproven `List` reads/writes (approved by the 12-19 safety-features ruling). No `UX.md` changes.

## Architecture

Before: `array_access.rs` checks `int` index + constant-expr class constants; `facts.rs` skips when `!has_conditions()` and checks `Call` / `Instantiation` only.

After:
- `sharp/mago/crates/analyzer/src/artifacts.rs`: add `has_list_index: bool`.
- `sharp/mago/crates/analyzer/src/expression/array_access.rs`: set `artifacts.has_list_index = true` on PHP# non-tuple `TArray::List` accesses.
- `sharp/mago/crates/analyzer/src/facts.rs`:
  - Run `check_calls` when `dialect.is_sharp() && (codebase.has_conditions() || artifacts.has_list_index)`.
  - Check `ArrayAccess` reads and `Assignment` / `UnaryPrefix` / `UnaryPostfix` `ArrayAccess` targets before `self.write`.
  - Monotonic `for`-loop bounds: for `let i = init; cond; step`, if `i` is only written by `step` (`i++`/`++i`/`i += k` with `k >= 0`, or `i--`/`--i`/`i -= k` with `k >= 0`) and `init` is unmodified in the loop, learn `i >= init` (or `i <= init`).
  - Pure `LocalDeclaration` equality: learn `local == value` in `facts.known` when `!self.writes(&self.normal(&value))`.
  - Count-preserving element write: in `Path::write`, writing `list[i] = v` on a `List` keeps facts that only read `count(list)`.
- `sharp/mago/crates/analyzer/src/facts/proof.rs`:
  - Add `check_list_index(access, is_write, facts)` checking `0 <= i && i < count(x)` and reporting `IssueCode::UnshownCondition` (skipping tuples where `tuple_names.is_some()`, non-`List`, and non-`int` indices).
  - Resolve class-constant fixed-length `TList::known_count` in `count(...)`.
- `sharp/composer/library/Sharp/ListMembers.sharp`: add `first()` (`when items.isNotEmpty()`; `first(predicate)` keeps its throw on data), 0-arg `firstOrNull()` (`predicate = null`), and `singleOrNull()`; add `when` preconditions on `last`, `removeFirst`, `removeLast`, `min`, `max`, `minBy`, `maxBy` (`when items.isNotEmpty()`), `removeAt`/`set` (`0 <= index && index < list.count()`), `insert` (`0 <= index && index <= list.count()`), `slice` (range inside list), and `chunked`/`windowed` (`size >= 1`). Copy `kotlin.collections` (departures: `insert`, `null` for `-1`).
- Migrate `docs/spec.md`, all ~40 `sharp/composer/library/Sharp/` files (including one proven reply helper for `Analysis/Analyzer/Codebase.sharp`'s ~20 `multipleX([name])[0]` reads), `sharp/mago/crates/analyzer/tests/sharp.rs`, and `Zend/tests/sharp/` (details in `examples.md`).

### Answers to the five architecture questions

1. **Single system precedent:** Yes. Copies Ada 2012 / SPARK whole: `Index_Check` uses the same prover (`facts.rs` + `proof.rs` + `omega.rs`) as `Pre` (`when`).
2. **Module precedents hold:** Yes (`sharp/mago/Precedent.md`: Ada 2012 / SPARK, Rust errors, Go errors-only build).
3. **First principles:** Each `List` access derives `0 <= i && i < x.count()` from its receiver and index against path facts; no duplicate bounds state.
4. **Architecture support:** Fixes four gaps directly in `facts.rs` (`has_conditions()` gate, `Assignment` LHS traversal, monotonic `for` bounds, count-preserving element writes).
5. **Simple, consistent API:** No new syntax or API; uses existing `x[i]`, `x.getOrNull(i)`, `x.count()`, `isEmpty()`, `isNotEmpty()`, `when`.

### Breadboard

none

## sharp, `sharp/mago`

### Capabilities

```diff
 ## Projects and packages
 - A developer can install PHP# with one command.
 - A PHP# developer can create a web project in the one shape: app/, tests/ and sharp.toml.
 - A PHP# developer can create a console project in the one shape: app/, tests/ and sharp.toml.
 - A PHP# developer can set a project's name, version, namespace and excluded paths in sharp.toml.
 - A PHP# developer can set the web server in sharp.toml.
 - A PHP# developer can set the extension hosts in sharp.toml.
 - A PHP# developer can write checks of their own, which run in every build.
 - A PHP# developer can name any class, method, property or enum case of the app in a check, and a rename that forgets the check stops the build.
 - A PHP# developer can move a composer.json project to a sharp.toml, once.
 - A PHP# developer can list a project's packages in a composer.json beside sharp.toml.
 - A PHP# developer can pin each package's version in composer.lock.
 - A PHP# developer can install a project's packages.
 - A PHP# developer can require a package and install it.
 - A PHP# developer can use any Composer repository.
 - A PHP# developer can run Composer plugins and scripts.
 - A PHP# developer can set which package versions are stable enough.
 - A PHP# developer can declare which packages a project conflicts with, replaces or provides.
 - A PHP# developer can list a project's packages in sharp.toml, and the packages of one feature alone.
 - A PHP# developer can take a package from a registry, a git repository, a folder or an archive.
 - A PHP# developer can list a package for one platform alone.
 - A PHP# developer can choose the registries and their order, and pin a package to one of them.
 - A PHP# developer can limit the version of a package the project doesn't list.
 - A PHP# developer can force the version of a package, whatever another package asks for.
 - A PHP# developer can hold back new releases, allow prereleases, or test the oldest allowed versions.
 - A PHP# developer can trust that no version with a known vulnerability is picked, unless the project lists it.
 - A PHP# developer can restore the exact files sharp.lock pins, offline once they are cached.
 - A PHP# developer can remove and update a package.
 - A PHP# developer can list the packages, the outdated ones and the vulnerable ones.
 - A PHP# developer can see why a package is installed.
 - A PHP# developer can use a JavaScript or TypeScript package from npm in a page. (not built)
 - A PHP# developer can show a React, Svelte or Vue component from npm in a page. (not built)
 - A PHP# developer can show a component of their own React, Svelte or Vue folder in a page. (not built)
 - A PHP# developer can keep a registry's login outside the project.
 - A PHP# developer can keep several projects in one repository under one sharp.lock.
 - A PHP# developer can build, test, format and restore all of them at once.
 - A PHP# developer can use one project of a workspace from another.
 - A PHP# developer can write a library, whose public classes need no user in its own project.
 - A PHP# developer can install a library that has only a sharp.toml from a folder, git or an archive.
 - A PHP# developer can run every command from any folder inside a project.
 - A PHP# developer can split sharp.toml across several files.

 ## Build
 - A PHP# developer can check a project.
 - A PHP# developer can see the line of code each error is about.
 - A PHP# developer can trust that a program that builds holds no mistake the compiler knows of.
 - A PHP# developer can state what a method or a constructor takes.
 - A PHP# developer can trust that every call meets that condition.
+- A PHP# developer can trust that every `List` index read or write is within the list's bounds.
 - A PHP# developer can trust that no code stands twice in a project.
 - A PHP# developer can have a project's laws proven.
 - A PHP# developer can see the smallest value tried that breaks a law. (not built)
 - A PHP# developer can trust that no method reads a table and then writes it outside a transaction. (not built)
 - A PHP# developer can compile a project.
 - A PHP# developer can have a project checked and compiled again after each save.
 - A PHP# developer can run any number of sharp commands on one project at once, and none waits for another.
 - A PHP# developer can format a project.
 - A PHP# developer can apply a project's fixes.
 - A PHP# developer can publish a project with only what the runtime reads.
 - A PHP# developer can publish an app as a container image, with no Dockerfile and no Docker.
 - A PHP# developer can push that image to a registry with the login Docker already keeps.
 - A PHP# developer can write that image to a file, or load it into a running Docker or Podman.
 - A PHP# developer can publish one image for several processor types.
 - A PHP# developer can set an image's name, tags, base image, ports, variables, labels and user in sharp.toml.
 - A PHP# developer can convert PHP files into PHP# files.
 - A PHP# developer can rename a declaration and every use of it.
 - A PHP# developer can move a class into another namespace.
 - A PHP# developer can move every class of a namespace into another namespace.

 ## Run and test
 - A PHP# developer can build a project and run it.
 - A PHP# developer can choose the URL a web project listens on.
 - A PHP# developer can run the last build without building again.
 - A PHP# developer can run a lone file with no project around it.
 - A PHP# developer can keep a project running and restart it when a file changes.
 - A PHP# developer can run the tests an edit can reach, and see how many it skipped.
 - A PHP# developer can have the tests an edit can reach run again after each save, or only checked and compiled.
 - A PHP# developer can run all of a project's tests.
 - A PHP# developer can see each failed test with its place, both values and what it printed.
 - A PHP# developer can see how long a test, a build and a task take on an idle computer, with the work of all cores, the work of the slowest one and the waits.
 - A PHP# developer can set a limit on a task's time, which ends the task and fails it.
 - A PHP# developer can have a test that never ends stopped, failed and named.
 - A PHP# developer can test an app against a real database or server.
 - A PHP# developer can be sure a test reaches nothing real that its test module doesn't bind.
 - A PHP# developer can have a test of two calls at once run in every order the calls can take. (not built)
 - A PHP# developer can make an outside service fail in a test. (not built)
 - A PHP# developer can have a test with a parameter run on many values that meet its `when` condition, and see the smallest value that fails. (not built)
 - A PHP# developer can run a list's map or filter on every core.
 - A PHP# developer can run a task from sharp.toml, after the tasks it depends on.
 - A PHP# developer can give a task arguments, with defaults and a list of allowed values.
 - A PHP# developer can set a task's folder and its environment variables.
 - A PHP# developer can run any installed package's program in a task, test-only packages included.
 - A PHP# developer can skip a task when nothing it reads or writes changed.
 - A PHP# developer can list the project's tasks with their descriptions.

 ## Data
 - A PHP# developer can add an empty migration.
 - A PHP# developer can apply a project's pending migrations.
 - A PHP# developer can print a key for the key ring SHARP_KEYS.

 ## Inspect
 - A PHP# developer can read how a part of the language works, with no network.
 - A PHP# developer can see which part of the guide explains a build error.
 - A PHP# developer can see a file's syntax tree.
 - A developer can write a highlighter from what each word of a file is.
 - A PHP# developer can see a file's outline.
 - A PHP# developer can see what a declaration is, by its name, and every use of it.
 - A PHP# developer can see which methods are like one, by its name.
 - A PHP# developer can draw a machine's graph.
 - A PHP# developer can check the effects a project declares against what its tests ran.
 - A PHP# developer can inspect the configured extensions.
 - A PHP# developer can list the files sharp processes.
 - A PHP# developer can get shell completions.
 - A PHP# developer can inspect a symbol's resolved call, route, event, and test graph with `sharp graph`.
 - A PHP# developer can read multiple classes or files in parallel with `sharp read`.
 - A PHP# developer can run parallel searches with enclosing files via `sharp search`.
```

### Precedent

From `sharp/mago/Precedent.md`: Ada 2012's `Pre` shown as SPARK does; Rust errors; Go errors-only build. No deviations.

### API

```diff
 - The commands `sharp --help` lists.
   `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
 - sharp.toml, the project's settings.
   - `cores` and `limit` of a task.
 - .sharp/, the compiled project the runtime reads.
```

### Depends on

Unchanged (`sharp/mago/Module.md`).

## Related work

Decisions: none
Designs: `docs/designs/one-to-many-lists-save-their-changes/design.md` (shares `sharp/composer/library/Sharp/Data/` files).
Other projects: none

## Overlaps

none

## Verification

1. `cargo test -p mago-analyzer` in `sharp/mago`: verifies `arguments()[1]` fails with `unshown-condition` naming `getOrNull(1)`, `items[-1]` and unproven `items[i] = v` fail, proven reads/loops/element writes/tuples pass, and `items.clear(); items[0];` fails.
2. `sharp build` and spec tests pass after migrating repository `List` accesses.

## Done when

- `this.environment.arguments()[1]` with no count check fails `sharp build` with `unshown-condition` and help naming `getOrNull(1)`.
- Proven `List` reads/writes compile cleanly; unproven `List` writes fail with write-specific help.
- Repository `List` accesses in `sharp/composer/library/Sharp/`, `docs/spec.md`, and tests are migrated and pass CI.

## Revisions

- Rev 3: Tightened helpers to `first()` (`when items.isNotEmpty()`), 0-arg `firstOrNull()`, and `singleOrNull()` only (removed speculative helpers and `indexed()`), added `when` on `insert`, `slice`, `chunked`, and `windowed`, named `kotlin.collections` precedent, and covered all ~40 library files including `Codebase.sharp`.
- Rev 2: Expanded with holistic `List` API helpers and matching `when` preconditions on throwing `List` methods.
- Rev 1: Initial design enforcing `0 <= i && i < x.count()` on `List` reads and writes via `facts.rs` / `facts/proof.rs`.
