# An agent sees which mistakes no law or test would notice

## Request

The language owner, 12-26:

> there are PRACTICAL THINGS the agent can do to validate tests. To delete the test or delete the code or logic. To break it on purpose. I don't know. Check.

- **"delete the code or logic", "break it on purpose":** mutation testing. Each break leaves one part of the code out, and the laws and tests run on what is left.
- **"delete the test":** a test that notices no break could be deleted, and nothing would be lost. The command names each such test and law among those the agent wrote or changed.

> This is part of the fucking language.

- One option of `sharp test`, with nothing to install and nothing to set.

> and also propose this to the php# agent (we can have separate threads for that) & then block this until it's done
> (this needs triage, shaping ,approval, etc)

- "this" is the output he was shown, `sharp test --break`. It stands under UX.

## Related requests

- "TESTS TAKE LESS THAN 2 F*CKING MINUTES. THE FULL F*CKING SUITES."
- "I want to time everything in processor seconds, not clock seconds."
- "test output that's too rich can fill up agent context windows (& agents run this, not people)"
- "I need a system precedent for everything."
- "I don't want php in our stack"
- "we want to use BUN as a precedent, not dotnet; the typescript ecosystem has done WAY more around this sort of stuff"

## Problem

An agent fixes a refund that paid back too much, and writes a law:

```csharp
public static int amount(int paid, int asked) => asked > paid ? paid : asked;
law neverMoreThanPaid(int paid, int asked) => Refund.amount(paid, asked) <= paid;
```

Somebody then changes the last `asked` to `paid`. A buyer who returns one of two lamps gets the money for both. The law still holds, and everything is green.

**How often:** seven files of this repository, broken by hand with a script, had 21 statements that could break with no law or test turning red.

### Cause

1. The agent believed the refund was covered, because everything was green.
2. Green says that the code meets the laws and tests there are. Nothing says what they leave open.

**Root cause:** `sharp test` answers one question, "does the code pass?". Nobody ever decided how an agent learns that a law or a test is missing.
**Also causes:** tests that catch nothing stay, because they are green too. The same command names them.
**Proof:** the break above, on 0.24.223: `neverMoreThanPaid` holds. With a second law, `when asked <= paid => Refund.amount(paid, asked) == asked`, the same break is refused.
**Decided by:** the PHP# orchestrator.

## Why

A bug the agent just fixed can't come back while everything is green, and a test that would never catch one doesn't stay.

## Goal

none

## Current state

The agent breaks the code by hand, runs `sharp test`, and puts the code back. Mostly it doesn't.

## Solution

`sharp test --break` breaks the code, one break at a time, and names two things: each changed statement that broke without any law or test turning red, and each changed law or test that no break turned red.

## Ways

| What he wants | This way | Google's | Rust's cargo-mutants |
| --- | --- | --- | --- |
| "delete the code or logic", "break it on purpose" | yes | yes | no |
| "delete the test" | yes | no | no |
| "part of the fucking language" | yes | yes | yes |
| suites under two minutes | yes | yes | yes |
| processor seconds | yes | yes | no |
| short output | yes | yes | yes |
| one modern system, copied whole | yes | no | yes |
| no PHP | yes | yes | yes |
| `sharp test` runs what an edit reaches | yes | yes | yes |

- **Google's** tool is closed, so nobody can copy it whole.
- **cargo-mutants**, run on the refund in Rust, never made the break from the Problem.

## User's perspective

- **They can** see each statement they changed that could be wrong unnoticed.
- **They can** see each law and test they wrote that notices nothing, also when they changed no other code.
- **They no longer** break code by hand.
- **Stays:** plain `sharp test`, `--all` and `--filter`, with their output and their time.
- **They give up** nothing.

## UX

The agent has fixed the refund and written its law. `sharp test` is green.

1. It runs the command:

```text
$ sharp test --break
1 break noticed
1 break nobody noticed
  app/Billing/Refund.sharp:5: `: asked` -> `: paid`
```

2. The last line tells it what to write: a law that says what a buyer gets who asks for less than was paid.
3. It runs the command again:

```text
$ sharp test --break
2 breaks noticed
```

He was shown this output and said to propose it. `>` to `>=` isn't printed, because it changes nothing here.

An agent then adds a law for code it didn't change, `law sameTwice(int paid, int asked) => Refund.amount(paid, asked) == Refund.amount(paid, asked)`:

```text
$ sharp test --break
1 law or test notices nothing
  app/Billing/Refund.sharp:7: `sameTwice` held under each of 3 breaks
```

It deletes the law, or writes what the code has to give.

- It exits 0, also with unnoticed breaks, as StrykerJS does. Some code can only be judged by its reader, so this is a report. A failed test exits 1, as today.

UX.md:

```diff
+ ## See what no law or test would notice
+ Sees: `sharp test --break` prints "2 breaks noticed", then "1 break nobody noticed" with the file, the line and the break, then "1 law or test notices nothing" with its line and its name, and exits 0. A failed test prints what `sharp test` prints, and exits 1.
+ Goes to: the shell.
```

## Architecture

