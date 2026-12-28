# A large project proves its laws in at most 2 processor seconds, not 135

## Request

12-24, on a table that says "First build 42 s":

> 3s max

- The laws are 24.2 s of a 34.5 s first build. The rest of the build is the work "The first build of a large project takes 42 s and 2 GB".

12-26:

> I want to time everything in processor seconds, not clock seconds. In all proejcts.

> we also need processor count

- Every number here is processor seconds, with the cores it ran on.

> explore ALL of those libraries AND a prototype on php#
> I want this to be absurdly fast

- Five provers ran on the same 830 laws. Z3 ran in a prototype of `sharp`.

12-28, returning revision 12:

> I'd approve Z3 as the direction. I wouldn't approve revision 12 as written.

> The most important thing to get right is the translation from PHP# into mathematics. Even a perfect solver will happily prove the wrong theorem if we give it one.

- `sharp-laws` owns that translation as typed verification conditions, under "The verification conditions".

> I wouldn't introduce Boogie itself as another runtime dependency. I'd copy its responsibility inside the existing Rust compiler.

- The verification conditions take Boogie's place, inside `sharp-laws`.

> I'd make the PHP# semantics the thing we test independently. Generate small programs and concrete inputs, evaluate them through PHP# itself, and compare those results with what the verification translation says. Include overflow, exceptions, recursion, collections, interfaces and combinations of those features.

- "The meaning is tested against PHP#" below. It runs in `sharp`'s CI, never in a build.

> A failed confirmation must leave the law unproven.

- "Three verdicts" below.

> I'd retain deterministic solver budgets and separately benchmark processor seconds for the complete law.

- "One budget for each law" below, and Done when 2.

> But the proposed final architecture hasn't been measured.

- "One set of numbers" below says what was measured and on what. Done when 1 measures the architecture that ships.

> Build typed terms directly, share identical expressions within the build, and measure how much solver setup remains necessary while preserving isolation between proofs.

- "Terms built once" below.

> Run a second solver on every build: No. Remove independent kernel verification: Yes, as an explicit trade-off. Treat the three-second build as established: No.

- No build asks a second solver. The trade-off stands under User's perspective and in the Decision.

## Related requests

- **11-30:** "working against lean seems dodgy; is that their direction?"
- **11-20:** "THE GOAL IS RAW FUCKING SPEED. We want INSTANT compilation." and "Not by skipping shit. Not by cahcing shit. By being fucking fast."
- **10-21:** laws and their proofs are written in PHP#, and nobody reads Lean. That stays.
- **12-27:** "Lean is for a person who writes them. Dafny asks a solver."

## Problem

An agent builds a fresh checkout of a large project, as each CI run does. Its 830 laws take 135.5 processor seconds with Lean, the median of 3 on the Mac test host. One true law took 17 s and ended unproven.

## Why

A fresh checkout, a CI run and a save answer at once, so agents write laws without a cost.

## Goal

"Absurdly fast compilation, laws, and checking".

## Current state

`sharp build` translates each law to Lean, which `sharp` carries, and Lean searches a proof with one list of tactics.

## Root cause

1. The agent waited 135.5 processor seconds for 830 laws, nearly all of it Lean searching for proofs.
2. Lean is made for a person who writes the proofs. PHP# has nobody, so Lean tries one list of tactics on every law.

**Root cause:** decision 057 proves laws with Lean, "Lean stays underneath". The Module's Precedent is Dafny, which gives each law to a solver.
**Also causes:** Lean's files are 129 MB of the download, and a true law stays unproven.
**Proof:** the same 830 laws with Z3 in the prototype: 2.27 processor seconds, all proven.
**Decided by:** the language owner.

## Solution

`sharp build` turns each law into typed verification conditions, as Dafny does through Boogie, and Z3 inside `sharp` decides them. Lean leaves PHP#.

## Ways

