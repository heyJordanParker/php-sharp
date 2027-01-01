# Foreign packages: one C ABI core with Rust FFI and sharp bindgen (Revision 18)

## Request

> how hard would it be to allow for imports from OTHER languages - like pure C, cpp or other fast languages go and rust
> Let users deal with their own holes. Stop overengineering the C imports.
> /shift-left and see if the fundamental design is solid & shapes & precedent
> Approve
> (Architect, 01-01)

One universal C ABI boundary for C, C++ `extern "C"`, Rust `staticlib`/`cdylib`, and Go `c-archive` via **Rust FFI (`extern "C"` + `Sharp.Interop` + `sharp bindgen`)**.

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.
- Keep everyday PHP# 100% memory-safe without adding an `unsafe` keyword dialect.
- Progressive self-hosting of `cli`, `formatter`, `linter`, and `syntax` calling `engine/` Rust libraries over C ABI.

## Problem

PHP# lacks native interop with C, C++ `extern "C"`, Rust, and Go libraries (PHP's FFI takes ~82 ns/call and requires the deleted PHP engine). Revision 15's Zig `@cImport` shape (`libclang` in `sharp build` + `pkg-config`) broke `salsa` caching, missed C macros (`deflateInit`, `SQLITE_TRANSIENT`), omitted C scalar/struct/callback types, and clashed with Linux `-static` musl linking.

## Why

Developers call C, C++ `extern "C"`, Rust, and Go libraries at native speed with zero borrow-checker, zero `conda-forge`, zero `libclang` in `sharp build`, and containment inside PHP#'s `uses` effects and `Disposable` wrappers.

## Goal

Give PHP# fast, reliable native interop across C, C++, Rust, and Go through one C ABI boundary.

## Current state

No native foreign-package FFI exists; `sharp/composer/library/Sharp/Interop/` only handles legacy PHP interop, and `link.rs` links Linux binaries `ld.lld -static` against musl `libc.a`.

## Root cause

C ABI is the only portable cross-compiler native ABI, and parsing host C headers inside `sharp build` breaks hermetic incremental caching and collides with static musl linking.

## Solution

One mechanism for every native foreign language: **Rust FFI precedent (`extern "C"` + `Sharp.Interop` primitives + `sharp bindgen <header.h>`)**.

1. **Explicit C ABI + `sharp bindgen`:** Body-less `public static extern "C"` methods inside a class carry exact C ABI widths via `Sharp.Interop` parameter/return types (no stringly-typed signature DSL). Optional `[Native(symbol:, library:, variadic:)]` handles symbol aliasing, library pinning, and variadic C functions (calling a variadic C function without `variadic: true` is a compile error). `sharp bindgen <header.h>` loads system `libclang` via `dlopen` (clear install error when absent) and generates editable `.sharp` bindings once.
2. **`Sharp.Interop` primitives and safety boundary:**
   - `Pointer<T>`, `Pointer<T>?`, opaque marker types (`Pointer<Sqlite3>`), `allocate`, `allocateZeroed`, `free`, `offset`/`[i]`, `fromAddress`, `cast<U>`.
   - Fixed-width C scalars (`Int8`..`UInt64`, `Float32`, `Float64`, `USize`, `ISize`) and `CString` are library `struct`s in `Sharp.Interop` wrapping `value` (`int`/`float`/`string`), not new checker primitives: PHP# `int`/`float`/`string` pass to them without a cast (throwing `ArgumentOutOfRangeException` if out of range), and C results arrive as their struct with `.value`. `[CStruct]` field access goes through `Pointer<CStruct>` + `sizeof<T>()`/`alignof<T>()` (keeping PHP# `struct`s immutable), plus non-capturing `CFunction<...>` callbacks, `Bytes.withPointer(...)`, `text(len)`/`bytes(len)`/`cString()`, and `#define` constants.
   - Imported C functions default to `uses any` (narrowable via `extern`) so C calls never enter pure functions or Z3 laws; thin wrappers expose `Disposable`.
