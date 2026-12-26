# A command that needs no options takes none

## Request

12-25, on "Our library's design: `jobs:work` has an empty options struct, only because `Commands.add` demands one":

> why the F*CK are we allowing such shitty f*cking designs

- **"allowing":** nothing in PHP# refuses the empty struct, because `Commands.add` can't be written without it. This design removes what forces it, in the language, and not only this one struct.

> propose those 3 in separate threads. they sound like coping for SHIT architecture

- This is one of the three. The empty struct is the coping. The architecture under it is how a call takes a function.

## Related requests

- **12-25:** "make the CORRECT way the ONLY way". One `add` stays, for both kinds of command.
- **11-19:** "we don't want implicit stuff". A type that decides what a call does or gives is still written.

## Problem

An agent adds `cache:clear` to an app. Its method takes nothing, and `sharp build` refuses it with two errors. So the agent writes a file with an empty struct, names it, and adds a parameter the method never reads. PHP#'s own `Jobs.work` does the same, and each app that runs jobs passes it `new WorkOptions()`.

### Cause

1. `Commands.add` takes a handler with one parameter, `TOptions`, so a method with none is refused.
2. A PHP# class has one method per name, so `add` can't have a second form for it, as C# would. A union of the two functions is how PHP# says "either".
3. PHP# refuses that union, and then has no type for `TOptions`, which no argument gives.

**Root cause:** `docs/spec.md` section 11 needs a type for every type parameter of a call, and a method has no way to say that one of its arguments makes the type unnecessary.
**Also causes:** the struct `HomeRoute` in every project of `sharp new web`, whose own design waits for the new handlers.
**Proof:** on 0.24.194, `add("clear", "Clears it.", this.clear)` gives "takes 1 parameter, and `this.clear` takes 0" and "Nothing fixes the type argument `TOptions`". The refused union is a bug with a task of its own.
**Decided by:** the language owner, who rules on PHP#'s types.

## Why

An agent's first guess compiles, and every file in the app holds something.

## Goal

none

## Current state

A command with no options needs a struct with an empty constructor, and a parameter for it.

## Solution

`Commands.add` takes a method with one options struct, or a method with no parameter. PHP# lets a method's signature say when a type parameter is not needed.

## User's perspective

- **They write** `ExitCode clear()`, and map it.
- **They no longer write** a struct with nothing in it.
- **Stays:** each command with options, as it is written. `--help`, each error's text and each exit code.
- **They change** `this.jobs.work(new WorkOptions())` to `this.jobs.work()`. The build names each place. `add("jobs:work", …, this.jobs.work)` stays as it is.

## UX

An agent adds a command that clears the cache:

```sharp title="app/Commands.sharp"
public ExitCode main() =>
    new Commands(this.environment, this.console)
        .add("orders:prune", "Deletes old orders.", this.orders.prune)   // takes PruneOptions
        .add("cache:clear", "Empties the cache.", this.clear)            // takes nothing
        .run();

private ExitCode clear() { … }
```

It runs `sharp run cache:clear`, and the cache is empty. `sharp run cache:clear --all` answers "Unrecognized option '--all'." and exits 1, as today.

UX.md: none, because no line of it names a command of the app.

## Architecture

```diff title="Commands.add, and what the build asks of a call"
  add<TOptions : Object>(name, description, handler)
-   handler: Function<ExitCode|Async<ExitCode>(TOptions)>
+   handler: Function<ExitCode|Async<ExitCode>(TOptions)>|Function<ExitCode|Async<ExitCode>()>
  the build, for each type parameter of a call
    an argument, a written type or the declared type gives it     <- as today
+   an argument chose the union's member without it: its bound     <- TOptions is Object
    else: compile error "Nothing fixes the type argument"          <- as today
```

**The rule, whole.** A call's type parameter takes its bound when all of these hold:

- The method takes an argument whose type is a union, and one member of that union names the type parameter.
- The call gave that argument a value of another member, which doesn't name it.
- No other argument and no result of the method names it.

So the author of the method writes, in its signature, that the type may be left out, and says which argument leaves it out. A forgotten type stays the error it is: `run()` of `void run<TItem>()`, which reads `typeof(TItem)`, `cache.get("orders")` and `new Shelf()` each have no such argument.

**In the library.** `Object` has no constructor parameters, so `add` reads no options for such a command. `--help` prints its description alone, and any argument is refused, by the code that does it today. `add` then calls the handler without a value.

**The same in other languages.** Each maps one command with options and one without:

```csharp title="C#, two overloads"
void Add(string name, Func<int> handler);
void Add<TOptions>(string name, Func<TOptions, int> handler);
```

```typescript title="TypeScript, one union"
function add<O extends object>(name: string, handler: ((options: O) => number) | (() => number))
add("cache:clear", () => 0)   // O is `object`, its bound
```

```rust title="Rust, with clap"
enum Command { Prune(PruneArgs), CacheClear }
```

**The boundary.** The analyzer decides the type. `Commands` only reads the options that type has.

**It refuses** nothing new, and one call it refuses today builds: a call that gives such a union the member without the type parameter. PHP#'s library and spec have no such call, because the union itself is refused today.

