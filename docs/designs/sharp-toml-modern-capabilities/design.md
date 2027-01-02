# Close modern capability gaps in sharp.toml

## Request

> okay do we lack any modern capabilities in sharp.toml? /shift-left& figure that out & start a new thread for that if so (like workspaces & shit)
> Approve
> (Architect, 01-01)

This design closes the three upstream manifest gaps in `sharp.toml` (`crates/database/src/{project.rs,workspace.rs}`, `crates/packages/`, `src/commands/{members.rs,task.rs}`): full virtual workspace root inheritance and member filtering, source-level `[dependency-overrides]`, and native `[profile.*]` plus task ergonomics and library publish metadata.

## Related requests

- Organize the `php-sharp` repository as a root `sharp.toml` workspace.
- Compile PHP# natively with LLVM/TPDE.

## Problem

1. The workspace root owns resolver policy (`AT_THE_ROOT`) but cannot declare `[workspace.dependencies]` or root `requires-sharp`, cannot exclude WIP folders from `members = ["services/*"]`, cannot filter commands with `-p <member>`, and forces every member to repeat `root = "../.."`.
2. `[dependency-overrides]` parses through `ranges()` (version strings only) instead of `from()`, blocking local `path` or `git` fork patches for broken transitive dependencies.
3. Native builds lack `[profile.dev]` / `[profile.release]` (`opt-level`, `strip`), `[tasks]` lacks `env-file`, parallel `depends-on`, `[target.<platform>.tasks]`, and `--watch`, and `library = true` packages lack publish metadata (`description`, `license`, `repository`, `readme`).

## Why

Monorepos manage shared versions and toolchain pins in one place, developers patch transitive dependencies cleanly with `path`/`git`, native release builds keep deterministic tuning in `sharp.toml`, and `sharp task` covers polyglot service workflows without bash wrappers.

## Goal

Give `sharp.toml` every modern Cargo/uv/pixi capability real projects hit while rejecting Composer/Cargo bloat.

## Current state

`workspace.rs` rejects `requires-sharp` in `ROOT_KEYS`, requires `root = "../.."` in members, has no `[workspace.dependencies]` or root `exclude`, `commands/members.rs` has no `-p` filter, `project.rs` restricts `[dependency-overrides]` to version strings, and `commands/task.rs` executes `depends-on` serially without `env-file` or `--watch`.

## Root cause

Three narrow boundaries in `project.rs` and `workspace.rs`: a half-virtual workspace root, `VersionRange`-only override parsing, and a PHP-bytecode-era manifest without native `[profile.*]` or publish metadata.

## Solution

Extend `sharp.toml` cleanly across four areas while keeping strict schema validation:
1. **Virtual workspace root:** add `[workspace.dependencies]` (`{ workspace = true }` inheritance), allow `requires-sharp` at root, add root `[workspace] exclude` member globs, add `-p <member>` filtering on `build`/`test`/`format`/`task`, and auto-discover the enclosing workspace root by walking upward (keeping explicit `root` optional).
2. **Source-level `[dependency-overrides]`:** parse overrides through `from()` so transitive overrides accept `path`, `git`, `url`, or version ranges.
3. **Native profiles and library metadata:** add `[profile.dev]`, which `sharp build` reads, and `[profile.release]`, which `sharp publish` reads (`opt-level`, `strip`), and optional `description`, `license`, `repository`, `readme` on `library = true` packages.
4. **Task runner ergonomics:** add `env-file` (`.env`), parallel execution of independent `depends-on` DAG nodes, `[target.<platform>.tasks]`, and `sharp task --watch`.

## Ways

| Requirement / Capability | CURRENT | Targeted Cargo/pixi/uv parity (picked) | Copy all of Cargo/pixi/Composer |
|---|---|---|---|
| `[workspace.dependencies]`, root `requires-sharp`, `exclude`, `-p`, auto-root | no | yes | yes |
| Transitive `path`/`git` `[dependency-overrides]` | no | yes | yes |
| Native `[profile.dev]` / `[profile.release]` | no | yes | yes |
| Task `env-file`, parallel `depends-on`, platform tasks, `--watch` | no | yes | yes |
| Preserves fixed `app/`/`tests/` shape, zero warnings, no install hooks | yes | yes | no |

- `CURRENT` forces repeated versions/roots across monorepo members and blocks transitive `path`/`git` patching.
- Copying all of Cargo/pixi/Composer introduces `[[bin]]`/`[lib]` path boilerplate, `build.rs` install hooks, additive `#[cfg(feature)]` compile matrices, and `[lints]` warning overrides that conflict with PHP#'s design.

## User's perspective

