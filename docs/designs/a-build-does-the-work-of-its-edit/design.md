# A build does the work of its edit

## Request

The language owner, 12-27, on four ideas an agent took from a small, fast compiler:

> nice, seems a little tame, tho?
> I want ambitious stuff. I want you to question our core architecture and core ideas. I want to get 100x faster than we are now. Rust is not the be all end all.
>
> Heck, we don’t even need to use rust. Focus on the results

- **"100x faster than we are now":** in processor time, a save inside a method on a Mac, a first build and a build that runs get over 100 times faster. A save that changes a declaration gets about 70, and one on Linux 75.
- **"we don't even need to use rust":** the rules move to PHP#. What maps files, writes machine code or calls Z3 and LLVM works on raw memory, which PHP# can't touch, so it stays in Rust.

A finished program's speed has a design of its own.

## Related requests

- 11-20: "THE GOAL IS RAW FUCKING SPEED. We want INSTANT compilation. Not by skipping shit. Not by cahcing shit. By being fucking fast."
- 11-25, on a server or answers kept between runs: "goddamn fuckign copign & hacking." 12-12, on a save that checks every file: "yes, this shoudl be incremental. if it's not it's abug." So a first build uses nothing kept, and a save keeps what it didn't touch.
- 12-23: "less than .3 seconds for FULL coverage of any issue & instant feedback"
- 12-24, on a save's memory: "our goal is rust memory usage; under 100MB for sure"
- 12-24, on the first build of a large project: "3s max"
- 12-26: "I want to time everything in processor seconds, not clock seconds."
- 12-26: "REMOVING our laws?" 12-27: "How do we develop php# IN php#?"

## Problem

An agent changes one method in a project of 5,853 files, and waits 1.08 s of processor time to know whether it is right. A fresh checkout and every CI run wait for a first build.

## Why

An agent that knows at once finds each mistake one line old.

## Goal

"Absurdly fast compilation, laws, and checking".

## Current state

`sharp build` prints every error of the project after each save, in 1.08 s with 817 MB held. A first build takes 336 processor seconds, 135.5 of them for laws. A native build of 4,000 small methods takes 21 s.

## Root cause

1. The agent's save runs 8.7 billion instructions.
2. On the standard library, a check over flat tables runs 11,268 instructions a method, and today's 895,000. Hashing, allocating and copying are 60%.

**Root cause:** we took Mago's form of a program: every type, name and answer is an object that is built, compared by content, encoded to disk and built again, and each pass walks it for itself.
**Also causes:** a save's 817 MB, a first build's 2 GB, and a native build in which LLVM optimizes every method each time.
**Proof:** [spike-checker.md](spike-checker.md). With 22 of today's 411 error codes, the flat check reports 2,037 of today's 2,154 lines on 2,137 planted mistakes. The other 117 need the codes it lacks.
**Decided by:** the PHP# orchestrator.

## Solution

The compiler holds a project as rows of numbers in one file, and reads that file as it lies on disk. One walk over a changed method gives its errors, its uses and its machine code. Its rules are PHP#, and an old rule goes only once the new one reports every line it reported.

## Ways

`CURRENT` is today's compiler. **A** is the design of the save before this one, with a solver for laws. **C** is the Solution, and **B** is C with its rules in Rust.

| What he wants | CURRENT | A | B | C |
|---|:---:|:---:|:---:|:---:|
| "INSTANT compilation" and "100x faster than we are now", for a save on a Mac | no | no | yes | yes |
| "3s max" for a first build, laws included | no | no | yes | yes |
| "under 100MB for sure" and "incremental" for a save | no | yes | yes | yes |
| "Not by cahcing shit", and as today "FULL coverage", every law and check, and the speed of a published program | yes | yes | yes | yes |
| "develop php# IN php#" | no | no | no | yes |

- **A:** a save takes 0.14 s, and a first build 57 processor seconds beside its laws.
- **B against C:** a walk in PHP# takes twice the instructions of C++, at most 0.1 s of a first build, as [spike-language.md](spike-language.md) shows. B would write 94,000 lines that move to PHP# later.
- **Save:** 5.7 of its 8 ms ran, on the Mac of the 1.08 s ([spike-save.md](spike-save.md)).
- **First build:** 1.7 of its 3 processor seconds ran. The rules not yet written have the rest ([spike-checker.md](spike-checker.md)).

