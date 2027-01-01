# Organize the php-sharp repository as a root sharp.toml PHP# workspace with a self-contained Rust engine/

## Request

> I want a thread on general project organization & file structure for php#
> this makes sense but I need to see an annotated file tree
> also, is it possible for our main project to be a php# project not a rust project? how? /shift-left & run /shaping
> okay get it fully designed & going
> (Architect, 01-01)

This design moves the repository root from legacy `php-src` C/autotools to a root `sharp.toml` virtual workspace (`stdlib/`, `packages/`, `tools/`, `tests/`, `benchmarks/`, `tasks/`) with a self-contained Stage-0 Rust Cargo sub-workspace at `engine/Cargo.toml` (zero `../` paths).

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.
- Completely remove `mago` from folders, crates, caches, env vars, pragmas, and docs.
- Close modern capability gaps in `sharp.toml` (`[workspace.dependencies]`, root `requires-sharp`, `-p <member>`).

## Problem

The repository root holds 40+ legacy `php-src` directories (`Zend/`, `ext/`, `sapi/`, `TSRM/`, `main/`, `pear/`, `win32/`, `build/`, `configure*`), buries the Cargo workspace at `sharp/mago/Cargo.toml` with upward `../runtime` and `../../benchmark/sharp-perf` paths (breaking `cargo hakari` and root IDE tooling), hides the standard library in `sharp/composer/library/Sharp/`, scatters tests across 6 folders, and relies on 20,504 lines of `sharp/bin/*` bash glue instead of `sharp.toml` `[tasks]`.

## Why

Contributors and agents enter the repository through `sharp.toml` (`sharp build`, `sharp test`, `sharp task`) on day one, dogfooding PHP# for stdlib, packages, tests, benchmarks, and repo tooling while keeping `engine/Cargo.toml` clean for `cargo hakari` and `rust-analyzer` without a multi-quarter compiler rewrite.

## Goal

Make `php-sharp` a clean, dogfooded PHP# project at `/` with a progressive path to self-hosting.

## Current state

`php-src` sits at `/`, `sharp/mago/Cargo.toml` is nested with `../` hacks, `sharp/composer/library/Sharp/` holds the stdlib inside a Composer plugin, and `sharp/bin/*` bash scripts orchestrate builds and checks.

## Root cause

PHP# began inside a fork of `php-src` and nested its compiler and standard library under `sharp/` to avoid colliding with `php-src` files.

## Solution

Delete legacy `php-src` directories once PHP removal lands, place `sharp.toml`, `sharp.lock`, and `sharp-toolchain.toml` (pinned `stage0` release binary + SHA-256) at `/`, promote `stdlib/`, `packages/`, `tools/`, `tests/`, `benchmarks/`, `tasks/`, `docker/`, and `docs/` to clean top-level directories, and consolidate all Rust crates (`compiler/*`, `cli/`, `runtime/`, `perf/`) into one self-contained `engine/Cargo.toml` sub-workspace with zero `../` paths.

## Ways

| Requirement / Capability | CURRENT | Root `sharp.toml` + `engine/` Cargo (picked) | Root `Cargo.toml` only | Big-bang rewrite of Rust kernel in PHP# |
|---|---|---|---|---|
| Main project is a PHP# project (`sharp.toml` at `/`) | no | yes | no | yes |
| Zero `../` Cargo hacks (`hakari` + `rust-analyzer` work) | no | yes | yes | n/a |
| Keeps PHP# 100% memory-safe (no `unsafe` dialect) | yes | yes | yes | no |
| Zero multi-quarter compiler rewrite freeze | yes | yes | yes | no |
| Progressive self-hosting path (`tools/`, then compiler passes via C ABI) | partial | yes | partial | no |

- `CURRENT` leaves `php-src` at `/` and breaks `cargo hakari` with `../runtime`.
- Root `Cargo.toml` only keeps the repo a Rust project with no root `sharp.toml`.
- Big-bang rewrite stalls shipping for 12+ months and requires `unsafe`, raw pointers, `no_alloc`, and C ABI FFI for LLVM 23 and Z3.

## User's perspective

Contributors run `sharp build`, `sharp test`, `sharp task build-engine`, and `sharp task check` directly from `/`. Rust developers work inside `engine/` with clean `cargo test --workspace` and `cargo hakari`.

## UX

From `/`:
- `sharp build` / `sharp test` builds and tests `stdlib/`, `packages/*`, `tools/*`, `tests/*`, and `benchmarks/*`.
- `sharp task build-engine` / `sharp task check` builds and checks the Rust `engine/` sub-workspace and runs repo checks (replacing `sharp/bin/*` bash scripts).
- No `UX.md` changes.