- Monorepos pin `requires-sharp` and shared dependencies once at root, exclude WIP folders, drop boilerplate `root = "../.."`, and target one member with `sharp test -p billing`.
- Developers patch transitive packages via `[dependency-overrides] foo = { path = "../foo" }`.
- Native release settings live in `[profile.release]`, tasks load `.env` and run independent dependencies in parallel, and libraries declare `license`/`description`/`repository`/`readme`.

## UX

```toml
[workspace]
members = ["services/*"]
exclude = ["services/experimental"]
requires-sharp = ">=0.25"

[workspace.dependencies]
http = "^1.2"

[dependency-overrides]
broken-dep = { git = "https://github.com/org/fork", rev = "abc1234" }

[profile.release]
opt-level = 3
strip = true
```

No `UX.md` changes.

## Architecture

```text
sharp.toml (root + include) -> crates/database/src/{workspace.rs,project.rs}
  -> auto-root walk + [workspace.dependencies] resolver + [profile.*] + [target.<platform>.tasks]
  -> crates/packages/ (source-level overrides via from())
  -> src/commands/{members.rs (-p filter), task.rs (env-file, parallel DAG, --watch), publish.rs (profile)}
```

### Architect's five questions

1. **One Precedent:** Yes. Cargo virtual workspaces + `[profile.*]` + `[patch]` combined with our existing pixi `[tasks]` precedent.
2. **Module Precedent holds:** Yes. Matches `sharp/mago/Precedent.md` ("Cargo's virtual workspace").
3. **First principles:** Each workspace-wide fact (`requires-sharp`, shared dep specs, member `exclude`, overrides) is declared once at root and inherited by members; `from()` is the single parser for both `[dependencies]` and `[dependency-overrides]`.
4. **Architecture support:** Yes. `workspace.rs`, `project.rs`, `crates/packages`, and `commands/task.rs` already separate root validation, dependency parsing, and DAG execution.
5. **Simple, consistent API:** One `-p <member>` flag across `build`/`test`/`format`/`task`, one `{ workspace = true }` inheritance syntax, and one `from()` syntax for overrides.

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
- - A PHP# developer can force the version of a package, whatever another package asks for.
+ - A PHP# developer can override any package's version or source (path, git, or url), whatever another package asks for.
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
+ - A PHP# developer can inherit shared dependencies and `requires-sharp` from a workspace root, exclude member folders, and target one member with `-p`.
  - A PHP# developer can use one project of a workspace from another.
- - A PHP# developer can write a library, whose public classes need no user in its own project.
+ - A PHP# developer can write a library with publish metadata (description, license, repository, readme), whose public classes need no user in its own project.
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
+ - A PHP# developer can configure native dev and release build profiles (`[profile.dev]`, `[profile.release]`) in sharp.toml.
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
- - A PHP# developer can run a task from sharp.toml, after the tasks it depends on.
+ - A PHP# developer can run a task from sharp.toml, with independent dependencies running in parallel, platform-specific tasks, `env-file`, and `--watch`.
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

- Several projects under one lock: Cargo's virtual workspace (`[workspace.dependencies]`, `exclude`, `-p`, auto-root discovery, `[profile.*]`, source overrides).

### API

```diff
  - The commands `sharp --help` lists.
    `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
+   `sharp build|test|format|task -p <member>` targets one workspace member; `sharp task --watch` re-runs on input changes.
  - sharp.toml, the project's settings.
    - `cores` and `limit` of a task.
+   - `[workspace.dependencies]`, root `requires-sharp`, root `exclude`, source `[dependency-overrides]`, `[profile.dev]`/`[profile.release]`, task `env-file`, `[target.<platform>.tasks]`, library publish metadata.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

`crates/database`, `crates/packages`, `crates/native`.

## Related work

- Decisions: none.
- Designs: `docs/designs/repo-organization/design.md` (cleanly simplifies the root `sharp.toml` workspace).
- Other projects: none.

## Overlaps

none.

## Verification

1. Workspace with `[workspace.dependencies]`, root `requires-sharp`, `exclude = ["services/wip"]`, and members without `root = ".."` resolves, builds, and runs `sharp test -p billing` cleanly.
2. `[dependency-overrides]` pointing a transitive dep to a local `path` and a `git` rev resolves and builds with the overridden source.
3. A dev build (`opt-level = 0`, the default of `sharp build`) compiles faster than a release build (`opt-level = 3`, stripped, the default of `sharp publish`), and `strip = false` keeps the symbols.
4. `sharp task` loads `env-file`, runs two independent `depends-on` tasks concurrently (wall time < sum of durations), honors `[target.<platform>.tasks]`, and re-runs on `--watch`.

## Done when

All four verification checks pass in `cargo test` and `sharp test`, with strict schema errors on unknown keys preserved.

## Revisions

- 1: Initial design after Architect approval.
- 2: A profile takes `opt-level` and `strip` alone. A PHP# program has no second unit for `lto` to link, and no debug information for `debug` beyond the line tables its stack traces read.