```diff
  sharp test --break
    check, build and run the tests                <- as `sharp test`. Red stops here
+   git: the lines that differ from where the branch left origin's default branch
+   crates/analyzer: the breaks of each changed statement, and the type check of each
+   crates/sharp-laws: does the break change a result? which law no longer holds?
+   compile: each broken method once more in the same build, and a number that picks one
+   test_run.rs: the tests that reach it, the quickest first, until one fails
+   for each changed law or test: the breaks of the code it reaches, until one turns it red
```

- **A break is made in the checked source tree.** What compiles and runs it never knows, so it works the same once native code replaces PHP's engine.
- **A break is dropped** when the type checker refuses it, or when the solver proves that no value tells it apart. Rules about the whole program, such as `unused-method`, drop nothing.
- **Never broken:** a statement whose every effect is `Logger` or `Cache`. The effect says so, never the name of the class.

[breaks.md](breaks.md) holds every break, how they run, what is printed, and the trial.

It refuses an agent nothing.

The five questions:

1. Yes: StrykerJS, the TypeScript ecosystem's own tool. Bun has none, and `bun test --changed` gives the option its form.
2. Yes. The approved command line, as in Bun, keeps `sharp test`.
3. Git keeps the changed lines. The analyzer knows what reaches a method, and the solver whether two versions differ. Nothing new is stored.
4. Yes, once laws are proven by a solver.
5. Yes: `sharp test --break`.

Decisions: none.

## sharp, `sharp/mago`

### Capabilities

```diff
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
  - A PHP# developer can list a package for one platform alone.
  - A PHP# developer can choose the registries and their order, and pin a package to one of them.
  - A PHP# developer can limit the version of a package the project doesn't list.
  - A PHP# developer can force the version of a package, whatever another package asks for.
  - A PHP# developer can hold back new releases, allow prereleases, or test the oldest allowed versions.
  - A PHP# developer can trust that no version with a known vulnerability is picked, unless the project lists it.
  - A PHP# developer can restore the exact files sharp.lock pins, offline once they are cached.
  - A PHP# developer can remove and update a package.
  - A PHP# developer can list the packages, the outdated ones and the vulnerable ones.
  - A PHP# developer can see why a package is installed.
  - A PHP# developer can use a JavaScript or TypeScript package from npm in a page. (not built)
  - A PHP# developer can show a React, Svelte or Vue component from npm in a page. (not built)
  - A PHP# developer can show a component of their own React, Svelte or Vue folder in a page. (not built)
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
+ - A PHP# developer can see which mistakes in the lines they changed no law or test would notice.
+ - A PHP# developer can see which laws and tests they changed notice no mistake at all.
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
+ - Breaking code on purpose: StrykerJS. All breaks sit in one build, a number picks one, and only the tests that reach it run. A break the type checker refuses is dropped, and a test that notices none is named.
+   - Deviation: git picks the lines, where StrykerJS takes a range by hand <- an agent answers for its own change.
+   - Deviation: laws judge a break too, and a solver drops one that changes nothing <- Stryker leaves those to its reader.
+   - Deviation: no settings and no HTML report <- agents run it.
+   - Deviation: a break leaves something out, or moves an edge by one <- fewer breaks that find the same hole.
```

### API

```diff
  - The commands `sharp --help` lists.
+   - `sharp test --break` breaks the code, and names each changed statement no law or test noticed, and each changed law or test that noticed nothing.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

As today, and git, for the changed lines.

## Related work

Decisions: `docs/decisions/108-a-tried-rule-is-a-test.md` says what is a law and what is a test. Both notice a break.

Designs:

- `laws-are-proven-by-a-solver/design.md` has to ship first. It proves a law in about two thousandths of a processor second.
- `a-command-reads-as-in-bun/design.md` owns the command line. It is approved, and `sharp test` keeps its name there.
- `tests-an-edit-reaches/design.md` owns the walk from a test to the code it reaches.
- `a-test-counts-processor-seconds/design.md` owns how a test's time is counted and ended.

Other projects: the shared `/tdd` skill tells agents to run this command. The context engineer owns it.

## Overlaps

none

## Verification

- The analyzer's tests hold each break of `breaks.md`, one that the type checker refuses, and one that is proven to change nothing.
- `sharp/language-tests` runs the refund: the output above, before and after the second law.
- A change of only log and cache lines prints `No line to break.`, through `Logger`, a project's own metrics class, and a package's cache.
- A law and a test that notice nothing are named, in a change that holds nothing else.

## Done when

On the `sharp` that CI built, on the Mac test host:

1. On the refund, the command names the break from `asked` to `paid`, and no other.
2. On the seven files of the trial, it names the 21 statements, and spends at most 10 processor seconds on all breaks together. By hand it took 299.
3. On the refund with `sameTwice` added and no other change, it names `sameTwice`. On the seven files, with only their 14 laws changed, it names none.
4. `sharp test` without the option takes no more processor time than on the release before.

## Revisions

- 1: the first.
- 2: a changed law or test has to notice a break too, the Precedent is StrykerJS, and an effect says what is a log or a cache.
