# A PHP# program that builds holds no mistake the compiler knows of

## Request

The language owner, 12-17:

> by default I do NOT want our language to have warnings - we should be strict, make the calls & just leave the correct way no nuance

- **A warning** is an issue the compiler prints while the build still passes. The checker has three such levels: warning, help and note. All three go for PHP# code.
- **"Make the calls":** each check ends as an error, or it is gone. `Which checks stay` holds each call.

> but 3rd party code might want to add MORE chekcs on top.

- An extension's check keeps the level its author chose. That part exists, and stays.

## Related requests

None found on the Board.

## Problem

An agent writes a method `TextOf` and `bill?.note() ?? ""` on a `Bill` that is never null. PHP# 0.24.154 prints three warnings and exits 0. The agent sees a passed build and goes on, and the next agent copies the code. PHP#'s own library held 25 such places, and a project of about 3,400 PHP# files holds 36.

## Why

Whoever reads PHP# code finds one way to write it, and a passed build leaves nothing to correct.

## Goal

"just leave the correct way no nuance"

## Current state

`sharp build` prints warnings and passes. `docs/spec.md` says "compiles, and warns" for a `?` that can't matter, and calls a name in the wrong case a warning.

## Root cause

1. A developer built an app with a method `TextOf` and `bill?.note() ?? ""` on a `Bill` that is never null. `sharp build` printed `method-name-case`, `redundant-nullsafe-operator` and `redundant-null-coalesce` as warnings, and exited 0.
2. Each check picks one of the checker's four levels, and a build fails only on an error. PHP# kept that from the checker it is built on, and `docs/spec.md` says such code "warns" and compiles.

**Root cause:** a check of PHP# code chooses its own level. Nothing of PHP#'s says that each one fails the build.
**Also causes:** nothing found on the Board.
**Proof:** the same app on the same host. Without the one rule: three warnings, exit 0. With it: three errors, exit 1.
**Decided by:** PHP#'s orchestrator, from the language owner's words above

## Solution

Every check of PHP# code is a compile error. A check that flags correct code is gone.

## Ways

| | CURRENT | One rule for every issue of a PHP# file | Each check gets the level error by hand | The build fails on a warning |
| --- | --- | --- | --- | --- |
| "I do NOT want our language to have warnings" | no | yes | yes | yes |
| "just leave the correct way no nuance" | no | yes | yes | no |
| "3rd party code might want to add MORE chekcs on top" | yes | yes | yes | no |
| a check written later can't warn | no | yes | no | yes |
| the errors say what to write, and `sharp build` fixes what it fixes today | yes | yes | yes | yes |

- **CURRENT:** the run above.
- **By hand:** plain PHP shares the checks and keeps its levels. 43 checks were triggered with PHP# code, and more places exist that no line reached.
- **Fails on a warning:** it would still print "warning", for an extension's advice too. This follows from what the setting compares, and was not run.

## User's perspective

- **They can** trust a passed build.
- **They no longer** read a list of warnings and decide which ones matter.
- **Stays:** each message, its help, and every fix `sharp build` applies. Plain PHP files and extensions keep their levels.
- **They give up** nothing they typed. A project with warnings corrects them when it updates, and the release notes list which. The project of 3,400 files has 36.

## UX

An agent writes the app from the Problem and builds it:

```diff title="sharp build"
- warning[method-name-case]: Method name `TextOf` should be in camel case.
+ error[method-name-case]: Method name `TextOf` should be in camel case.
```

The two others change the same way, and the build exits 1. The agent writes what each help says, and builds again.

The language owner asked for this change in the Request.

```diff title="sharp/mago/UX.md, Build a project"
- A type error prints the file, the line of code with a mark under each wrong part, and what was expected, and exits 1.
+ Each mistake it knows of prints the file, the line of code with a mark under each wrong part, and what to write, and exits 1. It prints no warning of its own.
```

## Architecture

