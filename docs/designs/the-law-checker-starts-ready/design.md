# A save under a law waits only for its proof, not for the law checker to start

## Request

The language owner, 11-23:

> and proving laws is no different from compilation for us. we do not care. The process needs to be INSTANT. The goals apply to the entire time agents need for their code change to be validated. Not to PART of that.

- **"INSTANT":** the law checker is ready in a few milliseconds, where it took most of the save.
- **"the entire time":** the same change ends the 563 MB download before a machine's first law.

## Related requests

12-24, on a save of a large project: "aim for 0.25s". The design a-save-reads-what-the-edit-reaches takes the rest of the save there, and names this start as what is left.

## Problem

A developer edits code that a law reads, and waits for the law checker. On a project of 3 files with one law of one line, five saves took 0.48 to 0.60 s on the Mac test host. The checker took 0.38 to 0.49 s of each, and proved the law in 0.09 s of its 0.40.

A machine that never proved a law first downloads all of Lean, 563 MB, and unpacks 2.9 GB. One developer waited 4 min 39 s.

### Cause

At each start the checker reads 3,671 files of Lean's library and builds one table of 103,100 facts from them, then the search trees its proofs use. Every start builds the same memory again.

The start by itself, in a program with the checker's own import and no other work on the machine (Linux, 32 threads):

```text
find the files           7 ms
map 3,671 files         26 ms
build the table         70 ms
build the search trees  34 ms
share it with threads   10 ms
```

- **With it taken away:** the same program reads that memory from one file. Four small theorems and one that fails give the same answers, and the whole program takes 77 ms. Without the search for Lean's folder, which the file makes needless, it takes 45 ms, 3 ms of it for the library.
- **With it back:** 224 ms, with the same answers.
- **On the Mac test host,** at a load of 75, processor time fell from 1.8 and 2.4 s to 0.15 s, instructions from 2.75 and 3.39 billion to 0.40, and memory from 415 to 120 MB.

## Why

An agent that waits half a second for one line under a law stops writing laws.

## Goal

"Absurdly fast compilation, laws, and checking".

## Current state

`sharp` carries the checker's program. It downloads Lean once, for its library's files, and reads them at each start.

## Solution

PHP#'s own build starts the checker once, with its library loaded, and saves that memory as one file. The file ships in `sharp`. Each start maps it.

## User's perspective

A save under a law takes 0.25 s or less. The first law on a machine needs no download, also offline. Every law is still proven by Lean's kernel, on every build that proves it today. `sharp`'s own download grows from about 125 to 210 MB.

## UX

`sharp build` prints what it prints today, without "Downloading the law checker (563 MB) into Mago's cache folder, once." `UX.md`: none.

## Architecture

```text title="PHP#'s own build"
crates/sharp-lean/build.rs
├── lake build                      <- as today
├── sharp-lean save <file>          <- new: import the library once, write its memory
└── checker.tar.zst                 <- the program and the file, without the .olean files
```

```text title="sharp build, with a law to prove"
sharp build
├── unpack the checker, once per version    <- 0.5 GB, was 2.9 GB
└── sharp-lean
    ├── map library.image                   <- was 3,671 files
    ├── elaborate the app's modules         <- as today
    └── prove, on every core                <- as today
```

**The boundary.** The library's memory is the same for every project, so it belongs to PHP#'s build. What an app adds belongs to the save.

**Lean writes and reads the file.** Lean 4.34.1's `CompactedRegion.save` takes `allowClosures`, for a program that reads its own memory back. Lean requires that the same program writes and reads it. One archive holds both, and its SHA-256 names their folder, so they never part.

**What goes, in the same release:**

