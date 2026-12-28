# What proves the solver

1. Every law of the spec, the library, PHP#'s own tests and the frozen project ends as before: `sharp/bin/spec`, the tests of `sharp/mago/tests/laws.rs`, and the frozen project's build. A law that Lean leaves open may be proven.
2. Every error of a law reads as before, but for `fails for`.
3. Each law of those tests has a false twin, which is refused.
4. The ways to call itself on a value that isn't smaller, about 60, are each refused: a test for each.
5. A law that calls a method on an interface without laws is refused, with a PHP# class and with a plain PHP class behind it.
6. Each method given as definitions alone: `isEven` and `isOdd`, which call each other, leave `alwaysEven`, `neverEven` and `nonsense` refused, each with its value. Z3 finds no two lists the joined-list fact fails on. A law whose claim joins two lists and filters the result proves when it is true and is refused, with values, in a twin that is false. A copy of `sharp` whose filter fact skips its induction steps fails that test.
7. Each part of a claim turned false: every twin of a part of a law of the spec, the library and the law tests is refused. A copy of `sharp` whose translation drops the second side of `&&` fails this test. Each form on the translation's list has a true law that proves and a false twin that is refused, and a form added to the translation without a place on the list doesn't compile.
8. One law's three rounds hold one core for at most 1 processor second, by the build's log.
9. cvc5 answers the question of each of those laws, and of each false twin, the same as Z3 once, before this ships.
   The questions are the ones `sharp` asks when this ships.
   The Mac and Linux builds prove the same laws, with the same step counts.
10. A clean machine with the install alone proves a law, on each platform: CI's `ARCHIVE`.
