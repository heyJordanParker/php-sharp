# A large project proves its laws in under 2 processor seconds, not 135

## Request

12-24, on a table that says "First build 42 s":

> 3s max

- The laws are 24.2 s of a 34.5 s first build. The rest has a design of its own.

12-26:

> I want to time everything in processor seconds, not clock seconds. In all proejcts.

> we also need processor count

- The laws used 2.27 processor seconds on the Mac test host's 20 cores, the median of 3, today 135.5. 0.57 of it asked each proof the other way round, which revision 11 removed. The laws get at most 2 of the 3, and the rest of the build 1, by the first build's own design.
- A whole first build of a new web project took 0.34 processor seconds on those 20 cores with the prototype, the median of 3. The frozen project's whole build is timed once it builds without errors, as Done when 1 says.
- The Mac ran at a load of about 20, Linux on 3 to 4 of 32 cores.

> explore ALL of those libraries AND a prototype on php#
> I want this to be absurdly fast
> Whatever makes the most sense long-term. But we need this to be VERY f*cking fast.

- All five ran on the same 830 laws. The fastest then ran in a prototype of `sharp`.

## Related requests

- **11-30:** "working against lean seems dodgy; is that their direction?" and "loop me in".
- **11-20:** "THE GOAL IS RAW FUCKING SPEED. We want INSTANT compilation." and "Not by skipping shit. Not by cahcing shit. By being fucking fast."
- **10-21:** laws and their proofs are written in PHP#, and nobody reads Lean. That stays.

## Problem

An agent builds a fresh checkout of a large project, as each CI run does. The laws take 24.2 of its 34.5 s. One law took 17 s and ended unproven, though it is true.

### Cause

1. The agent waited 24.2 s for 830 laws, by the log of 0.24.154, nearly all of it Lean searching for proofs.
2. Lean is made for a person who writes the proofs. PHP# has nobody, so Lean tries one list of tactics on every law.

**Root cause:** decision 057 proves laws with Lean, "Lean stays underneath". The Module's Precedent is Dafny, which gives each law to a solver.
**Also causes:** Lean's files are 129 MB of the download, and a true law stays unproven.
**Proof:** the same 830 laws with Z3: 2 processor seconds, all proven. With Lean: 135.5.
**Decided by:** the language owner.

## Why

A fresh checkout, a CI run and a save answer at once, so agents write laws without a cost.

## Goal

"Absurdly fast compilation, laws, and checking".

## Current state

`sharp build` proves each law with Lean, which it carries.

## Solution

`sharp build` asks a solver about each law, as Dafny does. Lean leaves PHP#.

## Ways

| | Lean, as today | `grind`, `lean-smt`, Lean-blaster | cvc5 | Z3 |
| --- | --- | --- | --- | --- |
| "3s max", in processor seconds | no: 135.5 | no: over 2,000 | no: 5.9 | yes: 2.27, and 0.57 of it goes |
| "absurdly fast" | no | no | no: three times Z3 | yes |
| each of the 830 laws ends as today | yes | no: at most 720 proven | yes | yes |
| a false law shows its value | not always | no | yes: 727 of 830 | yes: 727 of 830 |
| "Not by skipping shit. Not by cahcing shit." | yes | yes | yes | yes |
| laws and proofs written in PHP# | yes | yes | yes | yes |

The other 103 false laws take no value.

## User's perspective

- **They get** a large project's laws proven in under 2 processor seconds, and the value that breaks a false law, also where today's build finds none.
- **A save** that changes one true law spends at most 0.11 processor seconds on it, today 0.76.
- **A false law** is refused in at most 0.65 processor seconds, and never over 1.
- **Memory falls a little:** a first build peaks at 2.4 GB, today 2.5.
- **They download** about 90 MB less.
- **Stays:** every law, proof body and error text.
- **Every law ends as it does today.** The prototype proves every true law and refuses each one turned false. The 212 law tests and the spec's 492 examples pass. 1 of 720 false laws loses its values and stays refused.
- **A question's facts can't contradict each other.** Each method reaches Z3 as definitions alone, and each fixed fact a form adds follows from what the question already holds: a joined list's first item is true of every two lists, and a filter's kept keys are proven by induction from the method's definition before they join. A fact that follows from the others holds in every case they allow, so no set of them contradicts. The prototype once wrote two methods that call each other two ways in one question, and proved `n == 7` for every `n`. Twins catch a question that drops part of a claim, as `questions.md` says.
- **A fault in Z3 itself** could pass a false law, as in Dafny. cvc5 gave the same answers on every law and false twin, and is asked once more before this ships. Asking it in every build would add 5.9 processor seconds.

## UX

1. An agent builds a fresh checkout. The build prints what it prints today.
2. It writes a false law:

```diff title="sharp build"
  error[law-unproven]: law timesIsZero is not proven
    when n > 0, still to show: m.add(m.times(n - 1)).amount == 0
+   fails for: m = Money(1, ""), n = 1
    help: the law for a smaller n is the call Money.timesIsZero(m, n - 1)
```

