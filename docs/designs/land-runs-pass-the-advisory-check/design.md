# A builder's land run passes the advisory check again

## Request

No post of the language owner asks for this. It is a red check every builder hits: since 2026-12-29 21:01 UTC no land run passes, so no finished thread reaches `master`.

## Related requests

The language owner, 2026-12-26: "Why the fuck are checks AFTER release?" The advisory check runs before anything lands, and stays whole.

## Problem

A builder runs `sharp/bin/land`, every job but `MAGO_CHECKS` passes, and the thread can't merge. The Landed-cost fix's run 52637653710 is one case: its native libraries built, and `cargo deny` refused the run. Every land since run 52612993411 fails the same way.

## Why

Builders get finished threads onto `master` again, and the next release can ship them.

## Goal

None.

## Current state

`sharp/bin/check mago-checks` runs `cargo deny`'s advisories on `sharp/mago/Cargo.lock`, and `sharp/mago/deny.toml` ignores none. The lock holds zbus 6.9.0, which RUSTSEC-2026-0740 names: a D-Bus peer can cut a program off or use up its memory. Fixed: ^5.19.2 and >=6.10.0. bincode, chrono and paste print warnings that fail nothing.

## Root cause

zbus 6.9.0 came with `zbus-secret-service-keyring-store` 2.0.0 through `secret-service` 6.0.0, the Linux credential store of `login.rs`. RustSec published the advisory after the lock was written, and the lock never moved.

## Solution

Move zbus to 6.11.0 in `sharp/mago/Cargo.lock`, which `secret-service` 6.0.0 allows, and run `cargo hakari generate` so `crates/workspace-hack` matches.

## Ways

| Need | CURRENT | Lock zbus 6.11.0 | Ignore the advisory |
|---|---|---|---|
| A land run passes | no | yes | yes |
| The check refuses a vulnerable crate | yes | yes | no |
| Linux login keeps its store | yes | yes | yes |

`cargo update -p zbus --precise 6.11.0 --dry-run` moves zbus and zbus_macros to 6.11 and adds zruntime. An ignore would ship the vulnerable zbus.

## User's perspective

A builder's land run passes. `sharp login` on Linux uses a zbus without the advisory.

## UX

None.

## Architecture

Nothing changes but one locked version:

```diff
  sharp/mago/Cargo.lock
- zbus 6.9.0, zbus_macros 6.9.0
+ zbus 6.11.0, zbus_macros 6.11.0, zruntime
```

No check is added or removed.

### Breadboard

None.

## sharp, `sharp/mago`

### Capabilities

No line changes.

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
- A PHP# developer can add an empty migration.
- A PHP# developer can apply a project's pending migrations.
- A PHP# developer can print a key for the key ring SHARP_KEYS.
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

### Precedent

Its `Precedent.md`, unchanged. Locking copies Cargo's lockfile with cargo-deny.

### API

No line changes.

- The commands `sharp --help` lists.
- sharp.toml, the project's settings.
- .sharp/, the compiled project the runtime reads.

### Depends on

The engine, the standard library, Composer and Lean, unchanged.

## Related work

Decisions: none.
Designs: none.
Other projects: none.

## Overlaps

None.

## Verification

`sharp/bin/check mago-checks` on the branch exits 0 with no zbus error.

## Done when

- `sharp/bin/land` for this thread passes every job, `MAGO_CHECKS` included.
- `cargo tree -i zbus` in `sharp/mago` prints zbus v6.11.0.
- `sharp login` on the Linux test host stores and reads its token.

## Revisions

- 1: first revision.