| | Lean, as today | `grind`, `lean-smt`, Lean-blaster | cvc5 | Z3, revision 12 | Z3, verification conditions |
| --- | --- | --- | --- | --- | --- |
| "3s max", laws in at most 2 | no: 135.5 | no: over 2,000 | no: 5.9 | yes: 2.27 | yes: 2.27 |
| "absurdly fast" | no | no | no | yes | yes |
| each of the 830 laws ends as today | yes | no: at most 720 | yes | yes | yes |
| laws and proofs written in PHP# | yes | yes | yes | yes | yes |
| no second solver in a build | yes | yes | yes | yes | yes |
| PHP#'s meaning tested against PHP# | no | no | no | no | yes |
| a failed confirmation leaves it unproven | n/a | n/a | no | no | yes |
| a deterministic budget for a whole law | no | no | no | no: per case | yes |

A Z3 proof checked in each build by Lean's kernel or cvc5 adds 5.9 to 135 processor seconds, so "3s max" refuses it.

## User's perspective

- **They get** a large project's laws proven in about 2 processor seconds instead of 135.5, and the value that breaks a false law where one is confirmed.
- **A false law** is refused with `fails for` and its value when PHP#'s own meaning breaks it on that value. Otherwise it is refused as not proven, as today.
- **They download** about 90 MB less: Lean's files go, and Z3 adds 37 MB.
- **Stays:** every law, proof body and error text. Every law that builds today builds after this ships.
- **They give up an independently checked proof.** Lean's kernel checks each proof Lean finds. Z3's "no such value" is final, as in Dafny. A fault in Z3 itself could pass a false law. Checking Z3's proofs in every build costs more than the whole build may take. The tests of PHP#'s meaning catch a fault in the translation, which is the part PHP# writes.

## UX

1. An agent builds a fresh checkout. The build prints what it prints today.
2. It writes a false law, and PHP#'s meaning confirms the value:

```diff title="sharp build"
  error[law-unproven]: law timesIsZero is not proven
    when n > 0, still to show: m.add(m.times(n - 1)).amount == 0
+   fails for: m = Money(1, ""), n = 1
    help: the law for a smaller n is the call Money.timesIsZero(m, n - 1)
```

3. Where no value is confirmed, the same error prints without `fails for`, as today.

The language owner approved `fails for` on 12-24. UX.md of `sharp/mago` gains no section.

## Architecture

```diff title="sharp build, with laws to prove"
  sharp build
    read and check the code                          <- as today
    crates/sharp-laws                                <- was crates/sharp-lean
-     translate each law, and the code it reaches, to Lean
-     unpack Lean, load its library, elaborate every module
-     search a proof with fixed steps, then freely
-     check the proof with Lean's kernel
+     meaning: each law's cases as typed verification conditions
+     evaluate: a condition on concrete values, every call run to its end
+     z3: each condition as one question, within the law's budget
+     verdict: proven, broken (the evaluator confirms the value), or unproven
    refuse the files whose law isn't proven          <- as today
    keep each outcome in .sharp/proofs.json          <- as today
```

**The fault in revision 12:** its translation wrote Z3 terms straight from the analyzer's tree, so PHP#'s meaning lived nowhere it could be tested alone, and a value Z3 named stayed a broken verdict when confirming it failed.

**The boundaries.** `meaning` alone knows PHP#: each operation, such as `+` on `int` with its overflow throw, is defined once there. `z3` alone knows Z3. `evaluate` runs conditions, and knows neither. `verdict` decides from the two answers.

### The verification conditions

A verification condition is compiler data: a typed term tree with the case's assumptions, its goal, and the definitions of the methods it reaches. Its types are PHP#'s: `int` with 64-bit limits, `bool`, a class, struct or enum as a data type, `List`, `Map`, `Res`, `Option`, and a value of an interface as an unknown type with its pure members. `questions.md` holds how each form of PHP# is written. A method that calls itself is written out a few calls deep, its last call unknown, as Dafny's fuel does. A form `meaning` can't write is refused with today's text.

### Three verdicts

