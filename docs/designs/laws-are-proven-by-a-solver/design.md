# A large project proves its laws in at most 2 processor seconds, not 135

## Request

12-24: "3s max", for a first build. The laws are 24.2 s of a 34.5 s first build; the rest is the work "The first build of a large project takes 42 s and 2 GB".

12-26: "I want to time everything in processor seconds, not clock seconds." Every number here is processor seconds, with its cores.

12-26: "explore ALL of those libraries AND a prototype on php#", "I want this to be absurdly fast". Five provers ran on the same 830 laws, and Z3 in a prototype of `sharp`.

12-28, returning revision 12:

> I'd approve Z3 as the direction. The most important thing to get right is the translation from PHP# into mathematics. I'd copy [Boogie's] responsibility inside the existing Rust compiler. I'd make the PHP# semantics the thing we test independently. A failed confirmation must leave the law unproven. I'd retain deterministic solver budgets and separately benchmark processor seconds for the complete law. Build typed terms directly, share identical expressions, and measure how much solver setup remains necessary while preserving isolation between proofs. Run a second solver on every build: No. Remove independent kernel verification: Yes, as an explicit trade-off.

12-29: "I don't like "budgets" and hardcoded limits; why are we introducing one here? what's the first principles logic behind this exact number?"

## Why a law has a limit

[limits.md](limits.md) answers his question whole: why a checker must stop, why the stop counts steps, where 1,282,000 comes from, derived from his 3-second bar, what Dafny does, and the nine cases that get no verdict. [bodies.md](bodies.md) holds what a developer writes when a law is not proven, and the change from Lean's kernel to Z3 as the check.

## Related requests

- 11-30: "working against lean seems dodgy; is that their direction?"
- 11-20: "Not by skipping shit. Not by cahcing shit. By being fucking fast."
- 12-27: "Lean is for a person who writes them. Dafny asks a solver."

## Problem

An agent builds a fresh checkout of a large project, as each CI run does. Its 830 laws take 135.5 processor seconds with Lean, the median of 3 by 0.24.154's build log. One true law took 17 s and ended unproven.

## Why

A fresh checkout, a CI run and a save answer at once, so agents write laws at no cost.

## Goal

"Absurdly fast compilation, laws, and checking".

## Current state

`sharp build` translates each law to Lean, which `sharp` carries, and Lean searches a proof with one list of tactics.

## Root cause

1. The agent waited 135.5 processor seconds, nearly all of it Lean searching for proofs.
2. Lean is made for a person who writes proofs. PHP# has nobody, so Lean tries one list of tactics on every law.

**Root cause:** decision 057, "Lean stays underneath". The Module's Precedent is Dafny, which gives each law to a solver.
**Proof:** the same 830 laws with Z3 in the prototype: 1.19 processor seconds, all proven.
**Decided by:** the language owner.

## Solution

`sharp build` turns each law into typed verification conditions, as Dafny does through Boogie, and Z3 inside `sharp` decides them. Lean leaves PHP#.

## Ways

`shaping.md` holds the fit check of shape B against Lean, the Lean-based provers, cvc5, revision 12 and a kernel check per proof. Each other way fails "3s max": Lean 135.5, the Lean-based provers over 2,000, cvc5 5.9, a kernel check 5.9 to 135 more.

## User's perspective

- **They get** a large project's laws in about 1.2 processor seconds instead of 135.5, and the value that breaks a false law where PHP#'s meaning confirms it.
- **They download** about 90 MB less: Lean goes, Z3 adds 37 MB.
- **Stays:** every law, proof body and error text. Every law that builds today builds after this.
- **A law that multiplies unknowns may end unproven.** Of the 40 forms, `n-cubes` does, and `s-filter-twice` does for another reason; [forms.md](forms.md) lists all nine that get no proof or value.
- **They give up an independently checked proof.** Z3's "no such value" is final, as in Dafny, so a fault in Z3 could pass a false law. A check per build costs more than the build may take.

## UX

1. An agent builds a fresh checkout. The build prints what it prints today.
2. It writes a false law, and PHP#'s meaning confirms the value:

```diff title="sharp build"
  error[law-unproven]: law timesIsZero is not proven
    when n > 0, still to show: m.add(m.times(n - 1)).amount == 0
+   fails for: m = Money(1, ""), n = 1
```

3. A law the limit stops, such as `a * a * a + b * b * b != c * c * c` when `a`, `b` and `c` are above 0, prints, after at most the 3 processor seconds one law may spend:

```text title="sharp build"
error[law-unproven]: law noTwoCubesMakeACube is not proven
  when a > 0 && b > 0 && c > 0, still to show: a * a * a + b * b * b != c * c * c
  its proof used up its 1,282,000 Z3 steps before it finished
  no small value breaks it, so it may be true: write a proof body that shows it
```

4. Where no value is confirmed, the error prints as today. The language owner approved `fails for` on 12-24.

## Architecture

```diff title="sharp build, with laws to prove"
  read and check the code                       <- as today
  crates/sharp-laws                             <- was crates/sharp-lean
-   translate each law to Lean, load Lean, search a proof, check it in the kernel
+   meaning: each law's cases as typed verification conditions
+   evaluate: a condition on concrete values, every call run to its end
+   z3: each group of up to 16 cases in one context, within the law's budget
+   verdict: proven, broken (evaluate confirms the value), or unproven
  refuse the files whose law isn't proven       <- as today
  keep each outcome in .sharp/proofs.json       <- as today
```

**The fault in revision 12:** it wrote Z3 terms straight from the analyzer's tree, so PHP#'s meaning lived nowhere it could be tested alone.

**The boundaries.** `meaning` alone knows PHP#: each operation, such as `+` on `int` with its overflow throw, is defined once there. `z3` alone knows Z3. `evaluate` knows neither. `verdict` decides from both answers.

### The verification conditions

A condition is compiler data: a typed term tree with the case's assumptions, its goal, and the definitions of the methods it reaches, each method given one way. `questions.md` holds how each form of PHP# is written. A form `meaning` can't write is refused with today's text.

### Three verdicts

- **Proven:** Z3 finds no value that breaks the condition.
- **Broken:** Z3 names values, `evaluate` runs the case on them to its end, and the goal is false.
- **Unproven:** neither. An unconfirmed value ends the law unproven.

### The meaning is tested against PHP#

`sharp`'s CI generates small programs and inputs, as Csmith does: `int` at its limits, throws, recursion, `List`, `Map`, interfaces, and their combinations. `sharp run`, `evaluate`, and Z3 with the inputs fixed must agree on each.

### One budget for each law

One count of Z3 steps, 1,282,000, serves all of a law's cases; `questions.md` holds how it is asked, and `limits.md` says where the number comes from and that it is a choice. Steps end the same on every machine with the same Z3 build: on the 830 laws, Mac and Linux arm64 gave every case the same steps in 3 runs. A law's steps in its group differ from asked alone by 6% at the median and 2.4 times at most, 2,710 against 1,108. The slowest true law of the large project takes 34,325 steps, so the count is about 37 times it. Processor seconds are measured per law, apart from the steps.

### Terms built once

`meaning` builds each term once for the build, and hands Z3 shared terms, never text. Each group of up to 16 cases of one file gets one Z3 context in a fixed order, and each case a fresh solver in it, so no case sees another's facts. A context per case costs 6.67 processor seconds instead of 1.58 and changes no verdict. The checker writes no file per library declaration, so `Type.ARRAY` and `Type.array` can't collide.

### One set of numbers

[how-it-is-built.md](how-it-is-built.md) holds them, from one prototype run.

### The five questions and the Decision

[how-it-is-built.md](how-it-is-built.md) holds both: Dafny is the one Precedent, and decision 122, "A solver proves the laws", replaces 109 and 057's parts on Lean.

### Breadboard

None: no screen. The four parts above are the code affordances.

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

Decisions: 057 keeps what a law is. 109 goes.
Designs: `the-law-checker-starts-ready` is replaced; `a-false-law-shows-its-value` confirms each value through `evaluate`.
Other projects: none.

## Overlaps

- What a PHP# operation means stood in each writer of Lean or Z3. `meaning` owns it.

## Verification

`verification.md` lists each check.

## Done when

On the `sharp` CI built, Mac test host, median of 3, with its cores:

1. The frozen project's first build spends at most 2 processor seconds on its laws, by its log.
2. The log names each law's seconds and steps; the slowest law takes at most 1, and every law ends with the same steps on Mac and Linux.
3. The generated-program tests pass, and a `sharp` whose `+` on `int` drops its overflow throw fails them.
4. `down(n)` with `0 <= n <= 3` ends proven, and no `fails for` prints an unconfirmed value.
5. `isEven` and `isOdd`, calling each other, leave `alwaysEven`, `neverEven` and `nonsense` refused with values.
6. Memory peaks no higher than 0.24.201's 2.5 GB, and no solver process runs.
7. `git grep -lwE 'Lean|elan|olean' -- sharp .github docs/spec.md` prints nothing; the archive is 90 MB smaller.

## Revisions

- 18: the limit's answer moved to `limits.md`, with its value shown as a choice and the reals route measured and refused; `d-floor` named.
- 28: at 1,282,000 steps the 830 false twins and the 40 small projects give the same verdicts and the same 1,283 printed value lines as at 1,466,000. 27: lists and maps are defined by a quantifier in place of a lambda, so Z3 counts their work: the 11 second case ends in 0.44, every verdict and printed value matches, the true laws take 1.492 on one thread, and the count is 1,282,000 steps. 26: where Z3 counts, read in its source: only the search loop charges a step, and the array theory's lambda axioms charge none; our lambdas are the point-by-point lists operations; the quantified encoding is not measured. 25: the slow case's time sits in the array theory's lambda axioms, which the step count does not see; four settings tried, one ends it and loses verdicts; no setting is proposed. 24: the count is 1,282,000 steps, from one thread's whole work counted without the probe and scaled to `php-sharp-mac-2`; the 3.068 was the probe's cost; 1.34 on one thread, 2.90 on 20 under load; the values and the contradiction check take what the count leaves; a step count does not bound time, and `n-triple` needs 15.5 million steps. 23: the count is 1,282,000 steps, from the laws' whole work on one thread, scaled to `php-sharp-mac-2`; no round 2 or 3, since no law needed one; the false twins asked once at the count; `n-triple` loses its value at it. 22: the rounds' shares come from the 830 false twins counted in every round, 250,000 for round 1; the count stays 1,282,000 at a median of five runs; the cold compile split; the false twins at the count; the Mac runner's rate on the forms, and the two choices that the count still needs. 21: the count is 1,282,000 steps, from the efficiency cores' rate, median of four runs. 20: the count was 3,600,000 steps for each law, from his bar and the one-thread rate. 19: the cubes error counts steps. 18: the count shown beside his words; step bodies and the move from Lean's kernel to Z3 in `bodies.md`; the nine cases with no verdict; the cold compile is not 3 seconds today.
- 17: the limit's reason and number, from the language owner's question; the numbers of the final prototype, median 1.19; the verdicts of all 40 forms in `forms.md`; products can't always end, by Matiyasevich. Refused in 16: the limit unexplained.
- 14: measured one context per group against one per case, and Mac against Linux; the other-way ask dropped; no file per library declaration; detail moved to side files. Refused in 13: Mac and Linux unmeasured, isolation's cost unmeasured, a design over 10,000 characters.
- 13: typed verification conditions, three verdicts, meaning tested against PHP#, one budget per law. Refused in 12: no tested meaning, an unconfirmed value kept as broken.
- 1 to 12: cvc5, then Z3 with per-case limits; `how-it-is-built.md` keeps their numbers.
