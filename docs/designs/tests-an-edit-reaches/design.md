# sharp test runs only the tests an edit can reach

The thread is #th_sr6upt2nwgmx.

## Problem

An agent that builds a PHP# project runs its tests after every edit. `sharp test` then runs all of them, although one edit reaches a few. The only way to run fewer is `--filter`, which the agent aims by hand and can aim wrong.

**Who has it today.** Few tests run through `sharp test` now. Of our own projects, one web app has 20, and the largest one runs its 1,800 tests with Pest, which this doesn't change. PHP#'s own tests become the first large suite, once #th_rri3sryoj3dz moves them to PHP#. So this pays off with that thread, and with each new app, whose tests are PHP# from its first day.

10,001 tests of plain code take 0.42 to 0.51 s after a build of 0.09 to 0.15 s. A test that starts an app or reads a database takes longer than one of those, and it is what an agent waits for.

Source, the language owner on 12-23: "Tests your change can not reach are skipped. After an edit, sharp test runs only the tests that reach it, and says how many it skipped. sharp test --all runs everything. PHP#'s own CI keeps running every test. It copies Bazel." and "Yes, we want that. High priority too, it will help our testing."

## sharp

### Capabilities

```diff
  ## Run and test
- - A PHP# developer can run a project's tests.
+ - A PHP# developer can run the tests an edit can reach, and see how many it skipped.
+ - A PHP# developer can run all of a project's tests.
```

Every other line is unchanged.

### Precedent

```diff
+ - Which tests run again: Bazel's `bazel test`. A test whose inputs are the ones it last passed with is not run. A failed test, and one with an external dependency, always runs.
```

One deviation: a Bazel developer lists each test's inputs in a BUILD file. PHP# reads them from the code. It follows calls by rapid type analysis, the published algorithm Go's own tools use: a call through an interface reaches only the classes that reached code creates.

### API changes

```diff
  sharp test
+ sharp test --all        runs every test
  sharp test --filter     runs each test whose name matches
  sharp test --no-run     compiles and runs none
```

`--filter` runs each match, as it does today, since a developer who names a test wants it run.

### Depends on

unchanged.

## Overlaps

- **#th_ztsvou7rhswz, tests on a real database or server.** Both designs need what a test can reach, so one walk answers both. This design owns the walk and when a test runs. That one owns which effects a test may reach.
- **#th_jad4aa3hwmbq, the speed of 10,000 tests.** It makes a test that runs cheaper. This one runs fewer.
- **#th_qxth7y5icvig, PHP#'s CI.** Its rule stands: no test of PHP# is skipped there.
- **A project's own picker of tests,** as one of our projects has for Pest, stays. It picks tests `sharp test` doesn't run.

## UX changes

```diff
  ## Run the tests
- Sees: `sharp test` prints the build's INFO lines and "Test run with 1 test passed after 0.041 seconds.", and exits 0. A failed test prints its file, line and both values, and exits 1.
+ Sees: `sharp test` prints the build's INFO lines and "Test run with 3 tests passed after 0.041 seconds. Skipped 9,998 tests this edit can't reach.", and exits 0. When the edit reaches none it prints "No test to run. Skipped 10,001 tests this edit can't reach.", and exits 0. A failed test prints its file, line and both values, exits 1, and runs again on the next `sharp test`.
  Goes to: the shell.
+
+ ## Run every test
+ Sees: `sharp test --all` prints "Test run with 10,001 tests passed after 0.482 seconds.", and exits 0.
+ Goes to: the shell.
```

A run that skips nothing prints today's line. The first run in a folder skips nothing.

## Architecture

1. **One Precedent?** Yes, Bazel. The one deviation is where the inputs come from.
2. **Does each Precedent still hold?** Yes. The command keeps the .NET CLI's form, and salsa's rule, work each answer out once per change, now covers a test's result.
3. **From first principles:** a test's result can change only when something it runs changes. So one fact is stored for each test: the hash of everything it could run when it last passed. Whether it runs is worked out from that and today's code.
4. **Does today's Architecture support that?** Yes. The compiler holds a hash of each method, property and class, the references between them, each event's listeners, and each service's binding.
5. **One call per action?** Yes: `sharp test`, and `--all` for everything.

### What a test can reach

The walk starts at the test method and its class's constructor. It grows until nothing new is found:

