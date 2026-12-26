# Every `sharp` command has one order, .NET's

## Request

The language owner, 12-26:

> This syntax is wrong.
>
> CLI syntaxes have a typical order. Review ours & make sure it's not retarded. This definitely is.

- A command on the whole project is a verb: `sharp build`. A command on a part of it names the part, then the verb: `sharp package add`.

> npm is added as the last parameter (before the package for some reason) is incoherent.

- The registry is part of the package's name: `sharp package add npm:react-day-picker`.

> Review the full CLI API & make sure it's canonical & system precedented. This is sloppy.

- `### API` holds every command and option. One Precedent gives the order: the .NET command line, as it is since .NET 10.

## Related requests

- **10-08:** "modern dotnet is the ONLY fucking version of C# we should be looking at".
- **12-25:** "the goal is to make the CORRECT way to do shit the ONLY way in php# & reduce agentic mistakes." So the old form of a command is refused, and names the new one.

## Problem

An agent types a command from what it knows, and the guess fails. Six commands act on packages, in three orders:

```text
sharp add package psr/log       verb, part
sharp list package              verb, part
sharp update psr/log            verb alone, so nothing says what is updated
sharp why psr/log               verb alone
sharp migrations add Orders     part, verb
sharp auth login repo.acme.com  part, verb
```

A registry is an option at the end: `--npm`, `--crate`, `--go`, `--conda`.

### Cause

1. The agent guesses `sharp package add`, as `dotnet package add`, and gets "unrecognized subcommand".
2. The commands were copied from the .NET command line before .NET 10. .NET 10 turned its own order around, because it "align[s] with general CLI standards".
3. Commands .NET lacks, such as `why` and `update`, were each named alone, against no rule.

**Root cause:** `Precedent.md` says "The commands: the .NET CLI", and no line says which version or gives the order. So an old form was copied, and new commands had nothing to follow.
**Also causes:** `--crate`, `--go` and `--conda` in the design of packages in other languages, and `--npm`.
**Proof:** .NET's documentation of its commands, and `sharp --help` of 0.24.202.
**Decided by:** the language owner.

## Why

An agent's first guess is right, and it learns the order once.

## Goal

"make the CORRECT way to do shit the ONLY way in php#"

## Current state

`sharp add package`, `sharp update` and `sharp migrations add` each have an order of their own.

## Solution

Fourteen commands change their form, by the one rule. A registry stands before a package's name, wherever a command takes one. Every command keeps what it does.

## User's perspective

- **They can** guess a command from one rule.
- **Stays:** `new web`, `new console`, `build`, `run`, `watch`, `test`, `format`, `publish`, `restore`, `convert`, `show`, `rename`, `move`, `migrations add`, `database update`, `auth login`, `auth logout`, and `debug` with `cst`, `outline`, `machine` and `effects`.
- **They change,** also in scripts and CI, and each old form stops with the new one in its error:
  - the fourteen commands marked below
    - `vendor/name:constraint` to `vendor/name@constraint`, as `dotnet package add Newtonsoft.Json@13.0.3`, because `:` now ends a registry, because `:` now ends a registry
  - the option `--workspace <folder>` to `--project <folder>`
  - `debug outline <path> --stdin-input` to `debug outline --stdin-input <path>`, as `build` and `format` take it
- **They lose** the options of `debug cst` that fix code and filter errors, such as `--fix`, and its second name, `debug ast`. It prints a syntax tree. `sharp build` finds errors, and `sharp format` applies the fixes.

## UX

```text
$ sharp add package psr/log
error: `sharp add package` is `sharp package add`. Run `sharp package add psr/log`.

$ sharp package add psr/log:^3
error: `psr/log:^3` is `psr/log@^3`. Run `sharp package add psr/log@^3`.

$ sharp watch test
error: `sharp watch` runs `run` or `build`. `sharp test` runs the tests an edit reaches.

$ sharp package add npm:react-day-picker
Added react-day-picker ^9 to sharp.toml.
Installed 1 package.

$ sharp package why npm:react-day-picker
sharp.toml needs it.

$ sharp package remove npm:react-day-picker
Removed react-day-picker from sharp.toml.
```

A package has one name in every command, the one it was added by. A name that no registry holds gets today's error.

He asked for the order and the review. Each new form is new to him.

UX.md: the sections of these commands take the new forms, and nothing else in them changes.

## Architecture

```text
sharp <verb>               acts on the whole project, or on code you name    build, test, rename
sharp <verb> <kind>        the same, where the verb has several kinds        new web, debug cst
sharp <part> <verb>        acts on one part of it                            package add, task run
      <registry>:<name>@<constraint>   one package, wherever it comes from      npm:zod@4
```

The arguments stand in `sharp/mago/src/commands/`. One table there holds each form that is gone, old to new. The argument reader asks it for a command, an option or a package's name that it can't read, and prints the new form. A package's name with a `/` before its `:` is Composer's old form, because no registry's name holds a `/`.

The five questions:

1. Yes, .NET 10's. It has all three forms: `dotnet build`, `dotnet new web`, `dotnet package add`.
2. Yes. The line in `Precedent.md` gains the version and the rule.
3. A command needs the thing it acts on, and what it does.
4. Yes.
5. Yes. `build --watch` goes, because `watch build` is the same action.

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
- - The commands: the .NET CLI. `new web|console`, `run --urls`, `watch`, `test`, `publish`, `restore` and `add package`.
+ - The commands: the .NET CLI since .NET 10. A verb acts on the project, as `build`. A part of the project comes before its verb, as `package add` and `tool run`.
+   - Deviation: a registry stands before a package's name, as `npm:zod` in Deno, in every command that takes a package <- one command takes a package from every registry.
+   - Deviation: `show`, `rename` and `move` name code <- gopls, below.
+   - Deviation: `debug`, `auth` and `extension` have no .NET command <- each follows the forms above.
+   - Deviation: `watch` takes `run` and `build`, and there `test` too <- `sharp test` runs only the tests an edit reaches.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

