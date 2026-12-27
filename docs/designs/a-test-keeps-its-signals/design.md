# A test that gets SIGTERM is reported by what happened to it

## Request

None of the language owner's. A builder and a web app of ours each lost time to it on 12-26.

## Related requests

None found.

## Problem

A test of a worker sends SIGTERM to its own process, to see the worker stop well. `sharp test` fails it at once with "it ran past 60 seconds and was ended". The web app's three worker tests fail that way every time.

## Why

A developer reads what happened, and looks for the fault in the right place.

## Goal

None.

## Current state

The developer gets a time limit as the cause of a test that ran for milliseconds.

## Root cause

1. A test sent SIGTERM to its process, and the report named the time limit.
2. At a test's limit, `sharp test` sends SIGTERM to ask where the test is. The test process answers every SIGTERM as that question, whoever sent it.

**Root cause:** the runner asks its question with a signal that belongs to the program under test.
**Also causes:** nothing else found.
**Proof:** a test that sends itself SIGTERM fails with the limit's text. With the question on another signal, it is reported as ended by SIGTERM.
**Decided by:** the PHP# orchestrator.

## Solution

`sharp test` asks with SIGUSR2, and SIGTERM is the test's own.

## Ways

| What has to be true | A: ask with SIGUSR2 | B: keep SIGTERM, and compare the time |
| --- | --- | --- |
| A test ended by SIGTERM is reported so | yes | yes |
| An app that handles SIGTERM goes on, and its test passes | yes | no, a native handler also calls the runner's, which ends the process |
| A test past its limit names its line | yes | yes |

## User's perspective

- **They can** test how their program takes SIGTERM.
- **Stays:** the limit, its text, and the line the test was on.
- **They give up** nothing.

## UX

A test that SIGTERM ended prints `it ended its process, by SIGTERM.` Another signal prints its number. A test whose program handles SIGTERM passes.

UX.md: none.

## Architecture

```diff
  sharp test, at a test's limit
-   sends SIGTERM, and the test process says where it is
+   sends SIGUSR2, and the test process says where it is
    kills the process when no answer comes
```

- **The fault:** one signal meant two things in one process.
- **The boundary:** the runner owns SIGUSR2 in a test process, and the program owns SIGTERM.

The five questions:

1. Yes, Node.js: its diagnostic report, which says where a process is, comes on SIGUSR2 by default.
2. Yes.
3. One fact, why the process ended. Its exit status holds it.
4. Yes.
5. Yes. No call is added.

No decision is added.

## sharp, `sharp/mago`

### Capabilities

None added, changed or removed. This one is true for signals now: "A PHP# developer can see each failed test with its place, both values and what it printed."

```diff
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
  - A PHP# developer can choose the registries and their order, and pin a package to one of them.
  - A PHP# developer can limit the version of a package the project doesn't list.
  - A PHP# developer can force the version of a package, whatever another package asks for.
  - A PHP# developer can hold back new releases, allow prereleases, or test the oldest allowed versions.
  - A PHP# developer can trust that no version with a known vulnerability is picked, unless the project lists it.
  - A PHP# developer can restore the exact files sharp.lock pins, offline once they are cached.
  - A PHP# developer can remove and update a package.
  - A PHP# developer can list the packages, the outdated ones and the vulnerable ones.
  - A PHP# developer can see why a package is installed.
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
  - A PHP# developer can check a file's text before it is saved, and see what it breaks in other files. (not built)
  - A PHP# developer can see the line of code each error is about.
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
  - A PHP# developer can move a class into another namespace.
  - A PHP# developer can move every class of a namespace into another namespace.

  ## Run and test
  - A PHP# developer can build a project and run it.
  - A PHP# developer can choose the URL a web project listens on.
  - A PHP# developer can run the last build without building again.
  - A PHP# developer can run a lone file with no project around it.
  - A PHP# developer can keep a project running and restart it when a file changes.
  - A PHP# developer can run the tests an edit can reach, and see how many it skipped.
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

Unchanged.

### API

None changed.

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

Unchanged.

## Related work

Decisions: none.
Designs: none.
Other projects: none.

## Overlaps

None.

## Verification

1. In `sharp/language-tests/tests/Command/RunnerTests.sharp`: a test whose program handles SIGTERM, also through the handler that stood there before, passes. One with no handler is reported as `it ended its process, by SIGTERM.`
2. The tests there of a test past its limit still find the line it was on.

## Done when

1. Both checks pass on Linux and macOS, on the build of the land run. Check 1 fails on 0.24.227.

## Revisions

1. First version.