## User's perspective

- After a save, an agent has every error of the project for about 8 ms of processor time on a Mac, and 14 on Linux. A fresh checkout builds in under 3 processor seconds.
- Tests and `sharp run` get faster: 30 million calls take 47 ms from the generator and 240 in the engine that runs them today. LLVM's code takes 35, and `sharp publish` keeps LLVM.

## UX

An agent changes a method of the most used class, and runs `sharp build`. It gets every error of the project, with today's text and exit code, for a hundredth of the work.

Every output stays. `UX.md`: none.

## Architecture

Today each box is a pass over objects. Then all read one file of rows:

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

The crate `tables` alone writes both kinds of file, `.sharp/project.tables` for the project and one in sharp's cache for each installed set of packages. Two builds of a project append in turn, behind one lock, and the second looks at its files again first.

The rules stand in `sharp/mago/rules`, on `Sharp.Analysis`, the API a project's own check has, and the release before compiles them. No new check refuses an agent something. [parts.md](parts.md) explains each part, and [breadboard.md](breadboard.md) the six releases, none with less than the one before.

### The five questions

1. **One Precedent?** Zig's compiler: numbered rows, dependencies by declaration, its own generator with LLVM for a release, and a compiler in its own language. Two deviations: the rows lie in a file, because the language owner refused a server, and what works on raw memory is Rust.
2. **For the whole Module?** Yes. It replaces salsa, which `Precedent.md` names for what a save works out again.
3. **What does the work need?** The text of the changed files, the declarations they name, and who uses a changed one.
4. **Does today's Architecture support it?** No, so the form in which it holds a program changes.
5. **One simple call?** Yes. A rule asks the program one question at a time, with the same calls a project's check uses.

### Data, files and decisions

The store in `.sharp`, the object model and the old checker go, as [parts.md](parts.md) lists. [decisions.md](decisions.md) holds the text of 112, a program is numbered rows, 113, the rules are PHP#, and 114, only a published program is optimized.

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

Every call a project's check makes stays, `new Worker(new Extension(...)).run()` included, and reads rows in place. Only the compiler calls what goes:

```diff
- Hosts.load, Hosts.declarer, Hosts.handle
```

### Depends on

`sharp/mago/crates/tables`, whose rows it reads.

## Related work

Decisions:

`docs/decisions/057-laws-and-lean-files.md` and `docs/decisions/103-a-check-reads-the-app.md` stand. `docs/decisions/109-the-law-checker-ships-ready.md` goes with Lean.

Designs, each on its own branch:

- `a-save-reads-what-the-edit-reaches` is replaced, because its store would be thrown away.
- `laws-are-proven-by-a-solver` waits for the language owner's yes. If he refuses it, Lean's 135.5 processor seconds stay in a first build, and the rest holds.
- `php-leaves-the-compiler` comes before the second release, because the rules are native code.

Other projects: none.

## Overlaps

- What a method means: the rules, not the checker and the native front.
- Whether a file changed: the tables, not `inputs.json` and `compiled.bin`.

## Verification

[verification.md](verification.md) has seven checks. At the core: every planted mistake gives today's line and code, and a save's rows equal a first build's.

## Done when

On the `sharp` that CI built, with `php benchmark/speed.php <sharp> --project <the frozen project>`, the median of 5, in processor time:

1. A save inside a method of the most used class, with the project's own checks, takes at most 0.0108 s on a Mac and 0.018 on Linux, and holds under 100 MB.
2. A first build with every law takes at most 3 s.
3. A build of 4,000 small methods into a program takes at most 0.2. Today: 21.
4. `sharp publish` gives a program that runs as fast as the release before, and `sharp/mago/crates/analyzer` is gone.

## Revisions

3. A Mac's save meets the 100 times. Refused: 70 times, and a first build with 0.7 s for what never ran.
2. A Mac's save asks the system which files changed. Refused: a save at a fifth of the goal.
1. The first.
