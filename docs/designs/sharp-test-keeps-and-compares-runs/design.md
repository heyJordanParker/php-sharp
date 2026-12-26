# `sharp test` keeps what every test did, and says what an edit broke or slowed

## Request

The language owner, 12-26:

> we need OUR test program, designed from first principles, solving modern problems, running ABSURDLY faster, serving agents better, and helping agents write correct code in its own ways
>
> following from first principles AND following a modern SYSTEM precedent

- **"designed from first principles":** `The facts` under `## Architecture`.
- **"ABSURDLY faster":** one process runs every test, in place of one PHP process per core.
- **"helping agents write correct code":** a failure names the edit and the first step that went differently, and a changed line that no test runs is named.
- **"a modern SYSTEM precedent":** Go's test system, whole.

> also we need to know wait time separately AND number of cores
>
> also we need our test to, by default, have a log of what took how long at each point of the app so they can be mined & regressions found.

- Each run is kept, with the work, the waiting and the threads of each test and of each step in it.

> No, my limits shouldn't get stricter, we need to track the number of threads as well.

- The limit stays 60 seconds. A test's seconds are its longest chain of work and waits, so four threads that work 20 seconds each use 20.

> Also we need a more sophisticated testing suite than "run tests, forget everything immediately"

- Every run is kept in one file, and the next run is compared with it.

## Related requests

- **12-23:** "it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something".
- **12-26:** "we can STILL use seconds, milliseconds, and all metrics. They're just not CLOCK based".
- **12-25:** "test output that's too rich can fill up agent context windows". A run that is fine prints one line.

## Problem

An agent edits `Orders.refund`, and one of its tests now reads the database 41 times where it read it once. The tests pass, so `sharp test` prints that all is well. The same run on a project of 10,001 tests works 4.8 to 5.3 seconds for `--all`.

### Cause

1. The agent isn't told, because `sharp test` forgets a run when it ends. It keeps only which tests passed.
2. 4 of the 5 seconds are PHP starting 11 more times, because PHP's engine runs one thread in a process.

**Root cause:** `sharp test` copies .NET's test platform, which prints a report for a person and keeps none, and it runs on an engine that can't share a process.
**Also causes:** a test that passed in one checkout runs again in the next. A correct test fails on a busy machine, because its limit reads the clock.
**Proof:** 10,001 tests on 0.24.209: 4.8 to 5.3 seconds of work in 12 processes, and 1.03 in one.
**Decided by:** the PHP# orchestrator.

## Why

An agent learns from one run what its edit broke and what it slowed, and fixes it in the same turn.

## Goal

"FULL coverage of any issue & instant feedback if the agent messed up something"

## Current state

`sharp test` runs the tests an edit can reach, and prints those that failed. It keeps no times.

## Solution

`sharp test` runs every test as a function inside one process, records each step the app takes, keeps every run, and compares the new one with the last.

## Ways

| | Go's test system | Bazel | cargo-nextest |
| --- | --- | --- | --- |
| "ABSURDLY faster": tests share a process | yes | no: a process for each target | no: a process for each test |
| "a log of what took how long at each point" | yes: its execution trace | no: a trace of the build's steps | no |
| waits, work and time in line apart | yes | yes | no |
| "regressions found" | yes: `benchstat` | no: another product does it | no |
| one checkout skips what another passed | yes | yes | no |

## User's perspective

- **They can** see which test their edit slowed and by which call, which changed line no test runs, and the steps of any test.
- **Stays:** every option of `sharp test`, which tests an edit runs, tests on a real database, and the limit of 60 seconds.
- **They give up** the clock time.

## UX

1. An agent edits `Orders.refund` and `Orders.list`, and runs `sharp test`:

```text
failed OrdersTests.refundsOnce (0.4 ms of work, 1 thread)
  tests/OrdersTests.sharp:11: order.refund(4) gave 8, expected 4
  Changed since it passed: Orders.refund (app/Orders.sharp:23)
  First step that differs: Database.query ran 2 times, was 1 (app/Orders.sharp:25)
slower OrdersTests.lists: Database.query ran 41 times, was 1 (app/Orders.sharp:31)
untested app/Orders.sharp:27: no test runs this changed line
✘ 11 tests: 1 failed, 10 passed. 3 ms of work on 1 of 12 cores. Skipped 9,990.
```

2. It fixes both. Everything passes, so one line prints:

```text
✔ 11 tests passed. 3 ms of work on 1 of 12 cores. Skipped 9,990.
```

3. A test that waits says so: `failed StockTests.reads (20 ms of work, 5.1 s waiting, 1 thread)`.
4. It asks where a test spends its time:

```text
$ sharp trace OrdersTests.lists
OrdersTests.lists                      1.9 ms of work, 3.1 ms waiting
  Orders.list          app/Orders.sharp:29     1.7 ms
    Database.query     app/Orders.sharp:31     0.2 ms, 3.1 ms waiting, 41 times (was 1)
```

`slower` and `untested` never fail a run. Their words are new to him.

UX.md: "Run the tests", "Have an endless test stopped" and "Run every test" take the lines above. "See a test's steps" is added.

## Architecture

