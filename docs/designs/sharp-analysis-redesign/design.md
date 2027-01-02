# Redesign Sharp.Analysis into a zero-copy handle SDK

## Request

> start a new thread on that & the overarching shape; /show-mein that thread & then propose if this system needs redesigning
> (Architect, 01-01)

> okay, what changes about the specimen
> also challenge that & try to break it
> (Architect, 01-01)

> after you finished iterating, present & /show-methe latest version & tag me
> Approve
> (Architect, 01-01)

"Sharp.Analysis" is PHP#'s analyzer SDK (`sharp/composer/library/Sharp/Analysis/`) and Rust host (`sharp/mago/crates/extension/`). This design replaces the 44,463-LOC binary-IPC / PHP-`serialize` host and 51-file Mago `TAtomic` mirror with a ~2k-LOC Roslyn-style zero-copy handle SDK sequenced with native PHP removal.

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.
- Keep `check-runs-the-app` purity so project checks read app symbols without running app code.

## Problem

Writing a project check requires `[extension-hosts.*]` in `sharp.toml`, a `checks/host.php` worker bootstrap, `Plugin` + `NodeAnalysisHook` wiring, and traversing 51 Mago-internal `AtomicType` classes (`ResourceType`, `Placeholder`, `IntMaskOf`, 11 `TypeFlags`). `Sharp.Analysis` and `crates/extension` span 44,463 LOC (10,940 LOC PHP#, 19,551 LOC Rust/C host, ~14k LOC tests) to serialize `CodebaseMetadata` over binary codecs or two-pipe PHP `serialize` on the native branch.

## Why

Developers write one `[Analyzer]` class in `checks/` with zero config boilerplate, zero `host.php`, and zero Mago internals. `sharp build` runs checks directly against frozen Rust `CodebaseMetadata` and ASTs with automatic incremental rebuild skipping and no PHP engine.

## Goal

Keep PHP# native, fast, and free of legacy PHP/Mago architecture.

## Current state

- `sharp/mago/crates/extension/` runs `host.php` over a 6k+ LOC binary IPC codec (`protocol.rs`) or two-pipe PHP `serialize` on the native branch.
- `sharp/composer/library/Sharp/Analysis/` (233 files) mirrors `mago_codex::ttype::TAtomic`, splits `Linter` (`Rule`, `LintContext`) from `Analyzer`, and exposes 14 unused Psalm provider hooks.

## Root cause

`Sharp.Analysis` copied Psalm's out-of-process plugin protocol and Mago's internal `TUnion`/`TAtomic` types instead of Roslyn's in-process read-only analyzers, leaving 30k+ LOC of serialization and PHP-only type mirrors that break once PHP is removed.

## Solution

Replace the extension host and 233-file SDK with an in-process zero-copy handle table (`u32` handles into a thread-local Rust arena holding borrowed references to frozen `CodebaseMetadata` and parsed ASTs) and a ~2k-LOC PHP#-native SDK carrying full PHP# `TypeSymbol`s, unified `[Analyzer]` checks, `Diagnostic` + `TextEdit` code fixes, automatic Rust-side dependency logging, and isolated `checks/` compilation units. Measure real-project build + check CPU time for `crates/native/src/interpret.rs` (MIR interpreter) vs cached native `cdylib` (`dlopen` over the same handle ABI) and lock execution to whichever is faster.

## Ways

| Requirement / Capability | CURRENT | Zero-copy handle SDK (picked) | Two-pipe serialize host | C# unionless Roslyn subset |
|---|---|---|---|---|
| Zero PHP engine dependency | no | yes | no | yes |
| Zero `host.php` / `[extension-hosts.*]` | no | yes | no | yes |
| Full PHP# types (`Union`, `Literal`, `Nullable`, `Tuple`, `Function`, `PhpArray`) | yes (Mago) | yes | yes (Mago) | no |
| Unified syntax + semantic `[Analyzer]` with `TextEdit` fixes | split | yes | split | yes |
| Automatic no-change rebuild skip | manual | yes | manual | yes |
| `check-runs-the-app` isolation | yes | yes (`checks/` unit) | yes | yes |

- `CURRENT` fails native PHP removal because the PHP engine is deleted and the pipe host relies on PHP `serialize`.
- Two-pipe serialize carries 30k+ LOC of IPC debt and double-copies `CodebaseMetadata`.
- C#'s unionless `ITypeSymbol` cannot distinguish `int|string` or `Voucher|Coupon` from `Any`.

## User's perspective

- **New:** Drop a `[Analyzer]` class in `checks/`; `sharp build` discovers and runs it automatically with full PHP# symbol types, syntax trees, and `TextEdit` fixes.
- **Removed:** `checks/host.php`, `[extension-hosts.*]` in `sharp.toml`, `Worker.run()`, `AtomicType`, `TypeFlags`, and `Codebase.multiple*`.
- **Preserved:** `typeof(...)`, `nameof(...)`, `check-runs-the-app` isolation, `--no-extensions`, `TextEdit` code fixes, and zero-rerun incremental caching on unchanged symbols.
- **Visibility rule (`too-wide-member` / `unused-class`):** A project check's `typeof(...)` or `nameof(...)` reference to an app symbol counts as an external use of that symbol (outside its namespace), so `too-wide-member` and `unused-class` do not flag a public app class or attribute solely because only `checks/` names it. No `[Kept]` workaround is required; `check-runs-the-app` still forbids running or instantiating app code.

## UX

```sharp
import Sharp.Analysis.{Analyzer, AnalysisContext, Diagnostic, CodeFix};
import App.Web.{Route, Authorize};

[Analyzer]
public class RequireAuth : Analyzer {
    public void analyze(AnalysisContext context) {
        for (const m of context.methodsWith(typeof(Route))) {
            if (!m.hasAttribute(typeof(Authorize)))
                context.report(Diagnostic.error(m.span, `Missing [Authorize] on ${m.name}`, fixes: [CodeFix.insertBefore(m.span, "[Authorize]\n")]));
        }
    }
}
```

- Removing `host.php`, `[extension-hosts.*]`, `AtomicType`, and the 14 unused Psalm provider channels was explicitly approved by the Architect.
- No `UX.md` changes.

## Architecture

```text
BEFORE:
sharp build -> crates/extension (protocol.rs / PHP serialize pipes) -> host.php Worker -> 233-file Sharp.Analysis

AFTER:
sharp build (frozen CodebaseMetadata + ASTs)
  -> crates/extension HandleArena (thread-local u32 -> borrowed &CodebaseMetadata / &AstNode + read hash log)
  -> Executor (measured winner: crates/native/src/interpret.rs MIR OR cached native cdylib via dlopen)
  -> checks/ unit (isolated, check-runs-the-app) -> ~2k-LOC Sharp.Analysis SDK (TypeSymbol, SyntaxNode, Diagnostic + CodeFix)
```

### Architect's five questions

1. **One Precedent:** Yes. Roslyn `DiagnosticAnalyzer` + `CodeFixProvider` (separate read-only analyzer assembly, unified syntax/semantic diagnostics, code fixes, direct in-memory symbol API).
2. **Module Precedent holds:** Yes. `sharp/mago/Precedent.md` already names Roslyn's analyzers.
3. **First principles:** Frozen `CodebaseMetadata` and parsed ASTs already live in Rust memory during `sharp build`. Exposing opaque `u32` handles via a thread-local `HandleArena` eliminates copying into `Mixed` and all IPC codecs; dependency hashes are recorded automatically on each handle read.
4. **Architecture support:** Today's `crates/extension` works around the missing native bridge with two-pipe PHP `serialize`. Replacing it with `HandleArena` plus the measured executor fixes the architecture directly.
5. **Simple, consistent API:** One `[Analyzer]` interface with `analyze(AnalysisContext)` covers both syntax/style (`context.syntaxTrees()`) and semantic checks (`context.methodsWith(...)`, `context.classes()`, `context.typeOf(...)`), returning `Diagnostic` with optional `CodeFix` (`TextEdit`).

### Handle binding and execution benchmark

- **Handle table:** `HandleArena<'a>` holds `Vec<HandleEntry<'a>>` (`Class(&'a ClassLikeMetadata)`, `Method(&'a FunctionLikeMetadata)`, `Property(&'a PropertyMetadata)`, `Type(&'a TUnion)`, `SyntaxNode(FileId, NodeId)`, `Attribute(&'a AttributeMetadata)`). PHP# wrapper structs carry a single `u32` handle and call `Sharp\Internal\Analysis::*` intrinsics borrowing the entry in place.
- **Full PHP# `TypeSymbol` variants:** `NamedTypeSymbol`, `UnionTypeSymbol`, `LiteralTypeSymbol`, `NullableTypeSymbol`, `TupleTypeSymbol`, `FunctionTypeSymbol`, `PhpArrayTypeSymbol`, `PrimitiveTypeSymbol`, `NeverTypeSymbol`, `AnyTypeSymbol`.
- **Execution spike:** Benchmark a real project with its `checks/` suite on both `crates/native/src/interpret.rs` (MIR) and compiling `checks/` once to a cached native `cdylib` loaded via `dlopen` against the same `extern "C"` handle-table ABI. Lock the faster backend as the sole executor.
- **Deleted:** legacy binary protocol, two-pipe PHP `serialize` host, `AtomicType` 51-file mirror, `Worker`, `Linter` protocol, and 14 unused Psalm provider channels (~30k+ LOC removed).

### Breadboard

none

## sharp, `sharp/mago`

### Capabilities

```diff
  # Capabilities

  ## Projects and packages
  - A developer can install PHP# with one command.
  - A PHP# developer can create a web project in the one shape: app/, tests/ and sharp.toml.
  - A PHP# developer can create a console project in the one shape: app/, tests/ and sharp.toml.
  - A PHP# developer can set a project's name, version, namespace and excluded paths in sharp.toml.
  - A PHP# developer can set the web server in sharp.toml.
- - A PHP# developer can set the extension hosts in sharp.toml.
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

- A project's own checks: Roslyn's analyzers (`DiagnosticAnalyzer` + `CodeFixProvider`, separate analyzer unit).

### API

```diff
  - The commands `sharp --help` lists.
    `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
  - sharp.toml, the project's settings.
    - `cores` and `limit` of a task.
  - .sharp/, the compiled project the runtime reads.
+ - `Sharp.Analysis`: `[Analyzer]`, `AnalysisContext`, `TypeSymbol`, `ClassSymbol`, `MethodSymbol`, `PropertySymbol`, `AttributeData`, `SyntaxTree`, `SyntaxNode`, `Diagnostic`, `CodeFix` (`TextEdit`).
```

### Depends on

`crates/codex`, `crates/syntax`, `crates/native`.

## Related work

- Decisions: none.
- Designs: sequenced with the native PHP-removal work so native drops the two-pipe PHP `serialize` host instead of porting it.
- Other projects: consumer projects migrate custom checks to `[Analyzer]` in `checks/`.

## Overlaps

none. `Sharp.Analysis` owns all project check and lint rules; `crates/extension` owns `HandleArena` and the executor.

## Verification

1. `sharp build` on a project with `checks/RequireAuth.sharp` reports the missing `[Authorize]` diagnostic with its `TextEdit` fix, rejects importing/running app code (`check-runs-the-app`), and runs with no PHP binary on `PATH`.
2. A check inspects `Voucher|Coupon`, `int|string`, `1|2`, `int?`, tuple, function, and plain-PHP array types via `TypeSymbol` without falling back to `Any`.
3. Re-running `sharp build` with no relevant symbol edits skips re-executing the analyzer (0 analyzer runs).
4. Recorded CPU seconds for MIR interpreter vs cached native `cdylib` on a real project build + check suite, with the faster backend active.

## Done when

`sharp build` runs `checks/` `[Analyzer]` classes with zero PHP engine, zero `host.php`, zero `[extension-hosts.*]`, full PHP# `TypeSymbol` coverage, `TextEdit` fixes, `check-runs-the-app` enforcement, automatic no-change rebuild skips, and the legacy IPC / `AtomicType` trees deleted.

## Revisions

- 1: Initial design after Architect approval of the v2 zero-copy handle SDK proposal, incorporating zero-copy handle binding, full PHP# `TypeSymbol` coverage, unified linter/`TextEdit` fixes, and the MIR-vs-`cdylib` benchmark requirement.
- 2: Clarified that a check's `typeof(...)` / `nameof(...)` reference counts as an external use for `too-wide-member` and `unused-class`, eliminating `[Kept]` workarounds on app classes named by project checks.
