# Every `sharp` command reads as the same command in Bun

## Request

The language owner, 12-26, on the design that copied .NET's command line:

> we want to use BUN as a precedent, not dotnet; the typescript ecosystem has done WAY more around this sort of stuff

- Bun's command line is the one Precedent of the `sharp` commands. An action that Bun has takes the word, the order and the option it has there.

The language owner, 12-26, before it:

> This syntax is wrong.
>
> CLI syntaxes have a typical order. Review ours & make sure it's not retarded. This definitely is.

- The order is Bun's: a verb, its options, then what it acts on. `sharp add npm:react-day-picker`.

> npm is added as the last parameter (before the package for some reason) is incoherent.

- The registry stands in the package's name, as in `bun add npm:nanoid`, which Bun 1.5.0 runs.

> Review the full CLI API & make sure it's canonical & system precedented. This is sloppy.

- `### API` holds every command and option, each beside Bun's own.

## Related requests

- **12-25:** "the goal is to make the CORRECT way to do shit the ONLY way in php# & reduce agentic mistakes." So `sharp` takes none of Bun's second names, such as `bun i` and `bun a`, and each old form is refused and names the new one.
- **12-18:** "we want to remove php as a dependency & maintaining composer is against that". `sharp pm migrate` stays the one way out of a `composer.json`.

## Problem

An agent types a command from what it knows, and the guess fails. It knows Bun's and npm's, and types `sharp add psr/log`. It gets "unrecognized subcommand". Six commands act on packages, in three orders:

```text
sharp add package psr/log       verb, part
sharp list package              verb, part
sharp update psr/log            verb alone
sharp why psr/log               verb alone
sharp restore                   .NET's word for install
sharp auth login repo.acme.com  part, verb
```

### Cause

1. The agent guesses `sharp add psr/log`, as `bun add zod`, and gets an error.
2. The commands were copied from .NET's command line, and those .NET lacks, such as `why` and `update`, were each named alone.
3. The first fix copied .NET again, in its newer order, because `Precedent.md` names it.

**Root cause:** `sharp/mago/Precedent.md` says "The commands: the .NET CLI". PHP# reads as C#, so the tool took C#'s command line too, and nobody asked which command line agents type most and which covers most of what `sharp` does. .NET has no lock file by default, no word for a task, and one registry.
**Also causes:** `--npm`, `--crate`, `--go` and `--conda` at the end of a command, in two other designs.
**Proof:** `bun --help` of 1.5.0 and the commands of 0.24.215, side by side in `### API`.
**Decided by:** the language owner.

## Why

An agent's first guess is right, because it already types these words every day.

## Goal

"make the CORRECT way to do shit the ONLY way in php#"

## Current state

The commands are .NET's, in the order of its older versions.

## Solution

Each command that Bun has takes Bun's form. A command that Bun lacks keeps its own, and follows Bun's shape. Everything a developer can do today stays, but for the two losses below.

## User's perspective

- **They can** type what they type in a Bun project.
- **Stays as it is:** `update`, `why`, `test`, `convert`, `show`, `rename`, `move`, `migrations add`, `database update`, `debug`, `completions` and `help`.
- **Changes,** also in scripts and CI, and each old form stops with the new one in its error: each `-` line of `### API`.
- **They lose:**
  - `restore --frozen`, which installs a `sharp.lock` that no longer fits `sharp.toml`. Nothing in this repository calls it. `--frozen-lockfile` stops there, as Bun does.
  - the options of `debug cst` that fix code and filter errors. `sharp check` finds errors, and `sharp fmt` applies the fixes.

## UX

```text
$ sharp add package psr/log
error: `sharp add package` is `sharp add`. Run `sharp add psr/log`.

$ sharp add psr/log:^3
error: `psr/log:^3` is `psr/log@^3`. Run `sharp add psr/log@^3`.

$ sharp add npm:react-day-picker
Added react-day-picker ^9 to sharp.toml.
Installed 1 package.

$ sharp build app/Till.sharp
error: `sharp build` takes no files. Run `sharp check app/Till.sharp`.

$ sharp init
error: `sharp create web <name>` starts a project. `sharp pm migrate` moves a composer.json to sharp.toml.

$ sharp run sed
error: sharp.toml has no task `sed`, and there is no such file. Did you mean `seed`?
```

