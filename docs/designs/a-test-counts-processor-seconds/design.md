# A test's time says how much work it did, on an idle machine and on a busy one

## Request

The language owner, 12-26:

> I want to time everything in processor seconds, not clock seconds. In all proejcts.

- `sharp test` gives a time for a failed test and for the run, and a limit for each test. None of them reads the clock any more. Each is given in seconds or milliseconds of work, which is the time the processors worked for the test, over all its threads and the programs it started. A wait uses no processor, so it stands beside the work.

> we can STILL use seconds, milliseconds, and all metrics. They're just not CLOCK based.
>
> also we need to know wait time separately AND number of cores

- Every number prints as ms or s, with the threads of the test and the cores of the run.

> No, my limits shouldn't get stricter, we need to track the number of threads as well.

- The limit stays 60 seconds, and work that threads do side by side counts once. Four threads that each work 20 seconds use 20, as today on an idle machine.

> Get all agents to see where they time various things in actual seconds (particularly for development feedback) & get them to traige & start threads for approval on how to fix those.

- `sharp test` is what a PHP# developer waits for after each edit.

> (this models rust or whatever)

- Rust judges its compiler's speed by the instructions it ran, as `rustc-perf` says. That is this idea.

> I do NOT want to hear any more excuses that "the mac is overloaded". Shit should be fast & not accumulate.

- Time that a test spends in line for a busy processor counts nowhere, and neither does that of a database it asks on the same computer. So a test over its limit is slow or waits.

## Related requests

- **12-23:** "it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something". 
- **12-26,** the rule all projects share now: time is the work, plus each wait. Only the wait for a processor is left out.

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

A test's time is its work plus its waits, without the time it stood in line for a processor. `sharp test` prints both parts, and ends a test whose sum passes the limit.

## User's perspective

- **They can** compare a test's work between two runs, whatever the machine did, and see which test waits.
- **Stays:** the limit's option and its 60, what a failed test prints besides its time, and the exit codes.
- **They give up** the clock time.

## UX

1. An agent changes `Orders.refund` and runs `sharp test`, while a video call and two builds run.
2. Two tests fail. One is wrong, and one waits on a server that never answers in time:

```diff title="sharp test"
- failed OrdersTests.refundsOnce (412 ms)
+ failed OrdersTests.refundsOnce (40 ms of work, 1 thread)
    app/Orders.sharp:23: expected 1, got 2
- failed StockTests.readsTheWarehouse (5,310 ms)
+ failed StockTests.readsTheWarehouse (20 ms of work, 5.1 s waiting, 1 thread)
    app/Stock.sharp:41: the warehouse did not answer
- ✘ Test run with 214 tests failed after 7.4 seconds: 2 failed, 212 passed.
+ ✘ Test run with 214 tests failed: 2 failed, 212 passed. 0.9 s of work on 8 of 12 cores.
+   Its tests waited 5.3 seconds, 5.1 of them in StockTests.readsTheWarehouse.
```

A test's wait below 0.2 seconds is left out of its block. The run's last line stands there once all waits together reach 0.2 seconds, and names a test only when that one waited 0.2 or more. A run of 214 tests with 0.08 each says "Its tests waited 17 seconds." A run that passes prints the same two lines.

3. A test that never ends is ended, whether it loops, waits or asks a dead server again and again:

```diff title="sharp test"
- app/Stock.sharp:41: it ran past 60 seconds and was ended.
+ app/Stock.sharp:41: it was ended after 60 s: 0.2 s of work and 59.8 s waiting.
```

The words are new to him.

```diff title="sharp/mago/UX.md"
 ## Run the tests
-Sees: "Test run with 3 tests passed after 0.041 seconds."
+Sees: "Test run with 3 tests passed. 41 ms of work on 1 of 12 cores.", and how long its tests waited in all, from 0.2 seconds up, with the one that waited longest
 ## Have an endless test stopped
-Sees: "it ran past 60 seconds and was ended."
+Sees: "it was ended after 60 s: 0.2 s of work and 59.8 s waiting."
 ## Run every test
-Sees: "Test run with 10,001 tests passed after 0.482 seconds."
+Sees: "Test run with 10,001 tests passed. 482 ms of work on 8 of 12 cores."
```

