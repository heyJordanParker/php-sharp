# A cloned PHP# project runs with `sharp run`

## Request

The language owner, 12-26:

> create a thread for a standartized way to setup projects (ignore the bin/setup thing; traige & shape this from first principels & system precedent)

- "standartized": the same one command in every project, `sharp run`.
- "setup projects": from a fresh clone to a page that answers and tests that pass.
- "ignore the bin/setup thing": no script, and no setup command.
- "system precedent": Encore, whole.

## Related requests

- **12-26:** "this is required so agents can setup their own projects & work environment as needed". Where a repository is cloned from stands in the agents' instructions, which another project owns.
- **12-26:** "why are we typing stuff taht can easily be taken from the code". The app's code already names its database.
- **12-26:** "Shit should be fast & not accumulate".
- "make the CORRECT way the ONLY way".

## Problem

An agent clones a web app with a PostgreSQL database and wants its page. I did it on 0.24.219:

1. `sharp run` serves, and every page answers 500. The agent has to find out which server the app needs, install one and write its address.
2. With both done, every page answers 500, because the tables are missing.
3. `sharp database update` fails, because it doesn't read the `.env` that `sharp run` reads.
4. `sharp test` fails for the same reason.

A package that isn't installed, or another `sharp` than the project pins, stops it earlier.

### Cause

1. The page answers 500, because nothing listens at the address the code reads.
2. `sharp` knows from the code that the app needs PostgreSQL, and does nothing with it.

**Root cause:** `sharp`'s commands copy a compiler's. They build the code, and leave to the developer what the code runs on.
**Also causes:** `sharp run` alone reads `.env`. A second worktree of a running app stops at `Address already in use`.
**Proof:** the four steps above, and PostgreSQL started by hand, after which the page answered and the test passed.
**Decided by:** the PHP# orchestrator.

## Why

An agent starts on the code it was sent to change, on any computer.

## Goal

"agents can setup their own projects & work environment as needed"

## Current state

The four steps, by hand, in each worktree.

## Solution

Each command that runs the app first supplies what the project needs and doesn't have: the `sharp` it pins, its packages, the servers its code names, and their tables.

## Ways

[ways.md](ways.md) compares four, and answers the five questions. Two agents worked one out alone, and both copied Encore.

## User's perspective

- **They can** clone a project and run it, in as many worktrees at once as they like, with nothing installed but `sharp`. Docker isn't needed.
- **They no longer** write a database's address, or list it in `.env.example`.
- **Stays:** an address of their own in the shell or in `.env` is used as today, also in production.
- **They give up** nothing. One thing changes: when the shell and `.env` both set a variable, the shell wins in `sharp run` too.

## UX

In a fresh clone:

```text
$ sharp run
Installed 12 packages.
Installed PostgreSQL 18.6.
Applied M20261226100000_CreateVisits.
Now listening on: http://127.0.0.1:8080
$ sharp test
✔ 1 test passed.
```

In a second worktree, while the first runs. It has a database of its own:

```text
$ sharp run
Applied M20261226100000_CreateVisits.
Now listening on: http://127.0.0.1:8081
```

The day after, the rows are still there:

```text
$ sharp run
Now listening on: http://127.0.0.1:8080
```

A setting the code requires and nobody gave is named before the program starts, and the program starts:

```text
note: STRIPE_KEY has no value. app/Module.sharp:14 requires it. Write it in .env.
```

- `sharp run`, `watch` and `task` do all of this. `sharp test` does too, on a new database for each run, so no test meets the developer's rows. `sharp build` installs only the pinned `sharp` and the packages.
- The port moves only when nobody chose one, by `--urls` or in `sharp.toml`.
- `sharp new` writes `requires-sharp`, and no `.env.example`.

He asked for the way, and not for these lines, so they go to him.

UX.md: "Run a project", "Run the tests", "Update the database" and "Create a project" take the lines above.

## Architecture

