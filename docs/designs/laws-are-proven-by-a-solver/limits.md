# Why a law has a limit, and where its number comes from

The language owner wrote:

> also I don't like "budgets" and hardcoded limits; why are we introducing one here? what's the first principles logic behind this exact number?

The code rules say "A limit is set well past what was measured". His words are newer, so they hold, and this design does not cite that rule as its reason.

## A stop must exist

A law that multiplies unknowns asks whether an equation has a whole-number solution. No procedure answers that for every equation and always ends (Hilbert's tenth problem, settled by Matiyasevich in 1970). Z3 promises no end either: its integer solver tries gcd, cube, cut and branch steps (`int_solver.cpp` of Z3 5.5.0, lines 294 to 302), and its default solver reaches the combined nonlinear module `nla::solver` (`theory_lra.cpp`, line 270), which has no termination proof. A build with no stop can hang forever: the cubes law alone ran 270 seconds, 268 processor seconds, and did not end.

## The number comes from his bar

His bar is 3 processor seconds, not clock seconds. One law may spend at most the whole bar, counted in Z3 steps, so the count is the bar times the rate Z3 works at per processor second.

**The rate is measured on the efficiency cores, the slowest the Mac has,** so a law under the count fits 3 processor seconds on any core. The 830 laws are 884,501 Z3 steps. One thread under `taskpolicy -b`, cache cold, spent 3.580, 4.333, 3.780, 3.335 and 3.805 solver check seconds on them, in five runs at a load of 6 to 22 on the test host's M1 Ultra, median 3.780. That is about 234,000 steps per processor second, so 3 processor seconds is 702,000 steps. The count stays 720,000, since five runs moved it by 2.5%, under a tenth. Two further runs were cut by the time limit or reused stored laws, and are not counted. One run on a performance core under load 25 gave 1.2 million, and 20 threads gave 3.5 million per clock second, so the efficiency cores give the lowest count.

- **The unit is a Z3 step, not a second,** so one law gets the same verdict on every machine, in any order, and with any other law added. Seconds give verdicts that do not repeat, which is why Dafny's documentation prefers its resource limit to its time limit.
- **The slowest true law of the large project takes 33,276 steps,** so the count is about 22 times it. Each of the 830 laws ends within 0.0061 processor seconds.
- **A law of another project with a harder true proof** that needs more is reported unproven.
- **A build can still pass 3 seconds:** ten laws that each spend the whole count take about 30 processor seconds. Nothing keeps every project under the bar, and this design says so.

Dafny sets the same kind of limit per method, `{:resource_limit N}`, and `--resource-limit N` on the command line (Dafny Reference Manual).

## The nine cases with no verdict

- `n-cubes` never ends. At the count, a law that never ends costs the whole 3 processor seconds, and the developer sees:
  `error[law-unproven]: law noTwoCubesMakeACube is not proven`, the law's line, "its proof used up its 720,000 Z3 steps before it finished", and "no small value breaks it, so it may be true".
- `s-filter-twice` is true and ends open at 63,952,031 steps, over the count. It gets the same error.
- Seven are refused before Z3, each correctly: `q-set-get`, `q-sized`, `r-collatz`, `r-fib`, `r-gcd`, `r-gcd-divides`, `s-map-sum`. [forms.md](forms.md) gives what the developer writes for each.

I added one intermediate law to each of the first two. For `n-cubes`, "when `c` is not above both `a` and `b`, the cubes differ" is proven in 406,489 steps, and the original still has the case with `c` above both. For `s-filter-twice`, "the filtered list keeps only items above 0" left the original open at the same steps.

## The rate on the Mac runner, and what is not settled

The land run has two Mac runners, `php-sharp-mac-1` and `php-sharp-mac-2`, with the same three labels, so no job picks one. A measure branch built the prototype and built the 40 small law projects of `forms.md` on one thread, once on any core and once under `taskpolicy -b`. **Only `php-sharp-mac-2` has answered.** It is an Apple M1 Ultra (Virtual) with 8 CPUs, none marked efficient, and its jobs stay under the 40 projects' 1,898,971 steps. The second runner's run did not start, because a rule refused the push of the measure branch until a Rust lint ran on its newest commit, and that commit changes no Rust.

Steps per second of Z3's own check calls, on the 40 projects, one thread:
- **Test host, any core:** 6.06 million
- **Test host, efficiency cores:** 0.74 million
- **`php-sharp-mac-2`, any core:** 4.57 million, and 5.05 million under `taskpolicy -b`, which does nothing in a virtual machine

The runner is 0.76 of the test host on any core. The 830 laws are not on the runner, since they are a project's code, so the host's two rates for them stand beside the forms' two:
- **Any core, 563 of the 830 laws:** 8.6 million steps per second of check calls, against 6.06 million on the forms
- **Efficiency cores, the same 563 laws:** 1.14 million, against 0.74 million on the forms

The two workloads differ by 1.4 times, more than a tenth, so the count comes from the slower of the two scaled rates: the forms'.

What the count needs from his bar, and I did not decide:
- **Which seconds.** Z3's check calls are 0.0576 seconds of the 0.333 the solver threads spend in "check" for those 563 laws, which also holds the facts a check asserts. The rate per second of check calls is 4 to 7 times higher than per second of the check phase, and 14 times higher than per second of the whole solver thread. A bar of 3 processor seconds over check calls only gives 19.5 million steps on the runner, over the check phase 3.4 million, and over each law's whole work about 0.4 million.
- **Which core.** The runner's virtual CPUs show no efficiency cores, so its slowest core cannot be named from inside the machine. The test host's efficiency cores run 8 times slower than its performance cores on both workloads.

Revision 22 keeps 720,000, the count of the check phase on the efficiency cores, the lowest of these but one, until the two are ruled.

## What the laws cost, and what they do not

The laws of the large project take 1.191 processor seconds, six runs, range 1.168 to 1.286, on the test host's performance cores.

One cold build of the whole project, one thread, on the efficiency cores under `/usr/bin/time -l`, took 138.5 clock seconds, 81.5 user and 18.4 system, and 1.25 GB resident. The laws were 6.76 processor seconds of that, in all 830 laws: assemble 0.40, unfold 0.44, build 1.22, check 3.81 and context 0.49 for the solver threads. The other 93 seconds are the compile outside the laws, which stops at 1,756 errors, and belongs to @th_yvc65wb2yd7t. `sharp` prints no split of parse and compile, so they stand as one number. On 20 threads the same compile spent 11 to 15 system seconds, and on one thread 1.1 to 4.0 on the performance cores, so most of the system time comes from the threads. The design answers for the laws' share only.

## What the count costs a false law

I turned each of the 830 laws false and asked them with every step of every round counted: 1,399 cases, on the test host.

- **821 laws are refused with a model, and 9 stay open.** All 821 find their model within 217,161 steps. The 9 spend 250,000 in round 1 and the rest of the old rounds, 2.6 million steps in all for a case, and find nothing, so 720,000 changes nothing for them. They get the error below.
- **718 of the 821 show values.** The other 103 are refused with nothing to print, which does not change with the count.
- **No law loses its values at 720,000.** The search for values after a model takes 585,343 steps at most for one case, under the count. The cases of one law share the count, and in 7 laws the later cases run out: those laws show the values of their first cases, and 278 of the 1,399 cases show none. 269 of them are cases of one law that has 343.

```text
error[law-unproven]: law <name> is not proven
  its proof used up its 720,000 Z3 steps before it finished
  no small value breaks it, so it may be true
```

The earlier text said one false twin lost its values after 799,007 steps. That run counted differently, and this one found no twin that does.