- **Proven:** Z3 finds no value that breaks the condition. With an unknown last call, this holds for every result that call could have.
- **Broken:** Z3 names values, and `evaluate` runs the case on them, every call to its end, and the goal is false. `fails for` prints them.
- **Unproven:** neither. A value the evaluator doesn't confirm sends the law to the next round, and after the last one it ends unproven.

The language owner's `down(n)`, with `0 <= n <= 3`, written out 2 calls deep, gets `n = 2` from Z3. `evaluate` runs `down(2)` to 0, the goal holds, and round 3 proves it.

### The meaning is tested against PHP#

`sharp`'s CI generates small PHP# programs and concrete inputs, as Csmith does for C compilers: `int` arithmetic at its limits, throws, recursion, `List` and `Map`, interfaces, and their combinations. Each program runs three ways, which must agree:

1. `sharp run`, PHP#'s own runtime.
2. `evaluate` on the program's verification conditions.
3. Z3 on the same conditions with the inputs fixed.

A difference names the program, the input and the three results. The twins of revision 12, a false copy of each law of the spec, the library and `sharp/mago/tests/laws.rs`, stay as regression tests.

### One budget for each law

A law gets one count of Z3's steps for all its cases, rounds and smaller values, and one count of `evaluate`'s steps for confirming. Both counts end the same way on every machine with the same Z3 build. Processor seconds are measured apart from them, per whole law, on the Mac test host, by Done when 2. `questions.md` holds the counts.

### Terms built once

`meaning` writes each term once for the build: two equal terms are one value, so a term the cases of many laws share is built and kept once. Z3 gets them per group of up to 16 cases of one file, in one Z3 context, in a fixed order, and each case gets a fresh solver in that context, so no question sees another's facts. A context kept for a whole worker would see groups in the order the threads take them, and Z3's search, and so its steps, would depend on that order. In the prototype, writing each repeated term once took its questions from 678 MB to 22 MB, and building Z3's terms is about a third of its time, so `meaning` hands Z3 shared terms directly, never text.

### One set of numbers

Every number here comes from prototype 80f9837eaac on the Mac test host's 20 cores, the median of 3, on the large project's 830 laws:

- **Lean:** 135.5 processor seconds.
- **Z3:** 2.27, of which 0.57 asks each proof a second time, which this design drops.
- **A new web project's whole first build:** 0.34.

The large project's whole first build is not measured: its copy had 1,756 errors outside the laws. Its 3 processor seconds belong to the work "The first build of a large project takes 42 s and 2 GB".

### The five questions

1. **One Precedent?** Dafny: verification conditions, as Boogie writes them, decided by Z3. Deviations: Z3 runs inside `sharp`, and Boogie's role is a part of `sharp-laws`.
2. **For the whole Module?** Yes. Lean was the deviation.
3. **What does the work need?** The meaning of each PHP# operation, stored once in `meaning`; each law's conditions, worked out from it; Z3's answer and the evaluator's, worked out from those.
4. **Does today's Architecture support it?** No. It writes for Lean, so `sharp-lean` becomes `sharp-laws` with the four parts above.
5. **One simple call?** Yes: `sharp build`.

### Decisions

`docs/decisions/116-a-solver-proves-the-laws.md` replaces 109, whose file goes, and the parts of 057 on Lean:

> A law is a claim over every value, and nobody writes its proof but in PHP#. So PHP# turns each law into typed verification conditions, and the solver Z3 decides them, as Dafny does through Boogie. Z3's proof is final: PHP# gives up the independent check Lean's kernel made, because it costs more than a whole build may take. PHP#'s meaning of each operation is stored once, and `sharp`'s CI tests it against PHP#'s runtime on generated programs. A law is broken only when PHP#'s meaning confirms the value; otherwise it is unproven. A second solver in each build was refused, because it adds 5.9 processor seconds.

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
+ - Laws: Dafny. The verifier turns each law into verification conditions, as Boogie does, and asks the solver Z3 on every build.
+   - Deviation: Z3 runs inside sharp <- nothing to start.
+   - Deviation: Boogie's role is a part of sharp-laws <- no second language to carry.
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
- `a-false-law-shows-its-value/design.md` searches values by running a law's own code, once the interpreter is in `sharp`. A value it finds is broken only once `evaluate` confirms it, as here.
- `a-save-reads-what-the-edit-reaches/design.md` cuts the rest of a save, and keeps `proofs.json`.

