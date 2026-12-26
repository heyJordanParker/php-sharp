# Every `sharp` command says how long its own work takes, and a program names its own steps

## Request

The language owner, 12-26, about the table another project of his prints:

> okay, this looks excellent
>
> what is our core functionality looking like here?
> this looks like something that we should support first party [...]
> we had a discussion on that so bring this shape in & let's iterate from there; I want this in core

- That project times its test suites, each step of its own commands, image builds and the programs they start, with one call. Each of those gets a place here.

> I want to time everything in processor seconds, not clock seconds. In all proejcts.
>
> tracking waits separately is smart
>
> we also need processor count (118 processor seconds that were supposed to run on ONE processor means 118 seconds of work on an idle machine; the same ran on 10 processors mean 11.8 seconds of actual work)

- `all cores`, `slowest core`, `waits` and `time` are the four columns. The cores stand in the name, and are a fact about the step, never about the computer.

> showing JUST a database lock & not all sub items adding up to the total waits is also weird

- Every line holds every column, and each column adds up.

> we can STILL use seconds, milliseconds, and all metrics. They're just not CLOCK based.
>
> No, my limits shouldn't get stricter, we need to track the number of threads as well.

- A table under one second prints in ms. The limit of a test stays 60 seconds, and threads that work side by side count once.

> A task past its limit prints `over` beside its time, and doesn't fail.
> what does the limit do then?
> shouldn't it be an optional limit & strictly enforced?

- "optional": a task or a step without a limit has none.
- "strictly enforced": at its limit, a task or a step is ended and fails, as a test is today.

> also is this clean?

- A limit that did nothing was not. Now a test, a task and a step have one rule, in [limits.md](limits.md).

## Related requests

- **12-23:** "instant feedback if the agent messed up something".
- **12-25:** "test output that's too rich can fill up agent context windows".

## Problem

An agent runs `sharp test` beside other builds. The time it reads holds what those builds did, so slow code and a busy computer look the same. `sharp build` and `sharp task` print no time, so a project that wants one writes its own, as one did.

### Cause

1. `sharp test` starts a clock, and reads it at the end.
2. PHP#'s library has the clock alone, `Clock.elapsedSince`, so a program can measure nothing better.

**Root cause:** PHP# took .NET's test platform and `Stopwatch`, which both read the clock, and never made a step a thing of its own.
**Also causes:** a correct test that needs over 60 clock seconds on a busy computer is ended.
**Proof:** `sharp/mago/src/commands/test_run.rs`, and `Clock.sharp`.
**Decided by:** the language owner, for processor seconds. The PHP# orchestrator, for the rest.

## Why

An agent that reads what its own code cost fixes the code.

## Goal

"Shit should be fast & not accumulate."

## Current state

`sharp test` prints clock times. No other command prints any.

## Solution

A step is an `Activity`, as in .NET. PHP# counts its work and its waits, and prints all steps of a command or a program as one table.

## Ways

[ways.md](ways.md) holds three, and the five questions. Two were made by agents that saw no other. All three chose .NET's `Activity` as the step.

## User's perspective

- **They can** see how long a test, a build, a task and a step of their program takes when nothing else runs, with a PostgreSQL or MySQL of their own in it, installed or in a container, when `sharp` starts it.
- **They can't** see that for a server that doesn't tell its own work, such as another company's API, or a database whose login may not ask. [counts.md](counts.md) lists the rights. Its line ends with `by the clock`, and there a test can still pass its limit because that server was busy.
- **Stays:** the test limit and its option, and `Clock` for real time.
- **They give up** the clock time in `sharp test`.

## UX

1. An agent runs `sharp test` while two builds run:

```text
failed StockTests.readsTheWarehouse (20 ms of work, 5.1 s waiting)
  app/Stock.sharp:41: the warehouse did not answer
✘ 214 tests: 1 failed, 213 passed.
                         all cores   slowest core   waits    time
sharp test, on 8 cores        1.3s           0.3s    5.1s    5.4s
  check                       0.1s           0.1s    0.0s    0.1s
  tests                       1.2s           0.2s    5.1s    5.3s
```

`sharp build` ends with the same table. A line of 0 is left out.

2. A project gives a task a limit in `sharp.toml`, and runs `sharp task release`:

```diff title="sharp.toml"
 [tasks.rehearse]
 cmd = "bin/rehearse"
+cores = 8
+limit = "30s"
```

```text
                           all cores   slowest core   waits    time
release, on 8 cores           144.1s          24.9s    2.8s   27.7s
  assets                       41.3s           9.6s    2.1s   11.7s
  rehearse                    102.8s          15.3s    0.7s   16.0s   of 30.0s
```

A task that gives no `limit` has none. One that names no cores is meant for 1. A task past its limit is ended, with each program it started, and no task that depends on it runs. `sharp task` then exits 1, as [limits.md](limits.md) shows.

3. A program names its own steps:

```sharp
private async void restore()
{
    using step = this.activities.startActivity("restore", limit: Duration.ofSeconds(3));
    await this.process.run("bin/restore");
}
```

A step past its limit is ended by a `TimeoutException`, with all it started.

