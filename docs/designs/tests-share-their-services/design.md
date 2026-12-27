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

- The Cause goes back to the design of 11-19, and Ways compares the fix with a design from scratch.

> Also we use SYSTEM precedent. Make sure you're not half assing this.
>
> And make sure everything tracks from first prinicples.

- One Precedent for all of effects, in place of Koka for one rule. Architecture starts from the facts.

## Related requests

- **11-19:** "then it's fine, approved", on effects as abstract classes with a real class and a fake. That stays, and gains the third kind of class.
- **12-23:** "Stop the build, and name the line to write", on a test that reaches a real effect it doesn't name. That stays: each test file names each real thing it reaches.
- "make the CORRECT way the ONLY way". The word `effect` on a class is right in one case only, and the build refuses it in every other.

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

**Root cause:** the design of 11-19 sorts every class behind an effect into real or fake, by a word its author writes.
**Also causes:** the word is never checked. It stands on `SilentResponse`, which does nothing, and it can be missing on a class that writes the disk through an `[Import]` method, because the build forgets that method's `uses`.
**Proof:** the runs of 0.24.227 in [ways.md](ways.md). With the word taken off an empty class, the same test builds. With it taken off a class that calls another effect, the build refuses the class.
**Decided by:** the PHP# orchestrator.

## Why

Each line of a test module then says one true thing: this test touches that real thing.

## Goal

"make the CORRECT way the ONLY way"

## Current state

An effect is what a method does beyond computing its result, such as a file, the clock or a payment. PHP# turns each one into an object: `Cache` says what a cache can do, `RedisCache` does it, and `FakeCache` stands in for it in a test. The app's module picks the real one. A test's module picks a fake, or names the real one to run on it, so no test charges a card by accident.

## Solution

A class behind an effect is one of three kinds:

- **Real:** its own code reaches the outside. It says `effect class`, and a test names it.
- **Built on other effects:** it reaches the outside only through what it is given. It is a plain class, and a test names what it is built on.
- **Fake:** it reaches nothing. It is a plain class too.

The build works out which one a class is, and refuses a word that doesn't fit. `RedisConnection` becomes an effect, because it is what reaches the server. An `[Import]` method has the effects its `uses` states, as the spec says.

## Ways

[ways.md](ways.md) compares four, and answers the five questions. A design from scratch comes out as this one, plus a ban on calling a PHP package from a plain class, which would take away what the app of this Problem does for every row it stores. So the design of 11-19 stands, and one rule of it changes.

## User's perspective

- **They can** write a class that builds on other effects without a word for it.
- **They no longer** bind such a class in a test. The web app's ten lines become seven: `SilentResponse` goes, and the three Redis classes become one line for the connection.
- **Stays:** every fake, and the error for a real effect that a test doesn't name.
- **They change** `new RedisConnection(url)` to `new SystemRedisConnection(url)`, `SystemLocks` to `DatabaseLocks`, and take the word `effect` off each class the build names. A method that calls an `[Import]` method with a `uses` now states that effect, as it does for every other call.

## UX

The developer builds the app, and the word is wrong on one class:

```text
error[invalid-effect]: `SilentResponse` reaches nothing outside the program, so it is no effect class.
   = Help: Remove `effect`: `public class SilentResponse : HttpResponseFeature`.
```

A test that reaches the cache and names nothing is refused. The help offers the fake of what the test's code asked for, and then the real thing:

```text
error[real-effect-in-test]: `CheckoutTests.pays` reaches the real `SystemRedisConnection`, through `RedisCache`.
   = Help: Bind `FakeCache` in the test module, or `SystemRedisConnection` to test against the real one.
```

So the test names three things less, and the one real thing that had no line:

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

A class that calls PHP itself and lacks the word is refused too, with the line to write. [rules.md](rules.md) shows it.

The three texts are new, of the kind he asked for: "name the line to write". UX.md: none.

## Architecture

From nothing, four facts:

1. A program reaches the outside only where its code calls out of PHP#.
2. A test has to say which of those calls may happen, so the build has to know each one a test reaches.
3. A test can swap an object and nothing else, so each real thing is an object with a fake.
4. A class that is given such objects reaches the outside through them alone. It adds nothing a test could name.

The design of 11-19 has the first three. The fourth is what it missed.

```diff
  a class that extends an `effect abstract` class
-   with `effect`: may do anything, and a test has to bind it
+   with `effect`: calls plain PHP that has an effect, itself. A test has to bind it
-   without `effect`: a fake, which may have no other effect
+   without `effect`: calls no such PHP. It may call the effects it is given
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
+ - Effects: Effect, the TypeScript library. An `effect abstract class` is its service. A class behind it is its layer, and what the class takes is what the layer needs. A test on `RedisCache` with a fake `RedisConnection` is its `layerWithoutDependencies` with a test layer.
+   - Deviation: `effect class` marks a layer that itself reaches the outside <- the build can then refuse a test that reaches something real by accident. Effect can't tell a real layer from a fake one.
+   - Deviation: a test starts from the app's module, and names only what is real <- in Effect each test provides every layer by hand.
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

Entity Framework Core 10, and for `Cache` ASP.NET Core's `HybridCache`.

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
+ public effect class SystemRedisConnection : RedisConnection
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
Other projects: the web app takes the word off its two wrong classes, renames its Redis connection, and takes four lines out of each test file for one it adds.

## Overlaps

- A page that calls a PHP library itself still reaches a real database unnamed. No word on a class changes that, so it has a design of its own.

## Verification

`sharp test` runs each case in [verification.md](verification.md), and `sharp build` of the library passes, so the word is right on each of its classes.

## Done when

- `sharp test` refuses the word on an empty class, and the same test passes once the word is gone.
- A test over the three Redis classes builds with one line, for the connection.
- The web app's test files build with seven lines where they have ten.

## Revisions

6. The Cause goes back to the design of 11-19, which knew two kinds of class where there are three. The Precedent is Effect for the whole system, in place of Koka for one rule.
5. An `[Import]` method's `uses` counts, and `SystemLocks` becomes `DatabaseLocks`.
4. The build checks the word. The shared test module goes, because it hid a real service from the file that reaches it.

1 to 3: a test module that many files share.
