# A save on a large project takes 0.25 seconds, 5 billion instructions and under 100 MB

## Request

The language owner, 12-24, on a save of a large project, PHP# beside Rust:

> Instructions          │ 8.7 billion   │ 60.5 billion │
> aim for 5
>
> Memory                │ 817 MB        │ 1,101 MB     │
> aim for under 100mb
>
> Time                  │ 1.08 s        │ 9.1 s        │
> aim for 0.25s

- **"aim for 5" and "aim for 0.25s":** a save asks only the questions its edit can change.
- **"aim for under 100mb":** it reads a declaration only when a question needs it.

On 12-23:

> it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something

- **"FULL coverage of any issue":** a save prints the errors a first build prints.

**Where this falls short:**

- A save that proves a law waits 0.4 s more, most of it the law checker's start, until that start's own task is built.
- The prototype missed the limits on the widest edit. The build is tested on it before the store changes.

## Related requests

**He refused stored answers once.** On 11-25 an agent offered "State saved between runs, checked by content hash", or a server:

> BOTH of those are goddamn fuckign copign & hacking. I WANT RAW SPEED MOTHERFUCKER. STOP DODGING THE PROBLEM.

On 12-12, on a check of every file after each save:

> yes, this shoudl be incremental. if it's not it's abug.

This design follows the newer words. As today, a save keeps each answer with the hash of what it read, and no server stays alive. The first build uses no stored answer.

- 11-23: "proving laws is no different from compilation for us." "The goals apply to the entire time agents need for their code change to be validated. Not to PART of that."
- 12-11: `.sharp/` holds at most 800 MB. It holds 647 today.

## Problem

The save above, on 5,853 checked files, is the cheapest one: an empty line at a file's end. One above a method takes 19.5 to 21.3 billion instructions and 1,180 MB.

## Why

When the answer comes at once, an agent asks after every edit, and each mistake is one line old.

## Goal

"Absurdly fast compilation, laws, and checking".

## Current state

A save checks only the files its edit reaches, but reads over 100 MB of stored answers. Those hold line numbers, so a moved line makes it work out every method's effects again.

## Solution

Each answer belongs to one method, declaration or file, and holds no line number. One index names the files that use each declaration.

## User's perspective

An edit inside a method costs the same in any file. A larger project adds only the time to look at its files. Nothing is lost.

## UX

`sharp build` prints what it prints today, sooner. `UX.md`: none.

## Architecture

```text title="sharp build after an edit"
sharp build
├── look at each file and folder once     <- was once for each reader
├── compare what the changed files declare
├── find in the index who uses a changed declaration
├── ask those methods again               <- once, was once to check and once to compile
│   ├── errors, and what each can do      <- stops where the answer is the same
│   ├── who uses a class or a member
│   └── the file's compiled code
├── prove a law whose declarations changed
├── ask the project's own checks about the files asked again
├── print every error                     <- reads only the files that have one
└── add one layer to the store            <- was the whole record
```

```text title=".sharp/, the parts that change"
.sharp/
├── analysis-objects/
│   ├── a file's declarations   <- apart from its answers
│   ├── a file's answers
│   ├── index/                  <- new: a row for each declaration, file and folder, in layers
│   └── effects, effect-summaries, references, reach, reached-files   <- deleted, 123 MB
└── inputs.json, compiled.bin   <- deleted, now rows of the index
```

### The index

- **A save reads rows.** A row holds a declaration, its file and the files that use it, or a file's size, time and hash. It is found by binary search in 4 MB. Only the file rows are all read, 0.9 MB.
- **A save writes one layer:** its new answers, measured at 12 to 43 KB, and the rows it changed. A reader asks the newest layer first. After 50 layers a build joins them, as the store joins its packs today.
- **An object is right, and the index follows it.** One rename publishes a layer with its objects, so a stopped build leaves the last whole one. A damaged index is made again from the objects. A first build publishes a layer every 500 files, and a stopped one goes on from there.
- **Two builds at once:** the second waits on today's write lock, then starts from the first one's layer.
- **`sharp test`** walks the index back from each changed declaration to the tests that reach it, and counts the rest as skipped.
- **A project's check** is asked again about a file when the file is, or a declaration the check read changed. Until push 3, a file it covers is asked whole.

### Limits

**Every save takes at most 0.25 s, 5 billion instructions and under 100 MB,** also one of the most used constructor. That is the whole command, with the project's own checks, which run inside the compiler.

A prototype of this store ran 141 edits spread over the frozen project and that constructor. It asks single methods, once, and keeps the members they name. The project's check doesn't load there, so the last column adds the 12 MB of a small one, which also takes 0.03 s and 0.3 billion. Load 4 to 11 on 20 cores, 8 threads.

