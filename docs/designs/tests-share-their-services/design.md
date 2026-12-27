# A test names only what is real

## Request

A web app asked on 12-26: its 142 test files each bind the same ten services, and "How does a project say it once for all its tests?" The language owner, 12-27, on revision 5:

> I need to see before & after and clearly understand this
>
> what is this, WHY does it exist, what problem does it solve

- Current state says what an effect is for, and UX shows one test before and after.

> what did we miss in the original design, is that still reasonable in hindsight, do we redesign it from scratch, or do we fix it
>
> is this a patch kind of thing or rewrite kind of thing?
>
> I need proper root cause analysis done & a FAR FAR more sensible proposal. This lacks a ton of context.

- The Cause goes back to the design of 11-19. The Solution is the design from scratch, and it says which part of 11-19 it keeps.

> Also we use SYSTEM precedent. Make sure you're not half assing this.
>
> And make sure everything tracks from first prinicples.

- .NET's dependency injection, which PHP#'s container already copies.

## Related requests

- **12-26:** "why are we typing stuff taht can easily be taken from the code". The word on a class behind an effect goes.
- **12-23:** "Stop the build, and name the line to write", on a test that reaches a real effect it doesn't name. That stays: each test file names each real thing it reaches.
- **11-19:** "then it's fine, approved", on effects as abstract classes, with a real class and a fake. The word on the real class goes, so this ruling changes.

## Problem

A developer tests a page of that app. The build stops until the test module binds ten services. Four of the ten reach nothing outside the program by themselves:

- `SilentResponse` has an empty method.
- `RedisCache`, `RedisLocks` and `RedisRateLimits` only send commands through the `RedisConnection` they are given.

So the developer writes four lines, in each of 142 files, that say nothing about what the test really touches. The Redis server, which is real, has no line at all.

### Cause

1. A test has to bind `RedisCache`, though what it reaches is the Redis server.
2. The build asks for each class that says `effect class`, and takes the word as proof that the class is real.
3. `RedisCache` has to say it. Without the word, the build refuses a class that extends an effect and calls another one.
4. The design of 11-19 knew two kinds of class behind an effect: a real one, with the word, and a fake, without it, which may reach nothing. A class built on another effect is neither. Nobody asked where it belongs, because the library had none yet.

**Root cause:** the design of 11-19 has a class's author write down whether the class is real, when its code already says so.
**Also causes:** the written word can be wrong. It stands on `SilentResponse`, which does nothing, and it can be missing on a class that writes the disk through an `[Import]` method, because the build forgets that method's `uses`.
**Proof:** the runs of 0.24.227 in [ways.md](ways.md). With the word taken off an empty class, the same test builds. With it taken off a class that calls another effect, the build refuses the class.
**Decided by:** the PHP# orchestrator.

## Why

Each line of a test module then says one true thing: this test touches that real thing.

## Goal

"make the CORRECT way the ONLY way". Nobody writes a wrong word where there is none.

## Current state

An effect is what a method does beyond computing its result, such as a file, the clock or a payment. PHP# turns each one into an object: `Cache` says what a cache can do, `RedisCache` does it, and `FakeCache` stands in for it in a test. The app's module picks the real one. A test's module picks a fake, or names the real one to run on it, so no test charges a card by accident.

## Solution

A class behind an effect is real when its own code calls out of PHP#. The build reads that from the code, and nobody writes it. `effect` stays on the abstract class alone. That class has no code to read, so the word is its promise to every caller: what is behind it may reach the outside.

- `SystemClock` calls PHP for the time, so it is real, and a test names it.
- `RedisCache` only calls the connection it is given. A test names the connection.
- `SilentResponse` and `FakeCache` call nothing. A test names neither.

`RedisConnection` becomes an effect, because it is what reaches the server. An `[Import]` method has the effects its `uses` states, as the spec says.

## Ways

[ways.md](ways.md) compares five, and answers the five questions. Two agents came to the chosen one alone. It keeps the abstract class, the module that picks the real one, and the fakes of 11-19. How the build knows what is real is new.

## User's perspective

- **They can** write any class behind an effect as a plain class.
- **They no longer** bind a class that reaches nothing by itself. The web app's ten lines become seven: `SilentResponse` goes, and the three Redis classes become one line for the connection.
- **Stays:** every fake, the module that picks the real one, and the error for a real thing that a test doesn't name.
- **They change** `effect class` to `class`, which `sharp build --fix` writes, `new RedisConnection(url)` to `new SystemRedisConnection(url)`, and `SystemLocks` to `DatabaseLocks`. A method that calls an `[Import]` method with a `uses` now states that effect, as it does for every other call.

## UX

A test that reaches the cache and names nothing is refused. The help offers the fake of what the test's code asked for, and then the real thing:

```text
error[real-effect-in-test]: `CheckoutTests.pays` reaches the real `SystemRedisConnection`, through `RedisCache`.
   = Help: Bind `FakeCache` in the test module, or `SystemRedisConnection` to test against the real one.
```

So the test becomes shorter:

```diff title="tests/CheckoutTests.sharp"
  module : App.Shop
  {
-     singleton Cache = RedisCache;
-     singleton Locks = RedisLocks;   <- and RateLimits
-     singleton HttpResponseFeature = SilentResponse;
+     singleton RedisConnection(Environment environment) =
+         new SystemRedisConnection(environment.require("REDIS_URL"));
  }
```