3. **Sound linking in `link.rs`:**
   - Vendored C `sources` compile with system `clang --target=<arch>-linux-musl --sysroot=<bundled-musl-sysroot> -c` using bundled musl 1.2.5 `include/` headers (~300 KB beside `musl/libc.a`, staying static) on Linux and system SDK on macOS; `pkg-config` system libs on Linux switch that binary to dynamic host libc.
   - Rust `staticlib` forwards `--target`, `rustc --print native-static-libs`, and `panic = "abort"`, and localizes non-exported symbols (or links `cdylib`) to prevent `__rust_alloc`/`rust_eh_personality` clashes with `sharp-runtime`.
   - Go `-buildmode=c-archive` adds C struct-by-value ABI lowering (`GoString`/`GoSlice`), enforces one Go runtime per binary, uses musl `CC` on static Linux, links macOS frameworks, and verifies `SIGURG`/`SIGSEGV` coexistence.
4. **Transitive target wall:** Analyzer traces calls transitively from server and browser WASM (`csr`/`ssr`) entry points so C calls stay on the server and npm calls stay in the browser.

## Ways

| Requirement / Capability | CURRENT | Rust FFI + `sharp bindgen` (picked) | Rev 15 Zig `@cImport` | Wasm Component Model | Rev 10 raw C++ + Conda |
|---|---|---|---|---|---|
| Native speed for C, C++ `extern "C"`, Rust, Go | no | yes | partial | no | partial |
| Zero `libclang` in `sharp build` (`salsa`) | yes | yes | no | yes | no |
| Real C libs (`sqlite3`, `zlib` macros, callbacks) | partial | yes | no | no | partial |
| Sound Linux musl/glibc + Rust `staticlib` linking | no | yes | no | yes | no |
| No borrow-checker, `conda-forge`, or `unsafe` dialect | yes | yes | yes | yes | no |

- `CURRENT` requires PHP's engine (~82 ns/call).
- Rev 15 misses `deflateInit`, lacks `libclang` in `sharp/llvm/build`, and clashes with static musl.
- Wasm adds ~15-25 MB + buffer copies and breaks OS C libs (`libpq`, SQLite WAL/mmap).
- Rev 10 requires C++ template ABI, unstable `rustdoc` JSON, runtime borrow-checker, and `conda-forge`.

## User's perspective

- Developers add a C, Rust, or Go dependency in `sharp.toml`, generate bindings with `sharp bindgen` (or commit them in a package), and call them directly at native speed via `Sharp.Interop.Pointer<T>`.
- Everyday PHP# code stays 100% memory-safe; FFI calls default to `uses any` and wrap cleanly in `Disposable` classes.

## UX

```toml
[dependencies]
sqlite = { path = "packages/sqlite", headers = ["sqlite3.h"], sources = ["sqlite3.c"] }
parser = { path = "packages/parser", rust = "Cargo.toml", headers = ["parser.h"] }
```

```sharp
import Sqlite.Sqlite;
import Sharp.Interop.Pointer;

const db = Pointer.allocateZeroed<Pointer<Sqlite3>?>(1);
Sqlite.sqlite3_open(":memory:", db);
Sqlite.sqlite3_close(db[0]);
db.free();
```

No `UX.md` changes.

## Architecture

```text
C (.h + .c / pkg-config) ───────┐
C++ (extern "C" .h) ────────────┼─▶ sharp bindgen (offline/cached Clang) ─▶ .sharp extern "C" decls
Rust (staticlib + .h) ──────────┤                                                │
Go (c-archive .h + .a) ─────────┘                                                ▼
                                        sharp build (salsa, zero libclang) ─▶ MIR/LLVM C ABI ─▶ lld linker
```

### Architect's five questions

