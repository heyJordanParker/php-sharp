# `sharp test` keeps what every test did, and says what an edit broke or slowed

## Request

The language owner, 12-26:

> we need OUR test program, designed from first principles, solving modern problems, running ABSURDLY faster, serving agents better, and helping agents write correct code in its own ways
>
> following from first principles AND following a modern SYSTEM precedent

- **"ABSURDLY faster":** one process runs every test.
- **"helping agents write correct code":** a failure names the edit and the first step that differs, and a changed line no test runs is named.
- **"a modern SYSTEM precedent":** Datadog Test Optimization, whole.

> also we need to know wait time separately AND number of cores
>
> also we need our test to, by default, have a log of what took how long at each point of the app so they can be mined & regressions found.

- Each run is kept, with the work, waiting, threads and cores of each test, and the work and waiting of each step.

> No, my limits shouldn't get stricter, we need to track the number of threads as well.

- The threads are kept too. `a-test-counts-processor-seconds/design.md` owns the limit of `sharp test`.

> okay, but why would we fail because the machine was busy?

- [own-runners.md](own-runners.md) ends that for PHP#'s own tests.

> Also we need a more sophisticated testing suite than "run tests, forget everything immediately"

- Every run is kept in one file, and an edit is compared with the code it started from.

> Shit should be fast & not accumulate

- A run goes a week after its last use. A slowdown is named until it is gone.

## Related requests

- **12-23:** "it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something".

## Problem

An agent edits `Orders.refund`, and one of its tests now reads the database 41 times where it read it once. The tests pass, so `sharp test` prints that all is well. On 10,001 tests, `--all` works 4.8 to 5.3 seconds.

### Cause

1. The agent isn't told, because `sharp test` keeps only which tests passed.
2. 4 of the 5 seconds are PHP starting 11 more times, because PHP's engine runs one thread in a process.

**Root cause:** `sharp test` copies .NET's test platform, which prints a report for a person and keeps none, and it runs on an engine that can't share a process.
**Also causes:** a test that passed in one checkout runs again in the next.
**Proof:** 10,001 tests on 0.24.209: 4.8 to 5.3 seconds of work in 12 processes, and 1.03 in one.
**Decided by:** the PHP# orchestrator.

## Why

An agent learns what its edit broke and slowed, and fixes it in the same turn.

## Goal

"FULL coverage of any issue & instant feedback if the agent messed up something"

## Current state

`sharp test` prints the tests that failed, and keeps no times.

## Solution

`sharp test` runs every test as a function inside one process, records each step the app takes, keeps every run, and compares each test an edit changed with its run on the default branch, which it makes when nobody has.

## Ways

[ways.md](ways.md) compares Datadog Test Optimization, Go's test system and Bazel. Only Datadog keeps the steps of each run and finds a regression in them. It leaves running the tests to each language, and PHP#'s own is one process.

## User's perspective

- **They can** see which test their edit slowed and by which call, a changed line no test runs, and each test's steps.
- **Stays:** every option of `sharp test`, which tests an edit runs, tests on a real database, and the limit of a test.
- **They give up** nothing.

## UX

1. An agent edits `Orders.refund` and `Orders.list`, and runs `sharp test`:

```text
failed OrdersTests.refundsOnce (0.4 ms of work, 1 thread)
  tests/OrdersTests.sharp:11: order.refund(4) gave 8, expected 4
  Changed since it passed: Orders.refund (app/Orders.sharp:23)
  First step that differs: Database.query ran 2 times, was 1 (app/Orders.sharp:25)
slower OrdersTests.lists and 3 more: Database.query ran 41 times, 1 on master (app/Orders.sharp:31)
slower OrdersTests.finds: Database.query waited 2.0 s, 3 ms on master (app/Orders.sharp:44)
untested app/Orders.sharp:27: no test runs this changed line
✘ 11 tests: 1 failed, 10 passed. 3 ms of work on 1 of 12 cores. Skipped 9,990.
  Its tests waited 2.0 s, all of it in OrdersTests.finds.
```

2. It fixes `refund` and `find`, and tests line 27. `slower` prints again, though its tests don't run:

```text
slower OrdersTests.lists and 3 more: Database.query ran 41 times, 1 on master (app/Orders.sharp:31)
✔ 11 tests passed. 3 ms of work on 1 of 12 cores. Skipped 9,990.
```

It prints until `list` is fixed or is on `master`.

3. It asks where a test spends its time:

```text
$ sharp trace OrdersTests.lists
OrdersTests.lists                      1.9 ms of work, 3.1 ms waiting
  Orders.list          app/Orders.sharp:29     1.7 ms
    Database.query     app/Orders.sharp:31     0.2 ms, 3.1 ms waiting, 41 times (1 on master)
```

