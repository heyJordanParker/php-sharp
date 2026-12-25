# An agent's write is checked in 0.25 seconds before it is saved, in a project of any size

## Request

The language owner, 12-25, on the Proposal for PHP#:

> **Proposal for PHP#: an agent's wrong write is answered in 0.25 seconds, in a project of any size**
> **WHERE IS THE FUCKING PROPOSAL YO UFUCK?**
> **You literally named the fucking acapability & that's fukcing it. HOW are you implementing that? what fucing architecture?**

- `## Architecture`: the check of a write is a save that compiles nothing.

> ## One broken project rule hides every error
> how the fuck is this the same task? organize this

- A bug with a task of its own.

The same day, before it:

> why the f*ck aren't we running the php# checker??

- A write in a large project waits 2 to 3 seconds for PHP#. This takes that wait away.

## Related requests

- **12-24, on a save:** "aim for 0.25s", "aim for 5" billion instructions, "aim for under 100mb". A write gets the same limits.
- **12-23:** "it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something". A write prints every error it causes, in any file.
- **Kept answers:** on 11-25 he refused them and a server, "BOTH of those are goddamn fuckign copign & hacking." On 12-24 he approved kept answers for a save, with no process that stays alive. This design adds a folder of layers to that store.

## Problem

rulebook asks PHP# about each write of an agent before the file changes. In the large test project, 2,838 PHP# files, five wrong writes took 2.07 to 2.78 s and 712 to 738 MB on 0.24.191.

A save of that project takes 1.08 s, and its accepted design brings it to 0.25 s. A write gains only part of that, because it has a path of its own through the compiler.

## Why

An agent hears its mistake before it writes a second file on top of it.

## Goal

"Absurdly fast compilation, laws, and checking".

## Current state

`sharp build --stdin-input app/Shop/Cart.sharp` reads the text from standard input and prints the errors of the project as if it were saved.

## Solution

One path checks a save and a write. A write's text takes the file's place in memory. Its answers go into one layer that only the next write reads, so a row of writes asks about each edit once.

## User's perspective

- **They can** hear in 0.25 s, before the file changes, what a write breaks in any file of a large project.
- **Stays:** the command, its output and its exit codes.
- **They still wait seconds** on the first check in a new checkout or after a pull, and on a write under a slow law.
- **They give up** no error: a commit still prints every one.

## UX

1. An agent changes `Order.total` from `int` to `Money`, and rulebook hands PHP# the text.
2. 0.25 s later the agent reads each error in `Order.sharp`, and the line of `Cart.sharp` that no longer compiles.

## Architecture

Today a write and a save are two paths:

```diff title="sharp build --stdin-input app/Orders/Order.sharp"
- compile the project's own checks, and start them       <- on every write
- read every kept answer of the project                  <- grows with the project
- put the text in place of the file
- ask again whatever the text changes
- walk every test of the project                         <- grows with the project
- print every error of the project
+ 1. start from the newest layer, a write's or a build's
+ 2. compare it with the files on disk, and with the text in place of its file
+ 3. find in the index who uses a changed declaration
+ 4. ask those methods, laws, tests and project checks again
+ 5. print the written file's errors, and the ones the text adds elsewhere
+ 6. add one layer of the answers it worked out, for the next write
```

Steps 2 to 4 are the save's own code. Each question looks for its answer in what this check worked out, then in the layers of earlier writes, then in those of builds, newest first.

- **The fault today:** the compiler holds the project as one value, so a write has to load all of it to change one file. Its path was added beside the save's, and most speed-ups of the save passed it by.
- **The rule for the boundary:** `Server::check(changes)` takes the changed files and gives the errors. The command knows where a text came from, and decides what is printed and kept.
- **A write changes nothing an app or a build reads.** It compiles nothing. It adds its layer in `.sharp/writes/`, a folder in the store's own form, which only the check of a write opens. A layer holds the answers of that one edit, and 50 of them are joined, as the store joins a build's. `sharp build` publishes its own layer and deletes the folder.

### Which errors are printed

- **A write:** every error in the written file, also an old one. In another file, each error the text adds.
- **`--staged`, a named file and `sharp build`:** every error of the project, as today, so a commit still stops at a broken caller.

