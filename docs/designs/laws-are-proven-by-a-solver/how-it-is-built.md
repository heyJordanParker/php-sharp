# What goes with Lean, where Z3 comes from, and what each prover did

## What goes

- `crates/sharp-lean/lean`, `generate-imports.lean`, `goal.rs`, `runner.rs`, and what `library.rs` does for Lean.
- The Lean of every CI job and image: `.github/actions/setup-lean`, and the step that writes `Imports.lean`.
- `.sharp/.lean` and the law checker's folder in the cache.
- Section 28.1 of the spec, "Lean files". Section 28 says "a solver" where it says Lean.

## Time and load

**One set of numbers, which design.md rests on.**

Prototype 24e734a592a, frozen project, 830 laws, Mac test host's 20 cores, median of 6: Z3 1.191, range 1.168 to 1.286 (1.168, 1.175, 1.184, 1.198, 1.278, 1.286). Linux 1.18 was measured on an earlier prototype. Lean's 135.5 is 0.24.154's log. The large project's whole build is not timed: its copy stops at 1,756 errors outside the laws.

**Earlier runs, kept for their history.** Design.md's "One set of numbers" holds the numbers this design rests on. The Mac test host's 20 cores, with revision 10's limits and the second ask, on the 823 laws of an older copy, at a load of about 20:

- **First build:** 2.91, 2.96 and 3.17 processor seconds, median 2.96. About 0.13 is translation.
- **A save:** the slowest true law 0.11 processor seconds, the slowest false one 0.65. None is over 1.
- **Ends:** 823 of 823 true laws proven, no false twin proven, 719 values shown, 212 of 212 law tests, all 492 spec examples.
- The 830-law copy on the Linux host is not yet asked with these limits.

**Linux, with revision 7's limits:**

The prototype in `sharp`, a release build, on the large project's 830 laws, on Linux with 32 threads, at a load of 34 to 108, which raises every number:

- **First build, three runs:** 1.91, 2.11 and 2.03 processor seconds. 0.16 to 0.23 of it is the translation, and the rest is Z3. It ran on 3.1 to 4.4 cores.
- **A save of one true law:** the slowest takes 0.19 to 0.20 processor seconds, and 0.10 to 0.11 on the Mac.
- **A save of one false law:** 4 to 6 of the 830 take over 0.3, the slowest 0.5 to 0.9, and 0.46 to 0.47 on the Mac. Before the search for smaller values had a limit, the slowest took 3.4.
- **What that limit costs:** of 734 places that print values, 32 print others, 21 of them longer and 8 shorter.
- **Lean, the same build:** 203 processor seconds and 31 s of waiting, at a load of 31 to 100. The 135.5 of the design is the middle of three runs at a load of 8 to 26.

- **The tests:** 212 of 212 law tests pass. Three changed their text: 2 print other values that also break the law or a class as `typeof`, and 1 asks a claim that Z3 can't finish either.
- **Memory, all processes of a first build summed, two builds each:** 2,540 and 2,543 MB with Lean, 2,435 and 2,382 with Z3. The code as it is now peaks at 2,110 to 2,210 MB, and 1.7 to 1.8 GB of it stands before the laws start.
- **The Mac:** each of the 830 laws and each false twin ends as on Linux, with the same steps: 1,423,925 for the true ones and 6,454,788 for the false ones. It was given the questions Linux had written. CI's Mac build translates them itself.

**One solver for each group of up to 16 cases.** One solver kept for each thread saves 0.2 processor seconds. But then a law's step count depends on what that thread asked before, and the false laws took over 4 minutes in place of 3 seconds.

## Where Z3 comes from

PHP#'s build makes Z3 5.5.0 from its source, pinned by SHA-256, and keeps the static library as a package, as it does for the engine's other libraries. Z3's own Linux archive asks for glibc 2.43, and `sharp` has to start on 2.39. Z3 adds 37 MB to `sharp`. Its licence is MIT, and the archive carries it.

**Why Z3, and not cvc5:** both prove all 830 laws and refuse each one turned false. Through their APIs, with one solver for each file, Z3 takes 1.2 processor seconds and cvc5 5.9. Dafny asks Z3 too.

**What Z3 needs that cvc5 didn't:**

- One data type for each use of `Res`, `Option` and `Map`. Z3 calls `ok` ambiguous when two uses share a generic one.
- A second question for a false law with a `forall` over a list beside a method that calls itself. Z3 finds no value over every list, so it is asked again over lists of 1, 2 and 3 items.

**The others, on the same 830 laws:**

- Lean-blaster proves 720, in 2,341 processor seconds, and names no value for a false law.
- `grind`, on Lean 4.37.1, proves 656 in 2,732.
- `lean-smt` proves none that our own rewriting doesn't.
- The analyzer's own prover closes 7. It has no induction, and 602 of the claims it leaves call a method.

## A second solver

No build asks one. cvc5 gave the same answers as Z3 on all 830 laws and their false twins, and asking it in every build would add 5.9 processor seconds. It reads the same conditions, so it would miss a fault in `meaning`; the generated-program tests catch that.

## The five questions

1. **One Precedent?** Dafny. Deviations: Z3 runs inside `sharp`, and Boogie's role is a part of `sharp-laws`.
2. **For the whole Module?** Yes. Lean was the deviation.
3. **What does the work need?** Each operation's meaning, stored once in `meaning`; each law's conditions, worked out from it; the verdict, from Z3 and `evaluate`.
4. **Does today's Architecture support it?** No: it writes for Lean, so `sharp-lean` becomes `sharp-laws`.
5. **One simple call?** Yes: `sharp build`.

## Decisions

A new decision, 122, "A solver proves the laws", replaces 109, whose file goes, and 057's parts on Lean:

> PHP# turns each law into typed verification conditions, and Z3 decides them, as Dafny does through Boogie. Z3's proof is final: PHP# gives up the check Lean's kernel made, because it costs more than a build may take. PHP#'s meaning of each operation is stored once and tested against its runtime on generated programs. A law is broken only when that meaning confirms the value.
