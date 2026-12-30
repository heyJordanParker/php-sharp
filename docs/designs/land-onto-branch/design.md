# `sharp/bin/land` checks and merges branches targeting a non-master integration branch

## Request

Allow `sharp/bin/land` to check and land parts of the native build against `native-integration` (or any target branch) on Linux and Mac CI, while keeping `master` lands unchanged.

## Related requests

- Pure PHP# native fallback and native compiler lanes land their parts onto the native integration branch before the final merge into `master`.

## Problem

`sharp/bin/land` hardcodes `origin/master` in seven places (fetch, conflict check, passed-run ancestor check, `release-notes`, `spec` guard, and merge command), and `.github/workflows/completes.yml` computes `BASE` against `origin/master`. Any branch based on `native-integration` (60+ commits behind `master`) is refused before CI runs.

## Why

Builders working on native slices need the exact same Linux and Mac CI verification and clean merge command against the integration branch without rebasing onto `master` prematurely.

## Goal

Let `sharp/bin/land --onto <branch>` run every CI check against `<branch>` and print the merge command targeting `<branch>`, with zero behavior change for `master`.

## Current state

`sharp/bin/land <thread> <title>` only supports `master` and pushes `land/<thread>-<sha>`.

## Root cause

`master` is hardcoded as the sole target branch in `sharp/bin/land` and in `.github/workflows/completes.yml`'s `BASE` calculation.

## Solution

Add one optional flag to `sharp/bin/land`: `--onto <branch>` (defaulting to `master`).

1. **Self-describing land branch name:**
   - Default (`master`): `land/<thread>-<sha>` (unchanged).
   - Non-master (`--onto <target>`): `land/<target>/<thread>-<sha>` (matches existing `land/**` triggers in `sharp.yml` and `completes.yml`).
2. **`sharp/bin/land` target handling:**
   - Fetch `origin/$target` and check conflicts via `git merge-tree ... origin/$target HEAD`.
   - When `target == master`: keep the existing passed-`sharp.yml`-run ancestor check and failed-master-run notice unchanged.
   - When `target != master`: require `origin/$target` to be an ancestor of `HEAD` (`git merge-base --is-ancestor "origin/$target" HEAD`).
   - Run `sharp/bin/release-notes --require "origin/$target"` and `sharp/bin/spec --base "origin/$target"`.
   - Keep all existing guards unchanged (clean worktree, `pre-land` notes, `ghcr.io` base images, duplicate-run guard, stale land-branch cleanup).
   - Print the merge command with `-f base=$target` (and for `target != master`, append `&& git push origin --delete $name` since `landed.yml` only auto-deletes on `master` pushes).
3. **`.github/workflows/completes.yml` base calculation:**
   - If `github.ref_name` has two slashes after `land/` (`land/<target>/<thread>-<sha>`), fetch `origin/$target` and set `BASE=$(git merge-base "origin/$target" HEAD)`.
   - Otherwise keep `BASE=$(git merge-base origin/master HEAD)` unchanged.

## Ways

- **CURRENT (`master` only):** Refuses every native integration branch.
- **Rebase native branch onto `master` on every small change:** High conflict churn across 4 active lanes.
- **`--onto <branch>` with `land/<target>/<thread>-<sha>` (picked):** Stateless, zero config files, reuses existing `land/**` CI triggers, and keeps `master` lands 100% unchanged.

## User's perspective

A builder runs `sharp/bin/land --onto native-integration <thread> "<title>"`, watches the exact same Linux and Mac CI run, and runs the printed merge command targeting `native-integration`.

## UX

```sh
# Master land (unchanged)
sharp/bin/land <thread> "<title>"

# Target branch land
sharp/bin/land --onto native-integration <thread> "<title>"
```

## Architecture

Only two files change: `sharp/bin/land` (parses optional `--onto <branch>`, parameterizes `target`, encodes `<target>` in `land/<target>/<thread>-<sha>`) and `.github/workflows/completes.yml` (derives `BASE` from `<target>` when present in the ref name).

## sharp, `sharp/mago`

### Capabilities

No user-facing `sharp` capability changes; internal developer landing tooling supports non-master target branches.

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
  - A PHP# developer can draw a machine's graph.
  - A PHP# developer can check the effects a project declares against what its tests ran.
  - A PHP# developer can inspect the configured extensions.
  - A PHP# developer can list the files sharp processes.
  - A PHP# developer can get shell completions.
```

### Precedent

```diff
  - Pre-submit landing: Google-style presubmit branch (`land/**`) generalized to any target branch via `--onto <branch>`.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

Unchanged (`git`, `gh`, `sharp.yml`, `completes.yml`).

## Related work

Unblocks landing native fallback and native compiler slices onto the native integration branch with full Linux and Mac CI verification.

## Overlaps

Touches only `sharp/bin/land` and `.github/workflows/completes.yml`.

## Verification

1. Unit/script tests for `sharp/bin/land` argument parsing (`--onto` vs default `master`), branch naming (`land/<target>/<thread>-<sha>` vs `land/<thread>-<sha>`), and `completes.yml` `BASE` extraction.
2. Run `sharp/bin/land --onto native-integration` on the native fallback branch, verify Linux and Mac CI pass cleanly, and verify a normal `master` land still works unchanged.

## Done when

`sharp/bin/land --onto native-integration` checks the native fallback branch on Linux and Mac CI, prints the merge command targeting `native-integration`, and `master` lands behave identically to today.

## Revisions

- 1: First revision.
