# A build of a large project with nothing changed ends in under two seconds

## Request

None of the language owner's for this fault. A web app of ours reported on 12-26 that its unchanged build takes 46 s on 8 cores.

## Related requests

- **12-12**, on a check of every file after each save: "yes, this shoudl be incremental. if it's not it's abug."
- **11-25**, on answers kept between builds: "I WANT RAW SPEED". The walk gets faster here, and nothing new is kept.

## Problem

A web app of 2,638 PHP# files runs `sharp test --no-run` twice with no edit between. Each run takes 46 s and 370 s of processor time. Its checker starts two such builds each time it starts, and each save runs the same step.

### Cause

1. The app's debug log says the analysis of 4,616 files was restored, and scan, populate and analysis took under 0.1 s together. The step `report` took 39 to 62 s.
2. `report` walks what each test can reach, in `walk_tests`. On generated projects its time grows with the square of the classes a test reaches.

```text
classes reached by each of 40 tests   500      1,000    2,000
processor time of the whole run       0.41 s   1.8 s    7.6 s
```

**Root cause:** the walk looks up inheritance by comparing pairs of classes. Each new call is compared with every class created so far, and each new class with every call, though the codebase already holds each class's ancestors and descendants. `tests-an-edit-reaches` measured the walk only on tests that reach few classes, so nobody saw it.
**Also causes:** nothing else found, on the Board or in the designs.
**Proof:** 80 tests in a project of 1,000 classes. When each test reaches all of them, `report` takes 3.80 s. When each reaches one, it takes 0.06 s. The web app's own log names the same step, but not the function inside it, so the app runs the fix before this is done.
**Decided by:** the PHP# orchestrator.

## Why

An agent on a large project gets the errors of its edit in the time the check itself needs.

## Goal

"it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something"

## Current state

The developer waits for the walk on every build and every save, longer with each class and each test they add.

## Solution

Before the walks, each declaration gets a number. A walk then marks what it reached with one bit each, and asks the codebase which classes descend from a class.

## Ways

| What has to be true | A: ask the codebase's inheritance | B: keep each test's walk between builds | C: A, on numbered declarations |
| --- | --- | --- | --- |
| The web app's unchanged build is under 2 s | no, a third of 370 s is left | yes | yes, by the model |
| A first build is fast too | no | no, it walks them all | yes |
| An edit to a class most tests reach is fast | no | no, it walks most of them | yes |
| Nothing new is kept between builds | yes | no | yes |

A model of the walk in Rust ran all but B on one made graph, three times, on one core. All reached the same declarations:

```text
one test that reaches       1,000 classes   2,000 classes   4,000 classes
today                       11.7 ms         37.7 ms         126 ms
A                           5.7 ms          12.1 ms         27.6 ms
C                           0.47 ms         0.93 ms         1.94 ms
```

What A leaves is the hashing of a pair of names for every reference it follows. C takes that away too.

## User's perspective

- **They can** build and save without waiting for the tests they did not run.
- **Stays:** every test picked, every test skipped, and every `real-effect-in-test` error with its text.
- **They give up** nothing.

## UX

`sharp test --no-run` prints what it prints today, and ends sooner. UX.md: none.

## Architecture

```diff
  walk_tests, for each test
-   a new call: compares every class created so far with the called class
+   a new call: takes the created ones among the called class's descendants
-   a new class: compares every class called so far with the new class
+   a new class: takes the calls recorded on each of its ancestors
-   a new class: reads the listeners of the whole project
+   a new class: takes the listeners of its own and its ancestors' names, from one table made once for all tests
-   what it reached: sets of pairs of names, sorted for the test's hash
+   what it reached: one bit for each declaration, already in the order of their names
```

- **The fault:** the walk owns a second way to answer "is this class one of those", beside the codebase's own.
- **The numbers:** the graph gives them once for each build, in the order of the names. Its references hold numbers, so no walk looks up a name. They are never written to disk.
- **The boundary:** the codebase owns inheritance, and the walk owns what one test can reach.
- **The smaller side is walked:** a called class such as an interface of the whole project can have more descendants than the test created, or fewer.
- **The container's part** follows the same rule: what one class takes from its services is worked out once for the tests that share those services.

The five questions:

1. Yes, rapid type analysis, as Bacon and Sweeney describe it: calls and created classes meet through the class hierarchy.
2. Yes. Which tests run again still copies Bazel.
3. Two facts, who inherits from whom and who references whom. The codebase and the analysis hold them, and the walk works out the rest.
4. Yes. `all_class_like_descendants` and the parents of each class are there already.
5. Yes. `walk_tests` stays the one call.

No decision is added.

## sharp, `sharp/mago`

### Capabilities

None added, changed or removed. This one gets faster: "A PHP# developer can run the tests an edit can reach, and see how many it skipped."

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

Unchanged: Bazel's `bazel test`, with each test's inputs read by rapid type analysis.

### API

None changed. `sharp test`, `sharp build` and `sharp check` keep their options and output.

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

Unchanged.

## Related work

Decisions: none.
Designs: [tests-an-edit-reaches](../tests-an-edit-reaches/design.md) owns the walk and its rules, which all stay. [a-save-reads-what-the-edit-reaches](../a-save-reads-what-the-edit-reaches/design.md) makes the rest of a save fast.
Other projects: none.

## Overlaps

Who descends from whom: the codebase and the walk both answer it today. The codebase owns it now.

## Verification

1. On the generated projects of 500, 1,000 and 2,000 classes with 40 tests, the instructions of `report` grow with the classes, not with their square.
2. For every test of PHP#'s own suite, of the frozen project and of a generated one with interfaces, open classes, listeners, traits and container services, the declarations it reaches and its refusals are the same before and after.

## Done when

1. `sharp test --no-run` with nothing changed, on the 2,000 classes and 40 tests, takes under 0.5 s of processor time. On 0.24.223 it takes 7.6 s.
2. The web app runs its two commands on the build of the land run, and each ends in under 2 s. On 0.24.223 they take 46 s.
3. Check 2 finds no difference.

## Revisions

2. Numbers the declarations. A model showed that the first version, which is way A here, leaves a third of the time.
1. First version.