```diff
  the project
    sharp.toml       which sharp and which packages, as today
+                    [servers], only to stay below a version
    sharp.lock       the exact packages, as today
+                    the exact version of each server
    app/Module.sharp the database the app uses, and its variable, as today
    app/Migrations/  the tables, as today
    .env             a developer's own values, as today
+   .data/           this folder's own servers and their rows, never committed
  sharp
+   supply           finds what is missing, and starts it
```

The rule: a fact the code states is read from the code. The version of a server is the one fact the code can't state, so `sharp.lock` pins it as it pins a package.

- **Which servers:** the compiler sees which variable reaches the address of a `SystemPostgresDatabase`, a `SystemMySqlDatabase` or a `RedisConnection`. When the variable has no value, `sharp` starts that server and sets it. Under `SHARP_ENV=Production` it starts none.
- **Whose rows:** each folder has its own server and data, on a socket only that user can open. No two worktrees meet on a port.
- **How long:** the commands of one folder share the server, and the last one to end stops it. Nothing stays in the background.
- **What stays on disk:** `.data/` goes with its folder. A server version that no project used for 30 days is deleted, as is a `sharp`.

[servers.md](servers.md) holds how each server starts, and what it costs: PostgreSQL about 0.15 seconds at each start, and 21 MB while it runs.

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
 - A PHP# developer can choose the registries and their order, and pin a package to one of them.
 - A PHP# developer can limit the version of a package the project doesn't list.
 - A PHP# developer can force the version of a package, whatever another package asks for.
 - A PHP# developer can hold back new releases, allow prereleases, or test the oldest allowed versions.
 - A PHP# developer can trust that no version with a known vulnerability is picked, unless the project lists it.
 - A PHP# developer can restore the exact files sharp.lock pins, offline once they are cached.
+- A PHP# developer can keep a project's database below a version. (not built)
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
+- A PHP# developer can run a cloned project with one command, its database included. (not built)
+- A PHP# developer can run several worktrees of a project at once, each with its own data. (not built)
+- A PHP# developer can see which settings a project still needs. (not built)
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
+- What a project runs on: Encore's `encore run`. The code names the database, and the command supplies it.
+  - Deviation: no daemon <- "not accumulate".
+  - Deviation: the data stands in the project's folder <- it goes when the worktree goes.
+  - Deviation: the version is pinned in the project <- our servers run 18.6, and the newest is 19.0.
+- Which `sharp` runs: Go's toolchain line. The project names it, and `sharp` gets it.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
+   - `[servers]`: postgres = "18", mysql = "9", redis = "8".
+ - sharp.lock, also with each server's name, version, and SHA-256 for each platform.
  - .sharp/, the compiled project the runtime reads.
+ - .data/, the project's own servers, with a .gitignore of its own.
```

### Depends on

It adds PostgreSQL, MySQL and Valkey, each downloaded when a project's code first names it.

## Related work

Decisions: 38, "Superglobals and the environment". The environment stays the only source of an address.
Designs: [a query runs on its request's thread](../a-query-runs-on-its-requests-thread/design.md) builds the native drivers, which have to open a socket by its path. [sharp test keeps runs](../sharp-test-keeps-and-compares-runs/design.md) prints the run's lines.
Other projects: none.

## Overlaps

The spec says that "PHP# makes no database for a test". That line goes. A test still makes rows of its own, because the tests of one run share the database.

## Verification

- The app of the Problem, cloned on a Mac and on Linux with only `sharp` installed: `sharp run` answers 200, and `sharp test` passes. The same with MySQL, and with a cache in Redis.
- Two worktrees run at once, and each counts its own visits.
- `kill -9` on `sharp run`, then `sharp run`: the rows are there.
- `DATABASE_URL` in the shell, in `.env`, and in both: no server starts, and the shell wins.
- A deleted worktree leaves no process and no file but the shared downloads.

## Done when

- Each check above passes on the `sharp` its CI run built.
- A second project, with other packages and another database, runs by the same command.

## Revisions

1. The first.
