# Why a law has a limit, and where its number comes from

The language owner wrote:

> also I don't like "budgets" and hardcoded limits; why are we introducing one here? what's the first principles logic behind this exact number?

The code rules say "A limit is set well past what was measured". His words are newer, so they hold, and this design does not cite that rule as its reason.

## A stop must exist

A law that multiplies unknowns asks whether an equation has a whole-number solution. No procedure answers that for every equation and always ends (Hilbert's tenth problem, settled by Matiyasevich in 1970). Z3 promises no end either: its integer solver tries gcd, cube, cut and branch steps (`int_solver.cpp` of Z3 5.5.0, lines 294 to 302), and its default solver reaches the combined nonlinear module `nla::solver` (`theory_lra.cpp`, line 270), which has no termination proof. A build with no stop can hang forever: the cubes law alone ran 270 seconds, 268 processor seconds, and did not end.

## The number comes from his bar

His bar is 3 processor seconds, not clock seconds, for the work a developer waits on. One law may spend at most the whole bar, counted in Z3 steps, so the count is the bar times the rate at which a law's whole work goes through Z3 steps. A law's whole work is assembling its question, unfolding, building, checking, confirming and the context, because a developer waits for all of it.

**The rate on the test host.** The 830 laws are 867,455 Z3 steps over their 874 cases. One thread, cache cold, any core, a fresh clone each time, spent 2.784, 3.025, 3.068, 3.069 and 3.169 processor seconds of whole work on them, median 3.068. That is 282,700 steps per processor second.

**The rate on the Mac runner.** The 830 laws are a project's code and can't run there, so the 40 small law projects of [forms.md](forms.md) ran on `php-sharp-mac-2`, an Apple M1 Ultra (Virtual) with 8 CPUs, and on the test host, one thread, any core. Steps per second of Z3's check calls: 4.57 million on the runner, 6.06 million on the host. The runner is 0.756 of the host, so the laws' rate there is 282,700 times 0.756, 213,600 steps per processor second, and **3 processor seconds is 641,000 steps.** No core is named.

- **The slower workload sets it.** The 40 projects' whole work goes through 1.64 million steps per second on the host, the 830 laws through 0.28 million, 5.8 times fewer, so the laws set the count.
- **`php-sharp-mac-1` has not answered.** Both runners carry the same labels, so no job picks one, and a rule refused the push of a second measuring run. The count takes the slower of the two runners, so it falls if that one is under 0.756 of the host.
- **One thread spends more than 20.** The same 830 laws took a median of 1.191 processor seconds of whole work on 20 threads, six runs, and 3.068 on one. I did not find why. The count uses the one-thread figure, the larger one, so the laws of the large project alone use the whole bar on one thread.

- **The unit is a Z3 step, not a second,** so one law gets the same verdict on every machine, in any order, and with any other law added. Seconds give verdicts that do not repeat, which is why Dafny's documentation prefers its resource limit to its time limit.
- **The slowest true law of the large project takes 34,325 steps,** so the count is about 18.7 times it.
- **A law of another project with a harder true proof** that needs more is reported unproven.
- **A build can still pass 3 seconds:** ten laws that each spend the whole count take about 30 processor seconds. Nothing keeps every project under the bar, and this design says so.

Dafny sets the same kind of limit per method, `{:resource_limit N}`, and `--resource-limit N` on the command line (Dafny Reference Manual).

## The nine cases with no verdict, and one more

- `n-cubes` never ends. At the count, a law that never ends costs the whole 3 processor seconds, and the developer sees:
  `error[law-unproven]: law noTwoCubesMakeACube is not proven`, the law's line, "its proof used up its 641,000 Z3 steps before it finished", and "no small value breaks it, so it may be true".
- `s-filter-twice` is true and ends open at 63,952,031 steps, over the count. It gets the same error.
- Seven are refused before Z3, each correctly: `q-set-get`, `q-sized`, `r-collatz`, `r-fib`, `r-gcd`, `r-gcd-divides`, `s-map-sum`. [forms.md](forms.md) gives what the developer writes for each.
- **`n-triple` loses its value.** With no limit it is refused with `a = 12, b = 9, c = 15`. At 641,000 steps it ends open and gets the error above. The other six forms that show a value show it at the count, within 6,083 steps.

I added one intermediate law to each of the first two. For `n-cubes`, "when `c` is not above both `a` and `b`, the cubes differ" is proven in 406,489 steps, and the original still has the case with `c` above both. For `s-filter-twice`, "the filtered list keeps only items above 0" left the original open at the same steps.

## What the laws cost, and what they do not

On one thread the laws take a median of 3.068 processor seconds of whole work, five runs, 2.784 to 3.169, and on 20 threads 1.191, six runs, 1.168 to 1.286.

One cold build of the whole project, one thread, on the efficiency cores under `/usr/bin/time -l`, took 138.5 clock seconds, 81.5 user and 18.4 system, and 1.25 GB resident. The laws were 6.76 processor seconds of that: assemble 0.40, unfold 0.44, build 1.22, check 3.81 and context 0.49. The other 93 seconds are the compile outside the laws, which stops at 1,756 errors, and belongs to the thread of the cold build. `sharp` prints no split of parse and compile, so they stand as one number. The design answers for the laws' share only.

## What the count costs a false law

I turned each of the 830 laws false and asked them once with 641,000 steps and no later round: 1,399 cases, on the test host.

- **821 laws are refused with a model, and 9 stay open.** All 821 find their model within 217,161 steps, 99% within 53,092. The 9 are laws `08311b81370c`, `39e1dfa9655e`, `4710ff085931`, `52d24f075a40`, `785191cea901`, `7e5b7afafdbe`, `9298077ca51d`, `e686779b02ac` and `ff21a0e68cd0`, by the first 12 digits of each law's hash. They end open at the count, and open after 2.6 million steps with the earlier rounds, so the count costs them nothing. They get the error above.
- **718 of the 821 show values.** The other 103 are refused with nothing to print, which does not change with the count.
- **No law loses all its values.** The search for values after a model takes 585,343 steps at most for one case, under the count. The cases of one law share the count, and in 7 laws the later cases run out: those laws show the values of their first cases, and 289 of the 1,399 cases show none. 269 of them are cases of one law that has 343.

```text
error[law-unproven]: law <name> is not proven
  its proof used up its 641,000 Z3 steps before it finished
  no small value breaks it, so it may be true
```