- **A call** reaches the method. Through an interface or an open class, it reaches that method in each class the walk has seen created, and in no other.
- **A service** the container builds reaches the binding a test of that file gets: its test module's, or else the base module's. The class it builds counts as created.
- **`TestServer<Web>`** reaches `Web`'s constructor and `main`, with the services `Web` takes. The routes `main` maps are references in its body, so their handlers are reached too.
- **`emit`** reaches every listener of that event, and the services each listener's class takes.
- **An object made from data,** by `Json`, `DbContext`, a route or the `parse` of a `[Tag]` family, counts as created for the type the call names and for every case or variant that type can hold.
- **A lambda** is part of the body that made it.

So a test that hands a `FakeConsole` to `Commands` never reaches `SystemConsole`, because nothing it runs creates one.

The standard library calls the engine through 11 `extern` lines that say `uses any`. It ships with the compiler, so the compiler lists what each does:

- `runFront` and `emit` run the PHP# code named above.
- `callEndpoint`, `drive` and `invoke` run a function the walk already reached.
- `fill`, `read`, `write`, `attributes` and `newInstance` only touch objects.
- `suspend` and the analyzer's `ask` reach the outside, so they are real effects.

An `extern` line of a project that says `uses any` always counts as a real effect.

### What the hash covers

- The definition hash of each declaration the walk reaches, and which listeners and bindings it found. Moving a method within its file changes none.
- the build id of sharp and of the engine it runs, sharp.toml, sharp.lock and composer.lock. A change to one of them runs every test, so an updated package runs every test.
- **Plain PHP in the project, or in a package linked to a folder.** The compiler doesn't follow it, so a test that calls any covers all of those files.
- **A type named in the code is no special case.** `typeof(TRoute)` in a page names its class where the page is written, so the walk follows it as any reference. Only a class value the code can't name, such as one read from a list of the project's classes, covers every file.

### When a test always runs

A test that reaches a real effect always runs, because its result depends on more than code. #th_ztsvou7rhswz defines a real effect by the binding the test gets.

### The run

1. The build runs as today.
2. sharp works out each test's hash, and picks the tests whose stored hash differs or is missing.
3. When none is left, no engine process starts. Otherwise `tests.php` gets the picked tests.
4. A test that passed stores its hash and its number of cases, which the skipped count needs. A test that failed, or whose process ended, stores nothing. A method with several cases passes when all of them do.

The store is one file under `.sharp/`, written under a temporary name, then renamed. A fresh checkout, as in CI, has no `.sharp/`, so it runs every test. PHP#'s own CI also passes `--all`.

### Cost

The wait is `sharp test` after an edit, 0.42 to 0.51 s on 10,001 tests in 1,000 files. An edit that reaches 10 of them has to end in less than 0.3 s, with the time spent choosing in it. A run of all tests may take no longer than today.

## Verification

Each is a test in `sharp/mago/tests`, on a project it writes. The first two are the core:

1. Two methods of one class, each with its own test: an edit to one method runs one test and skips one.
2. **An app tested as apps are.** A web project has three pages, a test of each through `TestServer`, a test of an event, and a console command tested on `FakeConsole`. An edit to a class only the event's listener uses runs one test and skips four. An edit to one page's handler runs the three `TestServer` tests and skips two, because all three start the same `Web`.
3. An edit to each of these runs the test that depends on it: a method three calls away, a base class, an implementation the test module binds, a constant, an enum case, a module binding, a new listener, a view, the test's own body, sharp.toml, composer.lock, and a plain PHP class.
4. A failed test runs again with no edit, and is skipped after it passed.

**A skipped test that would have failed is a defect, so the builder looks for one.** On a generated project with 1,000 classes, whose tests use all of the above, objects made from data included, make 200 random edits, one at a time. Every test that `sharp test --all` then fails must be one `sharp test` ran.

## Done when

1. After an edit to one method, `sharp test` runs the tests that reach it, and prints how many it skipped.
2. `sharp test --all` runs every test.
3. The web project of check 2 skips what check 2 says.
4. The 200 random edits find no skipped test that would have failed.
5. On 10,001 tests, the median of 5 runs after an edit that reaches 10 is less than 0.3 s, and `--all` is no slower than the release before.

## Revisions

1. First version.
2. A call reaches only classes the test's code creates, and the walk goes through `TestServer` and events, so tests of an app are skipped too. composer.lock and linked packages are covered. `--filter` runs each match, as today. It says who has the Problem.
3. Objects made from data count as created, and a type named in the code is followed as any reference.
4. The key holds the build id of sharp and of its engine, not the version, so a new build of the compiler runs every test.
