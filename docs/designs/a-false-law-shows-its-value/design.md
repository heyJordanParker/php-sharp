# A false law shows the smallest value that breaks it

## Request

The language owner, 12-24, on the Proposal of this change:

> Build it.

It said that `sharp build` prints the value that breaks a false law, that it tries the numbers and texts of the code first, then letters of other languages, then random values, and that a save with a false law takes up to 0.05 s longer.

## Related requests

- **12-24:** "Organize those in their proper SEPARATE threads." This design holds only the false law.
- **12-24**, on tests over values: "just make sure it's fast, of course".
- **12-23:** "THE GOAL IS RAW FUCKING SPEED". A save where every law is proven does no work for this.

## Problem

An agent writes a law that is false. The build refuses it and says that it "may be true: write a proof body that shows it". The agent goes on to prove something false.

A fee is never above 700, says the law, and the code returns 701 for each amount above 700. The build tries 0, 1 and -1, and 701 isn't among them. For a text it says less. "Capitals keep a title's length" is false for "ß", which becomes "SS", and the build tries nothing at all.

### Cause

The search runs inside Lean, on the Lean translation of the law. It has five values written by hand, 0, 1, -1, "" and "a". Where the law reaches a function that Lean only knows by name, such as `uppercase`, no search runs, because Lean has no code to run.

With it taken away: not run yet. The first task of `## Plan` runs both laws through the interpreter, and stops the work if either value isn't found.
With it back: 0.24.170 prints "no small value breaks it, so it may be true" for the fee, and only the open claim for the title.

## Why

An agent that reads the breaking value fixes the law or the code at once.

## Goal

"Take the best from tear".

## Current state

A law that five values don't break "may be true". A law about a text function says nothing about its values.

## Solution

The compiler runs the law's own code on many values, with the interpreter that runs PHP code made while an app runs. The values come from the same `values` that tests with a parameter use. The search in Lean goes.

## User's perspective

- **They can** see the value that makes a law false.
- **They no longer** try to prove a law that a value breaks.
- **Stays:** a law is still proven or refused. No law passes because of this.
- **They give up** nothing.

## UX

1. An agent writes `law feeIsSmall(int cents) => Fees.fee(cents) <= 700;` and builds:

```diff title="sharp build"
  error[law-unproven]: law feeIsSmall is not proven
-   = no small value breaks it, so it may be true: write a proof body that shows it
+   = fails for: cents = 701
```

2. It writes `law shoutKeepsLength(string title)`:

```diff title="sharp build"
  error[law-unproven]: law shoutKeepsLength is not proven
-   = still to show: Titles.shout(title).length() == title.length()
+   = fails for: title = "ß"
```

He approved both on 12-24. UX.md: none, because its section "Build a project" names no single error.

## Architecture

```diff
  sharp build
    Lean proves each law
-     an open law: Lean compiles «$breaking» and runs it on five values
+     an open law, in the compiler itself:
+       its claim and `when`, lowered to the compiler's middle form
+       the interpreter runs them on `values`, at most 100,
+         within one count of steps for the whole save
+       a value that breaks it is made smaller, and printed
```

- **The interpreter is the one that runs `eval`,** and it calls the same runtime functions as a finished program. So `uppercase` answers as it does in the app.
- **A law's code has no effect,** which the build already demands, so running it in the compiler touches nothing.
- **A claim computes with exact integers,** and the code it calls throws where it overflows. A value whose run throws breaks no law, as today.
- **Values of a `machine`** that break one of its case's own rules are left out, as today.
- **Deleted:** `translate/search.rs`, `Sharp.Law` in `Law.lean`, and the runner's search. The search for the moves that break a machine's rule stays in Lean, because the proof uses it.
- **All open laws of a save share one count of steps,** which the interpreter counts, and which takes at most 0.05 s. A step is a call or one turn of a loop. One value gets a hundredth of the count, and a run that passes it is dropped and proves nothing. So a law about a method that loops as often as its number says is tried on small numbers, and the largest one ends early. This holds for a true law without a proof too.
- **The count is a number of steps and no time,** so a law gives the same answer on every machine. `benchmark/speed.php` sets it on the test host.
- **Time today.** A save with a false law takes 0.41 to 0.45 s, and one with a true law 0.38 to 0.42 s. Compiling and running the search in Lean goes away.

The five questions:

1. One Precedent: Dafny, which prints a counterexample for a failed proof. Where the value comes from follows Hypothesis, as tests with a parameter do.
2. The Module's Precedent holds.
3. The facts are the law and the code it names. The value is worked out and stored nowhere.
4. Not today: the search stood in Lean because no other part could run PHP# code inside the compiler. The interpreter can, so the search moves there.
5. Yes: `sharp build`.

Decisions: none.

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
+- A PHP# developer can see the smallest value tried that breaks a law. (not built)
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
 - A PHP# developer can draw a machine's graph.
 - A PHP# developer can check the effects a project declares against what its tests ran.
 - A PHP# developer can inspect the configured extensions.
 - A PHP# developer can list the files sharp processes.
 - A PHP# developer can get shell completions.
```

### Precedent

Unchanged: "Laws: Dafny. The verifier runs inside the compiler on every build."

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
```

```diff title="docs/spec.md, section 28"
+**A law the build can't prove is tried on 100 values,** and the smallest one that breaks it stands under the error, as `fails for: cents = 701`. When none does, the error says how many were tried, and the law still needs a proof.
```

### Depends on

- What it uses today, and `sharp-runtime`, for the interpreter and `values`.

## Related work

Decisions:

- `057-laws-and-lean-files.md`: what a law is, and why a value that passes proves nothing.

Designs:

- `a-test-runs-on-many-values/design.md`: it writes `values`, which this uses. It is built first.
- `php-leaves-the-compiler/design.md`: the interpreter and the middle form.

## Overlaps

- A law and a test with a parameter try the same values. `sharp-runtime` owns them.

## Plan

1. Run both laws above through the interpreter, before anything else is written.
2. The compiler runs an open law on `values` and prints what breaks it.
3. The search in Lean goes.

It starts once `a-test-runs-on-many-values` is built.

## Verification

- The two laws under `## UX` print those values.
- Every law of the spec that shows `fails for:` today still shows a value.
- A true law without a proof shows no value.

## Done when

- `sharp build` prints `fails for: cents = 701` and `fails for: title = "ß"`.
- `benchmark/speed.php` holds one limit for three saves, at most 0.05 s more than a save where every law is proven: the false law above, `law totalIsNotNegative(int days) when days >= 0 => Fees.total(days) >= 0` on a method that loops `days` times, and 100 laws without a proof at once.
- A save where every law is proven takes the same time as before.

## Revisions

- 2: one count of steps for all open laws of a save.
- 1: the first.
