# A developer can have a rule tested after every short run of calls

## Request

The language owner, 12-24:

> I want an initial assessment & a proposal for how we can take the safety & correctness ideas from here & apply it inside php# natively

This design takes tear's main idea, a test that drives an app through many runs of calls.

> Organize those in their proper SEPARATE threads.

The four other ideas have a thread each. This design holds only this one.

> And make sure the research was sufficient & deep enough. (& that we're not just loooking for easy wins)

This one can reach 10 of the 15 call-order bugs under Problem, and a model of one of them was found. The four other ideas reach none.

## Related requests

- The language owner, 12-24, on a law that also runs as a test: "This leaks test logic into production". So these calls and rules stand in `tests/`, as a test on many values does.
- The language owner, 12-24: "there's ONE correct way to do shit & agents don't have to use nuance to pick." `## Overlaps` gives each kind of mistake its one place.
- The language owner, 12-24, on tests over values: "just make sure it's fast, of course".
- The language owner, 11-11: "The precedent is OTHER LANGUAGES." The Precedent below is a library, since no language has this. It is named as one.

## Problem

A developer tests each feature alone, and users run them after each other. A shop refunds an order, then cancels it, and has a lamp too many.

Of the 461 fixes one web app made in 60 days, 15 were a call that broke on what an earlier call left behind. I read the text of each fix:

- 10 need only calls, and none needs more than five. A swipe is captured, tagged and captured again, and then it can't be tagged by hand. A cut that is stored, corrected and opened again has lost lines.
- 5 need new code between two calls, such as a stored result that an older version of the app made. No run of calls inside one test reaches those, and this design doesn't claim them.

The build, the laws and three tests of the lamp shop all pass on 0.24.170. No law can hold the rule, because it reads a database.

## Why

An agent writes a rule once, and each later method that breaks it fails a test nobody had to think of.

## Goal

"Take the best from tear".

## Current state

A developer writes a loop of random calls by hand. The one I wrote for the lamp shop takes 35 lines, and it printed a failure of six calls where three are enough.

## Solution

A test class says how the app starts, which calls a user can make, and what must stay true. `sharp test` makes every run of those calls, the shortest first, and checks the rule after each call.

The first failure is a shortest one, because shorter runs came first. So nothing is random, no seed is printed, and no search has to shorten it.

## User's perspective

They write the calls and the rule, and never an order of calls. `[Test]` stays as it is. They give up nothing.

## UX

```csharp title="tests/Shop/LampsRules.sharp"
public class LampsRules
{
    public LampsRules(private Lamps lamps) {}

    [Initialize] public async void open() => await this.lamps.open(3);

    [Step] public async void buy(int id) when 1 <= id && id <= 3 { await this.lamps.buy(id); }
```

```csharp title="the same class, below a [Step] for cancel and one for refund"
    [Invariant] public async void everyLampIsSoldOrInStock()
    {
        Expect.that(await this.lamps.left() + await this.lamps.sold() == 3);
    }
}
```

```text title="sharp test"
everyLampIsSoldOrInStock failed after:
  buy(1)
  refund(1)
  cancel(1)
```

```text title="sharp test, when the rule holds"
LampsRules passed: every run of up to 3 calls, 819 runs.
```

A step can use what an earlier step returned. When `buy` returns an `Order`, a step that takes an `Order` runs with each order the run has so far:

```csharp title="a step that takes an earlier result"
    [Step] public async Order buy(int id) when 1 <= id && id <= 3 => await this.lamps.buy(id);

    [Step] public async void cancel(Order order) => await this.lamps.cancel(order.id);
```

New UX, which the language owner has not seen: the three attributes and these two outputs.

```diff title="sharp/mago/UX.md, a new section"
+ ## Test a rule after every short run of calls
+ Sees: `sharp test` prints the class, how many calls its longest full set of runs has, and how many runs it made. A run that breaks a rule prints the rule and each call on its own line, and exits 1.
+ Goes to: the code of the last call.
```

## Architecture

```diff title="sharp test"
  the compiler
    finds each [Test]
+   finds each class with a [Step], and refuses a parameter with no end
  the test runner
    runs a [Test] once, on new services
+   makes the runs of a [Step] class, the shortest first
+     1. new services, then [Initialize]
+     2. each call, then every [Invariant]
```

- **The values of a step** come from its parameters: both of a `bool`, each case of an enum with no data, each number between the two ends its `when` states, and each result an earlier step of the run returned with that type. Any other parameter is the compile error `step-has-no-end`, which names `when`. It refuses only new code.
- **`when` on a step** is read before the call. A run whose next call doesn't meet it isn't made, so runs that can't happen cost nothing.
- **The limit is 2,000 runs a class.** I wrote the old re-tag code of that web app as a model with its five calls: capture, finish, tag, discard and tag again. The 168th run found the bug, with five calls. Every run of up to six calls is 1,715 runs. So 2,000 reaches the longest of the 10 bugs with one call to spare.
- **More calls make shorter runs.** A class with 15 calls reaches only two or three of them after each other. So a class holds the calls of one rule and no others, and its output says how far it got.

The five questions:
1. One Precedent, Hypothesis, with the deviations below.
2. The sharp Module's Precedents stand, and one line is added.
3. The facts are the start, the calls, their values and the rule. The runs are worked out from them.
4. The runner makes new services for each test today, so a run is one more use of that.
5. One action, `sharp test`, with no flag.

**Speed.** A test with new services and a SQLite database of its own takes 0.16 ms for each start on 0.24.170, measured over 1,000 starts under a load of 40. So 2,000 starts take about 0.35 s, and `## Done when` limits the whole class. A class whose code did not change is skipped, as each test is.

Decision, new: **A test makes every short run, and no random ones.** Hypothesis and tear pick runs at random and then shorten what fails. PHP# makes them all, the shortest first, so two machines give the same answer and the first failure is a shortest one. A bug that needs more calls than the limit reaches stays unseen, and the output says how far it got.

## sharp, `sharp/mago`

### Capabilities

```diff title="sharp/mago/Capabilities.md"
  # Capabilities

  ## Projects and packages
  - A developer can install PHP# with one command.
  - A PHP# developer can create a web project in the one shape: app/, tests/ and sharp.toml.
  - A PHP# developer can create a console project in the one shape: app/, tests/ and sharp.toml.
  - A PHP# developer can set a project's name, version, namespace and excluded paths in sharp.toml.
  - A PHP# developer can set the web server in sharp.toml.
  - A PHP# developer can set the extension hosts in sharp.toml.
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
  - A PHP# developer can write checks of their own, which run in every build.
  - A PHP# developer can name any class, method, property or enum case of the app in a check, and a rename that forgets the check stops the build.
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
  - A PHP# developer can test an app against a real database or server.
  - A PHP# developer can be sure a test reaches nothing real that its test module doesn't bind.
  - A PHP# developer can run a list's map or filter on every core.
  - A PHP# developer can run a task from sharp.toml, after the tasks it depends on.
  - A PHP# developer can give a task arguments, with defaults and a list of allowed values.
  - A PHP# developer can set a task's folder and its environment variables.
  - A PHP# developer can run any installed package's program in a task, test-only packages included.
  - A PHP# developer can skip a task when nothing it reads or writes changed.
  - A PHP# developer can list the project's tasks with their descriptions.
  - A PHP# developer can have a test of two calls at once run in every order the calls can take. (not built)
  - A PHP# developer can make an outside service fail in a test. (not built)
  - A PHP# developer can have a test with a parameter run on many values that meet its `when` condition, and see the smallest value that fails. (not built)
+ - A PHP# developer can have a rule tested after every short run of calls.

  ## Data
  - A PHP# developer can add an empty migration.
  - A PHP# developer can apply a project's pending migrations.
  - A PHP# developer can print a key for the key ring SHARP_KEYS.

  ## Inspect
  - A PHP# developer can see a file's syntax tree.
  - A developer can write a highlighter from what each word of a file is.
  - A PHP# developer can see a file's outline.
  - A PHP# developer can draw a machine's graph.
  - A PHP# developer can check the effects a project declares against what its tests ran.
  - A PHP# developer can inspect the configured extensions.
  - A PHP# developer can list the files sharp processes.
  - A PHP# developer can get shell completions.
```

### Precedent

Hypothesis's stateful tests, whole: `@initialize`, `@rule`, `@precondition` as `when`, `@invariant`, and bundles, which hand a step's result to a later one. Three deviations. `@rule` is `[Step]`, since a rule reads as the thing that must hold. A bundle is the result's own type, since PHP# has types where Python names each bundle. The runs are all short ones, as the Decision says.

### API

```diff title="Module.md, Public API"
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

The engine, the standard library, Composer and Lean, as today.

## The standard library, `sharp/composer/library`

### Capabilities

none

### Precedent

As above.

### API

```diff title="Sharp.Testing, attributes"
  [Test]
+ [Initialize]
+ [Step]
+ [Invariant]
```

### Depends on

Unchanged.

## Related work

Decisions:

- `108-a-tried-rule-is-a-test.md`: a rule that is tried stands in `tests/`.

Designs:

- `a-test-runs-on-many-values/design.md`: one call on many values. This is many calls on few values.
- `tests-an-edit-reaches/design.md`: which tests an edit runs.

## Overlaps

Each mistake has one place, by what the rule is about:

- **One value, and what it may do next:** a `machine`, and the build proves it. An order that is refunded can't be cancelled, when its state is that value.
- **Several rows or tables after several calls:** a class with a `[Step]`. The number of lamps is a count over orders and stock, so no one value holds it and no `machine` can.
- **One call on any value:** a law when the build can prove it, else a test with a parameter.
- **Two calls at the same moment:** the test of two calls at once. Here one call ends before the next one starts.

## Plan

1. The attributes, `step-has-no-end`, and the runs, with results handed on.
2. The two outputs. All of it ships in one release.

It starts when `sharp test` runs in the native build.

## Verification

- The lamp shop fails with `buy(1)`, `refund(1)`, `cancel(1)`, and passes once `close` changes only a paid order.
- The old re-tag code, written as a step class in PHP#, fails after five calls, and passes with its fix.

## Done when

- `sharp test` in the lamp shop prints the first failure above and exits 1, and exits 0 on the fixed shop.
- `benchmark/speed.php` has a class with 2,000 runs on a SQLite database, at most 0.5 s, and its other lines do not rise.

## Revisions

- 3: two sentences made exact.
- 2: no stops, results handed on, a limit taken from real bugs, and one place for each mistake.
- 1: the first.
