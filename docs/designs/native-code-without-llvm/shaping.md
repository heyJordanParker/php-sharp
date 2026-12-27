# A native build writes its machine code in a fraction of a second: Shaping

## Questions

1. Add, remove, refactor, or rewrite? A rewrite of the step that turns the native build's program into machine code, `sharp/mago/crates/native/src/llvm.rs` `write`, and possibly a removal of LLVM from it.
2. Which one system Precedent? The native build has none for code writing yet, and `$SHARP_LOOP/precedents.md` names none. Each shape names the one it copies, found with /precedent.
3. Which project builds the Capability? PHP#: the native build in `sharp/mago/crates/native`. `sharp/mago/Capabilities.md` keeps "A PHP# developer can compile a project." and the publish lines unchanged. No `UX.md` interaction changes: the same commands give the same program, sooner.

## Cause

The native build was designed on LLVM because its bar was the speed of Rust's programs, so every build, a save and a test run included, runs LLVM's whole `default<O2>` optimizer and its optimizing code writer (`llvm.rs`, `write`: `module.run_passes("default<O2>")`, then `OptimizationLevel::Default`). On 4,000 small methods that is about 19 processor seconds of optimizing and 7 of writing on the Linux host, 85% of the build's samples. FTLC, whose own code writer makes one pass, builds the same methods written in C++ in 0.8 s.

## Energy level

Broad. The language owner asked whether removing LLVM can speed PHP# up, and said: "Heck, we don't even need to use rust. Focus on the results", and "No shortcuts".

## Requirements

| R | Requirement | Status | Source |
|---|-------------|--------|--------|
| R0 | A developer or agent who builds a native program, on each save, test run and CI run, gets machine code without waiting on LLVM's 25 processor seconds for 4,000 methods | Core goal | "explore if removing the LLVM can speed us further" |
| R1 | A first build takes at most 3 processor seconds, so writing code leaves most of that to the rest of the build | Must-have | "3s max"; "time everything in processor seconds" |
| R2 | A program runs at least as fast as it does today, so the program a User runs is never slower | Must-have | "I WANT RAW SPEED"; take nothing away |
| R3 | It builds for every platform it builds for today: macOS on arm64, and Linux on x86-64 and arm64 | Must-have | `llvm.rs` `machine`; "A PHP# developer can publish one image for several processor types." |
| R4 | Every number is processor seconds and peak memory, on the test host | Must-have | "I want to time everything in processor seconds, not clock seconds" |
| R5 | The speed is the build's own: no cache, skipped work, more threads, resident server, or more machines | Must-have | "I WANT RAW SPEED", and the rule that speed is raw speed |
| R6 | A developer runs the same commands, and no setting picks how code is written | Must-have | "make the CORRECT way the ONLY way"; no proposal holds a setting that picks the old or the new |
| R7 | Every program that compiles today still compiles and gives the same answer: exceptions, `async` and its coroutines, cycles, and the web server included | Must-have | Take nothing away: `llvm/coroutine.rs`, `llvm/cycles.rs`, `llvm/web.rs` |
| R8 | A build holds no more memory than it does today | Must-have | Take nothing away |

## Boundaries

- X1: No R without a quoted source, so no Capability nobody asked for.
- X2: No R for a case nobody ever hit.
- X3: The R list of the picked shape is frozen, and a change to it starts here.
- X4: The simplest shape that passes every R wins.
- X5: Every UX R passes the principle that only excellent UX ships.
- X6: The fit check names the Problem the request solves.
- X7: No change to PHP#'s syntax or type rules.
- X8: How fast the front of `sharp build` reads, checks and lowers the code is th_y7rxwrunqcpo's work.
- X9: How fast the runtime library's maps, texts and lists are is th_gwlvcnl6rmd6's work.

## Measured so far

The 4,000 small methods are the text the native build hands to LLVM. Processor seconds:

- Linux host, x86-64: LLVM as used today about 19 to optimize and 7 to write; LLVM with nothing optimized 3.0 to write; TPDE, a C++ library that reads LLVM's form and writes code in one pass, 0.18. TPDE wrote 8.4 MB of code, unoptimized LLVM 9.0.
- Test Mac, arm64, Homebrew LLVM 23, each less about 2.0 of reading the text, which the build never does: `default<O2>` 8.9 and writing 6.0; LLVM's three cheapest cleanups (`sroa`, `instcombine`, `simplifycfg`) 2.1 to 2.4; writing with nothing optimized 3.9 to 4.2, and 2.0 after the three cleanups. Peak memory: 519 MB to read, 669 MB for `default<O2>`, 290 MB to write the cleaned module unoptimized.

How fast the programs run, best of 7, processor time:

- `fib(35)`, Linux host, x86-64, ms: LLVM today 35.0; three cleanups then TPDE 39.9; LLVM unoptimized 42.2; LLVM's light optimizer then TPDE 43.4; TPDE alone 46.6.
- `words`, test Mac, a PHP# program that makes 200,000 lines of 12 words from 20,000 with the benchmark's generator, splits them and counts them in a `Map`, s: `default<O2>` 4.68 to 5.19; `default<O1>` 4.83 to 5.03; unoptimized 4.90 to 5.13. Nearly all its time is the runtime library's, so the code writer moves it by under 5%.

TPDE has no writer for macOS objects: its ELF writer is about 1,200 lines of C++ (`AssemblerElf`, `ELF.hpp`).

## Shapes

Sketched by fresh agents A and B, in [shape-a.md](shape-a.md) and [shape-b.md](shape-b.md), and by me as C.

- A: PHP#'s own SSA form, built from the middle form with folding, inlining and its own coroutine lowering, written by TPDE's core through an adaptor of ours. Precedent: TPDE as its authors mean it, with an adaptor per IR. LLVM leaves code writing; about 5,800 lines move from `llvm.rs` into the SSA builder.
- B: Cranelift writes each method from the middle form, after a coroutine transform in the middle form. Precedent: rustc's Cranelift backend. About 5,000 to 6,000 lines replace `llvm.rs`.

### C: One pass for every build, LLVM's optimizer for a published program, as Rust pairs Cranelift with LLVM

Precedent: Rust. `cargo build` writes code with Cranelift, `cargo build --release` with LLVM, from the same compiler's form. Here the command decides, so no setting does: `sharp publish` is the one build a User's program comes from.

| Part | Mechanism | Flag |
|------|-----------|:----:|
| C1 | The native build keeps building one LLVM module, as `llvm.rs` `emit` does today | |
| C2 | Every build but `sharp publish` runs LLVM's coroutine lowering and `sroa`, `instcombine`, `simplifycfg`, then hands the module to TPDE, linked into `sharp`, which writes the object in one pass | ⚠️ |
| C3 | `sharp publish` runs `default<O2>` and LLVM's code writer, as every build does today | |
| C4 | A macOS object writer for TPDE, on the model of its ELF writer, about 1,200 lines of C++, and Darwin's arm64 rules in its arm64 compiler: `x18` left alone, `_` before each symbol, stack arguments packed by size | ⚠️ |
| C5 | CI runs the spec examples through both writers, so a program gives the same answer from each | |

C2's first question is settled: TPDE takes the module of a real `async` program after LLVM's coroutine lowering (spike S1). It stays flagged until such a program, run, gives the same answer (S2). C4 stays flagged until one macOS program TPDE wrote links and runs (S3).

## Fit check

| R | CURRENT | A | B | C |
|---|:-:|:-:|:-:|:-:|
| R0 | ❌ | ✅ | ✅ | ✅ |
| R1 | ❌ | ❌ | ❌ | ✅ |
| R2 | ✅ | ❌ | ❌ | ✅ |
| R3 | ✅ | ❌ | ✅ | ❌ |
| R4 | ✅ | ✅ | ✅ | ✅ |
| R5 | ✅ | ✅ | ✅ | ✅ |
| R6 | ✅ | ✅ | ✅ | ✅ |
| R7 | ✅ | ❌ | ❌ | ❌ |
| R8 | ✅ | ✅ | ✅ | ✅ |

Notes:

- CURRENT R0, R1: 26 processor seconds on the Linux host and about 15 on the test Mac to optimize and write 4,000 methods.
- A R1, B R1: their 0.4 to 0.8 is an estimate from TPDE's paper; neither has written a method yet.
- A R2, B R2: neither has an optimizer that matches `default<O2>`. Three cleanups then TPDE, what A's folding equals, ran `fib(35)` in 39.9 ms against 35.0, and B's Cranelift writes code that TPDE's paper puts between the two. A program a User runs would be slower.
- A R3, C R3: TPDE writes no macOS object and knows only Linux's arm64 rules (A6, A7, C4).
- A R7, B R7: each writes the coroutine lowering anew, which LLVM does for us today.
- C R7: TPDE took the `async` program's module, but nothing it wrote from such a module has run yet.
- C R1 and R2 hold because the build and the published program are two builds: on the test Mac, the three cleanups take about 0.3 and TPDE 0.40 to 0.44 processor seconds for the 4,000 methods, at 246 MB, against about 15 and 669 MB today; a published program is written as today.
- C R6: `sharp publish` decides, as `cargo build --release` does, and no setting does.

## Spikes

- S1, done: the `async` version of `words` (56 coroutine calls in its module), the 4,000 methods, `words` and `fib`, each through LLVM's coroutine lowering and the three cleanups, then TPDE, for Linux on arm64, on the test Mac. TPDE wrote every one.
- S2, open: the spec examples and `words`, written by TPDE on the Linux host, give the answers LLVM's programs give, and the time of each.
- S3, open: a macOS object writer and Darwin's arm64 rules in TPDE, enough for `fib` linked with the runtime by `ld64.lld`, run on the test Mac.
