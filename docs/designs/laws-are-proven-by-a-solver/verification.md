# What proves the solver

1. Every law of the spec, the library, PHP#'s own tests and the frozen project ends as before: `sharp/bin/spec`, the tests of `sharp/mago/tests/laws.rs`, and the frozen project's build. A law that Lean leaves open may be proven.
2. Every error of a law reads as before, but for `fails for`.
3. Each law of those tests has a false twin, which is refused.
4. The ways to call itself on a value that isn't smaller, about 60, are each refused: a test for each.
5. A law that calls a method on an interface without laws is refused, with a PHP# class and with a plain PHP class behind it.
6. The facts of every question, without its claim, have a value that meets them, so no law is proven from a contradiction.
7. cvc5 answers the question of each of those laws, and of each false twin, the same as Z3 once, before this ships.
   The questions are the ones `sharp` asks when this ships.
   The Mac and Linux builds prove the same laws, with the same step counts.
8. A clean machine with the install alone proves a law, on each platform: CI's `ARCHIVE`.