The five questions:

1. The commands copy System.CommandLine, whose command needs no options. The type rule is TypeScript's, whose inference falls back to the bound wherever nothing gives the type. PHP# does so only where the signature says it, because a type is still there while a PHP# program runs, and a method can read it.
2. Yes, for both Modules.
3. The facts are the command's name, its description and its method. The options are worked out from the method's parameter, and a method with none has none.
4. No. The rule on type parameters forces a type that nothing uses, so it changes.
5. Yes: `add`, for both.

**Time and load:** the analyzer asks the new question only where it reports an error today, so a build that passes does no more work. SPEED counts it.

### Decisions

`docs/decisions/117-one-call-takes-a-function-with-or-without-its-argument.md`:

> A PHP# class has one method per name, so a call that takes two kinds of function takes their union, and a type parameter that only the other member names is its bound. Two names, as `add` and `addWithOptions`, were refused, because an agent guesses one of them and is wrong half the time. A function that may take fewer parameters than its type, as in TypeScript, was refused, because it hides a parameter somebody forgot.

## Sharp.System, `sharp/composer/library/Sharp/System`

### Capabilities

The Module has no file yet. This is it whole, and every line is true today:

```diff title="Capabilities.md"
+# Sharp.System
+
+- A PHP# developer can map a program's commands, each with its options and arguments.
+- A PHP# developer can print a program's commands, and one command's options, with `--help`.
+- A PHP# developer can end a program with an exit code.
+- A PHP# developer can read the program's arguments, its environment variables and the machine it runs on.
+- A PHP# developer can run another program, and read what it prints.
+- A PHP# developer can talk to a running program, wait for it and stop it.
+- A PHP# developer can wait for a signal of the operating system.
```

### Precedent

```diff title="Precedent.md"
+# Sharp.System
+
+- `Commands`: System.CommandLine. A command has a name, a description and options with types, bound to the method it runs.
+  - Deviation: the options are one struct, which the method takes. There each option is an object of its own.
+- `Process`, `ChildProcess` and `Environment`: .NET's `Process` and `Environment`.
```

### API

```diff
 Commands(environment, console): run
-Commands.add<TOptions>(name, description, handler): the handler takes TOptions
+Commands.add<TOptions>(name, description, handler): the handler takes TOptions, or nothing
 Argument: an attribute for an option that is read by its place
 Environment: arguments, variable, variables, setVariable, require, currentDirectory, changeDirectory, processorCount, machineName
 Process: exit, id, run, start, waitForSignal
 ChildProcess: writeInput, closeInput, readOutputLine, readOutput, readError, wait, kill
 ProcessResult: exitCode, output, errorOutput, successful
 ExitCode: success, failure, code
 PosixSignal, SystemEnvironment, SystemProcess
```

### Depends on

- `Sharp.IO.Console`, which prints.
- `Sharp.Async`.

## Sharp.Jobs, `sharp/composer/library/Sharp/Jobs`

### Capabilities

None changes: an app can still run its queued and scheduled jobs. The Module has no file, and the work that changes one of its Capabilities writes it.

### Precedent

As today: Hangfire's jobs.

### API

```diff
 Jobs: enqueue, continueWith, schedule, install
-Jobs.work(WorkOptions options)
+Jobs.work()
-WorkOptions
 AutomaticRetry, Cron, JobId, UniqueFor
```

### Depends on

- What it uses today.

## sharp, `sharp/mago`

### Capabilities

None changes:

```diff
 # Capabilities
 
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

```diff
+- A type parameter that an argument leaves out: TypeScript. Its inference gives the bound.
+  - Deviation: only where a union in the signature has a member without it <- a PHP# program can read the type while it runs, so a forgotten one stays an error.
```

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
```

### Depends on

- What it uses today.

## Related work

Decisions: none on generic calls.

Designs: `one-method-answers-every-client/design.md` changes the handlers of routes. They can then take a method with no parameter in the same way, which is a task of its own.

Other projects: none.

## Overlaps

none

## Verification

1. `sharp/mago/crates/analyzer/tests/sharp.rs`: a call whose union argument leaves the type parameter out compiles, with the bound as its type. `run()` of a `void run<TItem>()`, `cache.get("orders")` and `new Shelf()` keep their errors.
2. A test of the library in `Zend/tests/sharp/`: a command with no options runs, as a method, as a lambda and as an `async` method. An option and an argument given to it are each refused, with today's text.
3. `sharp/bin/spec` passes with the examples of sections 11 and 27 changed.

## Done when

1. A new console project with the `Commands` under UX, and a `clear` that takes nothing, builds, and `sharp run cache:clear` exits 0. Today it is a compile error.
2. `git grep -l WorkOptions -- sharp docs/spec.md Zend/tests/sharp` prints nothing. Today it prints 13 files.
3. The frozen project builds, once each `new WorkOptions()` in it is gone.

## Revisions

- 2: the type is left out only where a union in the signature allows it. In the first, a forgotten type of a method like `void run<TItem>()` compiled.
- 1: the first.
