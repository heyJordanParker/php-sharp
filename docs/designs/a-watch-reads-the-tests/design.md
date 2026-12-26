# `sharp test --watch` checks and runs the tests on each save

## Request

None of the language owner's for this option. A web app of ours asked on 12-26 for a watch that checks its tests as well as its code.

## Related requests

- **12-18**, on the checker of that web app: "our checker should, overall, be instant & take less than 350ms". That checker runs `sharp test --no-run` after each save today, and an agent waits 31 s in the median.
- **12-26**, on the names of the commands: "use BUN as a precedent, not dotnet". Bun has `bun test --watch`.
- "the CORRECT way to do shit the ONLY way". `--watch` is the one word for this on `sharp build`, and `sharp test` takes the same.

## Problem

An agent saves a test that returns the wrong type while `sharp build --watch` runs. The watch says "No issues found". The agent learns of the two errors only when it runs `sharp test --no-run`, which starts from cold each time. So the web app's checker can't move to the watch.

### Cause

1. The watch reads no file under `tests/`, because it runs `sharp build` on each save, and `sharp build` leaves the tests out.
2. That is right for `sharp build`, which writes what ships. The tests are sources of `sharp test` alone, as `cargo test` alone builds a crate's tests.

**Root cause:** `--watch` was given to `sharp build` and to a program that runs, and nobody decided how a watch reads the tests.
**Also causes:** nothing else found, on the Board or in the designs.
**Proof:** on 0.24.223, a test with a wrong return type passes `sharp build` and gives two errors under `sharp test --no-run`.
**Decided by:** the PHP# orchestrator.

## Why

An agent sees the errors and the failed tests of its save without starting anything, and a checker gets each save's errors from one running command.

## Goal

"it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something"

## Current state

The agent, or its checker, starts `sharp test` anew after each save.

## Solution

`sharp test` takes `--watch`. It runs the tests, waits for a save, and runs them again, with every option it was started with. With `--no-run` it checks and compiles the tests on each save and runs none.

## Ways

| What has to be true | A: `sharp test --watch` | B: `sharp build --watch` reads the tests too | C: an option on `sharp build` that adds the tests |
| --- | --- | --- | --- |
| A broken test is an error in the watch | yes | yes | yes |
| `sharp build` still writes only what ships | yes | no | no |
| One way to check the tests | yes | no, `sharp test --no-run` does it too | no, the same |
| The tests can run on each save | yes | no | no |
| A name an agent knows from Bun | yes | no | no |

A build with tests in it is what `sharp test --no-run` is today, so B and C add a second way.

## User's perspective

- **They can** leave one command open that checks and runs the tests an edit reaches.
- **They no longer** start `sharp test` after each save.
- **Stays:** `sharp build --watch`, `sharp test` and every option of both.
- **They give up** nothing.

## UX

An agent changes `app/Till.sharp` while the watch runs:

```text
$ sharp test --watch
Test run with 214 tests passed after 0.310 seconds.
Watching for changes. Press Ctrl+C to stop.
app/Till.sharp changed.
failed TillTest.aSaleAddsItsPrice (2 ms)
  <the file, the line and both values, as today>
✘ Test run with 9 tests failed after 0.1 seconds: 1 failed, 8 passed. Skipped 205 tests this edit can't reach.
Watching for changes. Press Ctrl+C to stop.
```

- `--watch` is copied from `bun test --watch`. Its two lines are the ones `sharp build --watch` prints today.
- Bun stops a run when a save comes, and starts anew. PHP# lets it end first, because the tests that passed in it are then not run again.
- With `--no-run` the watch prints what `sharp test --no-run` prints.

The language owner has not asked for this option, so it is his to approve.

### A checker reads the errors of one save

The web app's checker starts the watch once, with both outputs in one pipe, and keeps it. An agent saves a test whose method now returns `int`, and the pipe gives:

```text
 INFO tests/StepTests.sharp changed.
error: ...
error: found 1 issues: 1 error(s)
 INFO Watching for changes. Press Ctrl+C to stop.
```

- **A round** is every line from a "changed." line to the next "Watching for changes." line. The first round starts with the program. The command of a round ends before the watch prints its last line, so the errors of a round always stand inside it.
- **Whose save it covers:** a round reads every file saved before its "changed." line. So an agent's save is answered by the first round that began after it.
- **Its result:** "No issues found." or "error: found", which are the last words of `sharp test --no-run` today.

The checker's own unfinished change already reads `sharp build --watch` this way: `watchReader` cuts the rounds at these two lines, and `roundCovers` compares a round's start with the save's time. So PHP# needs no second output for programs.

