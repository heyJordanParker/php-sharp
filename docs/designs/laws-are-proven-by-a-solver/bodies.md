# What a developer writes when a law is not proven, and what checks it

## Today

Decision 057 makes a law's body its proof: `sharp` turns the body into a Lean theorem, and Lean's kernel checks it. `Money.times` is proven by a recursion written as the body.

## The change

Z3 does not read a Lean proof, so decision 057's body goes with Lean. This design keeps a developer's way to prove a hard true law, as a Dafny lemma does:

- **A body is a list of steps:** a claim, a case split, a call to another law, and a call to its own law on an argument the checker proves smaller, as a decreases clause does. A call to its own law is induction, so `Money.times` keeps its recursion.
- **Z3 proves each step in turn, within the law's count,** and the last step proves the law.
- **Not built, not measured.** The prototype has no step body, so rev18 offers it as a design, not as a result. A hard true law's body in this form is not yet tried.

## What `n-cubes` needs

Euler's descent for cubes works with numbers of the form p² + 3q², which are plain integers, so a body of integer steps with a self-call can in principle carry it. Whether each step proves within the count is untried, so this design does not say that removal is the only way. It says that no proof body for it was written here.

## What checks the proof

Today Lean's kernel checks a proof. After this design Z3 checks it, so a fault in Z3 could pass a false law that Lean's kernel refuses.

The language owner already accepted this trade at revision 12: "Remove independent kernel verification: Yes, as an explicit trade-off."
