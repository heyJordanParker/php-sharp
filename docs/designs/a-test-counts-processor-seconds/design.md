# A test's time says how much work it did, on an idle machine and on a busy one

## Request

The language owner, 12-26:

> I want to time everything in processor seconds, not clock seconds. In all proejcts.

- `sharp test` gives a time for a failed test and for the run, and a limit for each test. All of them count processor time: the time the system's processors worked for the test, over all its threads and the programs it started.

> Get all agents to see where they time various things in actual seconds (particularly for development feedback) & get them to traige & start threads for approval on how to fix those.

- `sharp test` is what a PHP# developer waits for after each edit. PHP#'s own tools have tasks of their own.

> I do NOT want to hear any more excuses that "the mac is overloaded". Shit should be fast & not accumulate.

- A test over its limit is slow itself, so nothing else explains it.

## Related requests

- **12-23:** "it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something". That feedback is `sharp build` and `sharp test`.

## Problem

A developer, most often an agent, runs `sharp test` while other programs run. A test's time holds what those programs did, so a slow test and a busy machine look the same, and the agent blames the machine. A test that needs more than 60 clock seconds on a busy machine is ended, though its code is right. How often that happened is unknown.

### Cause

1. A developer sees `failed OrdersTests.refundsOnce (412 ms)` and can't tell slow code from a busy machine.
2. `sharp test` starts a clock when a test starts, and reads it when the test ends.

**Root cause:** it copies .NET's test platform, which counts by the clock.
**Also causes:** nothing else in `sharp test`.
**Proof:** `sharp/mago/src/commands/test_run.rs`, and "Every test has 60 seconds" in the spec.
**Decided by:** the language owner.

## Why

An agent that sees a slow test fixes the test.

## Goal

"FULL coverage of any issue & instant feedback if the agent messed up something"

## Current state

- A failed test prints its clock time, and the run prints its own.
- A test is ended after 60 clock seconds, or those of `--test-timeout`.

## Solution

Each time that `sharp test` prints is processor time. A test's limit counts processor time too, and a test that does nothing for as long is ended as one that waits.

## User's perspective

- **They can** compare a test's time between two runs, whatever the machine did.
- **Stays:** the limit's option and its 60, what a failed test prints besides its time, and the exit codes.
- **They give up** the clock time. A test that waits on a server shows only the time it worked.

## UX

1. An agent changes `Orders.refund` and runs `sharp test`, while a video call and two builds run.
2. One test fails, and its block says how long it worked.

```diff title="sharp test"
- failed OrdersTests.refundsOnce (412 ms)
+ failed OrdersTests.refundsOnce (38 ms of processor time)
    app/Orders.sharp:23: expected 1, got 2
- ✘ Test run with 214 tests failed after 3.1 seconds: 1 failed, 213 passed.
+ ✘ Test run with 214 tests failed in 0.9 processor seconds: 1 failed, 213 passed.
```

3. A test that loops forever, and one that waits on a server that never answers, are ended:

```diff title="sharp test"
- app/Orders.sharp:23: it ran past 60 seconds and was ended.
+ app/Orders.sharp:23: it used 60 processor seconds and was ended.
+ app/Stock.sharp:41: it waited for 60 seconds and was ended.
```

He asked for processor seconds. The words are new to him.

```diff title="sharp/mago/UX.md"
 ## Run the tests
-Sees: "Test run with 3 tests passed after 0.041 seconds."
+Sees: "Test run with 3 tests passed in 0.041 processor seconds."
 ## Have an endless test stopped
-Sees: "it ran past 60 seconds and was ended."
+Sees: "it used 60 processor seconds and was ended.", or "it waited for 60 seconds and was ended." when it did nothing for that long
 ## Run every test
-Sees: "Test run with 10,001 tests passed after 0.482 seconds."
+Sees: "Test run with 10,001 tests passed in 0.482 processor seconds."
```

## Architecture

```text
sharp test
  | asks the system for the processor time of
  v
a test process, and the programs it started      one test at a time runs in each
  | at each test's start and end                 -> the test's time
  | while it runs                                -> its limit
  | when the run ends, over all of them          -> the run's time
```

- **The system holds the number.** It counts the processor time of each process group already. `sharp test` reads it, and the tests hold no code for it.
- **A test is ended for one of two reasons.** It used its limit of processor time, or its group used none for as long as the limit. The law checker ends a proof by the same two rules today.
- **A run costs no more.** A process answers for its own time in about the time of one system call for each test.

The five questions:

1. .NET's test platform, with the deviation under `### Precedent`.
2. It holds for the whole Module.
3. One fact: the processor time of a group, which the system keeps.
4. Yes.
5. Yes. No call is added.

No decision is added.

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
 - A PHP# developer can run all of a project's tests.
 - A PHP# developer can see each failed test with its place, both values and what it printed.
+- A PHP# developer can see how much processor time a test and a run took, whatever else the machine did. (not built)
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

```diff
  - How tests run and report: .NET's test platform, behind `dotnet test`, as it prints for an agent.
+   - Deviation: its times and limits are processor time <- a busy machine changes no number.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

`sharp test --test-timeout <seconds>` keeps its name, and counts processor seconds.

### Depends on

None changes.

## Related work

Decisions: none. Designs: none on this.

## Overlaps

None.

## Verification

`sharp/mago/tests/sharp_command.rs`, each with a limit of 1 second:

- A test that loops forever is ended as one that used its processor seconds.
- A test that reads a socket nobody writes to is ended as one that waited.
- A test that starts a program which works for half a second reports at least that.
- One run of the same tests, alone and beside a program on every processor, gives times within 10% of each other.

## Done when

- The checks above pass on the `sharp` its CI run built.
- `sharp test` prints no clock time.

## Revisions

- 1: the first.
