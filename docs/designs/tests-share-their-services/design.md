# A test names only what is real

## Request

None of the language owner's. A web app asked on 12-26: its 142 test files each bind the same ten services, and "How does a project say it once for all its tests?"

## Related requests

- **12-23:** "Stop the build, and name the line to write", on a test that reaches a real effect it doesn't name. That stays: each test file names each real thing it reaches.
- "make the CORRECT way the ONLY way". The word `effect` on a class is right in one case only, and the build refuses it in every other.

## Problem

A developer tests a page of that app. The build stops until the test module binds ten services. Four of the ten reach nothing outside the program by themselves:

- `SilentResponse` has an empty method.
- `RedisCache`, `RedisLocks` and `RedisRateLimits` only send commands through the `RedisConnection` they are given.

So the developer writes four lines, in each of 142 files, that say nothing about what the test really touches. The Redis server, which is real, has no line at all.

### Cause

1. A test has to bind `SilentResponse`, which does nothing.
2. The build asks for each class that says `effect class`, and never asks what the class does.
3. The word is wrong on these four, and no check says so. For the three Redis classes a developer has no choice: without the word, the build refuses a class that extends an effect and calls another effect.
4. `RedisConnection` opens the socket and is a plain class, so the word stands on the classes around it.

**Root cause:** `effect class` was made to mean "implements an effect", when a test needs it to mean "reaches the outside".
**Also causes:** nothing else found. The build also forgets the `uses` of an `[Import]` method, so a class that writes the disk through one looks as if it did nothing.
**Proof:** three runs of 0.24.227, in [ways.md](ways.md).
**Decided by:** the PHP# orchestrator.

## Why

Each line of a test module then says one true thing: this test touches that real thing.

## Goal

"make the CORRECT way the ONLY way"

## Current state

A class that extends an effect needs the word as soon as it calls anything, and a test has to bind each class that has it.

## Solution

`effect class` means that the class itself reaches the outside. The build refuses the word on a class that doesn't, and no longer asks for it on a class that only uses effects it is given. `RedisConnection` becomes an effect, because it is what reaches the server. An `[Import]` method has the effects its `uses` states, as the spec says.

## Ways

| What has to be true | The build checks the word | The word goes, and the build works out what is real | A shared test module binds the ten |
| --- | --- | --- | --- |
| "name the line to write": each file names each real thing it reaches | yes | yes | no |
| What is not real needs no line | yes | yes | no |
| "the ONLY way": a wrong declaration is a compile error | yes | no, nothing is declared | no |
| A test can put a fake in the place of whatever is real | yes | no | yes |

The runs and the reason of each no stand in [ways.md](ways.md).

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

The app binds the connection once, and the cache takes it:

```sharp title="app/Module.sharp"
singleton RedisConnection(Environment environment) =
    new SystemRedisConnection(environment.require("REDIS_URL"));
singleton Cache = RedisCache;
```

A test that reaches the cache and names nothing is refused. The help offers the fake of what the test's code asked for, and then the real thing:

```text
error[real-effect-in-test]: `CheckoutTests.pays` reaches the real `SystemRedisConnection`, through `RedisCache`.
   = Help: Bind `FakeCache` in the test module, or `SystemRedisConnection` to test against the real one.
```

A class that calls PHP itself and lacks the word is refused. This store writes the disk through an `[Import]` method, and today it builds:

```sharp title="app/Shop/DiskStore.sharp"
public class DiskStore : Store
{
    [Import("file_put_contents")]
    private static int write(string path, string text) uses Files;

    public override void keep(string text) => DiskStore.write("orders.txt", text);
}
```

```text
error[incompatible-effects]: `DiskStore.keep` calls `DiskStore.write`, which has the effect `Files`.
   = Help: It reaches the outside itself, so declare it `public effect class DiskStore`.
```

With the word it builds, and a test that reaches it has to name it.

The three texts are new. The language owner asked for the kind, "name the line to write", and not for these words.

UX.md: none.

## Architecture

```diff
  a class that extends an `effect abstract` class
-   with `effect`: may do anything, and a test has to bind it
+   with `effect`: calls plain PHP that has an effect, itself. A test has to bind it
-   without `effect`: a fake, which may have no other effect
+   without `effect`: calls no such PHP. It may call the effects it is given
```

