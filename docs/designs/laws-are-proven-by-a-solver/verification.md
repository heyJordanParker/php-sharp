# What proves the solver

1. Every law of the spec, the library, PHP#'s own tests and the frozen project ends as before: `sharp/bin/spec`, the tests of `sharp/mago/tests/laws.rs`, and the frozen project's build. A law that Lean leaves open may be proven.
2. Every error of a law reads as before, but for `fails for`.
3. Each law of those tests has a false twin, which is refused.
4. The ways to call itself on a value that isn't smaller, about 60, are each refused: a test for each.
5. A law that calls a method on an interface without laws is refused, with a PHP# class and with a plain PHP class behind it.
6. Each proof asked the other way round: the prototype's question at the fault, for `alwaysEven`, `neverEven` and `nonsense`, is a test, and each is refused with "the facts of its question contradict each other". No true law, law test or spec example is refused by it.
7. Each part of a claim turned false: every twin of a part of a law of the spec, the library and the law tests is refused. A copy of `sharp` whose translation drops the second side of `&&` fails this test. A project law with a form outside the list stops the build with `error[law-form-untested]`.
8. One law's three rounds hold one core for at most 1 processor second, by the build's log.
9. cvc5 answers the question of each of those laws, and of each false twin, the same as Z3 once, before this ships.
   The questions are the ones `sharp` asks when this ships.
   The Mac and Linux builds prove the same laws, with the same step counts.
10. A clean machine with the install alone proves a law, on each platform: CI's `ARCHIVE`.
