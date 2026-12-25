# A large project proves its laws in half a second

## Request

12-24, on a table that says "First build 42 s":

> 3s max

- **"3s max":** proving the laws is 24.2 s of a first build. It becomes 0.4 s. The rest of the build has a design of its own.

## Related requests

- **11-30:** "how do we solve this though? working against lean seems dodgy; is that their direction? does it make sense to stick to the old format? how hacky is the new format?" and "loop me in". So he decides this before any of it is built.
- **11-20:** "THE GOAL IS RAW FUCKING SPEED. We want INSTANT compilation." and "Not by skipping shit. Not by cahcing shit. By being fucking fast."
- **10-21:** laws and their proofs are written in PHP#, and nobody reads Lean. That stays.
- **12-24:** "Build it.", to a build that prints the value that breaks a false law.

## Problem

An agent builds a fresh checkout of a large project. It takes 34.5 s, 24.2 s of them for 830 laws. One law took 17 s and ended unproven, though it is true. Each new checkout and CI run waits the same.

### Cause

1. The agent waited 24.2 s for the laws. The build's own log says so, on 0.24.154.
2. Lean searched for proofs in nearly all of that time. Loading Lean took 0.5 s, and checking the finished proofs 3.8 s of one core.
3. Lean is a proof assistant: a person writes its proofs. PHP# gives it only the same fixed steps for every law. In the longest law those steps read every fact again 37 times.

**Root cause:** decision 057 proves laws with Lean, "Lean stays underneath". The Module's Precedent is Dafny, which gives each law to a solver, a program made to find such answers alone.
**Also causes:** the build holds 1,360 MB while it waits. Lean's files are 129 MB of the download. A true law stays unproven. Searched: every design here and the Board, for "Lean".
**Proof:** 817 of the same laws, given to the solver cvc5: 0.25 to 0.29 s on Linux, 0.33 to 0.40 s on the Mac, all proven. Given to Lean: 24.2 s. The other 13 were each proven by cvc5 too, in an earlier wording of their queries.
**Decided by:** the language owner.

## Why

A fresh checkout, a CI run and a save answer at once, so agents write laws without a cost.

## Goal

"Absurdly fast compilation, laws, and checking".

## Current state

`sharp build` proves each law with Lean, which it carries and unpacks once on each machine.

## Solution

`sharp build` asks a solver about each law, as Dafny does. Lean leaves PHP#.

## User's perspective

- **They get** a large project's laws proven in 0.4 s, and the value that breaks a false law, also where the build finds none today.
- **They download** 121 MB less.
- **Stays:** every law and proof body as it is written, every law that is proven today, and every error's text.
- **They give up** one check. Today a second program, Lean's kernel, checks each proof that Lean's search finds. The solver's answer is final, as in Dafny, so a fault in it could pass a false law. None of the 817 answers was wrong: a separate checker, Ethos, read a proof of each. In the build it would cost 29 s of processor time in place of 5.

## UX

1. An agent builds a fresh checkout. The laws take 0.4 s, and the build prints what it prints today.
2. It writes a law that is false:

```diff title="sharp build"
  error[law-unproven]: law timesIsZero is not proven
    when n > 0, still to show: m.add(m.times(n - 1)).amount == 0
+   fails for: m = Money(1, ""), n = 1
    help: the law for a smaller n is the call Money.timesIsZero(m, n - 1)
```

3. It reads the value, and changes the law.

He approved the line `fails for` on 12-24. Otherwise today's text stays. UX.md: none, because its section "Build a project" names no error.

## Architecture

```diff title="sharp build, with laws to prove"
  sharp build
    read and check the code                       <- as today
    crates/sharp-laws                             <- was crates/sharp-lean
-     translate each law, and the code it reaches, to Lean
-     unpack Lean, load its library, elaborate every module
-     search a proof with fixed steps, then freely
-     check the proof with Lean's kernel
+     refuse a law or a method that calls itself on a value that isn't smaller
+     translate each case of a law to one question
+     ask libexec/sharp/cvc5, one per core, law after law
+     no: proven.  yes, with values: false.  unknown: not proven
    refuse the files whose law isn't proven       <- as today
    keep each outcome in .sharp/proofs.json       <- as today
```

**The fault today.** A law needs a yes or a no. Lean helps a person who writes a proof.

**The boundary.** `sharp-laws` turns PHP# into questions and answers into errors. cvc5 only answers, over its standard input and output, in SMT-LIB, the language every solver reads. 

### One question for each case of a law

`questions.md`, beside this file, holds how each part of PHP# is written as a question, and what each answer leads to. Its rules:

- **A case is one question:** each `if`, each `match` arm and each `return` of a law's body. It asks for values that break the claim, so "no such value" means proven. The laws the body calls are facts in it.
- **A method that calls itself** is unfolded once for each call the case names, as Dafny does. A call of the law itself on a smaller value is what proves a claim about it.
- **"A smaller value" is checked before any question,** in one place, the analyzer. Only Lean caught the one hole known in it, which 0.24.202 closes.
- **The limit is a count of the solver's steps, never a time,** so a law ends the same way on every machine. A law that stays open takes 0.05 s, and 0.35 s at most.

### What goes, and what comes

`how-it-is-built.md`, beside this file, lists each file, job and spec section that goes with Lean, and where cvc5 comes from. The archive gains cvc5, 7.9 MB compressed under a BSD licence, and loses Lean's 129 MB.

### Time and load

The Mac had a load of 11 for Lean and of 24 for cvc5. The processor works 4 to 5 s in place of 192 s for Lean's search alone. One solver holds 65 MB at most.

A save that proves one law starts one solver, which takes 2 ms on Linux.

A prototype wrote the questions, so these times leave that out. Today's translation for Lean takes 0.2 s of one core.

### The five questions

1. **One Precedent?** Dafny, whole: questions in SMT-LIB, a solver beside the compiler, one unfolding, a count of steps as the limit, values for a false law. The one deviation is cvc5.
2. **For the whole Module?** Yes. `Precedent.md` names Dafny, and Lean was the deviation.
3. **What does the work need?** The code a law reaches, and its claim.
4. **Does today's Architecture support it?** No. Its translation writes for Lean, so it is rewritten.
5. **One simple call?** Yes: `sharp build`.

### Decisions

`docs/decisions/116-a-solver-proves-the-laws.md` replaces 109, whose file goes, and the parts of 057 on Lean:

> A law is a claim over every value, and nobody writes its proof but in PHP#. So a solver proves it, as in Dafny, and its answer is final. Lean was refused, because it is made for a person who writes proofs, and took 24 s where the solver takes 0.4. A second program that checks each proof was refused, because it costs six times the solving and found no fault.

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
- - Laws: Dafny. The verifier runs inside the compiler on every build.
- - How the law checker starts: Lean's compacted regions. Its loaded library is one file, mapped into memory.
+ - Laws: Dafny. The verifier runs inside the compiler on every build, and asks a solver that ships beside it.
+   - Deviation: the solver is cvc5 <- a law about a `Map` is proven.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

```diff
  - The engine, libexec/sharp/php-http, which runs programs, tests and Composer.
  - The standard library, sharp/composer/library, which ships beside sharp.
  - Composer, libexec/sharp/composer.phar, which resolves and installs packages.
- - Lean, which PHP#'s build puts into sharp, and which proves a project's laws on every build.
+ - cvc5, libexec/sharp/cvc5, which says for each law whether any value breaks it.
```

## Related work

Decisions: `docs/decisions/057-laws-and-lean-files.md` keeps what a law is and how its body proves it.

Designs:

- `the-law-checker-starts-ready/design.md` is replaced.
- `a-false-law-shows-its-value/design.md` runs a law's own code on values, once the interpreter is in `sharp`. It then takes the place of the small values here, and tries the solver's values first.
- `a-save-reads-what-the-edit-reaches/design.md` cuts the rest of a save, and keeps `proofs.json`.

Other projects: none.

## Overlaps

- "Calls itself on a smaller value" stood in the analyzer and in `sharp-lean`. The analyzer owns it.

## Verification

1. Every law of the spec, the library, PHP#'s own tests and the frozen project ends as before: `sharp/bin/spec`, the tests of `sharp/mago/tests/laws.rs`, and the frozen project's build. A law that Lean leaves open may be proven.
2. Every error of a law reads as before, but for `fails for`.
3. Each law of those tests has a false twin, which is refused.
4. The ways to call itself on a value that isn't smaller, about 60, are each refused: a test for each.
5. The facts of every question, without its claim, have a value that meets them, so no law is proven from a contradiction.
6. Ethos reads a proof of each of those laws once, before this ships.
7. A clean machine with the install alone proves a law, on each platform: CI's `ARCHIVE`.

## Done when

On the `sharp` that CI built, on the Mac test host:

1. A first build of the frozen project gives its laws at most 0.6 s, the median of 3, with the load beside it. Today: 24.2 s.
2. A save that proves one law spends at most 0.03 s on it, by the build's log.
3. `git grep -lwE 'Lean|elan|olean' -- sharp .github docs/spec.md` prints nothing.
4. The archive is at least 110 MB smaller than 0.24.201's.

## Revisions

1. First version.