He asked for the order, the review and Bun. Each new form is new to him.

UX.md: the sections of these commands take the new forms, and nothing else in them changes.

## Architecture

```text
sharp <verb> [options] [<what it acts on>]    add, install, run, test, build, check, fmt      bun add, bun test
sharp <family> <verb>                         pm migrate, migrations add, database update     bun pm migrate
      <registry>:<name>@<version>             npm:zod@4                                       bun add npm:nanoid
```

The arguments stand in `sharp/mago/src/commands/`. One table there holds each form that is gone, old to new. The argument reader asks it for a command, an option or a package's name that it can't read, and prints the new form. A package's name with a `/` before its `:` is Composer's old form, because no registry's name holds a `/`.

**`sharp run <name>` runs a task or a file,** as `bun run <file or script>` does. A task's name goes first, and `./seed` is always a file. `sharp run` alone starts the app, so `sharp run --help` lists the tasks under the options, where `bun run` lists the scripts. `--watch`, `--port`, `--hostname` and `--no-build` belong to an app or a file, and with a task they are refused.

**`sharp check` checks, and `sharp build` checks and compiles.** Today `sharp build <file>` checks that file and compiles nothing, so one word does two things. Bun has a word for each.

The five questions:

1. Yes, Bun's. The deviations are under `### Precedent`.
2. Yes. The line in `Precedent.md` names Bun.
3. A command needs what it does, and the thing it acts on.
4. Yes.
5. Yes. `watch` and `publish` go, because they are `run` and `build` with an option. `task` goes, because `run` runs it.

## sharp, `sharp/mago`

### Capabilities

No line changes.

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
- - The commands: the .NET CLI. `new web|console`, `run --urls`, `watch`, `test`, `publish`, `restore` and `add package`.
+ - The commands: Bun's command line. A command is a verb, its options, then what it acts on, and a package is `<registry>:<name>@<version>`.
+   - Deviation: none of Bun's second names, such as `bun i` <- one way to do each thing.
+   - Deviation: `sharp run` alone starts the app, and `sharp run --help` lists the tasks <- a project has one app, which Bun's has to name.
+   - Deviation: `sharp test` runs the tests an edit reaches, and `--all` runs every one <- Bun runs all, and `--changed` asks git.
+   - Deviation: `sharp fmt` applies the fixes too, which is `bun lint --fix` <- PHP# has no linter beside its build.
+   - Deviation: `build --container` and its options <- Bun builds no image.
+   - Deviation: `convert`, `show`, `rename`, `move`, `debug`, `migrations`, `database` and `create key` <- Bun has none of these. `login` and `logout` are words Bun reserves.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

```diff title="Packages"
- sharp add package <name> [--feature <name>]
+ sharp add [<registry>:]<name>[@<version>] [--feature <name>]      bun add
- sharp remove package <name> [--feature <name>]
+ sharp remove [<registry>:]<name> [--feature <name>]               bun remove
- sharp restore [--locked | --frozen]
+ sharp install [--frozen-lockfile]                                 bun install
  sharp update [[<registry>:]<name>]                                bun update
- sharp list package
+ sharp list                                                        bun list
- sharp list package --outdated
+ sharp outdated                                                    bun outdated
- sharp list package --vulnerable
+ sharp audit                                                       bun audit
  sharp why [<registry>:]<name>                                     bun why
- sharp init
+ sharp pm migrate                                                  bun pm migrate
- sharp auth login <host> [--token <token> | --username <name> --password <password>]
+ sharp login <host> [--token <token> | --username <name> --password <password>]
- sharp auth logout <host>
+ sharp logout <host>
```

