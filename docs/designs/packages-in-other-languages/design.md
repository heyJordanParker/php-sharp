# Foreign packages: one C ABI core for C, Rust, and Go (Revision 15)

## Request

Reset foreign-package interop to the cleanest first-principles architecture based on modern industry precedent, replacing revision 10's raw C++ ABI import, unstable `rustdoc` JSON scraping, runtime borrow-checker, and `conda-forge` toolchain bundling.

## Related requests

- Pure PHP# programs run natively from `master`.
- Legacy PHP packages stay isolated behind a foreign-package boundary and never leak PHP quirks into PHP#'s core compiler IR.

## Problem

PHP# apps have no native, low-overhead way to call established C, Rust, or Go libraries. Revision 10 attempted to solve this by importing raw C++ headers (templates, STL, exceptions), scraping unstable `rustdoc` JSON to auto-import generic Rust crates like `axum`, building a runtime borrow-checker, and bundling four foreign toolchains plus `conda-forge` inside `sharp restore`.

## Why

A single, rock-solid C ABI core gives PHP# direct native calls into C, Rust, Go, and C++ (`extern "C"`) libraries with minimal compiler complexity and zero meta-build-system bloat, aligned with browser-only npm packages under one restore and one checker.

## Goal

Give PHP# developers direct, fast access to established native libraries across C, Rust, and Go through one clean, maintainable FFI boundary.

## Current state

No native foreign-package importer is built yet; PHP#'s only bridge is PHP's FFI extension (~82 ns/call).

## Root cause

Revision 10 tried to bypass fundamental ABI boundaries that no mainstream language bypasses:
- **Rust has no stable ABI:** `repr(Rust)` struct layouts and calling conventions change across compiler versions, generics have no compiled symbol until monomorphized inside `rustc`, and traits/lifetimes do not exist outside `rustc`.
- **C++ has no portable cross-compiler ABI for templates, exceptions, or STL:** instantiating templates requires compiling C++ source, STL layouts differ between libc++ and libstdc++, and Swift spent 5+ years with a dedicated Clang team on C++ interop while templates still fail.

That is why Zig (`@cImport`), Rust (`bindgen`), Go (`cgo`), and Bun (`bun:ffi`) all converge on the exact same architecture: **C ABI (`.h`) is the single universal foreign-language boundary.**

## Solution

One mechanism for every native foreign language: **C ABI core (Zig `@cImport` precedent)**.

1. **C header importer + paired implementation (`libclang`):** Read `.h` headers using the exact target triple and flags of the build, emit PHP# `extern` declarations with raw unchecked `Pointer<T>` handles (`Sharp.Interop.Pointer<T>`), and pair every declaration with its matching implementation (`sources`, system `library` via `pkg-config`, Rust `staticlib`, or Go `c-archive` build recipe). No runtime borrow-checker and no mutex wrapper.
2. **Transitive target wall + mixed-server rule:** The analyzer traces calls transitively from every server entry point (routes, jobs, CLI) and browser entry point (`@rendermode InteractiveWebAssembly`), so shared helpers cannot hide an `npm` call on the server or a C call in browser WASM. Mixing a native C/Rust/Go package with an uncovered Composer PHP package on the temporary PHP-engine fallback is refused with a clear compile error naming both (keeping strict native mode strict and avoiding a throwaway PHP-extension bridge).
2. **One ABI for all four languages, plus idiomatic PHP# wrapper packages:**
   - **C:** imported directly from `.h` headers (zero wrappers).
   - **C++:** imported via its `extern "C"` header (as SQLite, DuckDB, and LLVM C APIs expose).
   - **Rust:** linked as a `staticlib`/`cdylib` exporting a C header (`cbindgen` / `extern "C"`). For generic or trait-heavy Rust crates, a library author wraps the crate in a thin PHP# package (matching Python's `polars`/`pydantic-core` and Node's `sharp`) that calls the C ABI underneath and exposes idiomatic PHP# types, `Result`, and `Disposable`.
   - **Go:** linked via `go build -buildmode=c-archive`, which emits a standard `.h` + `.a`.
3. **Lean toolchains (no `conda-forge`):** Use system or vendored C libraries (`pkg-config` / local C sources) and system `cargo`/`go` when already on `PATH` (downloading only on demand when absent). No `conda-forge` package manager or glibc `lib/` sidecar directory.

## Ways

- **CURRENT (PHP FFI):** ~82 ns/call, requires PHP engine.
- **Rev 10 (raw C++ + `rustdoc` scraping + runtime borrow-checker + `conda-forge`):** Multi-year compiler burden, unstable nightly `rustdoc` format, impossible generic-trait auto-import (`axum`), four bundled toolchains. Rejected.
- **Rev 11 (C ABI + deferred UniFFI Layer 2):** Left two ways for Rust. Tightened into rev 12.
- **Rev 12 (picked, C ABI core only):** One universal ABI boundary matching Zig/Rust/Go/Bun, ~1 ns native calls, zero runtime borrow-checker, zero `conda-forge`, zero second mechanism.

## User's perspective