```diff title="Every command and option"
  sharp new web|console <name>
- sharp new key
+ sharp key create                              dotnet user-jwts create
- sharp init
+ sharp project migrate                         dotnet sln migrate: composer.json to sharp.toml, once
  sharp build [<path>...] [--staged] [--stdin-input <path>] [--reporting-format <format>]
- sharp build --watch
+ sharp watch build                             dotnet watch build
  sharp run [--urls <url>] [--no-build] [<file> [<argument>...]]
- sharp watch [--urls <url>] [<file> [<argument>...]]
+ sharp watch [run] [--urls <url>] [<file> [<argument>...]]                 dotnet watch, whose default is run
  sharp test [--all] [--filter <name>] [--no-run] [--test-timeout <seconds>] [--maximum-failed-tests <n>] [--output <level>]
  sharp format [<path>...] [--verify-no-changes] [--staged] [--stdin-input <path>]
  sharp publish [--container [--registry <host>] [--tag <tag>]... [--platform <list>] [--archive <file>]]
  sharp restore [--locked | --frozen]
  sharp convert <path>... [--dry-run]

- sharp add package <name> [--feature <name>]
+ sharp package add [<registry>:]<name>[@<constraint>] [--feature <name>]   dotnet package add
- sharp remove package <name> [--feature <name>]
+ sharp package remove [<registry>:]<name> [--feature <name>]               dotnet package remove
- sharp list package [--outdated | --vulnerable]
+ sharp package list [--outdated | --vulnerable]                            dotnet package list
- sharp update [<name>]
+ sharp package update [[<registry>:]<name>]                                dotnet package update
- sharp why <name>
+ sharp package why [<registry>:]<name>                                     dotnet nuget why

- sharp task
+ sharp task list                               dotnet tool list
- sharp task <name> [<argument>...]
+ sharp task run <name> [<argument>...]         dotnet tool run

  sharp auth login <host> [--token <token> | --username <name> --password <password>]
  sharp auth logout <host>
  sharp migrations add <name>
  sharp database update [<migration>]
  sharp show <name> [--uses]
  sharp rename <name> <new name>
  sharp move <name> <namespace>

- sharp debug cst <file> [--tokens | --names | --json] and 13 options for errors and fixes
+ sharp debug cst <file> [--tokens | --names | --json]
- sharp debug outline <path>... [--json] [--stdin-input]
+ sharp debug outline [<path>...] [--json] [--stdin-input <path>]
  sharp debug machine <name>
  sharp debug effects <report>
- sharp debug list-files [--zero-terminate]
+ sharp debug files [--zero-terminate]
- sharp debug extension list [--json]
+ sharp extension list [--json]                 dotnet workload list
- sharp debug extension validate
+ sharp extension validate
- sharp completions <shell>
+ sharp completions script <shell>              dotnet completions script
  sharp help [<command>]

  every command
- --workspace <folder>
+ --project <folder>                            as .NET's
  --threads <n>  --colors <when>  --no-extensions  --no-version-check  --help  --version
  --php-version <version>  --allow-unsupported-php-version
```

- **A registry's name is its key in `sharp.toml`:** `crate:`, `go:`, `conda:` and `npm:`. A name without one is Packagist's, as today. `package list` prints each package by this name, so what it prints can be typed.
- **`--project <folder>`** runs the command as if from that folder. In the folder of one project it acts on that project, and in the root of several on all of them, as `dotnet package list --project` takes a project or a solution. That is what `--workspace` does today, and its name says it only for the second.
- **`project migrate`, not `project convert`:** in .NET `project convert` turns a lone file into a project. `sharp convert` stays the one command that turns PHP into PHP#.

### Depends on

None changes.

## Related work

Decisions: none.

Designs:

- `packages-in-other-languages/design.md`: its `--crate`, `--go` and `--conda` become the names before the package.
- `an-app-uses-packages-from-npm/design.md`: `npm:`.
- `a-program-opens-pages-in-chrome/design.md`: `sharp package add sharp/browser`.

Other projects: each that calls one of the fourteen, in its scripts and its CI, changes the word.

## Overlaps

None.

## Verification

- `sharp/mago/tests/sharp_command.rs`: each new form runs, and each old command, option and package name exits 2 with the new one in its text. `watch test` names `sharp test`.
- `sharp --help` prints the list of `### API`.

## Done when

- `git grep -nE 'sharp (add|remove|list) package|sharp (update|why|init)\b|sharp new key|build --watch|debug list-files'` finds only the table of old forms and its test.
- An empty project takes `sharp package add psr/log`, `package list`, `package why psr/log`, `package update` and `package remove psr/log`, in that order, each with exit 0.

## Revisions

- 5: `sharp format` applies fixes, and .NET's own `@` is named.
- 3: every command's options are listed, from the program's own help. Each old form names the new one, options and `psr/log:^3` too. `watch run` works, and `extension` is a part of its own.
- 2: `debug` and `auth` are reviewed, `project migrate` replaces `project convert`, a package keeps its registry in every command, each change stands in the user's part, and the hint about npm is gone.
- 1: first version.
