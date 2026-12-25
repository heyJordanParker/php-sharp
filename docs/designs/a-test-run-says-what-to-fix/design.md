# A test run says what to fix, and always ends

## Request

The language owner, 12-25, on a Proposal to print the name of a test that has run for 60 seconds:

> that seems like a hack. why are we randomly naming tests above a threshold instead of fixing the fundamental problem that our output is shit

- `## Solution`: the output is redesigned whole. No line names a slow test. A test that never ends is a failure, reported as every other one.

> What is the precedent for test suites outputting shit

- `### Precedent`: Bazel's `bazel test`, which `sharp test` already copies to decide which tests run.

> also keep in mind that test output that's too rich can fill up agent context windows (& agents run this, not people) so we need to use a precedent that works in 2026 for agent development

- `## UX`: one line for each failed test, at most 20 of them, nothing for one that passed, and the rest in a file. Bun and Vitest print only the failures to an agent too.

> shift left, propose a fix of the problem, not the symptom & make sure it has SYSTEM precedent

- `## Architecture`: `sharp test` reads its test processes while they run. All five faults of the output come from reading them at the end.

## Related requests

- **12-24, on every design:** "system precedent for everything".

## Problem

An agent runs `sharp test` before each push, and learns from its output what to fix. On constructor one test never ended, and the agent spent about 15 minutes finding which one it was.

That is one of five faults, found by running three small test classes:

1. **It is silent until every test ended.** With an endless test, 60 seconds showed none of the run's 17 failures.
2. **It repeats itself.** 17 failures of 3 tests took 3,212 characters, 15 lines of them for one test.
3. **It doesn't say which class.** A failure reads `Test greets()`, and two classes can each have a `greets`.
4. **It throws away what a test printed,** so an agent that needs it changes the test and runs it again.
5. **When a test ends its process, every later test of that process fails with it,** each with the whole error text.

### Cause

`TestRun::methods` in `src/commands/project.rs` starts the test processes, waits until all have ended, and reads what each printed after that. So it can't know which test is running, end one, or start the rest again.

With it taken away: `prototype/live.py` reads the same runner's lines as they come. It printed the first failure after 0.2 seconds, ended the endless test at its limit of 2, named it with the line of its loop, and ran the 17 cases after it.
With it back: today's `sharp test` of the same project printed only what the build says, until it was stopped from outside.

## Why

An agent goes from a failed run to the fix with no second run, and never reads more than about 6,000 characters.

## Goal

none

## Current state

The build's INFO lines, then nothing until the last test ends, then a line for each failed case.

## Solution

`sharp test` runs and reports tests as Bazel does. Each test has 60 seconds. A failed test is one line, printed when it fails, and what it printed is in a file of its own. A passed test prints nothing.

## User's perspective

- **They can** read what failed while the rest runs, and trust that a run ends.
- **They no longer** search for an endless test, or run a test again to see what it printed.
- **Stays:** which tests run, `--filter`, `--all`, `--threads`, both values of a failed check, and the exit code.
- **They give up** a test that takes over 60 seconds, unless the run says so with `--timeout`. Constructor's 131 tests take 4.5 seconds together, on a Mac at a load of 133.

## UX

An agent edits `Orders` and runs the tests. One of them now never ends:

```text title="sharp test"
✘ CommandsTests.greets at tests/CommandsTests.sharp:15: (console.written → ["Hello.\n", "pricing 1\n"]) == ["Hello.\n"]
✘ OrdersTests.refundsOnce at tests/OrdersTests.sharp:11: (new Orders(console).total(4) → 8) == 9
✘ OrdersTests.ships(1) at tests/OrdersTests.sharp:14: (new Orders(console).total(day) → 2) == 40. 14 more of its 15 cases failed.
✘ OrdersTests.waits at app/Orders.sharp:23: it ran for 60 seconds and was ended.
✘ Test run with 2,019 tests failed after 60.4 seconds: 18 failed, 2,001 passed. What each printed is in .sharp/tests/.
```

1. The first three lines are there within a second, so the agent fixes them while the run goes on.
2. The fourth names the line the test was on, so the agent opens `Orders.sharp` at its loop.
3. `.sharp/tests/OrdersTests.ships.log` holds what `ships` printed for each day, and each failure's stack.

With no failure:

```text title="sharp test"
✔ Test run with 3 tests passed after 0.041 seconds. Skipped 9,998 tests this edit can't reach.
```

Every rule of the output:

- **One line for one test,** cut at 300 characters. The file holds it whole. A test with arguments shows its first failed case and counts the others.
- **At most 20 failed tests,** then "480 more tests failed. Each has its file in .sharp/tests/.".
- **A test that ends its process** fails alone, with the last line the process wrote. The tests after it run in a new process.
- **The build's INFO lines are gone** from `sharp test`. Its errors and warnings stay.