He approved `fails for` on 12-24. A law in a project never meets a form Z3 wasn't tested on: every form the translation knows has a true law and a false twin in `sharp`'s own CI, so a law that builds today builds after this ships. UX.md of `sharp/mago` gains no section.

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
+     give it each method as definitions alone, one way in it
+     ask Z3, a library inside sharp, on every core
+     no: proven.  yes, with values: false.  unknown: not proven
    refuse the files whose law isn't proven       <- as today
    keep each outcome in .sharp/proofs.json       <- as today
```

**The boundary.** `sharp-laws` turns PHP# into questions and answers into errors. Z3 only answers.

### One question for each case of a law

A question asks for values that break one case of a law. "No such value" means proven. A method that calls itself is written out a few calls deep, as Dafny does. `questions.md` holds how each part of PHP# is written.

### Three rounds, counted in steps

A changed law gets a short check, a search for a value that breaks it, and a long check. The limits count Z3's steps, never the time, so a law ends the same on every machine. Together they hold one core for at most 1 processor second. `questions.md` holds the rounds.

### A method is given as definitions alone

Z3 proves any claim from facts that contradict each other. A question's facts are the case's own conditions, the claims of the laws it calls, each proven, and definitions: each method as one function, defined by its body. A definition holds for some values whatever else holds, so definitions can't contradict. A method is written out a few calls deep, or as Z3's own recursive definition where the analyzer sees its recursion get smaller, and the methods of a cycle are written together. The few fixed facts a form adds, such as a joined list's first item, each follow from the rest: the join's fact is true of every two lists, which `sharp`'s CI proves, and each induction fact joins only once Z3 proved its steps from the question's own definitions. A fact that follows from the others leaves every case they allow, so fixed facts that hold one by one also hold together. `questions.md` holds the rule.

`how-it-is-built.md` holds what goes, where Z3 comes from, and the other provers.

### The five questions

1. **One Precedent?** Dafny, with its solver Z3. The one deviation: Z3 runs inside `sharp`.
2. **For the whole Module?** Yes. Lean was the deviation.
3. **What does the work need?** The code a law reaches, and its claim.
4. **Does today's Architecture support it?** No. It writes for Lean.
5. **One simple call?** Yes: `sharp build`.

### Decisions

`docs/decisions/116-a-solver-proves-the-laws.md` replaces 109, whose file goes, and the parts of 057 on Lean:

> A law is a claim over every value, and nobody writes its proof but in PHP#. So a solver proves it, as in Dafny, and its answer is final. Lean was refused, because a person writes its proofs, and it took over 60 times the work. cvc5 was refused, because it proves the same in three times the work. Asking a second solver each time was refused, because it adds 5.9 processor seconds. A method reaches the solver as definitions alone, so a question's facts can't contradict each other. Asking each proof the other way round was refused, because it only caught a method written two ways.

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
- - A PHP# developer can see the smallest value tried that breaks a law. (not built)
+ - A PHP# developer can see the smallest value tried that breaks a law.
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
 - A PHP# developer can run a project's tests.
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
+   - Deviation: the solver, Z3, runs inside sharp <- nothing to start.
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
+ - Z3, a library linked into sharp, which says for each law whether any value breaks it.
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

`verification.md` lists each check: every law ends as before, and each false twin is refused.

## Done when

On the `sharp` that CI built, on the Mac test host:

1. A first build of the frozen project takes at most 3 processor seconds in all, and its laws at most 2, the median of 3, and its log names the processors it used. Its laws today: 135.5.
2. By the build's log, a save spends at most 0.2 processor seconds on each true law, and under 1 on each of them turned false.
3. That first build and all its processes peak at no more memory than 0.24.201's, today 2.5 GB. `ps` shows no process of a solver.
4. `git grep -lwE 'Lean|elan|olean' -- sharp .github docs/spec.md` prints nothing.
5. The archive is at least 90 MB smaller than 0.24.201's.
6. The two methods `isEven` and `isOdd`, which call each other, leave `alwaysEven`, `neverEven` and `nonsense` refused, each with the value that breaks it.

## Revisions

- 12: each fixed fact follows from the question's other facts, with the reason; no new refusal, since every form the translation knows gets a true law and a false twin in `sharp`'s CI. Refused in 11: fixed facts tested one by one, and `law-form-untested` could stop a law that builds today.
- 11: each method given as definitions alone, one way in a question, in place of asking each proof the other way round; the laws at most 2 of the 3 processor seconds, with the processor count; the whole first build of a new web project measured. Refused in 10: no measured first build, a contradiction harder than 1,000 steps, and a refusal the UX lacked.
- 10: each proven question asked the other way round in 1,000 steps, which keeps the laws at 2.27 processor seconds on the Mac. Measured in 9: 25,000 steps took the laws to 3.41, and the filter it named asks 708 questions, not 179.
- 9: a whole first build in 3 processor seconds with its processor count, a twin for each part of a claim, and the counterexample Capability marked built. Refused in 8: laws alone in 3, no check of a question that drops part of a claim.
- 8: limits in processor seconds, and each proof asked the other way round. Refused in 7: a clock-time limit, and no check of a question `sharp` writes wrong.
- 7: the prototype's newest numbers, with the Mac and the spec run. Refused in 6: results nobody had seen, a limit that fitted one law, and memory it didn't explain.
- 6: Z3 takes cvc5's place, and a changed law is asked in three rounds.
- 1 to 5: with cvc5.
