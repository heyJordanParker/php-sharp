# A watch that waits costs close to nothing

## Request

None of the language owner's for this fault. A web app of ours reported on 12-26 that an idle `sharp build --watch` in its container keeps one core busy.

## Related requests

- **12-18**, on the checker of that web app: "our checker should, overall, be instant & take less than 350ms". The checker moves to this watch, so a save has to start its build at once.
- **12-26**: "time everything in processor seconds, not clock seconds". The bars below are processor seconds.

## Problem

Each agent on the web app has a container of its own, and the Mac shares the project's folder with it. `sharp build --watch` with no save used 10 s of processor time in 10 s. Four such containers run at once, so four idle watches would hold four cores.

### Cause

1. On a folder shared from the Mac, the watch walks the whole project once a second and asks for the size and time of every file. It leaves out only `.sharp` and `.git`, so it walks `node_modules` too. One walk over 51,936 shared files takes 2.0 s of processor time, so the next one is due before it ends.
2. It walks because events were found to come up to minutes late there. The change that added the walk measured one edit 83.9 s late.

**Root cause:** the watcher of folders decides alone what changed, and it doesn't know what a build reads. So it can only ask about everything. The build's record holds exactly that list, with how each file and folder looked, and the watch reads the record after each build.
**Also causes:** nothing else found, on the Board or in the designs.
**Proof:** in a container on the same Mac, asking about 6,000 known paths took 6 to 30 ms in most rounds, and listing the folders to find the files took 2.0 s.
**Decided by:** the PHP# orchestrator.

## Why

An agent can leave a watch open all day beside others, and get the answer to a save at once.

## Goal

"it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something"

## Current state

On a shared folder a save starts a build once the running walk ends and the next one finds it. The processor never rests.

## Solution

On a shared folder the watch listens to the file events, as it does everywhere else. For an event that never comes, it also asks at intervals whether the last build is still current: it compares each file and folder in that build's record with how it looks now. No walk of the project is left.

## Ways

| What has to be true | A: events alone | B: walk only the code files each second | C: events, and the record compared at intervals |
| --- | --- | --- | --- |
| An idle watch stays under 1 s of processor time a minute | yes | no | yes |
| A save starts its build at once | yes | no, up to 1 s later | yes |
| A save whose event is lost still starts a build | no | yes | yes |
| A new file starts a build | yes | yes | yes |

The runs behind each no, all in containers on one Mac under heavy load:

- **A loses saves:** of 400 saves in a folder under the Mac's home, sent in four rounds over a minute, all 400 events came, the last of each round within 0.64 s. Beside them, 400 saves in a folder under `/tmp` gave no event. In another run, 468 of 1,500 saves sent right after the listener started gave none.
- **B is too slow:** a walk over folders with 864 code files takes 0.23 s, so 60 of them take 14 s.
- **C sees every save:** I wrote over 10 files and renamed new ones over 10 others, in two shared folders. Asking for each file's time showed all 40, the slowest after 0.31 s.

## User's perspective

- **They can** leave a watch open in every container.
- **They no longer** wait for a walk before a save is seen.
- **Stays:** every change that starts a build today, on every kind of folder.
- **They give up** nothing.

## UX

The agent saves `app/Till.sharp` on the Mac. The watch in the container prints "app/Till.sharp changed.", the build's lines and the watching line, as today. UX.md: none.

## Architecture

```mermaid
flowchart TB
  save["A save"] -->|event| watch["The watch"]
  record[".sharp/, the last build's record: each file and folder it read, and how it looked"] -->|compared at intervals, on a shared folder| watch
  watch -->|a path differs| build["sharp build"]
  build -->|writes| record
```

```diff
  the watcher of folders
    listens to the operating system's events
-   on a shared folder: listens to nothing, and walks every file each second
  the watch
    takes the paths the last build read from its record
+   on a shared folder: compares those paths with the record at intervals
```

**The fault:** "did something change" has two answers today, one by event and one by a walk that knows nothing of the build. The record is the one place that says what a build depends on.

**The comparison:**

- It covers what starts a build today: each file and folder in the record, what the extension hosts read, the settings, `public/` under `sharp watch`, and the neighbors in a workspace. The two last are listed once when the watch starts, and a folder of theirs again when its time changes.
- It asks for one status for each path. A folder's status changes when an entry is added, removed or renamed. Only then is that folder read, and its entries are compared with the recorded ones. That is how a new source file is found.
- The record holds each path as the build found it. So an edit made while the build ran is found by the first comparison after it.
- A build that fails before it writes a record leaves the last record in place, as today. The paths of the save that started it are compared with the status the watch already keeps for them, so one save doesn't build again and again.

**The interval** is one second, or a hundred times what the last comparison took if that is longer. A small project is asked each second, as today, and a comparison never takes more than a hundredth of one core, however large the project is or how busy the Mac.

**An event is a hint.** On a shared folder it starts a build only when its path differs from what the watch last knew. So an event that comes minutes after its comparison starts nothing.

**Where events can't be had** on a shared folder, as when the container has no room for more listeners, the watch says so once and goes on with the comparison. It never failed there before.

The five questions:

1. Yes, Syncthing: it listens to the file system's notifications, and scans at intervals because "it is possible that some changes aren't picked up by it".
2. Yes. `sharp watch` still restarts an app as `dotnet watch` does.
3. One fact, what the last build read and how it looked. The build owns it and writes it once.
4. Yes. The record already keeps the status of each file, and the status and entries of each folder.
5. Yes. The watch has one call that waits for the next change, whatever told it.

`start_watcher` loses its interval, its poll thread and its choice between two watchers. The one walk it makes as it starts stays, and leaves out the folders the project's sources leave out. No decision is added.

## sharp, `sharp/mago`

### Capabilities

None added, changed or removed. This one gets faster: "A PHP# developer can have a project checked and compiled again after each save."

```diff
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
+ - How a watch learns of a change: Syncthing. It listens to the file system's events, and compares at intervals for the ones that never come.
```

### API

None changed. `sharp build --watch` and `sharp watch` keep their options and output.

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

Unchanged.

## Related work

Decisions: none.
Designs: [one-save-one-build](../one-save-one-build/design.md) keeps how a saved file looked before its build. The comparison uses the same status and the same rule.
Other projects: the web app starts the watch in its checker, in place of its own listener.

## Overlaps

What changed since the last build: the watcher's walk and the build's record both hold it today. The record owns it now.

## Verification

1. In a container on a shared folder, a listener that reports nothing stands in for the operating system's. An edit in place, a rename over a file, a new source file, a removed one and a changed `sharp.toml` each start one build.
2. The same five with the events on each start one build, and not a second one when the event comes after the comparison.
3. An edit made while a build runs starts the next build, with events off.
4. On a local folder nothing is compared, and the watcher's own tests pass unchanged, except the two of the poll that is gone.

## Done when

1. A watch over the web app in its container uses under 1 s of processor time in 60 s without a save. On 0.24.223 it uses 10 s in 10 s.
2. A save on the Mac then starts a round, and the median of 20 saves is under 100 ms from the write to "changed.".
3. Verification 1 to 4 pass.

## Revisions

1. First version.