An error is old when the files on disk have it without the text. A write's layer holds the errors from before it and after it, so the next check knows both: the later ones are on disk when the write was let through, and the earlier ones when it was refused.

### Its cost

The limits are the save's: 0.25 s, 5 billion instructions and under 100 MB, for the whole command.

- **Every write but the first:** it asks about its own edit alone and adds 12 to 43 KB, also in a checkout nobody built. The layers already answer for the text before it. The widest edit has to reach 0.22 s and 4.7 billion before the save's store changes.
- **The first check after a pull, or in a new checkout,** asks about every file no answer covers: 42 s in a new checkout of the large test project. rulebook stops waiting after 30 s and lets that write through. The check adds a layer every 500 files, so the next one goes on from there.
- **A write under a law waits for its proof.** A law of one line fits the limit, at 0.15 to 0.19 s for such a save. One through a constructor that checks its argument takes 0.31 s, and the longest in the large test project 17 s. Proving faster is work of its own, on the first build's laws. Until it is done, those writes miss the limit.
- **Beside a running build,** a check takes no lock. It starts from the newest whole layer that build has published.

### The five questions

1. **One Precedent?** rust-analyzer. An open file's text takes the place of the file on disk, and one set of questions answers for both.
2. **For the whole Module?** Yes. That no process stays alive is the save's deviation.
3. **What does the work need?** The text, what the file declared before, who uses it, and the errors already there.
4. **Does today's Architecture support it?** Once the save's index replaces the whole record. This is built on it.
5. **One simple call?** Yes, `check(changes)`, for a save, a write, `--staged` and a named file.

### Decisions

`docs/decisions/111`, "A write is checked as a save that compiles nothing":

> A check of its own for an unsaved text grows slower than the save's, and gives other errors. So the compiler has one check, which takes changed files wherever their text comes from. What a write works out is kept apart, where only the next write reads it, because an app runs what `.sharp/` holds.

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
+ - A PHP# developer can check a file's text before it is saved, and see what it breaks in other files.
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

The line on salsa gets one sentence:

```diff
+ An unsaved text is an input in place of its file, as an editor's open file is there.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

`sharp build --stdin-input <file> [--reporting-format json]` stays as it is: exit 0 with no error, 1 with one.

### Depends on

As today.

## Related work

- `docs/designs/a-save-reads-what-the-edit-reaches`: the index, the layers and the questions. This is built after its last push.
- `docs/designs/a-check-names-the-app`: a project's own checks run inside the compiler.

## Overlaps

- **`--staged` and a named file** share the write's old path today, and move into the same call.
- **Which errors a write prints** is built on the old path now, because rulebook waits for it. Its tests stay, and its filter goes with that path.

## Plan

One task, after the last push of the save's design:

1. `Server::check(changes)`, with the save on it.
2. `--stdin-input`, `--staged` and named files on it. Their old path, `restored_server` with a scope, is deleted.

## Verification

1. **The same errors:** for the 12 edits the save's design lists, the errors a write prints in the written file are a saved build's, byte for byte. In other files they are that build's less the ones of the build before. `--staged` after each edit prints that whole build's errors.
2. **Nothing an app reads changes:** after a write, every file of `.sharp/` outside `writes/` is byte for byte what it was, also with another file saved and not built.
3. **Ten files written and saved in turn, no build between:** the tenth prints none of the first nine's errors in other files. By the service's own count, it asks no method that only their edits reach.
4. **A refused write, then its fix:** the fix prints no error that only the refused text had.
5. **A checkout nobody built:** the second write reads and adds no more than it does in a built one.

## Done when

On the `sharp` the CI run built, `benchmark/speed.php <sharp> --project <the large test project> --write <file>` prints at most 0.25 s, 5 billion instructions and under 100 MB, median of 5 with the load beside it, for a wrong type inside the most used class, for a parameter added to its constructor, for that parameter right after another write of the same file, and for a method that a law of one line reads. The second write in a checkout with an empty `.sharp/` meets them too. It fails today, at 2.07 s and 712 MB at best.

## Revisions

3. Each write adds a small layer, and the wait for a slow law is stated. Refused in 2: one file that each write wrote whole, and a law's time as if it always fit.
2. A write keeps its answers where only the next write reads them, and compiles nothing. Refused in 1: a check that changed `.sharp/`, and costs it left out.
1. First version.
