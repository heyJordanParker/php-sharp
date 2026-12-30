# A build does the work of its edit (Revision 5)

## Request

The language owner asked for a 100x faster compiler and approved this clean Zig + oxc shape to hand straight to builders:

- Mac body edit: about 8 ms of processor time (135x faster than today's 1,080 ms).
- Linux body edit: about 14 ms (75x faster, bounded by `stat()` over 5,853 files without a daemon).
- Signature edit: about 15 ms (70x faster, re-checking callers).
- First build of 5,853 files with all laws: under 3 processor seconds.
- Save memory: under 100 MB (down from 817 MB).
- Rules stay in Rust until native PHP# ships and matches Rust speed.

## Related requests

- First build of a large project: 3 s max, timed in processor seconds.
- Save feedback: under 0.3 s for full coverage of every issue, under 100 MB memory, incremental.

## Problem

An agent saving one method in a 5,853-file project waits 1,080 ms of processor time (8.7 billion instructions, 817 MB RAM). A cold first build takes 336 processor seconds (135.5 s in Lean laws, plus object-graph construction and repeated AST/IR walks).

## Why

Instant feedback on every save lets agents catch mistakes one line old without waiting seconds per edit or minutes per fresh checkout.

## Goal

Absurdly fast compilation, laws, and checking.

## Current state

`sharp build` prints every error after a save in 1,080 ms with 817 MB held. A first build takes 336 processor seconds (135.5 s in Lean laws), and a native build of 4,000 methods spends 85% of its 21 s in LLVM.

## Root cause

Mago's object-graph IR allocates, hashes, clones, and serializes every type, symbol, and diagnostic as heap objects, and each pass walks the graph separately. Profiling shows 80% of per-body instructions (895,000/body) are pure object-model overhead, compared with 11,268 instructions/body over flat integer tables (80x fewer) and 54 MB resident memory.

## Solution

Replace Mago's object-graph store and multi-pass checker with a four-part Zig + oxc architecture in Rust:

1. **Flat-table IR on disk (`mmap` `.sharp/project.tables`, Zig precedent):** Store declarations, types, scopes, and bodies as dense integer-indexed rows in one memory-mapped file. One crate (`tables`) owns reads and writes behind a file lock for concurrent builds.
2. **Single-pass rule engine in Rust (oxc precedent):** Walk each changed method body once, dispatching every rule registered for each node kind in that single walk so no rule queries tables twice. Keep all rules in Rust (do not self-host rules in PHP# until native PHP# ships and matches Rust speed).
3. **Gatekeeping 20-rule spike before porting all 411 rules:** Before rewriting all 411 error codes, implement the single-pass visitor on the 20 slowest real rules and the 791 hard bodies (currently 3.5M instructions/body in the legacy checker) to prove the 3-second cold-build bar holds on real code, not extrapolation.
4. **Fast codegen for `run`/`test`, LLVM only for `publish` (Zig precedent):** Emit machine code in one pass for dev/test loops; run LLVM optimization only on `sharp publish`.

## Ways

- **CURRENT:** 1,080 ms save, 817 MB RAM, 336 s first build. Fails every bar.
- **Rev 4 (flat tables + rules in PHP#):** Coupled a compiler rewrite to an unshipped self-hosted PHP# runtime and extrapolated 389 of 411 rules without spiking them. Rejected.
- **Rev 5 (picked, Zig + oxc in Rust):** Keeps the proven 80x flat-table win, keeps rules in Rust, spikes the 20 slowest rules + 791 hard bodies before the full port, and states the real 70x to 135x save numbers honestly.

## User's perspective

- After a save, an agent gets every diagnostic in ~8 ms on macOS, ~14 ms on Linux, or ~15 ms on a signature edit, under 100 MB RAM.
- A fresh checkout builds with all laws in under 3 processor seconds.
- Published binaries keep full LLVM optimization speed; dev runs and tests build without LLVM overhead.

## UX

No command, flag, `sharp.toml` key, or diagnostic text changes. Every existing error code and message stays identical.

## Architecture

```text
changed files ─▶ flat reader ─▶ .sharp/project.tables (mmap rows, crate: tables)
                                         │
                   one walk per changed method (Rust single-pass rule engine)
                                    ├──▶ diagnostics (all 411 rules)
                                    ├──▶ Z3 law prover (laws-are-proven-by-a-solver)
                                    └──▶ fast codegen (run/test) │ LLVM (publish only)
```

### Build slices

- **Slice 1 (Gatekeeping Spike, build first):** Implement the `tables` crate schema for declarations and bodies plus the Rust single-pass node visitor, and port the 20 slowest real error rules plus support for the 791 hard bodies. Measure cold build on 5,929 files and per-body instructions. Stop and adjust the visitor layout if cold build exceeds 1.5 s (leaving 1.5 s for Z3 laws under the 3 s bar).
- **Slice 2 (Incremental save + FSEvents/stat discovery):** Add `.sharp/project.tables` persistence, declaration-level dependency edges, macOS FSEvents change discovery, and Linux parallel `stat()` fallback. Prove ~8 ms Mac body save, ~14 ms Linux body save, ~15 ms signature save, and under 100 MB RAM.
- **Slice 3 (Full rule parity in Rust):** Port the remaining rules into the single-pass visitor in batches, deleting each legacy Mago rule only once the new rule matches 100% of its diagnostic lines on the planted-mistake corpus and the large project.
- **Slice 4 (Fast dev codegen vs LLVM publish):** Wire single-pass machine code generation for `sharp run` / `sharp test` and reserve LLVM optimization passes for `sharp publish`.

## sharp, `sharp/mago`

### Capabilities

No capability line changes; compiling and checking a project gets faster on both cold builds and incremental saves.

```diff
  # Capabilities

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
  - A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
  - A PHP# developer can have a project's laws proven.
  - A PHP# developer can see the smallest value tried that breaks a law. (not built)
  - A PHP# developer can have the build refuse a method that reads a table and then writes it outside a transaction. (not built)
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
  - A PHP# developer can draw a machine's graph.
  - A PHP# developer can check the effects a project declares against what its tests ran.
  - A PHP# developer can inspect the configured extensions.
  - A PHP# developer can list the files sharp processes.
  - A PHP# developer can get shell completions.
```

### Precedent

```diff
- - Incremental checking: salsa-style object caches.
+ - Compiler IR and codegen: Zig (dense flat tables, declaration-level dependencies, fast dev codegen, LLVM for publish).
+ - Single-pass rule dispatch: oxc (one AST/IR walk per changed method dispatching all rules in Rust).
```

### API

No public CLI command, `sharp.toml` key, or diagnostic format changes.

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

Unchanged (Z3 for laws via `laws-are-proven-by-a-solver`, LLVM for `sharp publish`).

## Related work

- Replaces the rejected revision 4 of `a-build-does-the-work-of-its-edit`.
- Integrates with `laws-are-proven-by-a-solver` (Z3 law proving, ~1.5 s cold budget).
- Self-hosting rules in PHP# is deferred to a separate future effort after native PHP# ships and matches Rust speed.

## Overlaps

- `crates/tables` becomes the single owner of `.sharp/project.tables`, replacing the legacy serialized Mago store and per-pass object caches.
- No public CLI command, `sharp.toml` setting, or diagnostic format changes.

## Verification

1. **Slice 1 gate:** Cold parse + single-pass check of 5,929 files (including the 20 slowest rules and 791 hard bodies) completes in under 1.5 processor seconds and under 100 MB RAM.
2. **Slice 2 gate:** On the 5,853-file project, Mac body save <= 10 ms, Linux body save <= 16 ms, signature edit <= 18 ms, peak RAM < 100 MB.
3. **Slice 3 gate:** 100% diagnostic parity against the legacy checker on the planted-mistake corpus, spec suite, and large project; full cold build with Z3 laws <= 3.0 processor seconds.
4. **Slice 4 gate:** Published binaries match today's LLVM benchmark speed; `sharp test` / `sharp run` compile without invoking LLVM.

## Done when

On CI's Mac and Linux test hosts, median of 3 runs on the 5,853-file project:
- First cold build (with Z3 laws) <= 3.0 processor seconds.
- Mac body save <= 10 ms (100x+ faster), Linux body save <= 16 ms (70x+ faster), signature edit <= 18 ms (60x+ faster), save peak RAM < 100 MB.
- Zero lost diagnostics compared to the legacy checker, and legacy Mago object-graph passes deleted.

## Revisions

- 5: Reset to Zig + oxc in Rust (keep rules in Rust, gate full port behind a 20-rule + 791-hard-body spike, state 70x to 135x save numbers explicitly).
- 1 to 4: Flat tables with rules in PHP# (rejected).