When the program ends, its table prints, with `restore` as a line. A step that starts inside another stands under it, also in a PHP# program it starts. Steps of one name are one line, as `restore, 3 times`. Work in no step is the line `other`.

A web app follows the same rule. It prints nothing for a request, and one table when it stops, with a line for each name.

4. A test that never ends is ended:

```text
app/Stock.sharp:41: it was ended after 60 s (0.2 s of work, 59.8 s waiting).
```

UX.md: "Run the tests", "Have an endless test stopped", "Run every test", "Build a project" and "Run a task" take these lines. "Time a program's steps" is added.

## Architecture

```diff
  sharp test, build, task      each start an activity, and one for each step in it
+ Sharp.Diagnostics            the same activity, for a program's own steps
+   the count                  each step's work and waits, by the system's own numbers
+   the table                  printed to standard error when the program ends
```

- **Work** is what the processors did for a step, over its threads and the programs it started.
- **Waits** are the time in which the slowest core had nothing it could run. Time in line for a busy core counts nowhere.
- **Time** is the slowest core's work plus its waits: what the step takes on an idle computer.
- **Cores** are named by the task or the step. `sharp test` and `sharp build` are meant for 8, what the smallest Mac has, and a task's `cores` changes that.
- **The slowest core** is worked out, so it is the same on every computer. Each test's own work and waits are measured, and the tests are dealt in turn over the 8, in the order of their names. A build deals its files the same way. The run itself uses every core that is free.
- **Steps side by side on one core** share a wait evenly, so the columns still add up.

[counts.md](counts.md) says how each kind of step is counted, and what it showed on busy computers.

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
+- A PHP# developer can see how long a test, a build and a task take on an idle computer, with the work of all cores, the work of the slowest one and the waits. (not built)
+- A PHP# developer can set a limit on a task's time, which ends the task and fails it. (not built)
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
+ - How a command's time prints: LLVM's `-ftime-report`, as `clang` prints it, where each column adds up to its total.
+   - Deviation: the columns are work, slowest core, waits and time <- its clock column changes with what else runs.
+   - Deviation: a step's own steps stand under it <- it nests nothing.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
+   - `cores` and `limit` of a task.
  - .sharp/, the compiled project the runtime reads.
```

`--test-timeout` keeps its name, and counts a test's time.

```diff title="docs/spec.md, section 35"
-- **Every test has 60 seconds,** or the seconds `--test-timeout` gives. A test that runs longer is ended and fails, with the line it was on.
+- **Every test has 60 seconds on an idle computer,** or the seconds `--test-timeout` gives. Threads that work side by side count once, and time in line for a busy core counts nowhere. A test that takes longer is ended and fails, with the line it was on.
```

### Depends on

None changes.

## The library, `sharp/composer/library/Sharp/Diagnostics`

A new Module.

### Capabilities

```diff
+- A PHP# developer can name a step of a program, and see how long it takes on an idle computer when the program ends. (not built)
+- A PHP# developer can set a limit on a step, which ends it with an exception. (not built)
+- A PHP# developer can add work that another program counted, such as that of an image build. (not built)
```

### Precedent

```diff
+ - .NET's `System.Diagnostics.Activity`.
+   - Deviation: it counts work and waits <- .NET subtracts two clock readings.
+   - Deviation: it takes a limit <- .NET limits a call apart, by `WaitAsync`, which throws the same `TimeoutException`.
+   - Deviation: `ActivitySource` is an effect a class takes in its constructor, as `Clock` is <- a static one hides what a class uses.
```

### API

```sharp
public effect abstract class ActivitySource
{
    public abstract Activity startActivity(string name, int cores = 1, Duration? limit = null);
}

public class Activity : Disposable
{
    public void addWork(Duration allCores, Duration slowestCore);
    public void dispose();
}
```

`addWork` moves that work out of the step's waits, because the step waited for it.

### Depends on

`Sharp.Time`.

## Related work

`sharp-test-keeps-and-compares-runs/design.md` keeps these numbers for every run. Its recorded steps become activities, so a program and a test have one kind of step.

## Overlaps

None.

## Verification

Each beside four busy programs on every core, and alone:

- The tables of `## UX` print, and each column of a table adds up.
- `slowest core` plus `waits` is `time` on every line, and stays within 10% of the run alone where cores aren't shared by two threads.
- A step that works 1 second shows no wait. One that sleeps 2 shows 2.
- Three steps side by side, each with 0.5 seconds of work and 1 of sleep, add up to their parent.
- The checks of [counts.md](counts.md).
- A web app prints no table for 1,000 requests, and one when it stops.
- The checks of [limits.md](limits.md).
- A task that starts `docker build` and calls `addWork` shows that work, and is judged by it.

## Done when

- The checks above pass on the `sharp` its CI run built.
- No `sharp` command prints a clock time.
- The project that times its steps by hand can replace each of them with one of these.

## Revisions

- 1 to 10: from `sharp test` alone to the approved table, for every command and program.
- 11: `waits` are those of the slowest core, which is counted for a started program and a build too.
- 13 and 14: a limit is enforced.
- 16: no limit rises.
