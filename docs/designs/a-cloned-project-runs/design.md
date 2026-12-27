# A cloned PHP# project runs with `sharp run`

## Request

The language owner, 12-26:

> create a thread for a standartized way to setup projects (ignore the bin/setup thing; traige & shape this from first principels & system precedent)

- One command in every project, `sharp run`, from a fresh clone to a page that answers and tests that pass. No script, and no setup command. The precedent is Encore.

> how would the [larger web app's] config after that & will this be able to be a flexible enough command for any usecase?

- [projects.md](projects.md) has that app's whole file, and each kind of need.

12-27:

> why is our default port 8080? isn't that unusual for web apps in 2026?

- It becomes 3000, Bun's.

> also do we support env files? and also SHOULD we? (is there a more modern paradigm/format or anything like that)

- `.env` holds the values that only a person has. The list of settings, which newer tools keep in a schema file, is the code.

> Varlock checks a value's type before the start too, and the proposal doesn't.
> should it?

- Yes. Encore checks it too. The code names the type, and `sharp run` checks the value before the app starts.

## Related requests

- **12-26:** "this is required so agents can setup their own projects & work environment as needed". Where a repository is cloned from is another project's.
- **12-26:** "why are we typing stuff taht can easily be taken from the code". The app's code already names its database.
- **12-26:** "Shit should be fast & not accumulate". A server runs only while something uses it.

## Problem

An agent clones a web app with a PostgreSQL database and wants its page. I did it on 0.24.219:

1. `sharp run` serves, and every page answers 500. The agent has to find the server the app needs, install it and write its address.
2. With both done, every page answers 500, because the tables are missing.
3. `sharp database update` fails, because it doesn't read the `.env` that `sharp run` reads.
4. `sharp test` fails for the same reason.

### Cause

1. The page answers 500, because nothing listens at the address the code reads.
2. `sharp` knows from the code that the app needs PostgreSQL, and does nothing with it.

**Root cause:** `sharp`'s commands copy a compiler's. They build the code, and leave to the developer what the code runs on.
**Also causes:** `sharp run` alone reads `.env`. A second worktree of a running app stops at `Address already in use`.
**Proof:** the four steps above, and PostgreSQL started by hand, after which the page answered and the test passed.
**Decided by:** the PHP# orchestrator.

## Why

An agent starts at once on the code it was sent to change.

## Goal

"agents can setup their own projects & work environment as needed"

## Current state

Those steps by hand, in each worktree. Our two web apps each do more by a script of their own.

## Solution

Each command that runs the app first supplies what is missing: the `sharp` the project pins, its packages, its servers, their tables and the first rows.

## Ways

[ways.md](ways.md) compares four, and answers the five questions.

## User's perspective

- **They can** clone a project and run it, in as many worktrees at once as they like, with nothing installed but `sharp`. Docker isn't needed.
- **They no longer** write a database's address, or list it in `.env.example`.
- **Stays:** an address of their own in the shell or in `.env` is used as today, and `sharp run` never changes the tables there.
- **Changes:** when the shell and `.env` both set a variable, the shell wins in `sharp run` too. A server runs on for 15 minutes after its last use.
- **They give up** nothing. Where nothing says the type, as in `const key = environment.require("KEY")`, they write `require<string>`, and `sharp build --fix` writes it for them.

## UX

In a fresh clone:

```text
$ sharp run
Installed 12 packages.
Installed postgresql 18.6 and minio-server 2025.10.
Applied M20261226100000_CreateVisits.
Now listening on: http://127.0.0.1:3000
$ sharp test
✔ 1 test passed.
```

A second worktree, while the first runs, has servers and rows of its own, and listens on 3001.

`sharp database shell` opens the database, and `sharp database conn-uri` prints its address for another program.

A setting the code requires and nobody gave is named, and the program starts:

```text
note: STRIPE_KEY has no value. app/Module.sharp:14 requires it. Write it in .env.
```

A setting whose value doesn't fit its type is an error, and nothing starts. The value isn't printed, because it can be a key:

```sharp
singleton JobQueue(Environment environment) = new JobQueue(environment.require<int>("WORKERS"));
```

```text
error: WORKERS in .env is no int. app/Module.sharp:15 needs one.
```

An S3 store, which no code names, stands in `sharp.toml` with the app's workers, as [projects.md](projects.md) shows.

`sharp watch`, `task` and `database update` supply all of it too, and `sharp test` does on a new database for each run.

UX.md: these lines go under "Run a project", "Run the tests", "Update the database" and "Create a project". "Look into the database" and "Upgrade the database" are new.

## Architecture

```diff
  the project
    app/Module.sharp the databases, their users and their variables, as today
    app/Migrations/  the tables and the roles, as today
+                    a Seeding class, for the first rows
    sharp.toml       which sharp and which packages, as today
+                    [services], workers and the tasks before the app, for
+                    what the code can't name
    sharp.lock       the exact packages, as today
+                    the exact version of each server
    .env             a developer's own values, as today
+   .data/           this folder's rows, files and keys, never committed
  sharp
+   the session      one background process for each folder. It alone starts and
+                    stops the servers, each when it is used, and writes .data/
+   conda-forge      where the servers' programs come from
```

The rule: a fact the code states is read from the code, and any other stands once in `sharp.toml`.

- **What is supplied:** whatever the code or `[services]` names and the developer gave no value for. Under `SHARP_ENV=Production`, nothing.
- **How long:** a server starts when something first connects to it, and stops 15 minutes after the last use.
- **A worker is the app.** It starts and ends with `sharp run`, and `sharp watch` starts it again with each build. `sharp test` starts none.
- **Settings:** before the app starts, `sharp run` reads each value into the type the code gives it.
- **Whose rows:** each folder has its own, and its tests have theirs. No test and no migration reaches a database that `sharp` didn't supply, unless somebody names it.

[servers.md](servers.md) holds each rule whole, what a run costs, and what happens when something goes wrong. [ways.md](ways.md) answers the five questions.

It adds one Decision: "`sharp` supplies what the code names", with the rule above.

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
+- A PHP# developer can have the `sharp` a project pins downloaded and used. (not built)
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
+- A PHP# developer can run a cloned project with one command, which installs its packages and supplies its servers and their tables. (not built)
+- A PHP# developer can list a server that the app's code can't name. (not built)
+- A PHP# developer can have a task run before the app, with the programs it needs. (not built)
+- A PHP# developer can have the app's workers run beside it, always on its newest build. (not built)
+- A PHP# developer can run several worktrees of a project at once, each with its own servers and data. (not built)
+- A PHP# developer can see which settings a project still needs. (not built)
+- A PHP# developer can have each setting's value checked against its type before the app starts. (not built)
 - A PHP# developer can choose the URL a web project listens on.
 - A PHP# developer can run the last build without building again.
 - A PHP# developer can run a lone file with no project around it.
 - A PHP# developer can keep a project running and restart it when a file changes.
 - A PHP# developer can run the tests an edit can reach, and see how many it skipped.
 - A PHP# developer can run all of a project's tests.
 - A PHP# developer can see each failed test with its place, both values and what it printed.
 - A PHP# developer can have a test that never ends stopped, failed and named.
 - A PHP# developer can test an app against a real database or server.
+- A PHP# developer can have each test run start on a new, migrated database. (not built)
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
+- A PHP# developer can open the database a project runs on, or get its address. (not built)
+- A PHP# developer can move the database's rows to a new major version. (not built)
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
+- What a project runs on: Encore's `encore run`. The code names the servers and the settings with their types, and a session for each checkout supplies the servers.
+  - Deviation: `[services]` <- both of our web apps need a server whose client is their own.
+  - Deviation: `workers` and `depends-on` <- Encore runs its own queue, and builds a page's assets itself. Our apps do both by commands of their own.
+- The programs of tasks and services: pixi's `[dependencies]`, by the name `[conda-dependencies]`, because `[dependencies]` holds PHP# packages.
+  - Deviation: the data stands in the project's folder <- it goes when the worktree goes.
+  - Deviation: the version is pinned in the project <- the servers have to match production's.
+  - Deviation: the app itself ends with `sharp run` <- it does today.
+- Where a web app listens while somebody develops: port 3000, as Bun, whose commands `sharp` copies.
+- Which `sharp` runs: Go's toolchain line. The project names it, and `sharp` gets it.
```

### API

```diff
  - The commands `sharp --help` lists.
+   - `sharp database shell`, `conn-uri` and `upgrade`, which take a variable's name when the app has several databases.
  - sharp.toml, the project's settings.
+   - `[conda-dependencies]`: the programs that tasks and services run, for one platform or for the tests too, as `[dependencies]`.
+   - `[services.<name>]`: a task that listens, and `provides`, the variables it gives everyone else. Under `[feature.test.services]`, for tests alone. `{{ port }}`, `{{ port.<name> }}`, `{{ data }}` and `{{ secret }}` stand for its own.
+   - `[workspace] workers`: the app's commands that run beside it. `depends-on`: the tasks that run before it.
+   - `[constraints]` also limits the version of a server.
+ - sharp.lock, also with each server's name, version, and SHA-256 for each platform.
  - .sharp/, the compiled project the runtime reads.
+ - .data/, the project's own rows, files and keys, with a .gitignore of its own.
```

### Depends on

It adds conda-forge, by the Rust library `rattler`, which pixi is built on. `sharp.toml` copies pixi already.

## Sharp.System, `sharp/composer/library/Sharp/System`

### Capabilities

The folder has no such file yet. This adds one line: "A PHP# developer can read a setting as the type it has."

### Precedent

Encore, whose configuration is typed and checked before the app runs.

### API

```diff
  Environment
-   string require(string name)
+   T require<T>(string name)
-   string? variable(string name)
+   T? variable<T>(string name)
```

[servers.md](servers.md) has the rules.

### Depends on

None changes.

## Sharp.Data, `sharp/composer/library/Sharp/Data`

### Capabilities

```diff
 - A PHP# developer can store an app's objects in a database.
 - A PHP# developer can find stored objects by a condition the build checks.
 - A PHP# developer can load an object's related objects with it.
 - A PHP# developer can read a list one page at a time.
 - A PHP# developer can change several things together or not at all.
 - A PHP# developer can run SQL of their own.
 - A PHP# developer can change a database's tables with migrations.
+- A PHP# developer can have a new database filled with its first rows. (not built)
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
 - A PHP# developer can run a rule on every save, and refuse the save.
 - A PHP# developer can check the final state of a transaction, and refuse the commit.
 - A PHP# developer can start a checked query from SQL of their own.
 - A PHP# developer can see what a save changes.
```

### Precedent

Entity Framework Core, as today. `Seeding` is its `UseSeeding`: it runs after the migrations at each update, also when none was pending, and adds what is missing. Deviation: it is a class a module binds, because PHP# has no options builder.

### API

```diff
+ - Seeding: abstract, with `async void run()`. `transient Seeding = FirstRows;` binds it.
```

Every other call stays.

### Depends on

Nothing new.

## Related work

Decisions: 38, "Superglobals and the environment". The environment stays the only source of an address.
Designs: [a query runs on its request's thread](../a-query-runs-on-its-requests-thread/design.md) builds the native drivers. [sharp test keeps runs](../sharp-test-keeps-and-compares-runs/design.md) prints the run's lines.
Other projects: our two web apps, as [projects.md](projects.md) says.

## Overlaps

- The spec says that "PHP# makes no database for a test". That line goes. A test still makes rows of its own, because the tests of one run share the database.

## Verification

[verification.md](verification.md) lists the runs. The first: the app of the Problem, cloned on a Mac and on Linux with only `sharp` installed, answers 200 with `sharp run`, and `sharp test` passes.

## Done when

- Each run of [verification.md](verification.md) passes on the `sharp` its CI run built.
- A second project, with other packages and another database, runs by the same command.

## Revisions

- 7: a web app listens on 3000, and a setting has a type that is checked before the start.
- 1 to 6: the servers the code names, in a session, as Encore has, for any project.
