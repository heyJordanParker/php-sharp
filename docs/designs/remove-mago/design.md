# Completely remove mago from PHP#'s codebase, crates, caches, and domain language

## Request

> and another for completely removing mago from our domain language
> make sure you shape & plan both then tag me
> (Architect, 01-01)

> #5 is not removing mago; if we BAN mago, we're still actively using it in committed code
> okay the rest seems sensible; get it broken down into work, shaped, designed, and on the way
> (Architect, 01-01)

"remove mago" renames every folder, crate, cache path, environment variable, config file, diagnostic string, PHP namespace, pragma, script, and doc from `mago` to `sharp` / `PHP#`, with zero ban rules or grep gates left in committed code.

## Related requests

- General project organization and file structure (`sharp.toml` root + `engine/` Cargo sub-workspace).
- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.

## Problem

Tracked files hold 23,902 `mago` matches across 3,351 files: 38 `mago-*` Rust crates, `sharp/mago/`, `Library/Caches/mago` and `~/.cache/mago`, `MAGO_*` environment variables, `mago.toml`, diagnostic text saying `"Mago"` / `mago ...`, `Mago\*` PHP namespaces, `@mago-ignore` pragmas, scripts (`sharp/bin/build-mago`), and upstream Zola docs (`sharp/mago/docs/`).

## Why

PHP# has one domain name (`sharp` / `PHP#`) across folders, Cargo crates, OS caches, environment variables, diagnostics, pragmas, and docs, so developers and agents never encounter legacy upstream fork names.

## Goal

Keep PHP#'s codebase, tooling, and domain language unified under `sharp` / `PHP#`.

## Current state

`sharp/mago/` holds the compiler workspace (`package = "mago"` and 38 `mago-*` crates), OS caches live under `mago/`, `ENVIRONMENT_PREFIX = "MAGO"`, `CONFIGURATION_FILE_NAME = "mago"`, and PHP pragmas use `@mago-*`.

## Root cause

PHP# forked the upstream Mago analyzer as its starting compiler and shipped under the `sharp` binary without renaming internal crates, folders, caches, config constants, pragmas, or docs.

## Solution

Rename and remove every `mago` identifier across four areas in one clean pass (coordinated with the repository layout move after PHP removal): folders/scripts/docs, Cargo crates/C shims, OS caches/env vars/config/diagnostics, and PHP namespaces/pragmas. Add no ban rule or committed grep gate that keeps the word in the repository.

## Ways

| Requirement / Capability | CURRENT | Complete rename, no ban rule (picked) | Partial rename (CLI only) | Complete rename + permanent ban gate |
|---|---|---|---|---|
| Zero `mago` in folders, crates, caches, env vars, pragmas, docs | no | yes | no | no (ban rule keeps the word) |
| Preserves all `sharp` CLI, build, test, and package capabilities | yes | yes | yes | yes |
| Clean git history (`git mv`) | n/a | yes | yes | yes |

- `CURRENT` leaves 23,902 matches across 3,351 files.
- Partial rename still leaks `mago-*` crates, `MAGO_*` env vars, and `Library/Caches/mago`.
- Adding a permanent ban gate keeps `mago` actively used in committed code, which the Architect rejected.

## User's perspective

- Diagnostics, SARIF reports, caches (`sharp/`), environment variables (`SHARP_*`), config (`sharp.toml`), and pragmas (`@sharp-ignore`, `@sharp-expect`, `@sharp-format-ignore`) all use `sharp` / `PHP#`.
- No user-facing feature is removed.

## UX

Developers see `sharp` in diagnostics, SARIF tool names, cache directories, `SHARP_*` env vars, and `@sharp-*` pragmas. No `UX.md` changes.

## Architecture

```text
BEFORE:
sharp/mago/ (package mago, 38 mago-* crates, mago_engine, mago.toml, MAGO_*, Caches/mago, Mago\*, @mago-*)

AFTER:
engine/compiler/ + engine/cli/ (package sharp-cli, 38 sharp-* crates, sharp_engine, sharp.toml, SHARP_*, Caches/sharp, Sharp\*, @sharp-*)
```

