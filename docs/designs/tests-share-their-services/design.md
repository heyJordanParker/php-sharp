# All tests of a project share the services they run on

## Request

None of the language owner's. A web app of ours asked on 12-26: its 142 test files each bind the same ten services, and "How does a project say it once for all its tests?"

## Related requests

- **12-23:** "Stop the build, and name the line to write", on a test that reaches a real effect it doesn't bind.
- "make the CORRECT way the ONLY way".

## Problem

That app has 142 test files. A test that reaches a real effect has to bind it since 0.24.219, so none of the 142 compiles until each binds the app's database, its clock and eight more. A builder writes those ten lines 142 times now, and the app can commit no PHP# until then. The next service means 142 edits.

### Cause

1. Each test file repeats the same bindings.
2. A module that binds them once is refused: "holds no test, so its test module would never run".

**Root cause:** PHP# ties a test's services to one file. Dagger, which its modules copy, also has bindings for all tests, and PHP# took only the ones of a single test.
**Also causes:** nothing else found.
**Proof:** `analyze_bindings` in `sharp/mago/crates/analyzer/src/statement/module.rs`, and the 142 files.
**Decided by:** the PHP# orchestrator.

## Why

A new service in the app is one edit in its tests.

## Goal

"make the CORRECT way the ONLY way"

## Current state

Each test file writes `module : App { … }` with every service its tests need.

## Solution

`tests/Module.sharp` holds the services that all tests in its folder run on. A test file's own module comes before it.

## Ways

| What has to be true | A: a module file in `tests/` | B: a base class for tests | C: `sharp.toml` lists them |
| --- | --- | --- | --- |
| Ten services stand once | yes | no, a class can't bind | yes |
| A test file can still bind one itself | yes | no | yes |
| The build still names a real effect nobody bound | yes | yes | yes |
| One way to bind, as in the app | yes | no | no |

- **B:** a class takes services in its constructor, and only a module says which ones those are.
- **C:** a binding is code, such as `new FakeClock(instant)`, and `sharp.toml` holds none.

## User's perspective

- **They can** bind a service once for every test, or for one folder of tests.
- **They no longer** repeat it in each file.
- **Stays:** a test file's own module, and every test that has one.
- **They give up** nothing.

## UX

```sharp title="tests/Module.sharp"
namespace Tests;

module : App
{
    scoped Database(Environment environment) = new SystemPostgresDatabase(environment.require("DATABASE_URL"));
    singleton Clock = new FakeClock(Instant.parse("2026-01-01T00:00:00Z"));
}
```

A test file needs no module then. One that wants another clock binds that alone, and keeps the shared database:

```sharp title="tests/Shop/SaleTests.sharp"
module : App { singleton Clock = new FakeClock(Instant.parse("2026-07-01T00:00:00Z")); }
```

The error for a real effect that nobody bound names both places:

```text
error[real-effect-in-test]: this test reaches SystemPostgresDatabase, and no test module binds it
   = Help: Bind it in this file, or in tests/Module.sharp for every test.
```

Nobody asked for these lines, so they go to the language owner.

UX.md: "Run the tests" takes the help line.

## Architecture

```diff
  the services of one test, the nearest first
    the module in its own file
+   tests/Shop/Module.sharp     every test in tests/Shop
+   tests/Module.sharp          every test
    the app's modules, and the standard library's
```

- **Which tests it serves:** those in its folder and below. The nearest binding of a service wins, as it does in `app/`.
- **It overrides the app,** so it names the app's namespace in its header, as each test module does.
- **An edit of it** runs the tests it serves again.
- **What is refused:** one with no test in its folder or below, with today's error. Outside the test folders, a `Module.sharp` with a header stays an error.

The five questions:

1. Yes, Dagger's Hilt: `@TestInstallIn` gives a binding to all tests, and a test's own `@BindValue` comes before it. The deviation is the folder, because PHP#'s modules go by folder.
2. Yes. Dependency injection still copies .NET's lifetimes and Dagger's check at compile time.
3. A test needs to know which services it runs on. That fact stands at the widest place it holds for.
4. Yes. The compiler already reads a test's module before the app's, and reads a list of them now.
5. Yes: one module, as everywhere.

No decision is added. The spec's "A test module is declared in the test file that uses it" gains the shared one.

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
+- A PHP# developer can say once which services all tests of a folder run on. (not built)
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
  - Dependency injection: .NET's. `singleton`, `scoped` and `transient` services, given through constructors.
+   - Services for all tests: Dagger's Hilt, `@TestInstallIn`.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

None changes.

## Related work

Decisions: none.
Designs: [tests on the real thing](../tests-on-the-real-thing/design.md) made each test name the real effects it reaches. This gives it one place to do so.
Other projects: the web app deletes its 142 copies.

## Overlaps

None.

## Verification

- Two test files and `tests/Module.sharp` with a real SQLite database: `sharp test` passes, and both read it.
- One of the two binds a clock itself: its tests get that clock, and the shared database.
- `tests/Shop/Module.sharp` binds another clock: the tests below it get that one, and the others don't.
- A changed `tests/Module.sharp` runs both files again, and a changed `tests/Shop/Module.sharp` only its own.
- Without the shared binding, the build is refused with the help above, and following it passes.
- `sharp test --native` gives the same.

## Done when

- `sharp test` passes on a project with two test files and one shared set of services.
- The web app's tests pass with its ten bindings in one file.

## Revisions

1. The first.
