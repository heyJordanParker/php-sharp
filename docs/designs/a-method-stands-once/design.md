# The build refuses code that already stands in another method, and `sharp show` lists what is like it

## Request

The language owner, 12-25:

> being able to find similar code with our CLI? or manual checks for it?

- Both. The build finds equal code at each save, and nobody has to run a check. `sharp show` finds alike code.

> can we make this reliable enough so this is an error, not a warning?

- Yes, for equal code: a whole method, or a block of 100 tokens. Every case it finds in PHP#'s library is a real copy.
- No, for alike code. Aroma finds `SortedSet.intersect` and `SortedSet.subtract` 91% alike, and they do the opposite. So alike code is shown and never refused.

> is this a new CLI command and old one, what does it do? how does it fit in the other commands/ how is it used?

- The old one. `sharp show Order.total` prints a method and every use of it today. After this it also lists the methods most like it.

> this isn't a proposal.

- This design, then its Proposal.

## Related requests

- **12-23:** "it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something".

## Problem

An agent writes code the project already has. It doesn't know the other place, so it has no name to search for. A fix in one place leaves the other wrong. Three kinds:

- **A whole method.** In PHP#'s library `DbContext.columnOf` and `ModelSchema.columnName` are the same line of code. The large project we test with holds between 35 and 59 such copies in 9,541 methods.
- **A block inside another method.** In the library two methods of `Worker` build the same four objects by the same lines. In the large project, 60 pairs of methods outside its tests share 100 tokens in a row.
- **Alike and not equal.** `DbContext.toCell` and `QueryText.cell` turn the same values into the same cells, and differ in their last line.

## Why

A rule that stands once is changed once.

## Goal

"FULL coverage of any issue & instant feedback if the agent messed up something"

## Current state

The build accepts any number of equal methods.

## Solution

Two parts, by what can be known for certain:

1. **Equal code is a compile error,** which names the other place: a whole method, or a block of 100 tokens over at least 10 lines.
2. **Alike code is listed** by `sharp show <method>`, with how much of the method each one shares.

## User's perspective

- **They can** trust that no method and no long block stands twice, and see what is like a method before they write or change one.
- **Stays:** everything `sharp show` prints today, and code that is alike.
- **They give up** nothing. An app with copies removes them.

## UX

An agent adds `ModelSchema.columnName` and saves:

```text
error[same-method]: `ModelSchema.columnName` has the same code as `DbContext.columnOf`.
  app/Data/ModelSchema.sharp:128
  = Help: Keep one of them, and call it from both places. `DbContext.columnOf` is private,
    so declare it `internal`, or move it to a class that both use.
```

The agent makes `DbContext.columnOf` internal, calls it, and deletes its own. Through rulebook the same error refuses the write.

A block:

```text
error[same-block]: these 12 lines of `Refunds.export` also stand in `Orders.export`.
  app/Refunds.sharp:7
  = Help: Move them into one method, and call it from both places.
```

Before a change, an agent asks what is like `DbContext.toCell`:

```diff
 $ sharp show DbContext.toCell
 Sharp/Data/DbContext.sharp:504
 private Any? toCell(Any? value, Class<Any?> type, Dialect dialect)
 
 2 uses
   ...
+
+Like it:
+  89%  Sharp.Data.QueryText.cell   Sharp/Data/QueryText.sharp:33
```

It changes both or joins them. A class, a property and a namespace print what they print today.

`sharp/mago/UX.md`:

```diff
+## See which methods are like one
+Sees: after the uses, `sharp show Order.total` prints "Like it:" and up to 5 methods, each with its share, name, file and line. With none like it, the part isn't there.
+Goes to: the shell.
```

He asked how the search is used, and has not approved this output yet.

## Architecture

```diff
  sharp/mago, the analyzer
    each method, checked on its own
+     gives a hash of its types and its code, with every name resolved and its parameters and locals numbered
    the whole project, as `unused-method` reads it
+     one index from a hash to its places. A hash with two places is the error
+     each block of 100 tokens that starts at a statement gives a hash too
  `sharp show <method>`
    reads the declaration and its uses from the last build
+     asks the search, by Aroma's method, over the trees of the project's methods
```

**When two methods are the same:** their parameter types, return type, `async` and effects are equal, and so is their code once formatting, comments, and the names of parameters and locals are set aside. Every other name is the declaration it resolves to, so the same text over two imports is not the same.

**When two blocks are the same:** SonarQube's size, 100 tokens in a row over at least 10 lines, compared as a method's code is. The longest run two places share is one error, and two equal methods are one `same-method`.

**What the errors leave out,** each by a case in our code:

- Two classes that each read their own members, as `FakeClock.advance` and `FakeRateLimits.advance`. The names resolve to different members, so they aren't equal.
- An override, and a whole method that implements an interface. `SystemHttp.get` and `FakeHttp.get` each have to be there.
- A whole method of fewer than 20 tokens. `=> text.trim()` says less than the name of the method that would replace it.
- A constructor, as a whole method. Nobody can call one from two classes' places.
- A member of an `extension` block takes the block's receiver as part of its code, so `List.map` and `Set.map` aren't equal.
- Tests, and installed packages. A test states its case whole, and nobody edits a package.

**Run on what we have,** by scripts that number parameters and locals. They don't resolve names, so the compiler finds fewer:

```text
                          methods   same method   pairs sharing a block of 100 tokens
PHP#'s library              1,676             3                                     0
the large test project      9,541      35 to 59                                    60
```

I read every case in the library, which agents write, and none was two rules that only look equal today. The three methods are `columnOf` and `columnName`, `readComplete` and `readUnion`, and `readDescribeRequest` in two classes. Five more pairs share 60 tokens, and each is one rule in two places. None reaches 100. The large project is counted and never read.

**Most copies there are shorter than a block.** It holds 1,672 exact copies of 5 lines or more, tests included, and 62 of 20 lines or more. SonarQube's size stays, because its users run it on every language.

**Why alike is no error.** I ran Aroma's own code over the library, with a reader for PHP#. It finds every equal pair at 100%, and real near copies, such as `BigInteger.compared` and `Decimal.compared` at 93%. In the same range stand `intersect` and `subtract` at 91%, and `isAbstract` and `isEnum` at 86%. Joining those would be wrong.

**Why `sharp show` takes a method's name and no loose code.** I wrote eight pieces the way an agent would before it knows the library, each doing what a library method does. Aroma's own search put the right method first for 2 of 8, and among its first four for 3. Such a list misleads. Asked with a whole method, it found every copy.

**Cost:** for a save, the hashes of each method that is analyzed again, and one lookup for each. The large project has 27,483 places where a block can start, so the index of blocks holds about 220 KB. For the search, Aroma's code in JavaScript read that project's 11,481 methods in 2.4 s, and `sharp` holds the parsed trees of the last build.

The five questions:

1. The errors copy SonarQube, and the search copies Aroma. Neither uses a part of the other.
2. The Module's others hold.
3. A method's code is stored once. Whether two are equal or alike is worked out.
4. The analyzer has both already: resolved names, and a whole-project index for `unused-method`.
5. `sharp show` keeps its one call.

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
-- A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
+- A PHP# developer can trust that every call meets that condition.
+- A PHP# developer can trust that no code stands twice in a project. (not built)
 - A PHP# developer can have a project's laws proven.
 - A PHP# developer can see the smallest value tried that breaks a law. (not built)
-- A PHP# developer can have the build refuse a method that reads a table and then writes it outside a transaction. (not built)
+- A PHP# developer can trust that no method reads a table and then writes it outside a transaction. (not built)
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
+- A PHP# developer can see which methods are like one, by its name. (not built)
 - A PHP# developer can draw a machine's graph.
 - A PHP# developer can check the effects a project declares against what its tests ran.
 - A PHP# developer can inspect the configured extensions.
 - A PHP# developer can list the files sharp processes.
 - A PHP# developer can get shell completions.
```

### Precedent

```diff
 # sharp
 
 (its lines stay as they are)
+- Code that stands twice: SonarQube. Its rule S4144 for two methods with one code, and its duplicated block, 100 tokens in a row over at least 10 lines.
+- Methods that are alike: Aroma, Facebook's code search.
```

One deviation: S4144 passes over a method of fewer than two statements, and we measure 20 tokens instead, since in PHP# one expression often holds a method's whole logic.

Deviations: S4144 compares the methods of one class, and this compares the project's, as SonarQube's blocks do. S4144 leaves out one-line methods, and this leaves out short ones, because `columnOf` is one line. SonarQube ignores what strings say, and this compares them, because two messages are two rules.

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
2. The two errors, once the store of `a-save-reads-what-the-edit-reaches` is on `master`.
3. `sharp show` lists what is like a method.

## Verification

- An analyzer test for each case above.
- `sharp build` of the library: 0 `same-method` and 0 `same-block`, and 3 `same-method` on the commit before step 1.

## Done when

- In a new project, a second method with the first one's code under other parameter names stops `sharp build` with the error in `## UX`.
- A block of 100 tokens over 10 lines, pasted into another method, stops it with `same-block`. One of 99 tokens doesn't.
- `sharp show DbContext.toCell` lists `QueryText.cell`. On the large test project it takes at most 0.3 s more than the same command without the list, the median of 5.
- A save on the large test project stays within its limit, by `benchmark/speed.php`.

## Revisions

- 1: the first.
- 2: equal blocks are an error too. `sharp show` lists alike methods, after a run of Aroma's own method.