```diff
  sharp test
    build                  checks the edit, and compiles the changed files
    reach                  picks the tests, by the hash of the code each one runs
-   a PHP process per core, each running tests.php
+   one child of sharp, which holds the compiled code in memory
+     a test               a function with services, clock and statics of its own
+     the recorder         one entry for each step
-   .sharp/tests.json      which tests passed
+   the record             every run, in one file for all checkouts of a project
+   the comparison         this run beside the last one
```

### The facts

- **What a test runs** is one hash of its code, its values and its bindings. The build owns it. A test that reaches no real effect and passed with a hash never runs with it again, in any checkout.
- **What a test did** is its steps: each call of a service, an effect, a route, a listener or a job, with its count, work and waiting. The run owns it. [record.md](record.md) says how it is kept, and how a regression is found in it.

### How a run is this fast

[measured.md](measured.md) holds each number and what it was measured on. An edit that reaches 11 tests works 1.6 to 1.8 seconds today. It should work about 0.2, which is a sum of measured parts and no whole run yet.

- **No start per core.** Threads are added only while the work left repays one.
- **No new executable.** macOS checks each new one for 230 to 256 ms on the clock.
- **A crash or a hang in a C library** ends the child. The guilty test is named, and the rest run in a new child.

### The five questions

1. **One Precedent?** Go's test system. The deviations are listed below.
2. **Does it hold for the whole Module?** Yes, and it replaces .NET's for tests. The command's words stay Bun's.
3. **From first principles:** `The facts`.
4. **Does today's Architecture support it?** No. PHP's engine needs a process per thread, so this ships on the native build.
5. **One call for each action?** `sharp test` runs, and `sharp trace` reads.

Decision added, `docs/decisions/123-a-test-run-is-kept.md`:

> A test run is a record that later runs are compared with, as in Go. A report that is printed and forgotten was refused, because nobody can find a regression in it. A process for each test was refused, because starting it costs more than the test.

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
+- A PHP# developer can see what a test worked and waited, on how many threads, whatever else the machine did. (not built)
+- A PHP# developer can see where each test spent its time, at each service, query and request. (not built)
+- A PHP# developer can see which test an edit made slower, and the call that did it. (not built)
+- A PHP# developer can see which changed lines no test runs. (not built)
+- A PHP# developer can skip a test in one checkout because it passed in another. (not built)
 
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
- - How tests run and report: .NET's test platform, behind `dotnet test`, as it prints for an agent.
+ - How tests run, report and are compared: Go's test system, which is `go test`, its execution trace and `benchstat`.
+   - Deviation: it records and keeps every run <- Go does so only when asked, and a regression shows only beside an older run.
+   - Deviation: it picks tests by what each one reaches, as Bazel's line says <- Go picks by package.
+   - Deviation: code is loaded into memory <- Go writes an executable for each package.
```

### API

```diff
  - The commands `sharp --help` lists.
+   - sharp trace [<test>] [--json]
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

`sharp test` keeps its options. `--threads` counts threads, and `--timeout` counts the longest chain of work and waits.

### Depends on

What it uses today, and `sharp/runtime`.

## sharp-runtime, `sharp/runtime`

### Capabilities

```diff
  - None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.
```

### Precedent

Go's execution trace, for the recorder: the runtime itself notes when a task works, waits, or stands in line.

### API

```diff
  - PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `memory`, `version` and `array`.
  - PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
  - The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object.
  - The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `builtin` holds PHP's functions as compiled code calls them.
  - The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `run_replaceable` serves it from a worker process, so the app's file can be replaced while it serves.
  - A native web program links `web`, which holds the library and the server, and calls `sharp_serve` with the function that answers a request. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.
  - PCRE2, the copy PHP's engine compiles in ext/pcre/pcre2lib.
  - tokio, h2 and rustls, which the server runs on.
  - bionic's and StringZilla's memory functions on x86-64, and Arm Optimized Routines on arm64, which a program on musl links as `memcpy`, `memmove`, `memset` and `memcmp`.
  - unicode-normalization, the crate that answers `normalizer_normalize`.
  - libmbfl and php_unicode.c, the copies PHP's engine compiles in ext/mbstring.
+ - The recorder: a step starts or ends, and a task waits or goes on.
+ - The statics of the running test.
```

### Depends on

None changes.

## Related work

Decisions: 123 is added.

Designs:

- `php-leaves-the-compiler/design.md` ships first, because the tests run as native code.
- `a-save-reads-what-the-edit-reaches/design.md` gives the 0.14 seconds of the check.
- `a-test-counts-processor-seconds/design.md` is replaced whole.
- `own-tests-in-php-sharp/design.md` moves PHP#'s own tests here, so PHP's `run-tests.php` and its limit by the clock go.
- `a-test-runs-on-many-values/design.md` and `tests-that-click/design.md` run inside this process.

Other projects: none.

## Overlaps

The limit of a test stands here alone.

## Verification

- `sharp/mago/tests/sharp_command.rs`: the project of `## UX` prints those lines, and then the one line.
- A second checkout of it runs no test.
- 10,001 tests run in one process, under 0.5 seconds of work.
- A test that works 1 second passes with a limit of 2 while every core is busy. One that waits forever ends at the limit.

## Done when

- One edit in a project of 10,001 tests works under 0.3 seconds in all, build included.
- `sharp trace` names the 41 queries of `OrdersTests.lists`.
- `git grep tests.php` finds nothing.

## Revisions

1. The first.