## Architecture

```text
a test process, and the programs it started      one test at a time runs in each
  |
  |  work      what the processors did for all of them, which the system counts
  |  waiting   the moments in which neither they nor a server they ask could run
  |  in line   one could run, and every processor was taken       -> counted nowhere
  v
sharp test:  prints work, waiting and threads, and ends a test at 60 seconds of both
```

- **Work is the system's own count.** It holds every thread and every program, also one that ended.
- **A wait is seen by looking, about 40 times a second, from the start of the run to its end,** as a sampling profiler does. `sharp test` asks the system which threads of the test and its programs can run. One that works and one that stands in line both can. When none can, the test waits. macOS gives it for each process, and Linux for each thread.
- **A server on the same computer is looked at too.** The system names the program at the other end of a test's connection. While that program can run, it works for the test or stands in line, and the test isn't waiting. On a Mac, a database in a container is seen as the container's machine.
- **Threads side by side count once toward the limit.** Between two looks, the work done is divided by the number of threads that could run, up to the machine's cores.
- **So a program that ended leaves nothing behind,** and several that work at once hide no wait.
- **One limit covers each way a test never ends.** A loop works for 60 seconds, a dead socket waits for 60, and a test that asks a dead server ten times a second does both.
It was tried on a Mac and on Linux with every processor busy. A single wait came out within 0.1 seconds, a run of short ones within a sixth, and work was never taken for a wait. [looks.md](looks.md) has every number.

The five questions:

1. .NET's test platform, with one deviation.
2. Yes.
3. The system keeps both facts: a process's work, and whether it can run.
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
+- A PHP# developer can see how long a test waited, and which test of a run waited longest. (not built)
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
+   - Deviation: its times and its limit are work plus waits, not the clock <- a busy machine doesn't change the work of a test.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

`sharp test --test-timeout <seconds>` keeps its name, and counts work plus waits.

```diff title="docs/spec.md, section 35"
-- **Every test has 60 seconds,** or the seconds `--test-timeout` gives. A test that runs longer is ended and fails, with the line it was on.
+- **Every test has 60 seconds of work and waiting,** or the seconds `--test-timeout` gives. Time in line for a busy processor counts nowhere. A test that takes longer is ended and fails, with the line it was on.
```

### Depends on

None changes.

## Related work

Decisions: none. Designs: `sharp-test-keeps-and-compares-runs/design.md` keeps these numbers for every run, once PHP's engine is gone.

## Overlaps

None.

## Verification

`sharp/mago/tests/sharp_command.rs`, each with a limit of 1 second:

- A test that loops forever is ended, with 1 second of work.
- A test that reads a socket nobody writes to is ended, with 1 second of waiting.
- A test that asks a closed port again every 100 ms is ended, with both numbers.
- A test that sleeps for 0.5 seconds and fails prints it as waiting, and the run's last line names it.
- A test that starts 20 programs, one after another, reports their work and no waiting, beside four busy programs on every processor.
- 216 tests that wait 0.08 seconds each on a real PostgreSQL's `pg_sleep` print 17.28 seconds of waiting within 10%, alone and beside four busy programs on every processor.
- A test with four threads that work and then a wait of a second reports both. Four threads that work 0.6 seconds each pass the limit of 1.
- A test whose PostgreSQL works 0.5 seconds passes that limit beside four busy programs on every processor.
- One run of the same tests, alone and beside three programs on every processor, gives the same work within 10%, and no waiting for a test that only calculates.

## Done when

- The checks above pass on the `sharp` its CI run built.
- `sharp test` prints no clock time.

## Revisions

- 6: times print in ms and s, with threads and cores. A database that stands in line no longer counts as waiting. Threads side by side count once, so the limit isn't stricter.
- 5: a database outside the test can still make it wait longer on a busy machine.
- 4: the looks cover the whole run, so many short waits add up to the right sum.
- 3: a wait is seen by what can run, so programs that ended and threads side by side count right. The waits have a Capability.
- 2: a wait is printed beside the work, and one limit holds both. Rust's way is answered.
- 1: the first.