| Edits, median / nine in ten under | Seconds | Billion instructions | MB | MB with a check |
| --- | --- | --- | --- | --- |
| 50 inside a method | 0.11 / 0.13 | 1.1 / 1.2 | 46 / 52 | 58 / 64 |
| 91 of a signature | 0.11 / 0.14 | 1.1 / 1.4 | 47 / 58 | 59 / 70 |

Two of the 141 missed, one at 0.30 s and one at 108 MB.

**The widest edit asks 547 methods in 523 files.** Without writing its answers:

| How it asks | Seconds | Billion instructions | MB |
| --- | --- | --- | --- |
| all at once | 0.30 | 5.2 | 133 |
| in groups of 100 files | 0.49 | 6.5 | 102 |

- **Memory:** 75 MB of the 133 are declarations, and a group lets its own go.

**Two tests come before the store changes,** and a miss sends the design back:

1. Push 2: asking those methods takes at most 3.2 billion and 0.12 s.
2. Before push 3, the prototype runs the whole edit on push 2's code, in one service and in groups: at most 4.7 billion, 0.22 s and under 100 MB, with the project's own checks loaded.

### The five questions

1. **One Precedent?** rust-analyzer's salsa, for what is asked again. Its answers stay in memory. Ours lie in our store, which copies Git, because no process may stay alive.
2. **For the whole Module?** Yes, once the project-wide answers are gone.
3. **What does the work need?** The changed text, the declarations before it, and who uses them.
4. **Does today's Architecture support it?** No. It holds the project as one value, which goes.
5. **One simple call?** Yes. A caller asks for an answer by its declaration.

### Decisions

`docs/decisions/104`, "An answer holds no position":

> An answer another file reads names a place by its declaration and the distance from its start, never by a line. Almost every edit moves lines.

`docs/decisions/105`, "An answer belongs to one method, one declaration or one file":

> The compiler works out no answer for the whole project, because a save would read and write it whole for one line. One index says who uses each declaration. A process that stays alive was refused, because every checkout would keep one.

## sharp, `sharp/mago`

### Capabilities

```diff
  - A developer can install PHP# with one command.
  - A PHP# developer can create a web project in the one shape: app/, tests/ and sharp.toml.
  - A PHP# developer can create a console project in the one shape: app/, tests/ and sharp.toml.
  - A PHP# developer can set a project's name, version, namespace and excluded paths in sharp.toml.
  - A PHP# developer can set the web server in sharp.toml.
  - A PHP# developer can set the extension hosts in sharp.toml.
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
  - A PHP# developer can write checks of their own, which run in every build.
  - A PHP# developer can name any class, method, property or enum case of the app in a check, and a rename that forgets the check stops the build.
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
  - A PHP# developer can draw a machine's graph.
  - A PHP# developer can check the effects a project declares against what its tests ran.
  - A PHP# developer can inspect the configured extensions.
  - A PHP# developer can list the files sharp processes.
  - A PHP# developer can get shell completions.
```

### Precedent

The line on salsa stays.

```diff
+ - Where those answers lie: Git's object store, with its packs, and its split commit-graph for the index.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

As today: the engine, the standard library, Composer and Lean.

## Related work

- `docs/designs/a-check-names-the-app` is built first, and ends the second copy of every answer.

## Overlaps

- The index owns whether a file changed. `inputs.json` and `compiled.bin` both claim it.

## Plan

Each push keeps every error and compiled file the same.

1. `benchmark/speed.php` edits inside a method, and the most used constructor.
2. A save asks only the methods that use a changed declaration, each once.
3. No answer holds a line, and what a method can do is its own answer.
4. The index replaces `inputs.json` and `compiled.bin`.
5. Declarations are read when asked for, the library's too.

## Verification

1. **The same errors:** 12 edits of a generated project of 60 classes, such as a body, a signature, a parent, a moved line, a deleted class, a law and an effect three calls away. After each, errors and compiled files are byte for byte a first build's. At most 5 s in all.
2. **Only what the edit reaches:** a moved line asks nothing about another file, by the service's own count.
3. **A stopped, a damaged and two builds at once** end with a first build's files.

## Done when

On the `sharp` the CI run built, `php benchmark/speed.php <sharp> --project <the frozen project> --edit <file>`, for a statement added inside a method of the most used class, and for a parameter added to its constructor, prints at most 0.25 s, 5 billion instructions and under 100 MB, with the project's own checks loaded, the median of 5 with the load beside it, on the test host and on a 12-core laptop at moderate load. It fails today. The first build takes no longer than before.

## Revisions

6. A project's check still gets a whole file.
5. The test before push 3 loads the project's own checks.
4. Memory counts the project's own checks, and has a test before the store changes. Refused in 3: the checks beside the limit.
3. His numbers are the limit of every save. Refused in 2: the prototype's misses as limits.
2. A prototype's numbers. Refused in 1: limits with no measurement.
1. First version.