The old word is a compile error with a fix:

```text
error[invalid-effect]: `SystemClock` is not abstract, so it can't be an effect.
   = Help: Write `public class SystemClock : Clock`.
```

Both texts name the line to write, as he asked on 12-23. UX.md: none.

## Architecture

From nothing, four facts:

1. A program reaches the outside only where its code calls out of PHP#.
2. A test has to say which of those calls may happen, so the build has to know each one a test reaches.
3. A test can swap an object and nothing else, so each real thing is an object with a fake.
4. A class that is given such objects reaches the outside through them alone. It adds nothing a test could name.

The design of 11-19 has the first three. The fourth is what it missed.

```diff
  effect abstract class Clock      may reach the outside, whatever is behind it
- effect class SystemClock         real, because the word says so
+ class SystemClock                real, because its code calls PHP
- effect class RedisCache          real too, and it isn't
+ class RedisCache                 ordinary code, and its connection is real
  class FakeClock                  calls nothing
```

[rules.md](rules.md) says what counts as reaching the outside, and where the check runs.

## sharp, `sharp/mago`

### Capabilities

No line changes:

```text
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
- - Dependency injection: .NET's. `singleton`, `scoped` and `transient` services, given through constructors.
+ - Services and their tests: .NET's dependency injection, whole. `singleton`, `scoped` and `transient` services, given through constructors. A class behind an abstract one is an ordinary class. A test starts from the app's own services and replaces the ones it wants, as `WebApplicationFactory` and `ConfigureTestServices` do.
+   - Deviation: `effect` on an abstract class <- the build tells pure code from code that reaches the outside, and proves laws over pure code. .NET tells nobody.
+   - Deviation: a test replaces only what is behind an effect, as today <- it runs the app's own code, and no copy of it.
+   - Deviation: a test that reaches the outside through a service it doesn't name is a compile error <- no test charges a card by accident. .NET runs it.
- - A test on the real thing: Blood's `blood test`. The test module names the real effect, since only a module creates one, and the test runs among the others.
```

### API

- The commands `sharp --help` lists.
- sharp.toml, the project's settings.
- .sharp/, the compiled project the runtime reads.

None changes.

### Depends on

None changes.

## Sharp.Data, `sharp/composer/library/Sharp/Data`

### Capabilities

No line changes:

```text
- A PHP# developer can store an app's objects in a database.
- A PHP# developer can find stored objects by a condition the build checks.
- A PHP# developer can load an object's related objects with it.
- A PHP# developer can read a list one page at a time.
- A PHP# developer can change several things together or not at all.
- A PHP# developer can run SQL of their own.
- A PHP# developer can change a database's tables with migrations.
- A PHP# developer can keep a value in a cache that several servers share.
- A PHP# developer can let one process at a time do a job.
- A PHP# developer can wait for a notification from PostgreSQL.
- A PHP# developer can let an app's user pick the columns a list searches and sorts by.
- A PHP# developer can find objects by their related objects.
- A PHP# developer can change or delete every row that meets a condition.
- A PHP# developer can add rows, and change the ones that are there, in one statement.
- A PHP# developer can put a condition on every read of a class.
- A PHP# developer can store a list or an object inside a row.
- A PHP# developer can store which case an object is in, with that case's own values.
- A PHP# developer can store several classes in one table, and read each row as its own class.
- A PHP# developer can store a value type in one column.
- A PHP# developer can run a rule on every save, and refuse the save.
- A PHP# developer can check the final state of a transaction, and refuse the commit.
- A PHP# developer can start a checked query from SQL of their own.
- A PHP# developer can see what a save changes.
```

### Precedent

None changes.

### API

These change:

```diff
- public class RedisConnection
-     RedisConnection(string url, Duration syncTimeout, Duration connectTimeout)
-     Any? command(List<string> command)
-     List<Any?> transaction(List<List<string>> commands)
+ public effect abstract class RedisConnection
+     Any? command(List<string> command)
+     List<Any?> transaction(List<List<string>> commands)
+ public class SystemRedisConnection : RedisConnection
+     SystemRedisConnection(string url, Duration syncTimeout, Duration connectTimeout)
- public effect class RedisCache : Cache
+ public class RedisCache : Cache
- public effect class RedisLocks : Locks
+ public class RedisLocks : Locks
- public effect class SystemLocks : Locks
+ public class DatabaseLocks : Locks
```

### Depends on

None changes.

## Related work

Decisions: none.
Designs: [tests on the real thing](../tests-on-the-real-thing/design.md) made each test file name the real effects it reaches. It still does, with fewer false ones.
Other projects: the web app takes the word off its classes, renames its Redis connection, and takes four lines out of each test file for one it adds.

## Overlaps

- A page that calls a PHP library itself still reaches a real database unnamed. That has a design of its own.

## Verification

`sharp test` runs each case in [verification.md](verification.md).

## Done when

- A test that reaches an empty class behind an effect builds with no line for it.
- A test that reaches a class whose code writes the disk is refused until it names that class.
- A test over the three Redis classes builds with one line, for the connection.
- The web app's test files build with seven lines where they have ten.
- `sharp build` and `sharp test` take no more processor time than on the release before, and a running app does nothing new.

## Revisions

8 and 9. The Precedent is .NET's dependency injection, for the app and its tests.
7. The word goes from every class that isn't abstract.
4 to 6. The build checks the word.

1 to 3: a test module that many files share.
