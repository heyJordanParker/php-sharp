# A build does the work of its edit

## Request

The language owner, 12-27, on four ideas an agent took from a small compiler that builds 4,000 methods in 0.8 seconds:

> nice, seems a little tame, tho?
> I want ambitious stuff. I want you to question our core architecture and core ideas. I want to get 100x faster than we are now. Rust is not the be all end all.
>
> Heck, we don’t even need to use rust. Focus on the results

- **"question our core architecture":** the form in which the compiler holds a program changes.
- **"100x faster than we are now":** in processor time, a save gets 56 times faster on a Mac and 93 on Linux, and a build that leaves a program to run about 140. A Mac needs 21 ms to list the files.
- **"we don't even need to use rust":** the rules move to PHP#. The files, the tables and the generator stay in Rust.

How fast a finished program runs has a design of its own.

## Related requests

- 11-20: "THE GOAL IS RAW FUCKING SPEED. We want INSTANT compilation. Not by skipping shit. Not by cahcing shit. By being fucking fast."
- 11-25, on a server or answers kept between runs: "goddamn fuckign copign & hacking."
- 12-12, on a save that checks every file: "yes, this shoudl be incremental. if it's not it's abug."
- 12-23: "it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something"
- 12-24, on a save's memory: "our goal is rust memory usage; under 100MB for sure"
- 12-24, on the first build of a large project: "3s max"
- 12-26: "I want to time everything in processor seconds, not clock seconds."
- 12-26, on laws: "REMOVING our laws?" Every law stays proven.
- 12-27: "How do we develop php# IN php#?"

## Problem

An agent changes one method in a project of 5,853 files, and waits 1.08 s before it knows whether the change is right. Every agent does so after every edit, all day. A fresh checkout and every CI run wait for a first build as well.

## Why

An agent that knows at once asks after every edit, so each mistake is found one line old.

## Goal

"Absurdly fast compilation, laws, and checking".

## Current state

`sharp build` prints every error of the project after each save, in 1.08 s with 817 MB held. A first build takes 336 processor seconds, 135.5 of them for laws. A native build of 4,000 small methods takes 21 s.

## Root cause

1. An agent changes one method and waits 1.08 s, for 8.7 billion instructions.
2. On the standard library's methods, a check over flat tables runs 11,268 instructions a method, and today's 895,000. Hashing, allocating and copying take 60% of those.

**Root cause:** we took Mago's form of a program, in which every type, name and answer is an object that is built, compared by content, encoded to disk and built again. Each pass walks it for itself.
**Also causes:** a save's 817 MB, a first build's 2 GB, and a native build in which LLVM optimizes every method each time.
**Proof:** [spike-checker.md](spike-checker.md). On 2,137 planted mistakes both report 2,037 lines, and the flat one misses 117.
**Decided by:** the PHP# orchestrator.

## Solution

The compiler holds a project as rows of numbers in one file, and reads that file as it lies on disk. One walk over a changed method gives its errors, its uses and its machine code. Its rules are PHP#.

## Ways

`CURRENT` is today's compiler. **A** is the design of the save that came before, with a solver for laws. **C** is the Solution, and **B** is C with its rules in Rust.

| What he wants | CURRENT | A | B | C |
|---|:---:|:---:|:---:|:---:|
| "INSTANT compilation" after every edit | no | no | yes | yes |
| "100x faster than we are now", with nothing left but the edit's own work | no | no | yes | yes |
| "3s max" for a first build, laws included | no | no | yes | yes |
| "under 100MB for sure" for a save | no | yes | yes | yes |
| "this shoudl be incremental" | no | yes | yes | yes |
| "Not by cahcing shit", and as today "FULL coverage", every law and check, and the speed of a published program | yes | yes | yes | yes |
| "develop php# IN php#" | no | no | no | yes |

- **A:** a save takes 0.14 s, and a first build 57 processor seconds beside the laws.
- **B:** writes the same 94,000 lines again, in a language they would leave later.
- **C:** its times come from [spike-checker.md](spike-checker.md), [spike-language.md](spike-language.md) and [spike-laws.md](spike-laws.md). A first build's 2.4 processor seconds are their sum, and no run has shown it whole.

## User's perspective

- An agent has every error of the project about 35 ms after it saves on a Mac, and 21 on Linux. A fresh checkout builds in under 3 processor seconds.
- Whoever builds PHP# writes a rule as a user writes a check, in PHP#.
- A program built by `sharp run` or `sharp test` may run up to a third slower than LLVM's, as a first test of calls and additions shows. `sharp publish` keeps LLVM, so a published program is as fast as today.

## UX

An agent renames a parameter in a class that 40 files use, and runs `sharp build`. It sees every error of the project, with today's text and exit code, about 30 times sooner.

