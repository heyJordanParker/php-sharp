# A project with PHP packages keeps running while pure PHP# goes native

## Request

The language owner approved decoupling pure PHP# native from PHP package compilation:

- Keep PHP package support so it does not block shipping pure PHP# native from `master`.
- Projects with no plain-PHP packages run natively by default.
- Projects with uncovered plain-PHP packages keep building, testing, and serving through the existing PHP engine until all their imported PHP packages compile natively.

## Related requests

- Pure PHP# programs run natively from `master`.
- Active consumer PHP packages are sorted into PHP# core or compiled packages.

## Problem

Once pure PHP# defaults to the native build on `master`, any project that imports a plain PHP package whose functions or classes are not yet compiled natively would fail to build, test, or serve.

## Why

Pure PHP# apps can ship on the native compiler immediately without breaking any existing project that still imports Composer PHP packages during migration.

## Goal

Ship pure PHP# native by default on `master` with zero regressions for projects importing plain PHP packages.

## Current state

`sharp build`, `sharp test`, and `sharp serve` always run through the PHP engine unless `--native` is passed explicitly. On the native branch, importing an unsupported plain PHP package fails the build.

## Root cause

Mode selection is a binary global flag (`--native`) instead of a per-project decision based on whether the project's imported packages all compile natively.

## Solution

Automatic per-project mode selection in the `sharp` build driver, with zero new `sharp.toml` settings:

1. After resolving imports, inspect the project's dependency graph for plain PHP (`.php`) package imports.
2. **Zero plain-PHP package imports:** build, test, and serve natively by default. No PHP engine is invoked.
3. **One or more plain-PHP package imports:** if every imported PHP package compiles natively, run natively; otherwise fall back to the existing PHP engine (`php-http`) and print one concise info line naming the packages that kept it on the engine.
4. **Strict `--native` override:** `sharp build --native` and `sharp test --native` never silently fall back; they fail loudly with the exact missing PHP symbols so compiler builders can test native PHP-package compilation directly.

## Ways

- **CURRENT (engine always default):** Pure PHP# apps never get native speed from `master`.
- **Hard native cutover (no fallback):** Breaks every project with Composer PHP packages until all 18,324 methods compile.
- **Manual `sharp.toml` toggle:** Adds throwaway configuration users must remember to add and later remove.
- **Automatic dependency-graph selection (picked):** Zero config, pure PHP# runs natively immediately, PHP-package projects never break, and `--native` stays strict for builders.

## User's perspective

- Developers on pure PHP# projects automatically run natively with no PHP engine.
- Developers on projects importing uncovered PHP packages see no breakage and get one info line naming which packages kept the project on the PHP engine.
- Once a project's PHP packages are replaced or compiled natively, it switches to native automatically with no config change.

## UX

Pure PHP# project: no output change, runs natively.

Project with uncovered PHP packages:

```text
using PHP engine: 2 PHP packages not yet native (geoip2/geoip2, carthage-software/cel-php)
```

Strict override:

```text
$ sharp build --native
error: native build refused (lists exact missing PHP symbols, no fallback)
```

## Architecture

One decision point in `sharp`'s build driver (`sharp/mago`) sits between dependency resolution and backend dispatch:

```text
resolve imports ─▶ any plain-PHP package?
                     ├── no  ─▶ native compiler & runtime (default)
                     └── yes ─▶ all imported PHP packages native-capable?
                                  ├── yes ─▶ native compiler & runtime
                                  └── no  ─▶ --native set?
                                               ├── yes ─▶ fail loudly with missing symbols
                                               └── no  ─▶ PHP engine fallback + 1-line notice
```

Removal condition: once all production PHP packages required by active projects are either replaced in `Sharp.*` core or compiled natively, delete the fallback branch.

## sharp, `sharp/mago`

### Capabilities

No capability line is removed; pure PHP# projects default to native while PHP-package projects keep working.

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
  - Project mode selection: automatic from the resolved dependency graph, with no throwaway config flag.
```

### API

No CLI command or `sharp.toml` setting changes.

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

Unchanged (native compiler backend and existing `php-http` engine during the transition).

## Related work

- Enables merging pure PHP# native into `master` without blocking on arbitrary Composer PHP compatibility.
- Temporary fallback is removed once active PHP packages are replaced in `Sharp.*` core or compiled natively.

## Overlaps

- Owned solely by `sharp`'s build driver in `sharp/mago`; no runtime or standard-library API changes.

## Verification

1. Fresh pure PHP# project builds, tests, and serves natively with no `php` binary on `PATH`.
2. Frozen project and a minimal project importing an unsupported plain PHP package build, test, and serve unchanged via the PHP engine, printing the one-line notice naming the uncovered package(s).
3. Minimal project importing a plain PHP package whose methods all compile natively runs natively with no fallback notice.
4. `sharp build --native` and `sharp test --native` on an unsupported plain PHP package fail loudly without falling back.

## Done when

On CI's Mac and Linux runners, all four verification cases above pass on a build from `master` with pure PHP# native enabled as default.

## Revisions

- 1: First revision.