1. **One Precedent:** Yes. Rust FFI (`extern "C"` + `#[repr(C)]` + offline `bindgen`).
2. **Module Precedent holds:** Yes. Fits `sharp/mago/Precedent.md` (`salsa` incremental builds, Cargo-style `sharp.toml`, LLVM codegen).
3. **First principles:** C ABI declarations live in `.sharp` files once (generated by `sharp bindgen`), parsed by `salsa` like any source file, lowered directly to LLVM `call`/`struct` layout, and linked by `lld` with explicit static-musl vs dynamic-host-libc rules.
4. **Architecture support:** Yes. Adding `extern "C"` and fixed-width C scalars to `crates/native/src/{mir.rs,llvm.rs}` and link-mode selection to `crates/native/src/link.rs` fits cleanly without workarounds.
5. **Simple, consistent API:** One `Sharp.Interop` namespace (`Pointer<T>`, `CFunction<...>`, C scalars, `sizeof<T>()`) and one `sharp bindgen` command for all four foreign languages.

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
+ - A PHP# developer can call C, C++ `extern "C"`, Rust `staticlib`, and Go `c-archive` libraries through `extern "C"`, `Sharp.Interop`, and `sharp bindgen`.
```

### Precedent

- Packages in other languages: Rust FFI (`extern "C"`, `#[repr(C)]`, `Pointer<T>`, and offline `sharp bindgen`).

### API

```diff
  - The commands `sharp --help` lists.
    `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
+   `sharp bindgen <header.h>` generates `.sharp` C ABI bindings from C headers.
  - sharp.toml, the project's settings.
    - `cores` and `limit` of a task.
  - .sharp/, the compiled project the runtime reads.
+ - `Sharp.Interop`: `[Native(symbol:, library:, variadic:)]`, `[CStruct]`, `Pointer<T>`, `CString`, `CFunction<...>`, fixed-width C scalars, `sizeof<T>()`, `alignof<T>()`, `Bytes.withPointer(...)`.
```

### Depends on

`crates/native` (`mir.rs`, `llvm.rs`, `link.rs`), `crates/packages`, `sharp/llvm/build` (Clang for `sharp bindgen` and musl C compilation), system or on-demand `cargo`/`go`.

## Related work

- Decisions: `docs/decisions/016-extern.md`, `docs/decisions/064-structs-never-change.md`.
- Designs: `docs/designs/repo-organization/design.md` (enables progressive self-hosting of `cli`/`formatter`/`linter`/`syntax` calling `engine/`).
- Other projects: none.

## Overlaps

none.

## Verification

1. `sharp bindgen` + `sharp build` compiles and runs SQLite (`sqlite3_open`, `sqlite3_exec` with `CFunction` callback, `SQLITE_TRANSIENT`), zlib (`z_stream` via `Pointer.allocateZeroed` + `deflateInit_`), and a local C library on both macOS arm64 and Linux x86-64/arm64 (static musl for vendored C sources; dynamic host libc for `pkg-config`).
2. Linking a Rust `staticlib` (with `--target`, `native-static-libs`, symbol localization) and a Go `-buildmode=c-archive` module succeeds with zero duplicate symbols and flat memory over 1,000,000 allocations/frees.
3. Calling an imported C function inside a pure function or Z3 law fails compile-time effect checking until narrowed with `extern`, and calling a server C function from browser WASM fails transitive target checking.

## Done when

On macOS and Linux CI runners, all three verification checks pass with native call speed, zero `libclang` inside `sharp build`, zero `conda-forge`, and zero runtime borrow-checker.

## Revisions

- 18: Clarified C scalars and `CString` as `Sharp.Interop` library `struct`s (`.value`, implicit pass with range check).
- 17: Settled `public static extern "C"`, `[Native(symbol:, library:, variadic:)]`, system `libclang`/`clang`, and bundled musl 1.2.5 headers.
- 11 to 16: Reset from Rev 10 to Rust FFI + `sharp bindgen` C ABI core.