- **"Itself"** covers the class's own methods, those it inherits, static methods, and each object that is no effect, such as the `DriverConnection` a database creates. It ends at a call on an effect object, because that object answers for its own calls.
- **PHP that has an effect** is a call whose declaration states one. That is an `extern` line with anything but `uses none`, or an `[Import]` method with a `uses`. `uses any` counts. `emit` doesn't, because `Events` is no effect class.
- **An `[Import]` method's `uses` reaches its callers,** as an `extern` line's does.
- **Each `System` class of the library is an effect class, and each class around an effect is named for what it uses:** `RedisCache`, `RedisLocks`, `RedisRateLimits`, and `DatabaseLocks`, which keeps its locks in the app's `Database`.
- **The check runs where the class is compiled.** The library's classes are checked when PHP# is built, so a project trusts their word and reads none of their code.
- **It refuses nothing in `tests/` and `Sharp.Testing`,** where a fake may write a file of its own.
- **Code that holds a `Cache` still has the effect `Cache`,** whatever object is behind it.
- **A test that reaches `SystemRedisConnection` always runs,** as with any real effect.

The five questions:

1. Yes, Koka's effect handlers. A handler that only calls another effect is that effect's user. The one deviation, the word on the class, is there because a test module has to name a class.
2. Yes. Dependency injection stays .NET's, and a test on the real thing stays Blood's.
3. One fact: whether a class itself reaches the outside. Its code holds it, and the word shows it.
4. Yes. Each method's summary already holds its own effects apart from its calls.
5. Yes: one word, with one meaning.

Data, files and decisions: the library gains `SystemRedisConnection` and `Sharp.Testing` gains `FakeRedisConnection`. No decision is added. The spec's section on effects gets the two meanings above, its list of standard effects gains `RedisConnection`, and `SystemLocks` becomes `DatabaseLocks` in it.

## sharp, `sharp/mago`

### Capabilities

No line changes:

**Projects and packages**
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

**Build**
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

**Run and test**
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

**Data**
- A PHP# developer can add an empty migration.
- A PHP# developer can apply a project's pending migrations.
- A PHP# developer can print a key for the key ring SHARP_KEYS.

**Inspect**
- A PHP# developer can see a file's syntax tree.
- A developer can write a highlighter from what each word of a file is.
- A PHP# developer can see a file's outline.
- A PHP# developer can see what a declaration is, by its name, and every use of it.
- A PHP# developer can draw a machine's graph.
- A PHP# developer can check the effects a project declares against what its tests ran.
- A PHP# developer can inspect the configured extensions.
- A PHP# developer can list the files sharp processes.
- A PHP# developer can get shell completions.

### Precedent

```diff
+ - What makes a class an effect: Koka's handlers. The effects of an implementation are those its own code has. One deviation: the class says so with `effect`, and the build checks it.
```

### API

- The commands `sharp --help` lists.
- sharp.toml, the project's settings.
- .sharp/, the compiled project the runtime reads.

None changes. The language's rule for `effect class` changes as above.

### Depends on

None changes.

## Sharp.Data, `sharp/composer/library/Sharp/Data`

### Capabilities

No line changes:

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

### Precedent

Entity Framework Core 10, and for `Cache` ASP.NET Core's `HybridCache`. An effect and its `System` class is the shape every other standard effect has. `DatabaseLocks` takes its name from Laravel's `DatabaseLock`, whose table it already copies.

### API

Every other class of the folder keeps its calls. These change:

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

`DatabaseLocks` keeps every call of `SystemLocks`, `install(schema)` included. In `Sharp.Net`, `RedisRateLimits` loses the word too. In `Sharp.Testing`, `FakeRedisConnection(List<Any?> replies)` gives each command the next reply, and keeps it in `commands`.

### Depends on

None changes.

## Related work

Decisions: none.
Designs: [tests on the real thing](../tests-on-the-real-thing/design.md) made each test file name the real effects it reaches. It still does, with fewer false ones.
Other projects: the web app takes the word off its two wrong classes, renames its Redis connection, and takes four lines out of each test file for one it adds.

## Overlaps

- **PHP that a test's code calls with no effect object around it** stays open, such as a page that calls a database library itself. It is a second problem, with its own design: no word on a class changes it.

## Verification

`sharp test` runs each case in [verification.md](verification.md), and `sharp build` of the library passes, so the word is right on each of its classes.

## Done when

- `sharp test` refuses the word on an empty class, and the same test passes once the word is gone.
- A test over the three Redis classes builds with one line, for the connection.
- The web app's test files build with seven lines where they have ten.

## Revisions

5. An `[Import]` method's `uses` counts, and `SystemLocks` becomes `DatabaseLocks`.
4. The build checks what `effect class` says. The shared test module goes, because it hid a real service from the file that reaches it.
3. The header names the part of the app and the shared modules.
2. A test file names the shared module.
1. The first.
