# A large project proves its laws in 7 processor seconds, not 135

## Request

12-24, on a table that says "First build 42 s":

> 3s max

- **"3s max":** the laws are 24.2 s of a 34.5 s first build. This takes their part, and the rest has a design of its own.

12-26:

> I want to time everything in processor seconds, not clock seconds. In all proejcts.

- The laws use 7.1 processor seconds in place of 135.5. That is over his 3 alone, so a later cut has to lower it.

## Related requests

- **11-30:** "how do we solve this though? working against lean seems dodgy; is that their direction? does it make sense to stick to the old format? how hacky is the new format?" and "loop me in".
- **11-20:** "THE GOAL IS RAW FUCKING SPEED. We want INSTANT compilation." and "Not by skipping shit. Not by cahcing shit. By being fucking fast."
- **10-21:** laws and their proofs are written in PHP#, and nobody reads Lean. That stays.

## Problem

An agent builds a fresh checkout of a large project. It takes 34.5 s, 24.2 s of them for 830 laws. One law took 17 s and ended unproven, though it is true. Each new checkout and CI run waits the same.

### Cause

1. The agent waited 24.2 s for the laws. The build's own log says so, on 0.24.154.
2. Lean searched for proofs in nearly all of that time. Loading Lean took 0.5 s, and checking the finished proofs 3.8 s of one core.
3. Lean is a proof assistant: a person writes its proofs. PHP# gives it the same fixed steps for every law.

**Root cause:** decision 057 proves laws with Lean, "Lean stays underneath". The Module's Precedent is Dafny, which gives each law to a solver, a program made to find such answers alone.
**Also causes:** the build holds 1,360 MB while it waits. Lean's files are 129 MB of the download. A true law stays unproven. Searched: every design here and the Board, for "Lean".
**Proof:** 817 of the same laws, given to the solver cvc5: 0.20 to 0.28 s, all proven. Given to Lean: 24.2 s.
**Decided by:** the language owner.

## Why

A fresh checkout, a CI run and a save answer at once, so agents write laws without a cost.

## Goal

"Absurdly fast compilation, laws, and checking".

## Current state

`sharp build` proves each law with Lean, which it carries and unpacks once on each machine.

## Solution

`sharp build` asks a solver about each law, as Dafny does. Lean leaves PHP#.

## Ways

| | Lean | cvc5 |
| --- | --- | --- |
| "3s max" for a first build, by the clock as he said it | no, 24.2 s | yes, 0.4 s of it |
| "Not by skipping shit. Not by cahcing shit." | yes | yes |
| laws and proofs written in PHP# | yes | yes |
| each law ends as it does today | yes | yes |

## User's perspective

- **They get** a large project's laws proven in 7 processor seconds in place of 135, and the value that breaks a false law, also where the build finds none today.
- **They need** 130 MB of memory for it, in place of 1,360.
- **They download** about 120 MB less.
- **Stays:** every law and proof body as it is written, and every error's text. 
- **Every law ends as it does today.** A prototype inside `sharp` wrote the question of each law of the large project from PHP#'s own code. All 830 that 0.24.214 judges are proven, and each is refused once its claim is turned false. The 2 whose file has errors stay unjudged, with today's text. The 24 laws of the spec end as the spec says. Laws over a `Map`, a lambda, a loop that filters and a value of an interface are among those tried.
- **They give up** one check. Today a second program, Lean's kernel, checks each proof that Lean's search finds. The solver's answer is final, as in Dafny, so a fault in it could pass a false law. `how-it-is-built.md` holds what a second check would cost.

## UX

1. An agent builds a fresh checkout. The laws take 7 processor seconds, spread over its cores, and the build prints what it prints today.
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
+     ask cvc5, a library inside sharp, on every core
+     no: proven.  yes, with values: false.  unknown: not proven
    refuse the files whose law isn't proven       <- as today
    keep each outcome in .sharp/proofs.json       <- as today
