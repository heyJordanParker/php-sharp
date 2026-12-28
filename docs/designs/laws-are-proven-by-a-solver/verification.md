# What proves the solver

1. Every law of the spec, the library, PHP#'s own tests and the frozen project ends as before: `sharp/bin/spec`, the tests of `sharp/mago/tests/laws.rs`, and the frozen project's build. A law that Lean leaves open may be proven.
2. Every error of a law reads as before, but for `fails for`.
3. PHP#'s meaning against its runtime: CI generates programs over `int` at its limits, throws, recursion, `List`, `Map`, interfaces and their combinations, with inputs, and `sharp run`, `evaluate` and Z3 with the inputs fixed agree on each. A copy of `sharp` whose `meaning` drops the overflow throw of `+` on `int` fails it, and so does one whose `Map` filter keeps a key it drops.
4. Three verdicts: `down(n)` with `0 <= n <= 3` ends proven; a copy of `sharp` that keeps a value the evaluator refutes as broken fails this test. `isEven` and `isOdd`, which call each other, leave `alwaysEven`, `neverEven` and `nonsense` refused, each with its confirmed value.
5. Each law of those tests has a false twin, which is refused.
6. The ways to call itself on a value that isn't smaller, about 60, are each refused: a test for each.
7. A law that calls a method on an interface without laws is refused, with a PHP# class and with a plain PHP class behind it.
8. One budget per law: the build's log names each law's Z3 steps and processor seconds, and the Mac and Linux builds prove the same laws with the same steps.
9. A clean machine with the install alone proves a law, on each platform: CI's `ARCHIVE`.