```diff title="sharp build, from a check to the report"
  a check finds an issue, with a level             <- shared with plain PHP
  drop_follow_on_issues                            <- as today
+ refuse_sharp_issues, in crates/semantics
+   an extension's issue: as it is
+   an issue in a plain PHP file: as it is
+   a check that is gone: dropped
+   every other issue in a PHP# file: an error
  the report, and the exit code
```

**The fault today:** the level belongs to each check, though only the language can say what fails a PHP# build. The rule now stands in one place, which every issue passes on its way to the report. Builds and watches both read their issues behind it.

### Which checks stay

43 checks were triggered with one line of PHP# each. They end so:

- **Errors, 37:** names, `?` and tests that can't matter, `match` arms that never run, values that may not fit, code that does nothing, and code its package marks `@deprecated`. The deprecation error shows the package's own text.
- **Gone, 6,** because correct code triggers each one, or another error covers it:
  - `rejected-nullable-parameter`: the library's `Expect.require` exists to refuse null.
  - `avoid-catching-error`: the library's container catches an error to throw it again.
  - `unused-template-parameter`: a type parameter may only tell two types apart.
  - `condition-is-too-complex`: it reports a limit of the checker.
  - `possibly-undefined-string-array-index`: an error already refuses the line.
  - The advice to write a struct for a tuple of more than four.

Two rules keep correct code free of errors:

- **A test of a named constant isn't flagged,** as in `Billing.TRIAL_DAYS > 7 ? 3 : 1`. A constant is a setting, and the code has to be right for each value somebody gives it. A test of a literal, as `if (true)`, is an error.
- **A law may state what always holds,** because its proof judges it. The twelve checks that say a test has one result don't run there, but for a type that can never match.

### Breadboard

None.

### The five questions

1. **One Precedent?** The Go compiler, which has errors and no warnings.
2. **For the whole Module?** Yes. How an error reads stays Rust's. Go decides only that there is one level.
3. **What does the work need?** One fact for each check: PHP# has it, or it hasn't. No level.
4. **Does today's Architecture support it?** It gives each check a level, and plain PHP needs that. So the language's rule goes behind the checks.
5. **One simple call?** Yes: `sharp build`.

Data and files: none.

### Decisions

A new one, `no-warnings`, in `docs/decisions/`, under the next free number:

> PHP# has no warnings. A check of PHP# code is a compile error, or it doesn't exist. So a new check has to be right each time it fires, and one that needs a person to judge is no part of the language. An extension adds advice of its own, at the level it chooses. A setting that picks what fails a build was refused, because two projects would then speak two languages.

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
 - A PHP# developer can see the line of code each error is about.
+- A PHP# developer can trust that a program that builds holds no mistake the compiler knows of.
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
 - A PHP# developer can have the tests an edit can reach run again after each save, or only checked and compiled.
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
 - A PHP# developer can read how a part of the language works, with no network.
 - A PHP# developer can see which part of the guide explains a build error.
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
+ - Which mistakes stop a build: the Go compiler. It has errors and no warnings.
```

### API

```diff
  - The commands `sharp --help` lists.
    `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

- The engine, libexec/sharp/php-http, which runs programs, tests and Composer.
- The standard library, sharp/composer/library, which ships beside sharp.
- Composer, libexec/sharp/composer.phar, which resolves and installs packages.
- Lean, which PHP#'s build puts into sharp, and which proves a project's laws on every build.

## Related work

Decisions: none on levels.

Designs: none.

Other projects: none.

## Overlaps

None.

## Verification

1. The command tests build the app of the Problem and get three errors and exit 1. An extension's warning stays a warning, and so does an issue in a plain PHP file.
2. One line of PHP# for each of the 43 checks: 37 errors, and nothing for the 6.
3. `sharp/bin/spec` accepts `docs/spec.md`, whose sections 11, 13, 14.4, 19, 23 and 24 no longer say that code warns.
4. `sharp build` in `sharp/composer`, and in a new web and a new console project, prints no issue.

## Done when

- `sharp build` exits 1 on the app of the Problem and names each of the three.
- No check of PHP# code gives a warning, and `docs/spec.md` names none.
- The release notes list each code with its count on the large project.

## Revisions

- 1: the first.