```

**The boundary.** `sharp-laws` turns PHP# into questions and answers into errors. cvc5 only answers. It is linked into `sharp` and reads each question from memory, in SMT-LIB, the language every solver reads.

### One question for each case of a law

A question holds one case of a law, and asks for values that break its claim. "No such value" means proven. A method that calls itself is unfolded once for each call the case names, as Dafny does, and the analyzer first checks that each such call takes a smaller value. The limit counts the solver's steps, so a law ends the same way on every machine. `questions.md` holds these rules whole, and how each part of PHP# is written as a question.

### What goes, and what comes

`how-it-is-built.md`, beside this file, lists each file, job and spec section that goes with Lean, and where cvc5 comes from.

### Time and load

Of the 7.1 processor seconds, 0.8 write the questions, 0.8 order them and 5.5 solve them. `how-it-is-built.md` holds each run.

### The five questions

1. **One Precedent?** Dafny, whole, with two deviations: the solver is cvc5, and it runs inside `sharp`.
2. **For the whole Module?** Yes. `Precedent.md` names Dafny, and Lean was the deviation.
3. **What does the work need?** The code a law reaches, and its claim.
4. **Does today's Architecture support it?** No. Its translation writes for Lean, so it is rewritten.
5. **One simple call?** Yes: `sharp build`.

### Decisions

`docs/decisions/116-a-solver-proves-the-laws.md` replaces 109, whose file goes, and the parts of 057 on Lean:

> A law is a claim over every value, and nobody writes its proof but in PHP#. So a solver proves it, as in Dafny, and its answer is final. Lean was refused, because it is made for a person who writes proofs, and took 135 processor seconds where the solver takes 7. A second program that checks each proof was refused, because it adds 29 processor seconds to a first build.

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
+ - Laws: Dafny. The verifier runs inside the compiler on every build, and asks a solver.
+   - Deviation: the solver is cvc5 <- a law about a `Map` is proven.
+   - Deviation: it runs inside sharp <- 130 MB in all, and nothing to start.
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
+ - cvc5, a library linked into sharp, which says for each law whether any value breaks it.
```

## Related work

Decisions: `docs/decisions/057-laws-and-lean-files.md` keeps what a law is and how its body proves it.

Designs:

- `the-law-checker-starts-ready/design.md` is replaced.
- `a-false-law-shows-its-value/design.md` runs a law's own code on values, once the interpreter is in `sharp`. It then replaces the small values here.
- `a-save-reads-what-the-edit-reaches/design.md` cuts the rest of a save, and keeps `proofs.json`.

Other projects: none.

## Overlaps

- "Calls itself on a smaller value" stood in the analyzer and in `sharp-lean`. The analyzer owns it.

## Verification

`verification.md` lists each check: every law of the spec, the library, PHP#'s tests and the frozen project ends as before, each has a false twin that is refused, and a second program reads a proof of each once before this ships.

## Done when

On the `sharp` that CI built, on the Mac test host:

1. A first build of the frozen project spends at most 7.5 processor seconds on its laws, the median of 3, from the first question written to the last answer. Today: 135.5.
2. A save that proves one law spends at most 0.03 processor seconds on it, and one that breaks a law at most 0.2, by the build's log.
3. The laws of that first build add at most 200 MB to its peak memory. `ps` shows no process of a solver.
4. `git grep -lwE 'Lean|elan|olean' -- sharp .github docs/spec.md` prints nothing.
5. The archive is at least 110 MB smaller than 0.24.201's.

## Revisions

- 4: the prototype writes all 830 laws of the large project from PHP#'s own code, and each ends as today. Time counts from the code on. A value of an interface is decided.
- 3: the second check has its price, and a law that stays open ends in 0.13 s.
- 2: the solver runs inside `sharp`, on 130 MB. A broken law answers in 0.13 s. The second check has its price in builds and saves. Questions written from PHP#'s own code ended all 24 laws of the spec as it says.
- 1: the first.