- `importLibrary`, `artifacts` and `found` leave the path of a request. The library's module names come from the loaded environment.
- `read_ahead.rs`, the download of Lean and `sysroot` in `library.rs`, with `issues::uninstalled_checker` and `issues::uninstallable_lean`.
- The Lean of the CI image's test target.
- The Lean in the `-dev` image, with the Lean stage of `runtime.Dockerfile`, the `LEAN_IMPORTS` argument and the Lean step in `image.yml`. The image keeps its tag, `excimer` and a writable `/var/cache/mago`.

The runner's own list of library files stays, with `generate-imports.lean` and its CI check, since the save reads it. Without the list the saved file is 786 MB, not 367.

**A request says whether it wants Lean's search.** The runner reads that today from the modules it imported, and the file always holds all of them.

### The five questions

1. **One Precedent?** Yes: Lean's own compacted regions, which its `.olean` files already are.
2. **For the whole Module?** Yes. Dafny also ships its prover inside its own download.
3. **What does the work need?** The library's facts, once for each PHP# version.
4. **Does today's Architecture support it?** No. It hands the user Lean's build files, and loads them on each start.
5. **One simple call?** Yes. The runner takes a request and answers it.

### Decisions

`docs/decisions/109`, "PHP# ships the law checker ready to prove":

> A law is proven on a save, so nothing the checker does may be the same for every project. PHP#'s build saves the checker's loaded library, and `sharp` carries it. A process that stays alive was refused, because every checkout would keep one. A smaller library was refused, because three fifths of Lean's modules still cost nine tenths of the start.

## sharp, `sharp/mago`

### Capabilities

```diff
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
  - A PHP# developer can check a project.
  - A PHP# developer can see the line of code each error is about.
  - A PHP# developer can state what a method or a constructor takes.
  - A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
  - A PHP# developer can have a project's laws proven.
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
  - A PHP# developer can build a project and run it.
  - A PHP# developer can choose the URL a web project listens on.
  - A PHP# developer can run the last build without building again.
  - A PHP# developer can run a lone file with no project around it.
  - A PHP# developer can keep a project running and restart it when a file changes.
  - A PHP# developer can run the tests an edit can reach, and see how many it skipped.
  - A PHP# developer can run all of a project's tests.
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
  - A PHP# developer can add an empty migration.
  - A PHP# developer can apply a project's pending migrations.
  - A PHP# developer can print a key for the key ring SHARP_KEYS.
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
  - Laws: Dafny. The verifier runs inside the compiler on every build.
+ - How the law checker starts: Lean's compacted regions. Its loaded library is one file, mapped into memory.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

```diff
- - Lean, which proves a project's laws on every build.
+ - Lean, which PHP#'s build puts into sharp, and which proves a project's laws on every build.
```

## Related work

- Decisions: `docs/decisions/057-laws-and-lean-files.md`. Lean's kernel checks each proof, which stays.
- Designs: a-save-reads-what-the-edit-reaches, on its own branch until its next push.

## Overlaps

None.

## Plan

One push, since the file replaces the download:

1. The runner's `save`, and the start from the file.
2. The archive with both, on macOS and Linux. Writing the file took 16 s, so it runs only when `lean/` changes, as `lake build` does.
3. The removals above.

## Verification

1. Every law test and the spec's 130 examples give the same answers, errors and open goals as before, byte for byte.
2. Every theorem keeps its judgment, and none counts more than 6 above the import, the bar `benchmark/speed.php` holds.
3. A law is proven in a container with no Lean, no elan and no network, on x86-64 and on arm64, and on macOS.
4. Two `sharp build`s start at once on an empty cache folder, and both prove their law.

## Done when

On the `sharp` the CI run built, on the test host:

1. A save with one law of one line to prove takes at most 0.25 s, the median of 5, with the load beside it. It takes 0.53 s today.
2. With an empty cache folder and no network, `sharp build` proves that law. It fails today.
3. The first law with an empty cache folder takes at most 3 s.

## Revisions

1. First version.
2. Check 2 allows a theorem's heartbeats to move, since they differ from run to run. The runner's file list stays, and the `-dev` image loses Lean.
