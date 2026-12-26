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

- `commands.md` holds every command and option, each beside Bun's own.

## Related requests

- **12-25:** "the goal is to make the CORRECT way to do shit the ONLY way in php# & reduce agentic mistakes." So `sharp` takes none of Bun's second names, such as `bun i` and `bun a`, and each old form is refused and names the new one.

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
2. The commands were copied from .NET's command line, and those .NET lacks, such as `why`, were each named alone.

**Root cause:** `sharp/mago/Precedent.md` says "The commands: the .NET CLI". PHP# reads as C#, so the tool took C#'s command line too. .NET has no lock file by default, no word for a task, and one registry.
**Also causes:** `--npm` and `--crate` at the end of a command, in two other designs.
**Proof:** `bun --help` of 1.5.0 and the commands of 0.24.215, side by side in `commands.md`.
**Decided by:** the language owner.

## Why

An agent's first guess is right, because it already types these words every day.

## Goal

"make the CORRECT way to do shit the ONLY way in php#"

## Current state

The commands are .NET's, in the order of its older versions.

## Solution

Each command that Bun has takes Bun's form. A command or an option that Bun lacks keeps what it does, and follows Bun's shape. It ships after `php-leaves-the-compiler/design.md`, so `build` gets its new meaning and its new words once.

## Ways

| | Bun's words, every command kept | Bun's words, and `watch`, `task`, `publish` folded | A second name for each command |
| --- | --- | --- | --- |
| "use BUN as a precedent, not dotnet" | no: Bun has no `watch`, `task`, or `publish` that builds | yes | no |
| "a typical order" for every command | yes | yes | no: two orders stay |
| "the CORRECT way to do shit the ONLY way" | no: `run --watch` and `watch` | yes | no |
| everything a developer does today | yes | yes | yes |



## User's perspective

- **They can** type what they type in a Bun project.
- **Stays as it is:** `init`, `update`, `why`, `test`, `convert`, `show`, `rename`, `move`, `debug`, `completions` and `help`.
- **Changes,** also in scripts and CI, and each old form stops with the new one in its error: each `-` line of `commands.md`.
- **They lose** nothing they can do. `debug cst` prints a tree alone: `sharp fmt` fixes code, and `sharp check` reports errors.

## UX

```text
$ sharp add package psr/log
error: `sharp add package` is `sharp add`. Run `sharp add psr/log`.

$ sharp add npm:react-day-picker
Added react-day-picker ^9 to sharp.toml.
Installed 1 package.

$ sharp build app/Till.sharp
error: `sharp build` takes no files. Run `sharp check app/Till.sharp`.

$ sharp build --production
error: `sharp build` has one kind of build, and it is the one to ship. Leave out `--production`.
```

He asked for the order, the review and Bun. Each new form is new to him.

UX.md: the sections of these commands take the new forms, and nothing else in them changes.

## Architecture

```text
sharp <verb> [options] [<what it acts on>]    add, install, run, test, build, check, fmt      bun add, bun test
sharp <family> <verb>                         migrate create, key generate, debug outline     bun pm migrate
      <registry>:<name>@<version>             npm:zod@4                                       bun add npm:nanoid
```

The arguments stand in `sharp/mago/src/commands/`. One table there holds each form that is gone, old to new. The argument reader asks it for a command, an option or a package's name that it can't read, and prints the new form. A package's name with a `/` before its `:` is Composer's old form, because no registry's name holds a `/`.

**`sharp run <name>` runs a task or a file,** as `bun run <file or script>` does. A task's name goes first, and `./seed` is always a file. `sharp run` alone starts the app, so `sharp run --help` lists the tasks under the options, where `bun run` lists the scripts. `--watch`, `--port`, `--hostname` and `--no-build` belong to an app or a file, and with a task they are refused.

**An option stands before or after its command,** as in `bun --watch run`, so both orders that developers type are the one command.

**`sharp check` checks, and `sharp build` writes the app.** Today `sharp build <file>` checks that file and compiles nothing, so one word does two things. Bun has a word for each.