### Architect's five questions

1. **One Precedent:** Yes. Standard single-brand Rust/compiler workspace naming (`sharp-*` crates, `SHARP_*` env vars, `sharp/` caches, `@sharp-*` pragmas).
2. **Module Precedent holds:** Yes. All `sharp/mago/Precedent.md` entries remain unchanged.
3. **First principles:** One product has one canonical identifier (`sharp` / `PHP#`) stored once per constant (`ENVIRONMENT_PREFIX = "SHARP"`, `CONFIGURATION_FILE_NAME = "sharp"`).
4. **Architecture support:** Yes. Renaming Cargo packages, constants, namespaces, and paths requires no architectural workaround.
5. **Simple, consistent API:** Every CLI flag, env var, pragma, cache path, and crate uses the same `sharp` prefix.

### Exact rename map

- **Folders, scripts, and docs:** `sharp/mago/` -> `engine/compiler/` + `engine/cli/` (coordinated with the repo layout move), `sharp/bin/build-mago` -> `scripts/build-sharp` (or `tasks/build.toml`), `sharp/build/<platform>/mago/` -> `sharp/build/<platform>/sharp/`, `docs/architecture/mago.md` -> `docs/architecture/compiler.md`, delete upstream Zola site (`sharp/mago/docs/`), rename `.claude/rulebook/require-one-thread-mago.ts` -> `require-one-thread-sharp.ts`.
- **Cargo workspace and crates:** Root package `mago` -> `sharp-cli`; all 38 workspace crates `mago-<name>` -> `sharp-<name>` (`mago-sharp-bridge` -> `sharp-bridge`, `mago-sharp-lean` -> `sharp-lean`, `mago-syntax-fuzz` -> `sharp-syntax-fuzz`); C shim `mago_engine` -> `sharp_engine`; prelude prefix `mago_prelude_` -> `sharp_prelude_`.
- **Caches, env vars, config, and diagnostics:** `Library/Caches/mago`, `~/.cache/mago`, `$XDG_CACHE_HOME/mago`, `/var/cache/mago` -> `sharp`; `.mago-watch-cookie-` / `mago-hang-watcher` -> `.sharp-watch-cookie-` / `sharp-hang-watcher`; `ENVIRONMENT_PREFIX = "SHARP"` and all `MAGO_*` -> `SHARP_*`; `CONFIGURATION_FILE_NAME = "sharp"`, delete `mago.toml` files; SARIF `.name("sharp")`; replace all `"Mago"` / `mago ...` diagnostic strings with `"PHP#"` / `sharp ...`.
- **PHP, Composer, and pragmas:** `Mago\Engine\compile` -> `Sharp\Engine\compile`, `Mago\Internal\*` / `Mago\inspect()` / `Mago\AvailableSince` -> `Sharp\*`, `@mago-ignore` / `@mago-expect` / `@mago-format-ignore` -> `@sharp-ignore` / `@sharp-expect` / `@sharp-format-ignore`.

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

All 38 renamed `sharp-*` crates and `sharp-runtime`.

## Related work

- Decisions: none.
- Designs: coordinated with the repository layout reorganization after native PHP removal lands so crate renames and directory moves happen once.
- Other projects: none.

## Overlaps

none.

## Verification

1. Full workspace build and test suite pass (`cargo test --workspace` and `sharp test`) after all renames.
2. `git grep -niE '(^|[^A-Za-z])mago([^A-Za-z]|$)'` returns zero matches in tracked code, Cargo manifests, scripts, pragmas, and active docs (with no ban-rule file left in the repo).
3. `sharp build` writes caches under `sharp/`, reads `SHARP_*` env vars, emits `"sharp"` in SARIF output, and honors `@sharp-ignore` / `@sharp-expect` / `@sharp-format-ignore`.

## Done when

All 38 crates, folders, caches, env vars, config constants, diagnostics, PHP namespaces, pragmas, and active docs use `sharp` / `PHP#`, all tests pass, and zero ban rules or grep gates are committed.

## Revisions

- 1: Initial design after Architect approval (dropped permanent ban gate so the word is not kept in committed code).
