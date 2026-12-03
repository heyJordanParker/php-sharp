# Writing agent briefs

An agent brief is the comment the maintainer posts on an issue when it moves to `ready-for-agent`. It is the contract a builder works from through `/implement`. The issue's body and discussion are context, and the brief is the contract.

## Principles

### The design is decided before the brief is posted
A builder builds once when the brief holds every design call. A design question found after the build costs a whole round of builds and tests. When one comes back, its facts are checked with the maintainer's own commands and the design is derived again from the problem, from first principles: the language owner, 11-29, "I don't care what options builders give you. YOU own this. YOU come up with options from first principles." It copies its system's one precedent from `precedents.md`, never a second system's (12-03), and names none in the repository. A design that changes what a value costs in memory or time names the profile it rests on, the allocation sites or the steps, and one with no profile goes out as a research brief that takes it: on 11-30 #827's call targets went through three shapes, each reasoned from the types, and each raised the peak more than the last.

### The brief names every file the change touches
The maintainer read the code the change reaches, so the brief lists each file it edits, adds or deletes. That list is the builder's lane, and the maintainer keeps lanes from overlapping. A brief that deletes, renames or changes the signature of a name lists every file `git grep -w <name> origin/master` finds, since on 11-29 three briefs (#1147, #1242, #1245) sent their builders back for files that search would have listed. A design that replaces a value or a function first lists, read that turn, everything the old one carries: each input a hash or record folds in, and each caller of what it returns. On 12-01 four cuts in a row each dropped one, and each builder stopped on it: #903's every-file inputs and then its standard library, folded into one hash, and #1381's `STATE` codebase, built by the function cut 6 deleted (retro 18:4xZ). Each function a brief has the change call, and each build or test step it has the change run in, is read with its callers that turn: #1533's brief named a program path only PHP's own script reaches and a build script no CI job runs (12-03). A brief written before the last release is read against the code again before its dispatch, and its files and design are corrected by a `Brief update:` first.

### Durability over precision
The issue may wait days while the code changes. Name types, signatures, commands and messages. Never name line numbers.

### Behavioral acceptance criteria
Each criterion is a command and what it prints, or a program and what it gives, and each one can be checked on its own. A criterion names the one test that proves the change, never a suite, since CI runs every suite on the tree that lands. Each PHP# line in the brief compiles with the released `mago`, but the lines the change itself makes compile.

### New syntax or meaning reaches the spec only as the language owner approved it
For new syntax or a new meaning, the brief copies the approved program from the rulings record as the spec's examples, and the spec text around them describes those lines. A rule the change seems to need beyond them goes to the language owner as a proposal first. A standard library member's spec text and examples are the maintainer's design, and the brief quotes each sentence and example it changes, with its new words.

### One way, made cheaper
A brief's design is the one way the job is done: it adds no fallback attempt, no second path, no cache, no skip and no check that decides whether a test runs. A speed brief names the work it makes cheaper and the measure that shows it, on the frozen project for the compile or on the last green run's job timeline for CI. PHP# is never slower than PHP: work PHP# does at run time that PHP's own engine also does costs at most what PHP's costs, the language owner's words of 11-29: "php# should be a faster language, not a slower one". A criterion's number is that bar, another target he set, or the before count it must beat, never a figure the brief picks: #1265's "within 3 times `getMethods()`" allowed PHP# to be slower. First it works, then it works well (his words, 11-29): a cut that makes PHP# faster than the release ships even when the bar isn't met yet, and the rest of the gap is a new issue, so speed work never holds a consumer's fix. A change that makes what a user waits on unusable, such as a 20-minute publish, never ships. Speed briefs go out by how many times off its goal each wait is, furthest first, so a cut that brings one near its bar sends the rest of its gap behind every wait further off: on 11-29 reflection at 1.1 times PHP's cost was briefed while a full analysis cost 3.5 times its goal, and the language owner called it a tiny optimization prioritized too soon.

