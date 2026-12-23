# sharp test runs only the tests an edit can reach

The thread is #th_sr6upt2nwgmx.

## Problem

An agent that builds a PHP# project runs its tests after every edit. `sharp test` then runs all of them, although one edit reaches a few. The only way to run fewer is `--filter`, which the agent aims by hand and can aim wrong. 10,001 small tests take 0.42 to 0.51 s after a build of 0.09 to 0.15 s, and a project's real tests are slower than those. How often a project runs its tests is unknown.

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

One deviation: a Bazel developer lists each test's inputs in a BUILD file. PHP# reads them from the code, since the compiler already knows what each method calls.

### API changes

```diff
  sharp test
+ sharp test --all        runs every test
  sharp test --filter     runs only the tests whose name matches
  sharp test --no-run     compiles and runs none
```

`--filter` picks tests by name, and the ones an edit can't reach are still skipped among them. `--all --filter` runs each match.

### Depends on

unchanged.

## Overlaps

- **#th_ztsvou7rhswz, tests on a real database or server.** That design decides what a real test is and lets it build. This one owns when a test runs, and runs each test with a real effect every time.
- **#th_jad4aa3hwmbq, the speed of 10,000 tests.** It makes a test that runs cheaper. This one runs fewer.
- **#th_qxth7y5icvig, PHP#'s CI.** Its rule stands: no test of PHP# is skipped there.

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
4. **Does today's Architecture support that?** Yes. The compiler holds a hash of each method, property and class, the references between them, and the effects of each body. `Reach` already walks those references for laws.
5. **One call per action?** Yes: `sharp test`, and `--all` for everything.

### What a test's hash covers

A `[Test]` method's hash covers:

- **Each declaration it can reach**, by the definition hash the compiler keeps. The walk starts at the test method, its class's constructor and its test module. It follows signature and body references, and skips attributes. Moving a method within its file changes no hash.
- **Each override.** A call through an interface or an open class reaches every implementation, as the effects solve already follows them. So a test on a fake `Mailer` also runs again when the real one is edited. That runs a few tests too many, and never one too few.
- **Every module of the project**, for a test whose class takes services, since a module picks what the test gets.
- **sharp's version, sharp.toml and sharp.lock.** A change to one of them runs every test.

A lambda needs no rule of its own. The code that made it is reached, and its body is part of that code.

### When the compiler can't tell

- **A test that reaches a real effect always runs.** Its result depends on more than code. An `extern` line that states an effect counts, and so does a read of a file.
- **A test that reads the project as a whole runs after any edit.** It does so when it raises an event, whose listeners can be anywhere, or reads a class picked at run time through `type`. Plain PHP in the project itself, which the compiler doesn't follow, counts as one too.

Both rules fail safe: when in doubt, the test runs.

### The run

1. The build runs as today.
2. sharp works out each test's hash from the analysis the build just made, and picks the tests whose stored hash differs or is missing.
3. When none is left, no engine process starts. Otherwise `tests.php` gets the picked tests, in place of a filter alone.
4. A test that passed stores its hash and its number of cases, which the skipped count needs. A test that failed, or whose process ended, stores nothing. A method with several cases passes when all of them do.

The store is one file under `.sharp/`, written as the compiler writes its others: under a temporary name, then renamed. Deleting `.sharp/` runs every test. A fresh checkout, as in CI, has no `.sharp/`, so it runs every test. PHP#'s own CI also passes `--all`.

### Cost

The wait is `sharp test` after an edit, 0.42 to 0.51 s on 10,001 tests in 1,000 files. An edit that reaches 10 of them has to end in less than 0.3 s, with the time spent choosing in it. A run of all tests may take no longer than today.

## Verification

Each is a test in `sharp/mago/tests`, on a project it writes. The first is the core of the system:

1. Two methods of one class, each with its own test: an edit to one method runs one test and skips one.
2. An edit to each of these runs the test that depends on it: a method three calls away, a base class, an implementation behind an interface, a constant, an enum case, a module binding, a listener, a view, the test's own body, sharp.toml, and a plain PHP class.
3. A failed test runs again with no edit, and is skipped after it passed.
4. A test that reaches an `extern` with an effect runs on each of three runs.

**A skipped test that would have failed is a defect, so the builder looks for one.** On a generated project with 1,000 classes, make 200 random edits, one at a time. After each, compare `sharp test` with `sharp test --all`: every test that `--all` fails must be one `sharp test` ran.

## Done when

1. After an edit to one method, `sharp test` runs the tests that reach it, and prints how many it skipped.
2. `sharp test --all` runs every test.
3. An edit to a test, a module or sharp.toml runs each test it can change.
4. The 200 random edits find no skipped test that would have failed.
5. On 10,001 tests, the median of 5 runs after an edit that reaches 10 is less than 0.3 s, and `--all` is no slower than the release before.

## Revisions

1. First version.
