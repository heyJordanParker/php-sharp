# 122. A solver proves the laws

A law is proven on a save, so a proof may cost no more than the save's own compile. With Lean, 795 laws of a large project took 185 s on eight threads, and one true law ran out of its time. With Z3 the same laws take 2 to 3 s on the same machine, and each is proven.

## Decision

PHP# turns each law into questions of typed values, and Z3 decides them inside `sharp`, as Dafny does through Boogie. Z3's proof is final: PHP# gives up the check Lean's kernel made, because it costs more than a build may take.

- **An answer that isn't a proof leaves the law unproven.** A case the solver gives up on, and a proof from facts that contradict each other, are errors that name the law.
- **A case may take 1,282,000 steps of the solver to be proven,** and as many to find the values that break it. No procedure decides a law that multiplies unknowns, so some questions never end. The count is Dafny's resource limit: it counts steps and never time, so a law ends the same way on every machine and on any number of threads.
- **A law that isn't proven is run on small values,** the smallest first, and the error names the first ones that break it. Where none does, the solver looks for others, and they are checked against the whole code before an error names them.

## Options

### Chosen: Z3 alone

Dafny, F* and Verus trust it, and a law's questions are the kind it decides in milliseconds.

### Rejected: Lean

Its search builds each proof from rewriting steps, and its kernel checks every one. A build waits for both.

### Rejected: Z3, and a second solver or Lean's kernel on its proof

A second answer would catch a fault of Z3, and every build would pay for it. Asked with each claim turned round, the solver proved none of the 795.

## Spec

- [Section 28, Verification](../spec.md#28-verification)
