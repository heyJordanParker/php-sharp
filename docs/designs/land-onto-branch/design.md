# Replace `sharp/bin/land` with fast trunk-based rebase and push (Revision 2)

## Request

Shift left on `sharp/bin/land`: delete the custom land script, `land/**` branch queue, `git notes` plumbing, and `.github/workflows/landed.yml`, and align PHP# with the fast trunk-based rebase, full-suite check, and fast-forward push flow for both `master` and integration branches.

## Related requests

- New work hits shared branches fast without merge queues or throwaway presubmit branches.
- Integration branches (such as the native compiler branch) use the exact same workflow as `master`.

## Problem

`sharp/bin/land` (161 lines of bash), `land/**` branches, `refs/notes/<thread>` attestations, and `.github/workflows/landed.yml` reinvent a custom merge queue hardcoded to `origin/master`. Every verified change waits behind extra push/merge hops, and branches targeting a non-master integration branch are refused outright.

## Why

Deleting bespoke landing plumbing lets verified work reach `master` and integration branches immediately via standard `git rebase` and fast-forward `git push`, with zero custom scripts to maintain.

## Goal

Fast, uniform trunk-based delivery to any target branch with full checks and zero merge queue.

## Current state

Builders run `sharp/bin/check pre-land` to attach a `git notes` attestation, run `sharp/bin/land` to push `land/<thread>-<sha>`, wait for CI, then run a printed `gh api /merges` call, after which `landed.yml` deletes the branch.

## Root cause

A bespoke bash presubmit/merge-queue mechanism was built instead of using standard trunk-based rebase, local verification, and fast-forward push.

## Solution

Delete the bespoke landing layer and adopt the uniform `/build` flow for every target branch (`master` or an integration branch):

1. **Delete bespoke plumbing:**
   - Remove `sharp/bin/land`.
   - Remove `.github/workflows/landed.yml`.
   - Remove `land/**` triggers from `.github/workflows/sharp.yml`, `.github/workflows/completes.yml`, and `.github/workflows/llvm.yml`.
   - Remove `refs/notes/<thread>` attestation plumbing from `sharp/bin/check`.
2. **Uniform rebase-and-push flow for any target branch `<target>`:**
   - Builder rebases onto `origin/<target>` (`git fetch origin <target> && git rebase origin/<target>`).
   - Builder runs the full verification suite (`sharp/bin/check` and tests) on the rebased commit; no check is skipped for docs-only changes.
   - Orchestrator reviews and accepts the proof.
   - Builder fast-forward pushes directly to `<target>` (`git push origin HEAD:<target>`).
3. **CI triggers:**
   - `sharp.yml` and `completes.yml` run on `push` to `master` and active integration branches (using the branch's parent commit for `BASE`, never hardcoding `origin/master` for non-master branches).

## Ways

- **CURRENT (`sharp/bin/land`):** Hardcoded to `master`, slow custom merge queue, breaks on integration branches.
- **Rev 1 (`sharp/bin/land --onto <branch>`):** Patches a bespoke script that should not exist. Replaced.
- **GitHub Pull Requests (`gh pr create`):** Blocked by repository rules banning PRs on own repos. Rejected.
- **Trunk-based rebase + full check + fast-forward push (picked, rev 2):** Zero custom landing script, zero merge queue, works identically on `master` and integration branches, keeps full suite and orchestrator proof acceptance.

## User's perspective

Builders rebase onto `origin/<target>`, run the full check suite, get proof acceptance, and run `git push origin HEAD:<target>`. No `sharp/bin/land`, no `git notes`, no `land/**` branches.

## UX

```sh
git fetch origin master && git rebase origin/master
sharp/bin/check
# after orchestrator accepts proof:
git push origin HEAD:master
```

The exact same three commands work for any integration branch by substituting the branch name for `master`.

## Architecture

Pure deletion and simplification:
- Deleted: `sharp/bin/land`, `.github/workflows/landed.yml`, `land/**` workflow triggers, and `git notes` attestation code.
- Updated: `sharp.yml` and `completes.yml` run on `push` to `master` and integration branches; repository `CLAUDE.md` and builder docs describe the rebase-and-push flow.

## sharp, `sharp/mago`

### Capabilities

No user-facing `sharp` capability changes; internal developer delivery shifts from a custom land queue to fast trunk-based push.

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
- - Pre-submit landing: custom bash `sharp/bin/land` + `land/**` branches + `landed.yml`.
+ - Delivery: standard trunk-based development (rebase onto target, run full suite, fast-forward push after proof acceptance).
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

Standard `git` and GitHub Actions `on: push`.

## Related work

Consolidates the fast rebase-and-push alignment work into this single design.

## Overlaps

Touches only `sharp/bin/land` (deleted), `sharp/bin/check`, `.github/workflows/` (`landed.yml` deleted, `sharp.yml`/`completes.yml`/`llvm.yml` updated), and `CLAUDE.md`.

## Verification

1. `sharp/bin/land` and `.github/workflows/landed.yml` no longer exist, and `git grep 'sharp/bin/land\|land/' .github/ sharp/ CLAUDE.md` finds no stale references.
2. A verified commit on the native integration branch pushes cleanly via `git push origin HEAD:<target>` and runs Linux and Mac CI.
3. A verified commit on `master` pushes cleanly via `git push origin HEAD:master` and runs the full suite with no checks skipped.

## Done when

`sharp/bin/land`, `.github/workflows/landed.yml`, `land/**` triggers, and `git notes` plumbing are removed, and both `master` and integration-branch commits deliver via rebase, full-suite proof acceptance, and fast-forward push.

## Revisions

- 2: Shift-left reset deleting `sharp/bin/land` and `landed.yml` in favor of fast trunk-based rebase + full-suite check + orchestrator proof acceptance + fast-forward push.
- 1: Added `--onto <branch>` to `sharp/bin/land` (replaced).
