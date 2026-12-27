# A build does the work of its edit: Shaping

## Questions

1. Add, remove, refactor, or rewrite? Rewrite: the checker's rules move to new tables, one kind of expression at a time. The object model, the stored answers, the second pass of the project's own checks and Lean go.
2. Which one system Precedent? Zig's compiler: interned tables of numbers, dependencies by declaration, its own code generator for development and LLVM for a release, and since 0.11 written in its own language.
3. Which project builds the Capability? PHP#, in `sharp/mago`. It changes no line of its `Capabilities.md`: "A PHP# developer can compile a project" and "can have a project checked and compiled again after each save" get faster. They serve every agent and developer who saves a file. `UX.md` stays.

## Energy level

High. He asks for ambitious work on the core architecture, and calls four smaller ideas tame.

## Cause

1. An agent changes one method of a project of 5,853 files and waits 1.08 s. The compiler runs 8.7 billion instructions and holds 817 MB.
2. On the same methods of the standard library, a check written over flat tables runs 11,268 instructions a method. Today's runs 895,000.
3. Of today's, 24% hash and look up, 19% allocate and free, 17% copy, 12% make and compare names as text, 10% build and compare types. The rules are most of the rest, and alone still take about 17 times the flat check.

**Root cause:** we took Mago's form of a program, in which every type, name and answer is an object that is built, compared by content, encoded to disk and built again. Each pass, such as the check, the project's own checks and the code, walks it for itself.
**Also causes:** a save's 817 MB, a first build's 2 GB, and a native build of 4,000 small methods that takes 21 s, because LLVM optimizes every method each time.
**Proof:** `spike-checker.md`. The flat check found 2,037 of the 2,154 lines with an error that both tools reported on 2,137 planted mistakes. The 117 it misses are rules it doesn't have yet.

## Requirements

| R | Requirement | Status | Source |
|---|-------------|--------|--------|
| R0 | An agent knows whether its edit is right without waiting, after every edit, in a project of any size | Core goal | "INSTANT compilation", 11-20 |
| R1 | A save, a first build and a build that runs take up to 100 times less processor time than today, with nothing left but the edit's own work | Must-have | "I want to get 100x faster than we are now", 12-27, and "processor seconds, not clock seconds", 12-26 |
| R2 | A save prints every error a first build prints | Must-have | "FULL coverage of any issue", 12-23 |
| R3 | A first build takes 3 processor seconds at most, laws included | Must-have | "3s max", 12-24 |
| R4 | A save holds under 100 MB | Must-have | "under 100MB for sure", 12-24 |
| R5 | The speed comes from doing the work fast. No process stays alive between two builds, and a first build uses no stored answer | Must-have | "Not by skipping shit. Not by cahcing shit. By being fucking fast.", 11-20 |
| R6 | A save does again only what its edit can change | Must-have | "this shoudl be incremental. if it's not it's abug", 12-12 |
| R7 | Every law is still proven, and every check a project has today still runs | Must-have | "REMOVING our laws?", 12-26 |
| R8 | A published program is as fast as today | Must-have | "I WANT RAW SPEED" |
| R9 | PHP# is developed in PHP#, so its builders use what its users use | Leaning yes | "How do we develop php# IN php#?", 12-27, in a thread of its own |

## Boundaries

- X1: No R without a quoted source, so no Capability nobody asked for.
- X2: No R for a case nobody ever hit.
- X3: The R list of the picked shape is frozen, and a change to it starts here.
- X4: The simplest shape that passes every R wins.
- X5: Every UX R passes the principle that only excellent UX ships.
- X6: The fit check names the Problem the request solves.
- X7: No change to the language. Every project that compiles today compiles after it.
- X8: How fast a finished program runs is the runtime's work, with a shaping of its own.
- X9: `sharp publish` keeps LLVM.

## Shapes

### A: Today's checker asks less

The accepted design of the save, [a-save-reads-what-the-edit-reaches](../a-save-reads-what-the-edit-reaches/design.md). A builder worked it out and measured it.

| Part | Mechanism | Flag |
|------|-----------|:----:|
| A1 | One answer for each part of a declaration, with no line in it, in `sharp/mago/crates/orchestrator` | |
| A2 | An index that says who uses each declaration | |
| A3 | Z3 in Lean's place, in `sharp/mago/crates/sharp-lean` | |

### B: The project is one file of tables, and one walk checks and compiles

A study worked it out from nothing, wrote a small compiler of that form, then a flat checker for the standard library.

