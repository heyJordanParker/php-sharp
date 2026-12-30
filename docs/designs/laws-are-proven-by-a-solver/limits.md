# Why a law has a limit, and where its number comes from

The language owner wrote:

> also I don't like "budgets" and hardcoded limits; why are we introducing one here? what's the first principles logic behind this exact number?

The code rules say "A limit is set well past what was measured". His words are newer, so they hold, and this design does not cite that rule as its reason.

## A stop must exist

A law that multiplies unknowns asks whether an equation has a whole-number solution. No procedure answers that for every equation and always ends (Hilbert's tenth problem, settled by Matiyasevich in 1970). Z3 promises no end either: its integer solver tries gcd, cube, cut and branch steps (`int_solver.cpp` of Z3 5.5.0, lines 294 to 302), and its default solver reaches the combined nonlinear module `nla::solver` (`theory_lra.cpp`, line 270), which has no termination proof. A build with no stop can hang forever: the cubes law alone ran 270 seconds, 268 processor seconds, and did not end.

## The number comes from his bar

His bar is 3 processor seconds, not clock seconds, for the work a developer waits on. One law may spend at most the whole bar, counted in Z3 steps, so the count is the bar times the rate at which a law's whole work goes through Z3 steps. A law's whole work is assembling its question, unfolding, building, checking, confirming and the context, because a developer waits for all of it.

**The rate on the test host.** The 830 laws are 843,223 Z3 steps over their 874 cases, with lists and maps defined by a quantifier (below). One thread, cache cold, any core, a fresh clone each time, no probe, took 1.423, 1.451, 1.492, 1.571 and 1.625 processor seconds for the laws, counted as the process's own CPU time around them, median 1.492. That is 565,200 steps per processor second. With lambdas, the encoding of revision 24, the same laws were 867,455 steps and a median of 1.342.

**The rate on the Mac runner.** The 830 laws are a project's code and can't run there, so the 40 small law projects of [forms.md](forms.md) ran on `php-sharp-mac-2`, an Apple M1 Ultra (Virtual) with 8 CPUs, and on the test host, one thread, any core. Steps per second of Z3's check calls: 4.57 million on the runner, 6.06 million on the host. The runner is 0.756 of the host, so the laws' rate there is 565,200 times 0.756, 427,300 steps per processor second, and **3 processor seconds is 1,282,000 steps.** No core is named.

- **The slower workload sets it.** The 40 projects' whole work goes through 1.79 million steps per second on the host, the 830 laws through 0.65 million, so the laws set the count.
- **`php-sharp-mac-1` has not answered.** Both runners carry the same labels, so no job picks one, and a rule refused the push of a second measuring run. The count takes the slower of the two runners, so it falls if that one is under 0.756 of the host.
- **The two figures for the same laws.** Revision 23 counted 3.068 on one thread and the title says 1.191 on 20. The 3.068 came from my own probe: with `SHARP_Z3_PROBE=1` the build prints a line and works out a shape for every case, inside the timed phases, and that took 2.7 times the work. Without it one thread takes a median of 1.342, and the title's 1.191 is the best of those five. On 20 threads, under the same counter and a load of 16 from other work on the host, five runs took 2.718, 2.885, 2.900, 3.116 and 3.139, median 2.900: more threads cost more processor seconds there, since they contend for caches and cores. So the laws' figure is 1.34 on one thread, and the bar of 3 holds for them on one thread and is passed by 20 threads on a loaded host.

- **The unit is a Z3 step, not a second,** so one law gets the same verdict on every machine, in any order, and with any other law added. Seconds give verdicts that do not repeat, which is why Dafny's documentation prefers its resource limit to its time limit.
- **The slowest true law of the large project takes 34,325 steps,** so the count is about 37 times it, by the 34,325 of the lambda encoding.
- **A law of another project with a harder true proof** that needs more is reported unproven.
- **A build can still pass 3 seconds:** ten laws that each spend the whole count take about 30 processor seconds. Nothing keeps every project under the bar, and this design says so.

Dafny sets the same kind of limit per method, `{:resource_limit N}`, and `--resource-limit N` on the command line (Dafny Reference Manual).

## The nine cases with no verdict, and one more

- `n-cubes` never ends. At the count, a law that never ends costs the whole 3 processor seconds, and the developer sees:
  `error[law-unproven]: law noTwoCubesMakeACube is not proven`, the law's line, "its proof used up its 1,282,000 Z3 steps before it finished", and "no small value breaks it, so it may be true".
- `s-filter-twice` is true and ends open at 63,952,031 steps, over the count. It gets the same error.
- Seven are refused before Z3, each correctly: `q-set-get`, `q-sized`, `r-collatz`, `r-fib`, `r-gcd`, `r-gcd-divides`, `s-map-sum`. [forms.md](forms.md) gives what the developer writes for each.
- **`n-triple` loses its value.** With no limit it is refused with `a = 12, b = 9, c = 15`, after 15,548,126 steps and 1.59 processor seconds of Z3's time on the test host. That is 10.6 times the count, so no step count that ends the cases below can give it. At 1,282,000 steps it ends open and gets the error above. The other six forms that show a value show it at the count, within 6,083 steps.

I added one intermediate law to each of the first two. For `n-cubes`, "when `c` is not above both `a` and `b`, the cubes differ" is proven in 406,489 steps, and the original still has the case with `c` above both. For `s-filter-twice`, "the filtered list keeps only items above 0" left the original open at the same steps.

## A step count does not bound the time, and where the work hides

The slowest open false twin ends at 641,982 steps after 11.08 processor seconds, 58,000 steps a second where the true laws run at 6 million. Z3's own statistics for that one case say where the time went: 12 conflicts and 1,001 decisions, so the search is small, but the array theory made 26,685 `array_ax2` axioms, 26,601 `array_sel_lambda` and 26,509 `array_sel_const` instances, 319,142 clauses and 26,635 `arith_eq_adapter` equalities. The case has 18 lambdas (the list operations written as lambdas) over arrays. Z3 counts a step for each unit of the search, and instantiating an array axiom for a lambda costs much more than a step, so the count stops the case long after the time it stands for.

Settings tried on that case, each with the same 641,000 steps:

- `smt.string_solver=seq`: 10.25 seconds, no change.
- `smt.arith.solver=2`: 11.74 seconds, no change.
- `smt.array.weak=true`: 9.85 seconds, no change.
- `smt.array.extensional=false`: ends at 27,163 steps in 0.006 seconds, with `incomplete (theory_array)`, which is no verdict.

The last one ends the case, and costs verdicts: with it the 830 true laws are still proven, but the false twins leave 14 laws open in place of 8 and 3 laws lose all their values, and the small project `s-filter-twice` ends open at 278,654 steps. It stays out.

**Where Z3 counts, read in its source at tag z3-5.5.0.** A step is one call of `reslimit::inc` (`src/util/rlimit.cpp:41`). The solver makes it in `context::get_cancel_flag` (`src/smt/smt_context.cpp:105-111`, the call on line 110), which the search, each item of the propagation queues (lines 1440 and 1458) and each round of final checks call once. `theory_array_full.cpp` and `theory_array_base.cpp` never call it, so when the array theory builds the axioms of a lambda (`instantiate_default_lambda_def_axiom`, `theory_array_full.cpp:794`, called at line 1074 of `propagate`), each axiom is a clause and costs no step of its own. A case that builds 26,000 of them is charged for the few propagations that follow. The rest of Z3 that charges (`theory_lra.cpp:4722`, `smt_model_finder.cpp:471`) is not on this path.

**Why our laws made lambdas.** A list is an array and a length. The operations that build a list from another one, the join of two lists, the slice (`seq.extract`), the merge of two maps and the values of a map, defined the new array point by point as a lambda.

**The quantified encoding, measured.** Each of those five places now makes a fresh array and asserts `forall place. array[place] == body`, and no lambda is left. Against the lambda encoding, on the test host, at 1,282,000 steps with a single check:

- **The slow case** that ran 11.08 processor seconds at 641,982 steps ends at 1,466,720 steps in 0.44 seconds, still open. The count now stops it in time.
- **The longest case of the 830 false twins** takes 1.19 processor seconds, where one did not end in 270 seconds.
- **The verdicts match.** 821 laws refused and 9 open, the same nine; the values each refusal prints, 1,283 lines, are the same lines as the lambda run printed.
- **The 40 small projects** end as before, and two that the lambda run did not end in 60 seconds, `q-merge-false` and `s-filter-twice`, now end at the count, open. `n-triple` is not about lists and ends open as before.
- **The 830 true laws** are all proven, 843,223 steps, a median of 1.492 processor seconds in five runs on one thread, 11 percent above the lambda encoding.

The false-twin and small-project runs above used the earlier count, 1,466,000. At the count of 1,282,000 the 830 false twins gave the same verdicts, 821 refused and the same 9 open, and the same 1,283 printed value lines, and the 40 small projects the same verdicts, four open: `n-cubes`, `n-triple`, `q-merge-false` and `s-filter-twice`. The count is worked out from the quantified encoding's rate of 565,200 steps a second.

## What the laws cost, and what they do not

On one thread the laws take a median of 1.342 processor seconds, five runs, 1.191 to 1.369, and on 20 threads under a load of 16 a median of 2.900, five runs, 2.718 to 3.139.

One cold build of the whole project, one thread, on the efficiency cores under `/usr/bin/time -l`, took 138.5 clock seconds, 81.5 user and 18.4 system, and 1.25 GB resident. The laws were 6.76 processor seconds of that: assemble 0.40, unfold 0.44, build 1.22, check 3.81 and context 0.49. The other 93 seconds are the compile outside the laws, which stops at 1,756 errors, and belongs to the thread of the cold build. `sharp` prints no split of parse and compile, so they stand as one number. The design answers for the laws' share only.

## What the count costs a false law

I turned each of the 830 laws false and asked them once with 1,282,000 steps and no later round: all 830 laws ended on the test host.

- **821 laws are refused with a model, and 9 stay open.** All 821 find their model within 217,161 steps, 99% within 53,092. The 9 are laws `08311b81370c`, `39e1dfa9655e`, `4710ff085931`, `52d24f075a40`, `785191cea901`, `7e5b7afafdbe`, `9298077ca51d`, `e686779b02ac` and `ff21a0e68cd0`, by the first 12 digits of each law's hash. They end open at the count, and open after 2.6 million steps with the earlier rounds, so the count costs them nothing. They get the error above.
- **718 of the 821 show values.** The other 103 are refused with nothing to print, which does not change with the count.
- **No law loses all its values.** The search for values after a model takes 585,343 steps at most for one case, under the count. The cases of one law share the count, and in 7 laws the later cases run out: those laws show the values of their first cases, and 289 of the 1,399 cases show none. 269 of them are cases of one law that has 343.

```text
error[law-unproven]: law <name> is not proven
  its proof used up its 1,282,000 Z3 steps before it finished
  no small value breaks it, so it may be true
```