Other projects: none.

## Overlaps

- "Calls itself on a smaller value" stood in the analyzer and in `sharp-lean`. The analyzer owns it.
- What a PHP# operation means stood in each place that wrote Lean or Z3. `meaning` in `sharp-laws` owns it.

## Verification

`verification.md` lists each check: every law ends as before, PHP#'s meaning agrees with its runtime on generated programs, and a value is printed only when confirmed.

## Done when

On the `sharp` that CI built, on the Mac test host, each number the median of 3 with the cores it ran on:

1. The frozen project's first build spends at most 2 processor seconds on its laws, by the build's log. Today: 135.5.
2. The build's log names each law's processor seconds and Z3 steps; the slowest law takes at most 1 processor second, and every law ends with the same steps on the Mac and on Linux.
3. The generated-program tests of PHP#'s meaning pass in CI: `sharp run`, `evaluate` and Z3 agree on every program, and a copy of `sharp` whose `meaning` writes `+` on `int` without its overflow throw fails them.
4. `down(n)` with `0 <= n <= 3` ends proven, and no law prints a `fails for` value the evaluator didn't confirm: a test in `sharp/mago/tests/laws.rs`.
5. The two methods `isEven` and `isOdd`, which call each other, leave `alwaysEven`, `neverEven` and `nonsense` refused, each with its confirmed value.
6. That first build and all its processes peak at no more memory than 0.24.201's, today 2.5 GB, and `ps` shows no solver process.
7. `git grep -lwE 'Lean|elan|olean' -- sharp .github docs/spec.md` prints nothing, and the archive is at least 90 MB smaller than 0.24.201's.

## Revisions

- 13: the language owner's review of 12-28. Each law becomes typed verification conditions in `sharp-laws`, as Dafny does through Boogie; three verdicts, a value broken only once the evaluator confirms it; PHP#'s meaning tested against `sharp run` on generated programs in CI; one step budget per law, its processor seconds measured apart; one set of numbers, from one prototype run; each term written once for the build and handed to Z3 directly; the lost kernel check stated as a trade-off. Refused in 12: "facts can't contradict" claimed as proof of correctness, a value that failed confirmation kept as broken, limits per case read as a processor-second ceiling, numbers from 823- and 830-law runs mixed, and a whole build taken as measured.
- 12: each fixed fact follows from the question's other facts, with the reason; no new refusal, since every form the translation knows gets a true law and a false twin in `sharp`'s CI. Refused in 11: fixed facts tested one by one, and `law-form-untested` could stop a law that builds today.
- 11: each method given as definitions alone, one way in a question, in place of asking each proof the other way round; the laws at most 2 of the 3 processor seconds, with the processor count; the whole first build of a new web project measured. Refused in 10: no measured first build, a contradiction harder than 1,000 steps, and a refusal the UX lacked.
- 10: each proven question asked the other way round in 1,000 steps, which keeps the laws at 2.27 processor seconds on the Mac. Measured in 9: 25,000 steps took the laws to 3.41, and the filter it named asks 708 questions, not 179.
- 9: a whole first build in 3 processor seconds with its processor count, a twin for each part of a claim, and the counterexample Capability marked built. Refused in 8: laws alone in 3, no check of a question that drops part of a claim.
- 8: limits in processor seconds, and each proof asked the other way round. Refused in 7: a clock-time limit, and no check of a question `sharp` writes wrong.
- 7: the prototype's newest numbers, with the Mac and the spec run. Refused in 6: results nobody had seen, a limit that fitted one law, and memory it didn't explain.
- 6: Z3 takes cvc5's place, and a changed law is asked in three rounds.
- 1 to 5: with cvc5.
