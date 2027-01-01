# A watch in a container on a shared folder finds each save within a second

## Request

The orchestrator, 12-28:

> The cause left is that a rename save gets its event only once. [...] Write the design: file events on by default, watches on folders, the poll only where the host gives no events. Prove each save kind three times: in place and rename, error after under 2 s, idle under 0.3 s a minute.

> **B, with A's folder poll inside it.** Events stay on wherever the host delivers them, and the poll only covers what events miss. A folder poll every 250 ms catches rename saves. A file poll every second runs while a save came in the last 2 minutes, and backs off to 8 s when idle. Name the 8 s wait for the first save after an idle spell in the design as the one gap.

- "Watches on folders": the watch already holds one recursive `notify` watcher on the project root, one inotify watch for each folder. It watches no file, so what is watched does not change.
- "Events on by default": whether a Mac folder shared into a container forwards events is the container host's setting (Colima's `mountInotify`, off by default). The design uses the events the host gives and compares for the rest.
- "Folder poll": reading the status of each folder the watch reads. A rename save changes its folder's modification time.
- "File poll": reading the status of each file the watch reads, as `Compared::changed` does today.

## Related requests

The thread's Done when asks for the error within 1 s. The orchestrator chose 1.5 s with this shape, and the error time includes the round that checks the test: 1.4 s on the test host's debug build, 0.8 s on CI's.

## Problem

A developer, or an agent, saves a test in a container whose project folder is a Mac folder, and waits for `sharp test --watch` to print its errors. With master's poll the error came 4 to 15 s after the save with the host's events off, and with them on a rename save got its event for one of six saves. Measured tables are in [how-it-is-built.md](how-it-is-built.md).

## Why

A developer who saves a file sees its errors while their hands are still on the keys, and an idle watch costs no more than today.

## Goal

none

## Current state

On a shared folder, "changed." comes up to 24 s after a save on 2,000 files.

## Root cause

**Root cause:** the watch has one speed for finding what the host's events miss, set by the cost of the slowest kind of change. A save in place changes a file's status, and only reading each file finds it, at a cost in proportion to the files. A rename save changes the folder's status, which reading the folders finds for nearly nothing.
**Also causes:** nothing found. `sharp watch` and `sharp build --watch` share `Changes`.
**Proof:** `inotifywait -m -r` on the same folder got an event for one of six rename saves, so no choice of what is watched gets them back. A pass over 2,000 files costs 20 to 43 ms of processor time, so a pass every second costs 2.6 s a minute.

## Solution

The watch reads each folder's status every 250 ms and finds a rename save within about 0.5 s. It reads each file's status every second for 2 minutes after a save, then every 8 s or a hundred times as long as a pass took, whichever is more. Events stay as they are.

## Ways

| | CURRENT | A: folders only | B: this design | C: every file each second |
| --- | --- | --- | --- | --- |
| Rename save under 1 s, events off | no | yes | yes | yes |
| Save in place under 1 s, events off, at work | no | no | yes | yes |
| Idle under 0.3 s a minute | yes | yes | 0.31 to 0.35, debug build | no, 2.6 |
| First save in place after idle under 1 s, events off | no | no | no, 8.5 s at most | yes |

## User's perspective

- **They can** save in a container on a Mac folder and see the errors in under 2.5 s on the debug build, with the host's events on or off.
- **They no longer** wait up to 24 s for "changed." there.
- **They give up** one wait: the first save in place after 2 minutes without a save, with events off, is found within 8.5 s on 2,000 files.
- **Stays:** events where the host gives them, every file the watch reads, and what it prints.

## UX

A developer saves a test on the Mac while `sharp test --watch` runs in the container on the same folder, and it now returns a string for `int`.

```text title="sharp test --watch"
INFO tests/Home/HomeTest.sharp changed.
error: tests/Home/HomeTest.sharp:9: returns string, expected int
```

The first line comes 0.2 to 1.1 s after the save, the error 1.6 to 2.5 s after it. Each UX change: none. UX.md: none.

## Architecture

```text
BEFORE   Changes --every max(1 s, 100 x took)--> Compared.changed: every path
AFTER    Changes --every 250 ms--> Compared.changed(folders only)
         Changes --every 1 s at work, else max(8 s, 100 x took)--> Compared.changed: every path
```

Only `sharp/mago/src/commands/changes.rs` and `changes/compared.rs` change. `Compared::changed` takes `folders_only`, `file_interval(since_save, took)` picks the wait, and `Changes` keeps `due_files` and `last_save`. How each is built is in [how-it-is-built.md](how-it-is-built.md).

1. **One Precedent?** Syncthing: events plus comparison at intervals. The two speeds deviate, below.
2. **Does it hold?** Yes.
3. **From first principles:** a watch needs the paths that changed. A rename changes a folder, a save in place changes a file, and what events miss is found by reading the one that changes.
4. **Does today's Architecture support it?** Yes. `Compared` knows the folders and the files, and only the interval was one.
5. **One call?** `Changes::next` stays the one call.

Checks that refuse an agent something, data added or deleted, and Decisions: none.

### Breadboard

none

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

Syncthing, for how a watch learns of a change. Deviation: its scan interval is one setting, and here a scan of every file runs every second for 2 minutes after a save and every 8 s or more after, with a scan of folders alone every 250 ms.

### API

none changes:

```diff
 - The commands `sharp --help` lists.
   `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
```

### Depends on

none changes.

## Related work

Decisions: none. Designs: none shares a system with it. Other projects: none.

## Overlaps

none

## Verification

On the test host, in a container on a Mac folder with 2,000 files, `sharp test --watch` from the prototype. Time to the error, in seconds, three saves each:

```text
at work      events off           events on
in place     2.03 2.48 1.87       1.57 1.67 1.93
rename       2.32 1.61 2.44       1.63 1.59 1.57
```

Idle, s a minute: 0.35 events off, 0.31 events on, which misses 0.3 on the debug build. The first save after idle, with events off, took 2.9 and 3.4 s to "changed." for a save in place. The rest is in [how-it-is-built.md](how-it-is-built.md).

- `cargo test -p mago commands::changes::compared`: a read of the folders finds a rename and not a save in place, a read of every file finds both, and a save is found once. It fails before the change.
- `file_interval` on a fake clock: a second under 2 minutes after a save, else 8 s or a hundred times a pass.

## Done when

1. In a container on a Mac folder, `sharp test --watch` on 2,000 files prints "changed." within 1.5 s of a save, in place or by rename, with the host's events on and off, three saves each, while a save came in the last 2 minutes.
2. The same prints the error of a test that returns a string for `int` within 2.5 s on the debug build.
3. The idle watch on those files costs under 0.3 processor seconds a minute, on the release build.
4. A `fix:` commit with its changelog.

## Revisions

1. The first.
