# A PHP# package lists a file that differs for each system

## Request

The language owner, 12-25, on a library that drives Chrome:

> ## **Packages for one platform**
> [...]
> this is a separate task
>
> separate work goes in separate threads
> (one thread = one task)

- This design holds that alone.

> why aren't the 3 other tasks defined?

- This is one of the three.

## Related requests

- **12-24:** "we'd implement a second package system??" So this is a table of `sharp.toml`, in the same lock, with the same commands.
- **12-23:** "we want it to work & cover the main cases". Packages in C, C++, Rust and Go are `packages-in-other-languages/design.md`, and use this table as every other package does.

## Problem

A developer writes a package around a program made for each system, such as a barcode scanner's driver. The driver is published as two packages, one for Linux and one for macOS. `sharp.toml` lists a package for every system or for none, so theirs installs on one.

They try pixi's table, and I ran it on 0.24.191. A `sharp.toml` with only `[target.osx-arm64.dependencies]` prints "Composer could not find a composer.json file".

### Cause

1. A developer lists a package made for Linux under `[target.linux-64.dependencies]`, as in pixi, and `sharp` 0.24.202 answers "sharp.toml has no `target`".
2. `sharp.toml` copies pixi's tables, and its design took only the tables that hold for every system.

**Root cause:** the design of `sharp.toml` left pixi's `target` table out, and nobody wrote down why.
**Also causes:** nothing found on the Board or in other designs.
**Proof:** the run above, and the list of tables in its message.
**Decided by:** the language owner, who ordered the table.

## Why

A team on Macs deploys to Linux. Both need the same package from the same `sharp.toml`.

## Goal

"full stack apps on php# natively"

## Current state

`[dependencies]` holds for every system.

## Solution

`sharp.toml` takes `[target.<platform>.dependencies]`. `sharp.lock` holds the packages of every platform, and each machine installs its own.

## User's perspective

- **They can** list a package for one system, and use one lock on all of them.
- **Stays:** every `sharp.toml` and `sharp.lock` of today, unchanged.
- **They give up** nothing.

## UX

The package from the Problem:

```toml title="sharp.toml"
[target.linux-64.dependencies]
"acme/scanner-linux" = "^2.0"

[target.osx-arm64.dependencies]
"acme/scanner-mac" = "^2.0"
```

1. They run `sharp restore` on the Mac. It prints "Locked 2 packages in sharp.lock." and "Installed 1 package."
2. They commit `sharp.lock`. On Linux, `sharp restore --locked` prints "Installed 1 package.", and the lock stays the same file.
3. They write `[target.linux64.dependencies]` by mistake, and it stops:

```text
error: sharp.toml's [target.linux64] is no platform. It takes: linux-64, linux-aarch64, osx-arm64, linux, osx.
```

```diff title="sharp/mago/UX.md, Install the packages"
+Sees: a package listed for another platform is locked and not installed, so the two numbers differ.
+Sees: a table for a platform PHP# has no release for prints the platforms it takes, and exits 1.
```

He ordered the table. Both lines are what pixi's table needs to be understood, and are new to him.

## Architecture

```diff
  sharp.toml ─▶ crates/database   reads [dependencies]
+                                 and [target.<platform>.dependencies]
              ─▶ crates/packages  solves once
+                                 solves once for each platform a table names, and once for the rest
              ─▶ sharp.lock       each package once, with its address and hash
+                                 and which platforms take it
              ─▶ install          every package of the lock
+                                 those of this machine's platform
```

- **A platform's list is `[dependencies]` with its own table on top.** The table wins for a name both hold, as in pixi.
- **A package is written once in the lock** when all platforms pin it alike. A name that differs is there twice, told apart by its address, as two versions in a workspace are today.
- **A published package keeps its tables,** so `acme/scanner` brings the right driver to the app that lists it.
- **An image gets its own.** `sharp publish --container` for `linux/amd64` on a Mac installs `linux-64`'s packages into the image.
- **Its cost:** a project without the table solves once, as today. With it, one more solve for each platform, from the same downloaded lists.

The five questions:

1. Yes, pixi, as the rest of `sharp.toml`.
2. Yes. No other Module changes.
3. Which platforms take a package. `sharp.toml` says it, and `sharp.lock` keeps the answer.
4. Yes. The lock already holds several environments, and a name twice.
5. Yes. No command is added.

Decision: none, since `sharp.toml` copies pixi already.

## sharp, `sharp/mago`

### Capabilities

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
+- A PHP# developer can list a package for one platform alone. (not built)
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

Pixi, for `[target.<selector>.dependencies]`.

Deviations:

- A selector is a platform PHP# has a release for, `linux` or `osx`. Pixi also takes patterns and platforms a project names itself, for graphics cards.
- A selector that fits no platform is an error, where pixi warns. A line that never takes effect is a mistake.
- `[target.<platform>.constraints]`, `.tasks` and `.activation` are left out, and stop as any unknown table does.

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
```

```diff title="sharp.toml"
  [dependencies]
  [feature.<name>.dependencies]
+ [target.<platform>.dependencies]
+ [feature.<name>.target.<platform>.dependencies]
```

`sharp add package <name> --platform linux-64` and `sharp remove package <name> --platform linux-64` write the table, as pixi's `--platform` does. `sharp list package` shows this machine's packages.

```diff title="sharp.lock"
  environments:
    default:
      packages:
      - composer: psr/log
+     platforms:
+       linux-64: [{composer: acme/scanner-linux}]
+       osx-arm64: [{composer: acme/scanner-mac}]
```

A lock with `platforms` is `version: 2`, so an older `sharp` says "Update sharp." Every other lock stays `version: 1`.

### Depends on

unchanged

## Related work

Decisions: none on packages.

Designs: `packages-in-other-languages/design.md` adds sources to the same table.

## Overlaps

none

## Verification

- **Tables:** a test for each selector, a name in both tables, a feature's table, and each refusal with its text.
- **Lock:** the same `sharp.toml` locked on Linux and on macOS gives the same bytes. The lock of a project without the table is byte for byte what the release before wrote.
- **Install:** a changed archive of this platform is refused by its hash, and one of another platform is never downloaded once locked.

## Done when

- The `sharp.toml` of `## UX`, with two packages that each hold a program for one system, restores on Linux and on macOS from one `sharp.lock`. On each, only that system's package is in `vendor`, and its program prints its version.
- `sharp publish --container` for `linux/amd64` on a Mac gives an image that holds the Linux one alone.
- A package that has the two tables, listed by a second project, brings that project the right one on both.

## Revisions

- 1: the first.
- 2: each table lists a package made for its system. A zip file with no name, version or dependencies of its own is no package.
