# One save under `sharp build --watch` builds once

## Request

None of his posts asks for this. It restores a line of `Capabilities.md`: "A PHP# developer can have a project checked and compiled again after each save."

## Related requests

> TESTS TAKE LESS THAN 2 F*CKING MINUTES
> <cite>the language owner, 12-23</cite>

A test that fails by chance sends a whole CI run again. This design ends one such failure, and adds no wait to a save.

## Problem

A developer saves a file once and wants one build. The operating system can report that one save as several events. When one of them arrives after the watch started the build, the watch builds the same files again and prints each error twice.

It was seen once. `a_watch_prints_what_a_build_prints_for_each_kind_of_error` failed in one run of 465 tests on the test host, because an error stood there twice. The same failure in CI costs a builder a run of about 17 minutes.

### Cause

`Changes::wait` joins the events that arrive within 30 ms of each other. It starts a build for every later event, and nothing asks whether the build before it already read the file as it is now.

With it taken away: a script saved a file with a type error, then sent a second event of that save inside the 30 ms. The watch built once and printed 4 errors, twice in a row.

With it back: the same second event, sent once the watch had printed "Wrong.sharp changed.". The watch built twice and printed 8 errors, twice in a row.

The failure on record left no log. That a late event caused it is inferred from its output, an error printed twice.

## Why

A developer reads each error once, and no builder sends a CI run again for this.

## Goal

The CI suite's: a green run in under 2 minutes, with no test dropped.

## Current state

A late event of a save starts a second build of files that did not change.

## Solution

The watch remembers how each file of a save looked right before it started the build. A later event on such a file starts a build only when the file changed since.

## User's perspective

One save of a file prints one build. A save made while a build runs still starts the next one, also when it puts the old text back. A save of a file with its text unchanged still builds, as today. No save waits longer.

## UX

The developer saves `app/Till.sharp`. The watch prints "app/Till.sharp changed.", the errors once, then the watching line.

`UX.md`: none. Its section "Build on each save" says this already.

## Architecture

```text title="sharp build --watch and sharp watch"
loop
├── Changes::wait                        joins the events of a save, as today
│   ├── is the path one the build reads?               <- as today
│   ├── has the file the status the last build began with?   <- new: then the event is dropped
│   └── keeps the status of each path of this save     <- new, once the events have joined
├── changes::build                       takes the build's start time, then builds
└── Changes::follow_the_last_build       as today
```

The status is `Status` in the database crate: size, modification time, inode and device. An event is dropped only when both hold:

- the file's status equals the kept one, and a path with no file was kept as one with no file
- its modification time is older than the build's start, which `Status::is_older_than` answers. The start is the modification time of a temp file the watch makes in `.sharp/`, as a compile's record takes its own.

Each other event builds, as today: one on a path that was not in the last save, one from a watcher that lost events, and every event when the temp file can't be made.

1. **One Precedent?** Git's index and its rule for a file changed in the same clock tick. `Status` already copies both.
2. **For the whole Module?** Yes. Every build asks this same question of each source file.
3. **What does the work need?** How each saved file looked before the build read it, and when that build began. The watch keeps each once, until the next save.
4. **Does today's Architecture support it?** Yes. The build's own record holds no status for a settings file or for a build that failed before it compiled, so the watch keeps its own.
5. **One simple call?** Yes. `wait` stays the one call, and its two callers do not change what they ask.

The watch reads the status of each saved file once and makes one empty file for each build. The 30 ms stay as they are.

Refused:

- A longer wait than 30 ms: each save would start later, and a later event would still build twice.
- The hash of the file against the last build's record: a build that failed on `sharp.toml` leaves the older record, so a developer who puts the old text back would get no build and keep reading the error.
- The status change time: a bind mount does not record every write in it.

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

As today: no line of `Precedent.md` changes.

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

As today: the engine, the standard library, Composer and Lean.

## Related work

`docs/designs/a-save-reads-what-the-edit-reaches` makes the build after a save faster. It leaves the watch as it is.

## Overlaps

None.

## Plan

1. The test below, red.
2. `Changes` keeps the statuses and the build's start, and drops an event that brings nothing new. One save then builds once.

## Verification

1. A test starts the watch on a project, saves a type error once, and once the watch printed "changed." sends a second event for that file with its text and modification time unchanged. It gets one build and each error once. Today it gets two builds.
2. The same test then saves the file while a build runs, and next puts the old text back while a build runs. Each starts another build.
3. A file replaced by an older file of another name, moved over it, starts a build.
4. `a_watch_prints_what_a_build_prints_for_each_kind_of_error` passes 50 times in a row beside the rest of its test binary, with every check it has.

## Done when

- A second event of one save, sent after the build started, prints no second build: check 1.
- No save is missed: checks 2 and 3.
- The test that failed by chance passes 50 times in a row: check 4.

## Revisions

1. First version.