### A speed criterion takes its count from bench.md
A speed criterion compares the one count `~/.claude/orchestrate/php-sharp/bench.md` defines for what the change targets: instructions retired on `--threads 1` as `benchmark/speed.php` counts them for work, and dhat's live bytes at the end of the phase the change targets for memory. Before and after alternate on one setup, 3 rounds each, and their medians are compared. Max RSS and wall time are reported beside them and never compared. A brief never picks another count, level, round number or statistic: on 12-01 the briefs of #903, #1381 and #1394 each did, and their builders measured six extra rounds (retro, 12-01). A count the maintainer asks for after the push goes in an issue comment, never a commit, since each commit is a CI run: #1427 ran twice for a head that added only counts (12-01). A CI count comes from a job the pull request's run runs, or else from the first staging run that carries it: on 12-01 #1377's brief asked for MAC_TESTS, which pull request runs skip.

### An issue's next cut waits for its last cut's pull request
An issue's next cut is briefed once the pull request holding its last cut has merged or closed, never onto a pull request whose run passed, since the new push throws that passed run away: on 12-01, 9 of the 11 pushes after a green run were a next cut I briefed onto the open pull request (#1443).

### Explicit scope boundaries
State what is out of scope, so the builder doesn't widen the change.

### A changed goal gets a whole new brief
A `Brief update:` corrects one part of the brief. When an issue's goal, order or design changes, post a new whole `## Agent Brief` comment, which replaces the old brief and every `Brief update:` before it, so a fresh builder never reconciles a history.

## Template

```markdown
## Agent Brief

**Category:** bug / enhancement
**Summary:** one line on what a PHP# user can do once it lands

**Verified:** (a bug) the repro's command and the output the maintainer saw, on the released version
**Root cause:** (a bug) the function a run of the repro shows emitting the refusal or the wrong value, and why. A cause read from the code alone is a guess.

**Current behavior:**
What a PHP# program does today, with the repro and the exact message.

**Desired behavior:**
What it does after the change, with its edge cases and error messages.

**Decided design:**
- `TypeOrFunction`: what changes and why
- every new public name, and every consumer the change reaches with its expected effect
- each spec sentence the design touches, quoted, and how the design keeps it: a design that changes one is a proposal for the language owner, never a brief

**Files it changes:**
- `path/to/file.rs`: what changes in it

**Acceptance criteria:**
- [ ] `<test name>` fails before the fix and passes after it
- [ ] <command> prints <output>
- [ ] `CARGO_BUILD_WARNINGS=deny cargo clippy --keep-going` and `cargo fmt --check` pass on the crates it touches, and CI runs every suite
- [ ] (a change users run) the pull request's `## Changelog` section says what works now and quotes what the last release did instead; a change no user runs, as CI, tests, benchmark counts or docs, has no such section, so it cuts no release, as release-please releases only a feat or a fix (v0.8.100 and v0.8.101 each released only "No change for users" entries, 11-29)

**Out of scope:**
- what this issue does not change
```

## Example

```markdown
## Agent Brief

**Category:** bug
**Summary:** a class that plain PHP uses through an inherited static method counts as used

**Verified:** `mago compile` on 0.6.23 with the program below prints "Nothing uses `App`, so it never runs."
**Root cause:** the resolver of a written class name records a reference to the class that declares the static member, never to the class written before `::`.

**Current behavior:**
A PHP# class `App` extends a plain PHP class that declares
`public static function make(): static`. One plain PHP file calls `App::make()`.
`mago compile` refuses `App` with "Nothing uses `App`, so it never runs."

**Desired behavior:**
`App` counts as used. A static call, a static property read and a constant read
in plain PHP count as a use of the class written before `::`, whichever class
declares the member.

**Decided design:**
- the resolver of a written class name records a reference to that class, as `new` already does
- unused-class detection, incremental invalidation and law reach read that reference unchanged

**Files it changes:**
- `sharp/mago/crates/analyzer/src/resolver/class_name.rs`: records the reference
- `sharp/mago/crates/analyzer/tests/sharp.rs`: the test

**Acceptance criteria:**
- [ ] `a_class_plain_php_names_is_used_whichever_class_declares_the_member_it_reaches` fails before and passes after
- [ ] clippy and fmt pass on the analyzer
- [ ] the pull request's `## Changelog` section quotes 0.6.23's message

**Out of scope:**
- a bare `use` import with no code after it, which still runs nothing
```