Every command, option and output stays. `UX.md`: none.

## Architecture

Today each box is a pass of its own over objects, and the store between them is encoded and decoded. Once it ships, all of them read one file of rows:

```mermaid
flowchart TB
  read["Reader: a changed file becomes rows (was a tree of objects)"] --> rows["Tables: the project as rows in one file (new, was an encoded store)"]
  walk["Rules, in PHP#: one walk over a changed method (was Rust, and one walk for each pass)"] <--> rows
  walk --> gen["Generator: machine code in one pass (new)"]
  gen --> rows
  walk -->|for publish alone| llvm["LLVM (was every build)"]
  own["A project's own checks, compiled (was a PHP engine)"] --> rows
  prover["Prover: asks Z3 (was Lean)"] <--> rows
```

### The parts

Rust holds what touches the disk, the processor and the operating system. PHP# holds what the language means, in `sharp/mago/rules`, on `Sharp.Analysis`, the API a project's own check has. The release before compiles it. No check is added that refuses an agent something.

[parts.md](parts.md) says how each part works. [breadboard.md](breadboard.md) names every part, and cuts the work into six releases, none with less than the one before.

### The five questions

1. **One Precedent?** Zig's compiler: numbered rows in arrays, dependencies by declaration, its own generator for development with LLVM for a release, and a compiler written in its own language. Deviation: the rows lie in a file, because the language owner refused a server.
2. **For the whole Module?** Yes. It replaces salsa, which `Precedent.md` names for what a save works out again.
3. **What does the work need?** The text of the changed files, the declarations they name, and who uses a changed one.
4. **Does today's Architecture support it?** No. It holds a program as objects, so that form changes.
5. **One simple call?** Yes. A rule asks the program one question at a time, with the same calls a project's check uses.

### Data and files

The store in `.sharp`, the object model and the old checker go, as [parts.md](parts.md) lists. No user's data stands in them.

### Decisions

[decisions.md](decisions.md) holds the text of 112, a program is numbered rows, 113, the rules are PHP#, and 114, only a published program is optimized. 112 replaces the store of 104 and 105.

## sharp, `sharp/mago`

### Capabilities

No line changes. Compiling a project gets faster, once and after each save.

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
+ - How a program is held, checked and compiled: Zig's compiler.
+   - Deviation: the rows lie in a file, because no process stays alive.
- - What a save works out again: rust-analyzer's salsa. Each answer is worked out once per change and shared, and installed packages are durable inputs, checked again only when the installed set changes.
```

### API

```diff
  - The commands `sharp --help` lists.
    `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

```diff
  - The standard library, sharp/composer/library, which ships beside sharp.
  - Composer, libexec/sharp/composer.phar, which resolves and installs packages.
+ - sharp/runtime, which the compiled rules and checks link.
+ - The release of sharp before it, which compiles the rules.
```

## The standard library, `sharp/composer/library/Sharp`

### Capabilities

none. A check can ask what it asks today.

### Precedent

.NET's base class library and `System.Reflection`, unchanged.

### API

Every call a project's check has stays, and reads rows in place. What only carries a program to another process goes.

### Depends on

`sharp/mago/crates/tables`, whose rows it reads.

## Related work

Decisions:

- `docs/decisions/057-laws-and-lean-files.md` and `docs/decisions/103-a-check-reads-the-app.md` stand.
- `docs/decisions/109-the-law-checker-ships-ready.md` goes with Lean.

Designs, each on a branch of its own until it is built:

- `a-save-reads-what-the-edit-reaches` is replaced. The first release meets its limits, and its store would be thrown away.
- `laws-are-proven-by-a-solver` stands. This design builds its questions from rows.
- `php-leaves-the-compiler` stands, and comes before the second slice, because the rules are native code.

Other projects: none.

## Overlaps

- What a method means stood in the checker and the native front. The rules own it.
- Whether a file changed stood in `inputs.json` and `compiled.bin`. The tables own it.

## Verification

[verification.md](verification.md) has six checks. The two at the core: every planted mistake gives today's line and code, and a save's rows equal a first build's.

## Done when

On the `sharp` that CI built, with `php benchmark/speed.php <sharp> --project <the frozen project>`, the median of 5, in processor time:

1. A save inside a method of the most used class, with the project's own checks, takes at most 0.05 s on a Mac and 0.03 on Linux, and holds under 100 MB.
2. A first build with every law takes at most 3 processor seconds.
3. A build of 4,000 small methods into a program takes at most 0.2 processor seconds. Today: 21.
4. `sharp publish` gives a program that runs as fast as the release before.
5. `sharp/mago/crates/analyzer` is gone.

## Revisions

1. The first.
