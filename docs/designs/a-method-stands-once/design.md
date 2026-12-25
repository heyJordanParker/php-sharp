# The build refuses a method whose code another method already holds

## Request

The language owner, 12-25:

> being able to find similar code with our CLI? or manual checks for it?

- The build finds it at each save. Nobody has to run a check, or remember to.

> can we make this reliable enough so this is an error, not a warning?

- Yes, for equal code: two methods with the same types and the same code always give the same answer. Alike code stays out, because no measure of "alike" is right every time.

> is this a new CLI command and old one, what does it do? how does it fit in the other commands/ how is it used?

- No command is added, and `sharp show` stays as it is. The search by a piece of code, which the first answer named, is refused below by a run.

> this isn't a proposal.

- This design, then its Proposal.

## Related requests

- **12-23:** "it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something". The error comes in the save that adds the method.
- **12-25,** on what stops agents' mistakes: "No, this just slaps a tool on that won't work with the very programming language we're developing". So it is an error of the compiler.

## Problem

An agent needs a column's name for a property, and writes the method. It doesn't know that the class beside it has the same one, so it has no name to search for. In PHP#'s own library `DbContext.columnOf` and `ModelSchema.columnName` are the same line of code. A fix in one leaves the other wrong. The large project we test with holds between 35 and 59 such copies in 9,541 methods.

## Why

A rule that stands once is changed once. An agent finds the method that is there at the moment it writes the second one.

## Goal

"FULL coverage of any issue & instant feedback if the agent messed up something"

## Current state

The build accepts any number of equal methods.

## Solution

A method that has the same types and the same code as another is a compile error, which names the other one.

## User's perspective

- **They can** trust that a rule written as a method stands in one place.
- **They no longer** search for copies by hand.
- **Stays:** `sharp show`, and code that is alike but not equal.
- **They give up** nothing. An app with copies gets an error for each, and removes it.

## UX

An agent adds `ModelSchema.columnName` and saves:

```text
error[same-method]: `ModelSchema.columnName` has the same code as `DbContext.columnOf`.
  app/Data/ModelSchema.sharp:128
  = Help: Keep one of them, and call it from both places. `DbContext.columnOf` is private,
    so declare it `internal`, or move it to a class that both use.
```

1. The agent makes `DbContext.columnOf` internal, calls it, and deletes its own. The build passes.
2. Through rulebook the same error refuses the write.

UX.md: none, because the Module's User meets text only.

## Architecture

```diff
  sharp/mago, the analyzer
    each method, checked on its own
+     gives a hash of its types and its code, with every name resolved and its parameters and locals numbered
    the whole project, as `unused-method` reads it
+     one index from a hash to its methods. A hash with two methods is the error
```

**When two methods are the same:** their parameter types, return type, `async` and effects are equal, and so is their code once formatting, comments, and the names of parameters and locals are set aside. Every other name is the declaration it resolves to, so the same text over two imports is not the same.

**What it leaves out,** each by a case in our code:

- A method with `this`, unless both stand in one class. `FakeClock.advance` and `FakeRateLimits.advance` read alike and change different objects.
- An override, and a method that implements an interface. `SystemHttp.get` and `FakeHttp.get` each have to be there.
- A body of fewer than 20 words and signs. `=> text.trim()` says less than the name of the method that would replace it.
- Tests, and installed packages. A test states its case whole, and nobody edits a package.

**Run on what we have,** by a script that compares the text of each method, with parameters and locals numbered:

```text
                          methods   refused
PHP#'s library              1,676         3
the large test project      9,541   35 to 59
```

All three in the library are real: `columnOf` and `columnName`, `readComplete` and `readUnion`, and `readDescribeRequest` in two classes. None is a false alarm. The large project is counted and never read. 24 of its 59 have the same name in two classes, so they may implement one interface, which the script can't see and the compiler can.

**A search by a piece of code is not built.** I tried one on the library, by the words and pairs of words that code shares, with five pieces an agent could write. It put the right method first for one of the five. An error needs no search, and the agent gets it without asking.

**Cost for a save:** one hash for each method that is analyzed again, and one lookup. The save's limit of 0.25 s and 5 billion instructions holds.

The five questions:

1. One Precedent, SonarQube's S4144.
2. The Module's others hold.
3. A method's code is stored once. Whether two are equal is worked out.
4. The analyzer has each method with its names resolved, and an index of the whole project for `unused-method`.
5. No call is added.

No Decision is added.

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
 - A PHP# developer can see the line of code each error is about.
 - A PHP# developer can state what a method or a constructor takes.
 - A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
+- A PHP# developer can have the build refuse a method whose code another method already holds. (not built)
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
 # sharp
 
 - The commands: the .NET CLI. `new web|console`, `run --urls`, `watch`, `test`, `publish`, `restore` and `add package`.
 - Several projects under one lock: Cargo's virtual workspace. `members`, one lock at the root, a command at the root acts on every member, and one in a member acts on that member.
 - Migrations: Entity Framework Core. `migrations add` and `database update`.
 - Laws: Dafny. The verifier runs inside the compiler on every build.
 - What a save works out again: rust-analyzer's salsa. Each answer is worked out once per change and shared, and installed packages are durable inputs, checked again only when the installed set changes.
 - What each word is: the semantic token types of the Language Server Protocol.
 - A method's condition: Ada 2012's `Pre`, shown at each call as SPARK does.
 - Dependency injection: .NET's. `singleton`, `scoped` and `transient` services, given through constructors.
 - A test on the real thing: Blood's `blood test`. The test module names the real effect, since only a module creates one, and the test runs among the others.
 - Which tests run again: Bazel's `bazel test`. A test whose inputs are the ones it last passed with is not run. A failed test, and one with an external dependency, always runs. PHP# reads each test's inputs from the code, by rapid type analysis, where Bazel reads them from a BUILD file.
 - A project's own checks: Roslyn's analyzers. An analyzer gets the program as the compiler read it, an attribute's arguments included, and never runs the program's code.
 - How an error reads: the Rust compiler. The message, the file and line, the line of code with a mark under each part, then the note and the help. An agent gets what a person gets.
 - Questions about the code: gopls. A name is written as the code writes it, `go_symbol_references` gives each use with its line, and `go_package_api` gives what a package offers.
+- Two methods with one code: SonarQube's rule S4144, "Methods should not have identical implementations".
```

Deviations: S4144 compares the methods of one class, and this compares the project's, because PHP# sees all of it. S4144 leaves out one-line methods, and this leaves out short ones, because `columnOf` is one line.

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
```

### Depends on

- What it uses today.

## Related work

Decisions: none.

Designs:

- `a-save-reads-what-the-edit-reaches/design.md`: the hash of a method is one more answer in its store.

## Overlaps

none

## Plan

1. The library's three copies are removed.
2. The error, once the store of `a-save-reads-what-the-edit-reaches` is on `master`.

## Verification

- A test of the analyzer for each case above, refused and left out.
- `sharp build` of the library: 0 `same-method`, and 3 on the commit before step 1.

## Done when

- In a new project, a second method with the first one's code under other parameter names stops `sharp build` with the error in `## UX`.
- A save on the large test project stays within its limit, by `benchmark/speed.php`.

## Revisions

- 1: the first.
