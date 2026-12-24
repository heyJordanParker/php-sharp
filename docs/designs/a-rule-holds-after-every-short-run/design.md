# A developer can have a rule tested after every short run of calls

## Request

The language owner, 12-24:

> I want an initial assessment & a proposal for how we can take the safety & correctness ideas from here & apply it inside php# natively

This design takes tear's main idea, a test that drives an app through many runs of calls, and tear's `env.restart`, which stops a host.

> Organize those in their proper SEPARATE threads.

The four other ideas have a thread each. This design holds only this one.

> And make sure the research was sufficient & deep enough. (& that we're not just loooking for easy wins)

The four other ideas would have found none of the 17 constructor bugs under Problem.

## Related requests

- The language owner, 11-11: "The precedent is OTHER LANGUAGES." The Precedent below is a library, since no language has this. It is named as one.
- The language owner, 12-23: "THE GOAL IS RAW FUCKING SPEED". An app without a step pays nothing, and one class has a fixed limit of runs.

## Problem

A developer tests each feature alone, and users run them after each other. A shop refunds an order, then cancels it, and has a lamp too many.

Of the 461 fixes constructor made in 60 days, read by title, and 54 of them by text, 15 were a call that broke on what an earlier call left behind. Two were an app that stopped halfway: a page stayed at "Capturing" for good, and another was never tagged.

The build, the laws and three tests of the lamp shop all pass on 0.24.170. No law can hold the rule, because it reads a database. A developer can't write the stop by hand either: a test may not create a database that fails, since only a module creates an effect.

## Why

An agent writes a rule once, and each later method that breaks it fails a test nobody had to think of.

## Goal

"Take the best from tear".

## Current state

A developer writes a loop of random calls by hand. The one I wrote for the lamp shop takes 35 lines, and it printed a failure of six calls where three are enough.

## Solution

A test class says how the app starts, which calls a user can make, and what must stay true. `sharp test` makes every run of those calls, the shortest first, and checks the rule after each call. It also stops the app at each `await` of a run's last call, starts it again, and checks the rule.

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

```text title="sharp test, on a buy with two writes and no transaction"
everyLampIsSoldOrInStock failed after:
  buy(1), stopped at its await on app/Shop/Lamps.sharp:27
```

```text title="sharp test, when the rule holds"
LampsRules passed: every run of up to 3 calls, 1,000 runs.
```

New UX, which the language owner has not seen: the three attributes and these three outputs.

```diff title="sharp/mago/UX.md, a new section"
+ ## Test a rule after every short run of calls
+ Sees: `sharp test` prints the class, how many calls its longest full set of runs has, and how many runs it made. A run that breaks a rule prints the rule, each call on its own line, and the `await` the app stopped at, and exits 1.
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
+     3. the last call again, stopped at each of its awaits,
+        new services over what the test module binds, then every [Invariant]
```

- **The values of a step** come from its parameters: both of a `bool`, each case of an enum with no data, and each number between the two ends its `when` states. Any other parameter is the compile error `step-has-no-end`, which names `when`. It refuses only new code.
- **The limit** is 1,000 runs a class, stops included. A run counts once it starts from new services.
- **A stop** drops the call's chain with no `finally` of the app, as a killed process does. An open transaction rolls back, as a closed connection's does. What the test module binds stays, such as its database and files. Every other service is made again.
- **A stop breaks only a rule the developer wrote,** so a second mail after a restart fails nothing unless a rule forbids it.

The five questions:
1. One Precedent, Hypothesis, with the deviations below.
2. The sharp Module's Precedents stand, and one line is added.
3. The facts are the start, the calls, their values and the rule. The runs are worked out from them.
4. The runner makes new services for each test today, so a run is one more use of that.
5. One action, `sharp test`, with no flag.

**Speed.** On the lamp shop with 9 possible calls, all 819 runs of up to three took 0.39 s, and all 7,380 of up to four took 6.2 s. Those runs emptied one database instead of making new services, so the build measures that part. A class with 1,000 runs takes at most 1 s on the test host, or it does not ship. A class whose code did not change is skipped, as each test is.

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
+ - A PHP# developer can have a rule tested after every short run of calls.
+ - A PHP# developer can have a rule tested after the app stops halfway through a call.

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

Hypothesis's stateful tests, whole: `@initialize`, `@rule`, `@precondition` as `when`, `@invariant`. Three deviations: `@rule` is `[Step]`, since a rule reads as the thing that must hold. The runs are all short ones, as the Decision says. A step can stop halfway, which is tear's `env.restart`.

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

Decisions: none about tests.
Designs: none.

## Overlaps

- A `machine` says which step may follow which inside one value. This tests calls that share a database.
- A test of two calls at once runs their orders. This runs calls one after another.

## Plan

1. The attributes, `step-has-no-end`, and the runs.
2. The stops.
3. The three outputs. All of it ships in one release.

## Verification

- The lamp shop fails with `buy(1)`, `refund(1)`, `cancel(1)`, and passes once `close` changes only a paid order.
- `buy` with two writes fails at the stop between them, and passes inside `transaction`.
- constructor's old re-tag code, written as a step class, fails.

## Done when

- `sharp test` in the lamp shop prints the first failure above and exits 1, and exits 0 on the fixed shop.
- `sharp test` prints the stop for the two writes and exits 1.
- `benchmark/speed.php` has a class with 1,000 runs, at most 1 s, and its other lines do not rise.

## Revisions

- 1: the first.