### How long a round takes

A round takes what `sharp test --no-run` takes after the same save, and the cold start is paid once. The runs are in `measured.md`.

- **The web app, on 0.24.223:** 46.7 s, nearly all of it the walk of what each test reaches. A watch alone doesn't end that wait.
- **With the walk's design built,** on 2,000 classes and 40 tests that reach them all: 0.29 to 0.39 s, and 0.30 s for the save that breaks a test.
- **The large test project, on 0.24.224:** 3.3 to 3.7 processor seconds. The save's own design brings that down.

The web app measures its round on the build that has the walk's design too, before its checker moves.

```diff
+ ## Run the tests on each save
+ Sees: `sharp test --watch` prints what `sharp test` prints, then "Watching for changes. Press Ctrl+C to stop.". A save prints "app/Till.sharp changed.", then the run of the tests it reaches. With `--no-run` it prints what `sharp test --no-run` prints and runs none.
+ Goes to: stays, until the developer stops it.
```

## Architecture

```mermaid
flowchart TB
  saves["A save"] --> watch["The watch"]
  watch -->|"sharp build --watch"| build["runs sharp build"]
  watch -->|"sharp watch"| app["runs sharp build, then starts the app again"]
  watch -->|"sharp test --watch, new"| test["runs sharp test with the same options"]
  build -->|writes| b["the build's record in .sharp/"]
  test -->|writes| t["the test build's record in .sharp/"]
  b -->|which paths to follow| watch
  t -->|which paths to follow| watch
```

**The fault:** the watch always runs `sharp build` and reads that command's record. It now runs the command it belongs to, and follows that one's record. A build with tests and one without already keep a record each.

**The settings of a test build** are made in one place, which `sharp test` and its watch both call. The watch makes them again after a change to `sharp.toml`, or it would read the record of another build.

**A round** is the same for all three: run the command, read its record, wait for a change. The watch goes on after a failed test.

The five questions:

1. Yes, Bun's `bun test --watch`. Letting a run end is the one deviation, and its reason stands under UX.
2. Yes. Which tests run still copies Bazel, and how they report still copies .NET's test platform.
3. One fact, what the last run of this command read. That command's record holds it.
4. Yes. Both kinds of build keep a record already.
5. Yes. One option, and `sharp test` decides which tests run.

No decision is added.

## sharp, `sharp/mago`

### Capabilities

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
+ - A PHP# developer can have the tests an edit can reach run again after each save, or only checked and compiled.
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

Unchanged. The command line's own design adds Bun, with each option's word.

### API

```diff
  - The commands `sharp --help` lists.
+   `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

Unchanged.

## Related work

Decisions: none.
Designs:
- [a-test-walk-costs-what-it-reaches](../a-test-walk-costs-what-it-reaches/design.md) takes the time out of a round that the web app waits for today. The checker moves once both are released.
- [an-idle-watch-costs-nothing](../an-idle-watch-costs-nothing/design.md) changes how a watch learns of a save. Either can ship first.
- [a-command-reads-as-in-bun](../a-command-reads-as-in-bun/design.md) keeps `sharp test` and its options. This adds the one Bun has too.
- [tests-an-edit-reaches](../tests-an-edit-reaches/design.md) picks the tests of each round.
Other projects: the web app's checker runs `sharp test --no-run --watch` in place of a new command for each save.

## Overlaps

None.

## Verification

1. A watch over a project with a test. A save puts a wrong return type into the test, and the watch prints the errors `sharp test --no-run` prints. The next save takes it out, and the watch prints no error.
2. A save breaks what a test checks. The watch prints the failed test, and after the save that repairs it, the passed run.
3. A save to `sharp.toml` that adds an excluded folder leaves the watch following the tests.
4. Ctrl+C during a run ends the test processes too, as the spec says of `sharp test`.

## Done when

1. Verification 1 runs in `sharp/mago/tests/sharp_command.rs` and passes. On 0.24.223 `sharp test --watch` is an unknown option.
2. A program that reads the pipe of `sharp test --no-run --watch` gets two saves, a broken test and its repair, each as one round with its own result. A test in the same file shows it.
3. On the 2,000 classes with 40 tests, a round takes at most 0.05 s more than `sharp test --no-run` after the same save, the median of five.
4. The web app's checker runs on `sharp test --no-run --watch`, and a wrong return type in a test reaches the agent from it.

## Revisions

2. Shows how the web app's checker gets the errors of one agent's save, and how long a round takes. The first showed only a person at a terminal, and invented a time.
1. First version.
