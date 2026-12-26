# A save never calls a used member unused

## Request

None of the language owner's for this fault. A web app of ours reported on 12-26 that a build named four used members as unused.

## Related requests

- **12-12**, on a check of every file after each save: "yes, this shoudl be incremental. if it's not it's abug."

## Problem

The web app built its unchanged files and read `Property "output" is never used`, with three more like it. All four are used in the same class. The app's own check refuses each such line, so a correct change could not be committed. The false lines came back on every build until another edit removed them.

### Cause

1. A save changes a method's signature. A class that calls it is checked again, but only in the methods that call it. The other methods are skipped, because nothing in them changed.
2. The check for unused members then runs on that class. It reads the uses this pass found, so it doesn't see a use in a skipped method.

**Root cause:** a save checks a class in parts, but the unused check still reads its uses as if the whole class was just checked. `class_like/mod.rs` hands it `artifacts.symbol_references` alone.
**Also causes:** nothing else found, on the Board or in the designs. The check for properties that are written and never read takes the same uses, so it has the same fault.
**Proof:** on 0.24.223, `Stores.owner` alone uses the property `seen`, and `Stores.open` calls `Spent.count`. A first build is clean. A new parameter on `Spent.count` gives "Property `seen` is never used". An edit after which `Stores` is checked whole is clean again.
**Decided by:** the PHP# orchestrator.

## Why

A developer can trust each line a build prints, and `--fix` never renames a member that is used.

## Goal

"it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something"

## Current state

After some saves a build prints a used private member as unused, and prints it again on each later build.

## Solution

A class checked in parts is judged on all its uses: the ones this save found, and the kept ones of the methods it skipped.

## Ways

| What has to be true | A: add the kept uses of the skipped methods | B: check a class whole when one method changes | C: judge unused members after the whole project |
| --- | --- | --- | --- |
| No used member is called unused | yes | yes | yes |
| A save checks only what its edit reaches | yes | no | no, it reads every class |

## User's perspective

- **They can** act on each unused member a save names.
- **Stays:** every true unused member is still named, on a first build and on a save.
- **They give up** nothing.

## UX

The case above prints "No issues found." UX.md: none.

## Architecture

```diff
  a class is checked again, in part
    uses found by this pass
+   the kept uses of each method this pass skipped
    the check for unused members reads both
    the check for properties never read reads both
```

- **The fault:** the skipped methods' uses are kept already, but they join the others only after the check ran.
- **The boundary:** the service that decides which methods are skipped also hands over their kept uses.

The five questions:

1. Yes, rust-analyzer: an answer about a class rests on all its parts, whichever of them ran again.
2. Yes.
3. One fact, the uses in each method. It stands once, with the method's kept answer.
4. Yes. The analyzer already takes uses from outside the pass, as `additional_symbol_references`.
5. Yes, no call is added.

No decision is added.

## sharp, `sharp/mago`

### Capabilities

None added, changed or removed.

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

Unchanged: rust-analyzer decides what an edit makes wrong.

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

Unchanged.

## Related work

Decisions: none.
Designs: [a-save-reads-what-the-edit-reaches](../a-save-reads-what-the-edit-reaches/design.md) keeps one answer for each method. This rule holds there too.
Other projects: none.

## Overlaps

none.

## Verification

A test in `sharp/mago/crates/orchestrator/tests` makes the edit of the Proof, and one each for a private method and for a property that is only written. Each gives the errors a first build of the same files gives. It fails before the change.

## Done when

1. The case of the Proof prints "No issues found." after the edit.
2. On a generated project with private members in every class, 200 random edits, one at a time, each print what a first build of the same files prints.

## Revisions

1. First version.