| Part | Mechanism | Flag |
|------|-----------|:----:|
| B1 | **The table file.** Names, types, declarations, bodies, uses, errors, proofs and machine code are rows of fixed size that name each other by number. The file on disk is what the compiler reads in memory, so nothing is decoded. It replaces `codex`'s types and the store in `orchestrator`. A save appends its rows | |
| B2 | **The reader** turns a changed file into rows, and matches each member by its name | |
| B3 | **The checker**, in `spike-checker.md`, walks a body once, and gives its errors, its uses and its typed middle form. Its rules are the 94,000 lines of `analyzer`, written again in Rust over B1 | |
| B4 | **The generator** writes machine code in the same walk. LLVM gets the same middle form for `sharp publish` alone | |
| B5 | **The project's own checks** are compiled PHP# and read B1 in place. Today a PHP engine gets 163,980 fields and reads 26,164 | |
| B6 | **The prover** asks Z3, as A3, and builds each question from the rows, with no text between. `spike-laws.md` | |

### C: B, and the rules are written in PHP#

| Part | Mechanism | Flag |
|------|-----------|:----:|
| C1 | B1, B2, B4 and B6 as they are, in Rust | |
| C2 | **The rules in PHP#.** Each kind of expression that moves is written in PHP# and compiled by our native compiler. Rust and PHP# rules read the same rows while both exist, so one walk calls both | |
| C3 | **The project's own checks and ours are one kind of program**, on one API over the rows. The API a project uses today, `Sharp.Analysis`, is that API | |
| C4 | A release of `sharp` is compiled by the release before it, as Zig, Go and Rust do | |

## Fit check

Problem: an agent waits a second after an edit, and five minutes of processor time in a fresh checkout, for work that isn't the edit's.

| R | Requirement, in full | Status | CURRENT | A | B | C |
|---|----------------------|--------|:-------:|:-:|:-:|:-:|
| R0 | An agent knows whether its edit is right without waiting, after every edit, in a project of any size | Core goal | ❌ | ❌ | ✅ | ✅ |
| R1 | A save, a first build and a build that runs take up to 100 times less processor time than today, with nothing left but the edit's own work | Must-have | ❌ | ❌ | ✅ | ✅ |
| R2 | A save prints every error a first build prints | Must-have | ✅ | ✅ | ✅ | ✅ |
| R3 | A first build takes 3 processor seconds at most, laws included | Must-have | ❌ | ❌ | ✅ | ✅ |
| R4 | A save holds under 100 MB | Must-have | ❌ | ✅ | ✅ | ✅ |
| R5 | No process stays alive between two builds, and a first build uses no stored answer | Must-have | ✅ | ✅ | ✅ | ✅ |
| R6 | A save does again only what its edit can change | Must-have | ❌ | ✅ | ✅ | ✅ |
| R7 | Every law is still proven, and every check a project has today still runs | Must-have | ✅ | ✅ | ✅ | ✅ |
| R8 | A published program is as fast as today | Must-have | ✅ | ✅ | ✅ | ✅ |
| R9 | PHP# is developed in PHP#, so its builders use what its users use | Leaning yes | ❌ | ❌ | ❌ | ✅ |

Notes:

- **A at R0, R1 and R3:** its prototype takes 0.14 s for a save, 8 times less than now, and it leaves a first build's check as it is. 57 processor seconds remain beside the laws.
- **B and C at R1:** a save is about 35 ms on a Mac and 21 on Linux. Asking a Mac for the times of 5,853 files takes 21 of them, measured on two Macs, so a Mac's save gets 56 times faster and Linux's 93. No shape can go under that listing without a process that stays alive, which R5 rules out. A build that runs gets about 140 times faster, because the toy compiled 4,000 methods in 0.06 s where today's takes 21.
- **B and C at R3:** about 2.4 processor seconds, against 336 for the released build and 192 for the newest parts of it. Files 0.25, the project's checks and output 0.25, reading and checking 0.5, laws 1.4. The files were measured. The rest is worked out from `spike-checker.md` and `spike-laws.md`, with five times the measured cost of a method for the rules still to come.
- **C at R1 and R3:** `spike-language.md`. The same walk over the same rows takes 0.09 s in PHP# and 0.02 in C++. Rules in PHP# over flat rows are still about 9 times cheaper than today's in Rust. The runtime's own work brings PHP# nearer to C++.
- **R9** stands on a thread of its own, and is no reason alone. It decides between B and C, because both write the same 94,000 lines again, and B would write them in a language they leave later.

## Picked

**C.** Every line of the rules is written again in any shape that reaches R1. C writes them once.
