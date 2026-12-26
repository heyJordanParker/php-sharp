# What goes with Lean, where Z3 comes from, and what each prover did

## What goes

- `crates/sharp-lean/lean`, `generate-imports.lean`, `goal.rs`, `runner.rs`, and what `library.rs` does for Lean.
- The Lean of every CI job and image: `.github/actions/setup-lean`, and the step that writes `Imports.lean`.
- `.sharp/.lean` and the law checker's folder in the cache.
- Section 28.1 of the spec, "Lean files". Section 28 says "a solver" where it says Lean.

## Time and load

The prototype in `sharp`, on the large project's 830 laws, on Linux with 32 threads, `--threads 20`, at a load of 30 to 120, which raises every number:

- **First build, round 1 at 600,000 steps:** 1.4 processor seconds, 0.26 s of waiting, 2.19 GB at the build's peak.
- **First build, round 1 at 25,000 steps:** 1.9 processor seconds.
- **A save of one true law:** 0.08 to 0.14 processor seconds. The law that takes 583,786 steps: 0.26 when round 1 has 600,000, and 0.82 when it has 25,000.
- **A save of one false law:** median 0.085. Over 0.3: 1 of the 830 in one run and 3 in the other, the slowest 0.31 and 0.44, nearly all of it in round 2.
- **Lean, the same build:** 203 processor seconds and 31 s of waiting, at a load of 31 to 100. The 135.5 of the design is the middle of three runs at a load of 8 to 26.

**One solver for each group of up to 16 cases.** One solver kept for each thread saves 0.2 processor seconds. But then a law's step count depends on what that thread asked before, and the false laws took over 4 minutes in place of 3 seconds.

## Where Z3 comes from

PHP#'s build makes Z3 5.5.0 from its source, pinned by SHA-256, and keeps the static library as a package, as it does for the engine's other libraries. Z3's own Linux archive asks for glibc 2.43, and `sharp` has to start on 2.39. Z3 adds 37 MB to `sharp`. Its licence is MIT, and the archive carries it.

**Why Z3, and not cvc5:** both prove all 830 laws and refuse each one turned false. Through their APIs, with one solver for each file, Z3 takes 1.6 processor seconds and cvc5 5.9. Dafny asks Z3 too.

**What Z3 needs that cvc5 didn't:**

- One data type for each use of `Res`, `Option` and `Map`. Z3 calls `ok` ambiguous when two uses share a generic one.
- A second question for a false law with a `forall` over a list beside a method that calls itself. Z3 finds no value over every list, so it is asked again over lists of 1, 2 and 3 items.

**The others, on the same 830 laws:**

- Lean-blaster proves 720, in 2,341 processor seconds, and names no value for a false law.
- `grind`, on Lean 4.37.1, proves 656 in 2,732.
- `lean-smt` proves none that our own rewriting doesn't.
- The analyzer's own prover closes 7. It has no induction, and 602 of the claims it leaves call a method.

## A second check of each proof

cvc5 got the same 830 laws and their false twins, and gave the same answers as Z3. A program for each law, a second time in every build, would add 5.9 processor seconds to a first build. That says nothing of the laws agents write next, as Dafny accepts too.
