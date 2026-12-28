# Shaping: PHP#'s laws are proven by a solver

## Frame

An agent builds a fresh checkout of a large project. Its 830 laws take 135.5 processor seconds with Lean. The language owner asked for "3s max" for a whole first build, in processor seconds, and "absurdly fast". On 12-28 he approved Z3 as the direction and returned revision 12: the translation from PHP# into the solver's terms is what PHP# owns for years, and revision 12 neither tests it nor keeps a counterexample apart from a proof.

## Requirements

- R0: a large project's laws in at most 2 of the build's 3 processor seconds ("3s max", "absurdly fast").
- R1: Z3, embedded in `sharp`, decides each condition ("Replace Lean with Z3: Yes", "Embed Z3 in sharp: Yes").
- R2: laws and proof bodies stay PHP#, unchanged ("Keep PHP# laws and proof bodies unchanged: Yes").
- R3: no second solver in a build ("Run a second solver on every build: No").
- R4: the loss of an independently checked proof is stated as a trade-off ("Remove independent kernel verification: Yes, as an explicit trade-off").
- R5: PHP# owns the meaning of every operation once, as typed verification conditions that are compiler data and tested alone ("one PHP# verification pipeline", "Verification conditions are typed, independently testable compiler data").
- R6: the translation's meaning is tested against PHP# itself, on generated programs and inputs, in `sharp`'s CI ("make the PHP# semantics the thing we test independently").
- R7: three verdicts, Proven, Broken and Unproven; a failed confirmation leaves a law Unproven ("A failed confirmation must leave the law unproven").
- R8: deterministic solver budgets for a whole law, and processor seconds benchmarked apart from them ("retain deterministic solver budgets and separately benchmark processor seconds for the complete law").
- R9: one authoritative set of numbers, and no claim the design hasn't measured ("The benchmarks need one authoritative version").
- R10: the next speed comes from building the solver's inputs, not from solving ("Build typed terms directly, share identical expressions").
- R11: no other check is rewritten here ("I wouldn't rewrite unrelated existing checks as part of this change").
- R12: every law that builds today ends as it does today.
- R13: a law ends the same in CI on Linux as on a builder's Mac.
- R14: no proof sees another's facts ("preserving isolation between proofs").

## Shapes

- **A: revision 12.** The prototype's translation writes Z3 terms straight from the analyzer's tree; a counterexample is confirmed only for printing; facts are argued consistent.
- **B: one verification pipeline, Dafny's shape.** PHP# turns each law into typed verification conditions, the role Boogie has in Dafny, inside `sharp-laws`. A Z3 backend answers them under a step budget per law. A candidate value is confirmed by running the conditions' own evaluator on it, and that evaluator is what the generated-program tests hold against PHP# itself.
- **C: B, plus an independent check of each proof.** Z3 writes a proof, and Lean's kernel or cvc5 checks it in each build.

## Fit check

| | A | B | C |
| --- | --- | --- | --- |
| R0 | yes | yes | no: Lean or cvc5 adds 5.9 to 135 |
| R1 | yes | yes | yes |
| R2 | yes | yes | yes |
| R3 | yes | yes | no |
| R4 | no: not stated | yes | n/a |
| R5 | no: Z3 terms straight from the tree | yes | yes |
| R6 | no | yes | no |
| R7 | no: Broken stays when confirmation fails | yes | no |
| R8 | no: limits per case | yes | yes |
| R9 | no: 823 and 830 runs mixed | yes | yes |
| R10 | no | yes | yes |
| R11 | yes | yes | yes |
| R12 | yes | yes | yes |
| R13 | yes | yes | yes |
| R14 | yes | yes | yes |

**B is picked.**

## Spikes

- Prototype 80f9837eaac, 830 laws, 874 cases, median of 3: Mac and Linux arm64 give every case the same verdict and steps. One Z3 context per group of 16 cases with a fresh solver per case: 1.58 processor seconds on the Mac; one context per case: 6.67, no verdict changed, 713 laws change steps by 6% at the median and 2.4 times at most. B keeps one context per group.

- Prototype 80f9837eaac, `solve/ask.rs` and `solve.rs:660`: a case whose values fail confirmation ends `Ended::Broken(None)`, "no value of it is confirmed". R7 holds in A only for printing.
- The language owner's run, `down(n)` with `0 <= n <= 3`: written out 2 deep, Z3 names `n = 2`; 4 deep, proven. Under B, the evaluator runs `down(2)` to 0, the claim holds, and the next round proves it.
