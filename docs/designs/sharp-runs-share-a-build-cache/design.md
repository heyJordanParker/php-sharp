# Any number of sharp commands run on one project at once, and none waits for another

## Request

The language owner, 12-29, on the watch that printed its error 14 s after a save:

> so what the fuck is the proposal?

This design: no `sharp` command of a project takes turns on a lock.

> is this fixing the SYSTEM or patching the problem?

- "the SYSTEM": how every `sharp` command compiles. `run`, `test`, its watch, `build`, the edit command and the engine's compile on demand all take `write.lock` and `compile.lock` today. Both go for all of them, and the watch itself is unchanged.

> why the FUCK do we have "mago analyze"? didn't we move to a centralized SHARP command? what the shit?

No `mago analyze` runs: the analysis is one step of `sharp build` and `sharp test`. The stale mago names in the source are their own thread.

> is this the right shape for this SYSTEM? did you go through various shapes & compare how each fits our AI coding requirements? I don't want to jump to another shape only to find it's stupid too in 2 weeks.

- "various shapes": `## Ways` compares Go's build cache, rustc's incremental sessions, and a warm daemon as Bazel keeps.
- "AI coding requirements": many agents and hooks run `sharp` on one project at once, each waits on its result, and each processor second counts.
- "not stupid in 2 weeks": with 200 agents saving at once, no run waits, and two runs repeat at most the step both started together.

## Related requests

> I WANT RAW SPEED

> processor seconds, not clock seconds

So the processor seconds two runs at once repeat are measured here.

## Problem

An agent in the consuming project saves a test whose helper returns a string where it declares `int`, and waits on `sharp test --watch`. The watch prints `changed.` in time, then its round waits 7 s on `compile.lock` while the edit hook's `sharp test --no-run --no-extensions` compiles the same project. The error comes 14 s after the save. It happens on every save while a hook runs, and every agent of the project waits through it.

## Why

An agent sees each save's errors as soon as its own run can find them, however many other runs work on the project.

## Goal

none

## Current state

A command that finds one file out of date compiles under the folder's exclusive lock, and every other command of the project waits until it ends.

## Root cause

**Root cause:** every `sharp` command writes its result into shared state of the `.sharp` folder: the record `inputs.json` and `compiled.bin`, the one `analysis` and `generation` ref of each list of sources, and the next number under `generations/`. Shared state needs one writer at a time, so a run takes `write.lock` and `compile.lock`, and the next run waits for the whole compile.
**Also causes:** the store's collection deletes every temporary file and unreached object at once, so it would delete a second writer's pack. The lock covers that too.
**Proof:** with every file lock taken out by an `LD_PRELOAD` shim (sharp 0.24.255, Linux arm64, 1,500 classes), 12 rounds of two compiles at once wrote every file whole, and all 24 outputs held the same 6,002 issues. Only shared state broke: both runs took `generations/3`, and one pack was written twice. Two analyses restored and persisted into one store at once also finished, and each restored correctly. `Objects::collect` broke the second writer.

## Solution

Each run keys its result by the hash of its inputs, as Go's build cache keys an action, and writes it once under that key by a temporary file and a rename. A run never writes state another run reads as its own. So the two locks go, and no command waits on another.

## Ways

| | CURRENT | A: Go's build cache | B: rustc's sessions | C: a warm daemon |
| --- | --- | --- | --- | --- |
| No run waits on another | no | yes | yes | no |
| No run sees half-written or stale output | yes | yes | yes | yes |
| Work one run finished is reused by the next | yes | yes | yes | yes |
| Two runs at once repeat at most one step | no, one waits | yes | no, the whole delta | yes, by waiting |
| Every command goes the one way | yes | yes | yes | yes |
| Holds with 200 agents saving at once | no | yes | no | no |
| Runs with no resident process | yes | yes | yes | no |

- CURRENT: the consuming project's round waited 7 s on `compile.lock`.
- B: two overlapping runs each start from the newest finished session, so each redoes every file changed since.
- C: Bazel prints "Another command is running. Waiting for it to complete on the server" to a second command, the 7 s fault again, and a resident process is no way to be fast here.

## User's perspective

- **They can** run any number of `sharp` commands on one project at once, and each prints its result as soon as its own work is done.
- **They no longer** wait on another command's compile.
- **Stays:** every command, its options and output, and a running program keeps the files it started with.
- **They give up** nothing. Two runs that start on the same save at the same moment both compute it, which costs processor seconds and never a wait.

## UX

The agent saves the broken test. The watch's round and the edit hook's run start on that save, and neither waits on the other. The watch prints the three errors as soon as its round analyzed the file. No control changes, and no UX.md changes.

## Architecture

Before:

```mermaid
flowchart TB
  cmd["each sharp command"] -->|"waits on"| lock["write.lock and compile.lock"]
  lock --> shared["inputs.json, compiled.bin, analysis and generation refs, generations/n"]
  shared --> store["objects and analysis-objects"]
  engine["the runtime"] -->|"reads the highest n"| shared
```