- Developers import C libraries from their `.h` headers and call them directly at native speed (~1 ns) using raw `Pointer<T>` handles.
- C++ (`extern "C"`), Rust (`staticlib`), and Go (`-buildmode=c-archive`) libraries link statically into the same native binary through the exact same ABI layer.
- `sharp restore` stays fast and lean without downloading Conda or redundant toolchains.

## UX

```toml
[dependencies]
sqlite = { path = "packages/sqlite", headers = ["sqlite3.h"], sources = ["sqlite3.c"] }
```

```sharp
import Sqlite.Sqlite;

const db = Pointer.allocate<Pointer<Void>>(1);
Sqlite.sqlite3_open(":memory:", db);
Sqlite.sqlite3_close(db[0]);
db.free();
```

No new PHP# language syntax is added. Unsupported constructs (such as raw C++ templates) produce a clear compile error naming the unsupported declaration.

## Architecture

```text
C (.h) ─────────────────────────┐
C++ (extern "C" .h) ────────────┼─▶ libclang reader ─▶ PHP# extern decls + Pointer<T> ─▶ native linker
Rust (staticlib + .h) ──────────┤
Go (-buildmode=c-archive .h+.a) ┘
```

- `sharp/compiler/packages/`: unified `sharp.toml` and `sharp.lock` (PHP#, C/Rust/Go, npm via Bun lock, legacy PHP) plus `npm/declare.ts` as the single `.d.ts` reader for npm.
- `sharp/compiler/importer/`: shared typed foreign declaration IR (identifying target and link/JS implementation) and `c_abi/` libclang header reader using the build's target triple.
- `sharp/compiler/analyzer/`: transitive entry-point target checker (server vs browser wall, and mixed native + PHP-fallback refusal).
- `sharp/compiler/native/` and `sharp/compiler/browser/`: native consumes C ABI link inputs for the server binary; browser owns WASM, JS glue, runtime validation, and Vite bundling.
- `sharp/library/Sharp/Interop/` + `sharp/runtime/`: raw unchecked `Pointer<T>` operations (`allocate`, `free`, index, `text`, `bytes`, `to`, `isNull`). New compiler modules live under `sharp/compiler/` (no new folders under legacy `sharp/mago/` or `crates/`).
- Build order: Slice 1 (C `.h` importer + `Pointer<T>` + static/system linking), Slice 2 (Go `-buildmode=c-archive` and Rust `staticlib` build integration into the same importer).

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
+ - A PHP# developer can call C, Rust, and Go libraries through a C ABI importer.
```

### Precedent

```diff
- - Packages in other languages: Swift's importer (Clang C++, rustdoc JSON, go/types, runtime borrow checker).
+ - Packages in other languages: Zig `@cImport` (libclang C ABI core with raw unchecked pointers for C, C++ `extern "C"`, Rust `staticlib`, and Go `c-archive`).
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

`libclang` for C header parsing; system or on-demand `cargo`/`go` when compiling Rust or Go dependencies.

## Related work

- Replaces revision 10 and revision 11 of `packages-in-other-languages`.
- Legacy PHP packages stay isolated under `php-packages-keep-the-engine` so PHP quirks never enter the core IR.

## Overlaps

- `sharp/compiler/packages/` owns `[dependencies]` and `sharp.lock`; `sharp/compiler/importer/` owns C header reading and binding generation.

## Verification

1. Import and call SQLite, zlib, and a local C library (`pricer.h` + `pricer.c`) directly from `.h` headers with zero hand-written wrappers.
2. Link and call a Go module compiled with `-buildmode=c-archive` and a Rust `staticlib` exporting a C header through the same C ABI layer.
3. Verify native call overhead matches direct C calls and memory stays flat over 1,000,000 allocations/frees.
4. Verify an unsupported C++ template header, a browser npm call reached via a shared helper from a server job, and a mixed server combining a C package with an uncovered Composer PHP package all fail cleanly at compile time.

## Done when

On CI's Mac and Linux runners, Slice 1 passes all C verification checks (SQLite, zlib, local C library) with native call speed and zero `conda-forge` or runtime borrow-checker dependencies.

## Revisions

- 15: Replaced legacy `sharp/mago/crates/` paths with clean `sharp/compiler/` and `sharp/library/` paths (no `mago` or `crates` remnants).
- 14: Folded in first-principles review: paired every C declaration with its link/build implementation using the same target triple, added transitive server/browser target checking and mixed-server compile refusal, aligned file tree with `packages/npm/declare.ts`, and dropped the unmeasured 1 ns claim.
- 13: Documented the idiomatic thin PHP# wrapper package pattern for generic/trait-heavy Rust crates (matching `polars`/`pydantic-core`), built on the same single C ABI core.
- 12: Tightened to one mechanism (C ABI core only, dropping deferred UniFFI Layer 2) and documented the ABI first principles for why Rust and C++ cross via C ABI.
- 11: Reset to C ABI core + UniFFI; cut raw C++ ABI, `rustdoc` JSON scraping, `axum` auto-import, runtime borrow-checker, and `conda-forge`.
- 1 to 10: Swift C++ importer, `rustdoc` scraping, runtime borrow-checker, `conda-forge` (replaced).