## Architecture

```text
php-sharp/
├── sharp.toml, sharp.lock, sharp-toolchain.toml, rust-toolchain.toml, CLAUDE.md
├── tasks/          (build.toml, test.toml, release.toml -> included in root sharp.toml)
├── stdlib/         (sharp.toml, app/Sharp.*, tests/ -> from sharp/composer/library/Sharp/)
├── packages/       (sharp-browser/, sharp-ui/, grammar/)
├── tools/          (sharp-tasks/ replacing sharp/bin/*; future sharp-cli/ via C ABI)
├── tests/          (language/, spec/, baselines/)
├── benchmarks/     (sharp.toml, cli/, web/, laws/)
├── engine/         (Cargo.toml, Cargo.lock, compiler/*, cli/, runtime/, perf/ -> zero ../ paths)
├── docker/         (Linux build/test containers)
└── docs/           (spec.md, architecture/, decisions/, designs/)
```

### Architect's five questions

1. **One Precedent:** Yes. Rust/Zig `stage0` bootstrap + Cargo/PHP# virtual workspace at `/`, with a single self-contained native engine sub-workspace (`engine/`).
2. **Module Precedent holds:** Yes. `sharp/mago/Precedent.md` (moved to `engine/Precedent.md`) keeps Cargo virtual workspaces for `sharp.toml`.
3. **First principles:** Root `sharp.toml` owns the project graph and `[tasks]`; `engine/Cargo.toml` owns the Rust compiler/runtime build graph; `stdlib/` owns `Sharp.*`. Each fact lives in one manifest.
4. **Architecture support:** Yes. `workspace.rs` already skips folders without `sharp.toml` when expanding `members` globs, so `engine/` coexists cleanly beside PHP# workspace members.
5. **Simple, consistent API:** One root command family (`sharp build`, `sharp test`, `sharp task <name>`) replaces fragmented `sharp/bin/*` bash entry points.

### Migration details (paired with remove-mago after PHP removal)

- Delete `Zend/`, `ext/`, `sapi/`, `TSRM/`, `main/`, `pear/`, `win32/`, `build/`, `docs-old/`, `sharp/engine-deps/` after moving `Zend/tests/sharp/` into tests/language.
- Retire `libexec/sharp/php-http` and rename every remaining `php-http` binary, process, script, and doc reference (including `101-php-http.md`) to `sharp` / `sharp-server` so no binary or running process is ever named `php-http`.
- `git mv` preserves history for `sharp/mago/crates/*` -> `engine/compiler/*`, `sharp/mago/src` -> `engine/cli/src`, `sharp/runtime` -> `engine/runtime`, `benchmark/sharp-perf` -> `engine/perf`, `sharp/composer/library/Sharp` -> `stdlib/app`.
- Update `.github/workflows/`, `build.rs` embed paths, `CLAUDE.md`, and `docs/architecture/`.
- Note: members use `root = ".."` and per-member `requires-sharp` until the `sharp.toml` modern-capabilities work lands automatic root discovery and root `requires-sharp`.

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
```

### Precedent

No change to existing `sharp/mago/Precedent.md` entries.

### API

```diff
  - The commands `sharp --help` lists.
    `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
  - sharp.toml, the project's settings.
    - `cores` and `limit` of a task.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

`engine/Cargo.toml` (`compiler/*`, `cli`, `runtime`, `perf`) and `sharp-toolchain.toml` (`stage0`).

## Related work

- Decisions: none.
- Designs: paired with `docs/designs/remove-mago/design.md` after native PHP removal lands.
- Other projects: none.

## Overlaps

none.

## Verification

1. From `/`, `sharp build`, `sharp test`, and `sharp task check` succeed using the root `sharp.toml` workspace.
2. From `engine/`, `cargo test --workspace` and `cargo hakari` succeed with zero `../` path entries in `engine/Cargo.toml`.
3. Zero legacy `php-src` directories (`Zend/`, `ext/`, `sapi/`, `TSRM/`, `main/`, `pear/`, `win32/`) and zero `php-http` binaries or processes remain.

## Done when

The repository root is a working `sharp.toml` PHP# workspace with `stdlib/`, `packages/`, `tools/`, `tests/`, `benchmarks/`, `tasks/`, `docker/`, `docs/`, and a self-contained `engine/Cargo.toml` sub-workspace passing all CI checks.

## Revisions

- 2: Added explicit retirement/renaming of `libexec/sharp/php-http` and all `php-http` binary/process/doc references to `sharp` / `sharp-server` per Architect naming rule.
- 1: Initial design after Architect approval of the root `sharp.toml` + `engine/` layout.