**`sharp build` writes one executable, and that is what ships.** `php-leaves-the-compiler/design.md` makes it so: with no engine, no runtime reads a folder, and `publish` would write the same file again. What `publish` adds there moves into `build`: the links `bin/shop` and `bin/php`, and the image with `--image`. In Bun this is `bun compile`, and `sharp compile` is refused and names `sharp build`.

The five questions:

1. Yes, Bun's. The deviations are under `### Precedent`.
2. Yes. The line in `Precedent.md` names Bun.
3. A command needs what it does, and the thing it acts on.
4. Yes.
5. Yes. `watch` goes, because it is `run` with an option, and `publish`, because `build` writes what ships. `task` goes, because `run` runs it.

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
+   - Deviation: none of Bun's second names, such as `bun i` <- one way to do each thing. `-t` stays, because it is the short letter of `--test-name-pattern` and not a second option.
+   - Deviation: `sharp build` writes the executable, which is `bun compile` <- PHP# has no bundle, so one word is enough.
+   - Deviation: `sharp init` takes the folder's `composer.json`, and starts no empty project <- a project is a web or a console one, so `sharp create` asks which.
+   - Deviation: `sharp run` takes `--hostname` <- a Bun app picks its host in its code, and a PHP# app gets it from outside.
+   - Deviation: `install --skip-lockfile-check` <- it installs a lock that no longer fits, which Bun can't.
+   - Deviation: `sharp run` alone starts the app, and `sharp run --help` lists the tasks <- a project has one app, which Bun's has to name.
+   - Deviation: `sharp test` runs the tests an edit reaches, and `--all` runs every one <- Bun runs all, and `--changed` asks git.
+   - Deviation: `sharp fmt` applies the fixes too, which is `bun lint --fix` <- PHP# has no linter beside its build.
+   - Deviation: `build --image` and its options <- Bun builds no image.
+   - Deviation: `convert`, `show`, `rename`, `move`, `debug`, `migrate` and `key generate` <- Bun has none of these. `migrate` and `migrate create` are the words of the TypeScript tools for a database's tables. `login` and `logout` are words Bun reserves.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

[commands.md](commands.md) holds every command and option of the first line, today's and the new one, beside Bun's own.

### Depends on

None changes.

## Related work

Decisions: none.

`php-leaves-the-compiler/design.md` ships first. Its `sharp publish`, which the language owner approved, becomes `sharp build` here.

Designs that name these commands take the new words:

- `an-app-uses-packages-from-npm/design.md`: `sharp add npm:react-day-picker`.
- `packages-in-other-languages/design.md`: its `--crate`, `--go` and `--conda` become the names before the package.
- `a-program-opens-web-pages/design.md`: `sharp add sharp/browser`.

Other projects: each that calls a changed command, in its scripts and its CI, changes the word.

## Overlaps

`sharp publish` is free once this ships. In Bun that word sends a package to its registry, and PHP# has no registry of its own yet.

## Verification

- `sharp/mago/tests/sharp_command.rs`: each new form runs, and each old command, option and package name exits 2 with the new one in its text.
- `sharp --help` prints the list of `commands.md`.

## Done when

- `git grep -nE 'sharp (add|remove|list) package|sharp (restore|new|watch|task|format|publish|auth|migrations|database)\b|--container|--urls|--verify-no-changes'` finds only the table of old forms and its test.
- An empty project takes `sharp add psr/log`, `list`, `outdated`, `audit`, `why psr/log`, `update`, `install --frozen-lockfile` and `remove psr/log`, in that order, each with exit 0.
- A project with a task `seed` runs it with `sharp run seed`, and `sharp run --help` lists it.

## Revisions

- 4: The six commands that two fresh agents guessed otherwise take the guessed word: `build --image`, `--watch` before the command, `-t`, `migrate create`, `migrate` and `init`.
- 2: `build` writes the executable that ships, so `publish` and `--production` go. Every form that Bun lacks is named as a deviation. `key generate` prints the key. `--skip-lockfile-check` keeps `restore --frozen`. Three ways stand side by side.
- 1: Bun is the Precedent. The design `every-command-names-its-thing-first`, which copied .NET 10, is refused.