After:

```mermaid
flowchart TB
  cmd["each sharp command"] -->|"hashes its inputs"| key["its run key"]
  key -->|"finds or writes, by rename"| entry["runs/key: generation root, analysis tree, record"]
  entry --> store["objects: the one store"]
  cmd -->|"renames"| newest["sources/s/newest: the key a run published last"]
  cmd -->|"hands its root to"| engine["the runtime"]
```

**The fault:** a run's result lives at paths every run shares, so correctness needs one writer at a time. The rule that places the boundary is Go's: a result is named by its inputs, written once, and never changed, so whoever writes it writes the same bytes.

How a run finds, makes and publishes its result, how the store is collected, and which files come and go: [how-runs-share.md](how-runs-share.md).

**Checks:** none.

**The five questions:**
1. Go's build cache keys and writes results, into the store that copies Git. Its one deviation is the retention in the Reference.
2. Yes. salsa still says what a save works out again inside a run, and Bazel which tests run again: test records are already keyed by the code each test reaches.
3. The facts are each source's content, the configuration, and the sharp build. A run's result is worked out from them and stored once under their hash. Which result is newest is one ref per list of sources, and it only says where the next run starts.
4. Today's Architecture stores results at shared paths, which is what needs the locks. This changes it: results go under their key, and the one store takes both kinds of objects.
5. A command calls one compile, which gives the result for its inputs. Whether it finds it or makes it is decided inside.

**Decisions:** none.

### Breadboard

In [how-runs-share.md](how-runs-share.md).

## sharp, `sharp/mago`

### Capabilities

Added, under Build:

- A PHP# developer can run any number of sharp commands on one project at once, and none waits for another.

Unchanged:

**Projects and packages**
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

**Build**
- A PHP# developer can check a project.
- A PHP# developer can see the line of code each error is about.
- A PHP# developer can trust that a program that builds holds no mistake the compiler knows of.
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

**Run and test**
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

**Data**
- A PHP# developer can add an empty migration.
- A PHP# developer can apply a project's pending migrations.
- A PHP# developer can print a key for the key ring SHARP_KEYS.

**Inspect**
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

### Precedent

Added to `Precedent.md`:

- How runs share compiled work: Go's build cache. A result is keyed by the hash of its inputs and written once by a rename, and no run takes a lock. Deviation: an entry lives while a ref or a live run reaches it, not 5 days.

Unchanged: what a save works out again (salsa), which tests run again (Bazel), and the store, which copies Git.

### API

Unchanged:

- The commands `sharp --help` lists.
  `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
- sharp.toml, the project's settings.
- .sharp/, the compiled project the runtime reads.

### Depends on

- The engine, libexec/sharp/php-http, which runs programs, tests and Composer.
- The standard library, sharp/composer/library, which ships beside sharp.
- Composer, libexec/sharp/composer.phar, which resolves and installs packages.
- Lean, which PHP#'s build puts into sharp, and which proves a project's laws on every build.

## Related work

Decisions: none.
Designs: `watch-finds-each-save` is replaced. Its cause, a watch that learns of a save late, was refuted: the watch saw the save in time and its round waited on the lock.
Other projects: none.

## Overlaps

none

## Verification

- Two runs at once, with no lock: on the test host, two copies of a 1,500-class project each change one method and run `sharp build` at the same moment, 12 rounds. Each prints the same issues as the same build alone, `strace -f -e flock` shows no lock wait, and a third build of each copy finds its entry and compiles nothing.
- The same save twice at once: the watch and `sharp test --no-run` start on one save. Both print the same errors, and the processor seconds of the pair are printed beside the 1.98 of the two in turn.
- Collection under a writer: the test in how-runs-share.md, 12 rounds.
- Three compiles of one tree at once, 12 rounds: none fails to read its generation, since each holds the lock of the ref it starts from, as a process reading it does.
- A run with an extension host writes two packs, its generation's and its analysis's. It publishes the generation before the hosts analyze, so `sharp run` never waits on them.
- A program keeps its generation: `sharp run` of a web page stays up while three builds of changed code publish and collect. It answers every request from one whole build, and reaches the newest.

## Done when

- In a Docker container on a Mac with sources on a shared folder, on a released PHP#, saving a test that returns a string for `int` makes `sharp test --watch` print that error within 1 s while the edit hook's `sharp test --no-run --no-extensions` runs on the same save, and fixing it prints no error. `sharp test --watch` beside the hook, three saves.
- No `write.lock`, `compile.lock` or `analysis-objects` is left in `.sharp` after a build: `ls .sharp`.

## Revisions

- 1: the first revision of this design. It replaces `watch-finds-each-save`, whose cause was refuted.
- 2: the collection deletes nothing written after it started, and a run locks its `runs/live/` file first.
- 3: generations stay numbered, `generations/<n>`, because a running server takes each newer build by its number.