4. A test on a real database has no kept run of `master`:

```text
not compared: OrdersTests.imports. To compare it, run `sharp test` on master once.
```

`slower`, `untested` and `not compared` never fail a run. Their words are new to him.

UX.md: "Run the tests" and "Run every test" take the lines above. "See a test's steps" is added.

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
+   the comparison         each changed test beside its run on the default branch, made when missing
```

### The facts

- **What a test runs** is one hash of its code, its values and its bindings. The build owns it. A test that reaches no real effect and passed with a hash never runs with it again, in any checkout.
- **What it is compared with** is its run on the code where the branch left the default branch. Git names that code.
- **What a test did** is its steps: each call of a service, an effect, a route, a listener or a job. The run owns it, as [record.md](record.md) says.

### How a run is this fast

`sharp test` runs the optimized machine code the app ships. The loader sends each call between classes through the recorder, so nothing is compiled twice. Only test files compile without optimizing.

An edit that reaches 11 tests works 0.25 seconds in all, and all 10,001 work 1.9. After a new `sharp`, `--all` compiles the tests once, 53 seconds of work or 3 on 20 cores. [loading.md](loading.md) has each part.

PHP#'s own `.phpt` runners stop reading the clock first, as [own-runners.md](own-runners.md) says.

### The five questions

1. **One Precedent?** Yes, Datadog's.
2. **The whole Module?** Yes, in place of .NET's for tests. The command's words stay Bun's.
3. **From first principles:** `The facts`.
4. **Does today's Architecture support it?** No. PHP's engine needs a process per thread, so this ships on the native build.
5. **One call for each action?** `sharp test` runs, and `sharp trace` reads.

[decision.md](decision.md) becomes a Decision of PHP#.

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
+- A PHP# developer can see where each test spent its time, at each service, query and request. (not built)
+- A PHP# developer can see which tests a branch makes slower than the default branch, and the call that did it. (not built)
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
+ - How tests are recorded, skipped and compared: Datadog Test Optimization, where a test is a trace and each call in it a span.
+   - Deviation: the record is a file on the developer's computer <- an agent reads it at once.
+   - Deviation: a slowdown is one more call, or more work <- Datadog reads a clock, so it waits for 100 runs.
+   - Deviation: a test reaches definitions, not files <- fewer tests run.
+   - Deviation: it runs the tests itself, all in one process <- Datadog has no runner.
```

### API

```diff
  - The commands `sharp --help` lists.
+   - sharp trace [<test>] [--json]
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

`sharp test` keeps its options.

### Depends on

`sharp/runtime` is added.

## sharp-runtime, `sharp/runtime`

### Capabilities

```diff
  - None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.
```

### Precedent

None changes. The recorder's steps are the spans of `sharp/mago`'s Precedent.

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
+ - The recorder: a step starts or ends, and a task waits or goes on. Only the loader of tests calls it.
+ - The statics of the running test.
```

### Depends on

None changes.

## Related work

Decisions: [decision.md](decision.md) is added.

Designs:

- `php-leaves-the-compiler/design.md` ships first. Its one kind of build stays.
- `a-save-reads-what-the-edit-reaches/design.md` gives the check's 0.14 seconds.
- `a-test-counts-processor-seconds/design.md` ships first too, on today's engine, and owns the limit for projects.
- `own-tests-in-php-sharp/design.md` moves PHP#'s own tests here.

Other projects: none.

## Overlaps

None.

## Verification

- `sharp/mago/tests/sharp_command.rs`: the project of `## UX` prints those lines. A second checkout runs no test, and still prints `slower`, also while a third runs other code of the same tests.
- A branch whose starting code nobody ran prints the same `slower`.
- The app's classes in a test are byte for byte those `sharp build` links.
- An app with C packages runs its tests in memory.
- A week of 500 edits a day leaves under 60 MB.

## Done when

- One edit of a class and its test in a project of 10,001 works under 0.3 seconds in all, on the generated project and on a web app with a database.
- `sharp test --all` works under 2 seconds in all for the 10,001, and takes under 4 on 20 cores after a new `sharp`.
- `sharp trace` names the 41 queries of `OrdersTests.lists`.
- `git grep tests.php` finds nothing, and what `own-runners.md` asks for holds.

## Revisions

1. The first.
2. Datadog is the Precedent, in Go's place.
3. Tests run the code the app ships, and PHP#'s own runners stop reading the clock first.
4. Test files compile nearly three times faster, and the first run has a limit.