The language owner asked for new output, and has approved none of these lines yet.

UX.md of `sharp/mago`:

```diff
 ## Run the tests
-Sees: the build's INFO lines, then the last line. A failed test prints its file, line and both values.
+Sees: the last line alone when every test passes. A failed test prints one line as it fails, with its class, file, line and both values. The last line counts the failed and the passed tests.
+Goes to: the shell, or `.sharp/tests/<Class>.<test>.log`, which holds all that a failed test printed.
+
+## Have an endless test stopped
+Sees: after 60 seconds, or the seconds `--timeout` gives, "OrdersTests.waits at app/Orders.sharp:23: it ran for 60 seconds and was ended." The other tests run on, and the exit code is 1.
+Goes to: the shell.
```

The section's other sentences stay.

## Architecture

```text
BEFORE   sharp test ──starts──▶ test processes
                    ◀──all they printed, once every one has ended──

AFTER    sharp test ──starts──▶ test processes
                    ◀──"case 7 starts", what it prints, "case 7 failed", as it happens──
           │ knows the running case of each process, and since when
           ├─▶ past the limit: ends the process, fails that case, starts a new one for the rest
           ├─▶ a failed test: its line to the output, all it printed to .sharp/tests/
           └─▶ a passed test: into tests.json, as today
```

- **`tests.php` prints a line before each case,** beside the one after it. What comes between is that case's own output.
- **An endless test gets a signal first.** The runner answers with the stack, which names the line of the loop. A process that is silent for 1 second is killed.
- **A native test program prints the same lines,** so nothing here depends on PHP's engine.
- **Cost:** one more short line for each case.

The five questions:

1. One Precedent, Bazel's `bazel test`.
2. The Module already named Bazel for which tests run. Now it covers how they run and report too.
3. The work needs which case runs where, since when, and what it printed. `sharp test` works these out from the lines it reads, and stores only the files.
4. Today's Architecture hides them until the end, so it changes there.
5. One command, `sharp test`.

Files: `.sharp/tests/`, one file for each failed test, deleted when that test runs again. No Decision is added.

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
+- A PHP# developer can see each failed test in one line that says where and why, and read all it printed in a file. (not built)
+- A PHP# developer can have a test that never ends stopped, failed and named. (not built)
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
-- Which tests run again: Bazel's `bazel test`. …
+- Tests: Bazel's `bazel test`. … Each test has a time limit, and one past it is ended and fails. A failed test is a line as it fails, and all it printed is in its own file.
```

The sentences at `…` stay as they are.

Run with a passing, a failing and an endless test, Bazel 9.4 printed the failure at once with the path of its log, and ended the endless one as `TIMEOUT`.

- Deviation: the limit is Bazel's for a `small` test, 60 seconds. Its default of 300 is for a whole file of tests, and here each method has a limit.
- Deviation: the failed check stands in the line. Bazel can't read a test's failure, so it prints only the path.
- Deviation: a passed test isn't listed, and its output isn't kept.
- Deviation: 20 failed tests at most. Bazel prints each one.

Rejected: Bun 1.4 and Vitest 5, which have a mode for agents. On an endless loop both named no test, and ran until they were stopped from outside after 40 seconds.

### API

```diff
 - The commands `sharp --help` lists.
+  `sharp test --timeout <seconds>` is new: the limit of each test in this run, 60 without it, as Bazel's `--test_timeout`.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
```

### Depends on

- What it uses today.

## Related work

Decisions:

- `108-a-tried-rule-is-a-test.md`: such a test reports its smallest failing value in its one line.

Designs: none.

## Overlaps

none

## Plan

1. `sharp test` reads its processes live, ends a test at its limit, and starts the rest again.
2. The lines, the files and the counts, in the same release.

## Verification

- **Runner:** in `sharp/language-tests`, a project with a test of each kind: failed, failed for 15 arguments, endless, one that ends its process, passed. With `--timeout 1`, its output is the lines of `## UX`, and the tests after the endless one and the dead one passed.
- **Size:** 500 failed tests print 22 lines and under 7,000 characters.
- **Speed:** 10,000 passing tests take no more instructions than before, within 1%.

## Done when

- A run with one test that loops forever ends within 62 seconds and names that test and the line of its loop. Today it never ends.
- The run of `## UX` prints 5 lines, where today's prints 21, and a failure stands in the output while other tests still run.
- `sharp test` in constructor's library prints one line, and passes.

## Revisions

- 1: the first.