```diff title="A project"
- sharp new web|console <name>
+ sharp create web|console <name>                                   bun create <template> <folder>
- sharp new key
+ sharp create key
- sharp build [<path>...] [--staged] [--stdin-input <path>] [--reporting-format <format>]
+ sharp check [<path>...] [--staged] [--stdin-filepath <path>] [--reporting-format <format>]      bun check
- sharp build [--watch] [--reporting-format <format>]
- sharp publish [--container [--registry <host>] [--tag <tag>]... [--platform <list>] [--archive <file>]]
+ sharp build [--watch] [--reporting-format <format>] [--production]                              bun build
+             [--container [--registry <host>] [--tag <tag>]... [--platform <list>] [--archive <file>]]
- sharp run [--urls <url>] [--no-build] [<file> [<argument>...]]
- sharp watch [--urls <url>] [<file> [<argument>...]]
- sharp task [<name> [<argument>...]]
+ sharp run [--watch] [--port <port>] [--hostname <host>] [--no-build] [<task or file> [<argument>...]]   bun run
- sharp test [--all] [--filter <name>] [--no-run] [--test-timeout <seconds>] [--maximum-failed-tests <n>] [--output <level>]
+ sharp test [--all] [-t, --test-name-pattern <pattern>] [--no-run] [--timeout <milliseconds>] [--bail[=<n>]] [--output <level>]   bun test
- sharp format [<path>...] [--verify-no-changes] [--staged] [--stdin-input <path>]
+ sharp fmt [<path>...] [--check] [--staged] [--stdin-filepath <path>]                            bun fmt
  sharp convert <path>... [--dry-run]
```

```diff title="Code, data, and every command"
  sharp show <name> [--uses]
  sharp rename <name> <new name>
  sharp move <name> <namespace>
  sharp migrations add <name>
  sharp database update [<migration>]
- sharp debug cst <file> [--tokens | --names | --json] and 13 options for errors and fixes
+ sharp debug cst <file> [--tokens | --names | --json]
- sharp debug outline <path>... [--json] [--stdin-input]
+ sharp debug outline [<path>...] [--json] [--stdin-filepath <path>]
  sharp debug machine <name>
  sharp debug effects <report>
  sharp debug list-files [--zero-terminate]
  sharp debug extension list [--json]
  sharp debug extension validate
  sharp completions <shell>
  sharp help [<command>]

  every command
- --workspace <folder>
+ --cwd <folder>                                                    bun --cwd
  --threads <n>  --colors <when>  --no-extensions  --no-version-check  --help  --version
  --php-version <version>  --allow-unsupported-php-version
```

- **A registry's name is its key in `sharp.toml`:** `npm:`, `crate:`, `go:` and `conda:`. A name without one is Packagist's, as today. `sharp list` prints each package by this name, so what it prints can be typed.
- **`sharp check`** takes the whole project when no path is given.
- **`sharp build --production`** is what `publish` does: it keeps only what the runtime reads. `--container` includes it.
- **`--port` and `--hostname`** are the two parts of `--urls`, with the same defaults.
- **`--test-name-pattern`** is a regular expression, as Bun's. A plain name still matches as it does today.
- **`--timeout`** is in milliseconds, 60,000 unless it is given. `--bail` alone stops at the first failure, and without it a run stops at 20, as today.

### Depends on

None changes.

## Related work

Decisions: none.

Designs that name these commands take the new words:

- `an-app-uses-packages-from-npm/design.md`: `sharp add npm:react-day-picker`.
- `packages-in-other-languages/design.md`: its `--crate`, `--go` and `--conda` become the names before the package.
- `a-program-opens-web-pages/design.md`: `sharp add sharp/browser`.

Other projects: each that calls a changed command, in its scripts and its CI, changes the word.

## Overlaps

`sharp publish` is free once this ships. In Bun that word sends a package to its registry, and PHP# has no registry of its own yet.

## Verification

- `sharp/mago/tests/sharp_command.rs`: each new form runs, and each old command, option and package name exits 2 with the new one in its text.
- `sharp --help` prints the list of `### API`.

## Done when

- `git grep -nE 'sharp (add|remove|list) package|sharp (restore|init|new|watch|task|format|publish|auth)\b|--urls|--verify-no-changes'` finds only the table of old forms and its test.
- An empty project takes `sharp add psr/log`, `list`, `outdated`, `audit`, `why psr/log`, `update`, `install --frozen-lockfile` and `remove psr/log`, in that order, each with exit 0.
- A project with a task `seed` runs it with `sharp run seed`, and `sharp run --help` lists it.

## Revisions

- 1: Bun is the Precedent. The design `every-command-names-its-thing-first`, which copied .NET 10, is refused.
