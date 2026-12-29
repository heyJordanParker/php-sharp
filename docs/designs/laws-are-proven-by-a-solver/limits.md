# Why a law has a limit, and where its number comes from

The language owner wrote:

> also I don't like "budgets" and hardcoded limits; why are we introducing one here? what's the first principles logic behind this exact number?

The code rules say "A limit is set well past what was measured". His words are newer, so they hold, and this design does not cite that rule as its reason.

## A stop must exist

A law that multiplies unknowns asks whether an equation has a whole-number solution. No procedure answers that for every equation and always ends (Hilbert's tenth problem, settled by Matiyasevich in 1970). Z3 promises no end either: its integer solver tries gcd, cube, cut and branch steps (`int_solver.cpp` of Z3 5.5.0, lines 294 to 302), and its default solver reaches the combined nonlinear module `nla::solver` (`theory_lra.cpp`, line 270), which has no termination proof. A build with no stop can hang forever: the cubes law alone ran 270 seconds, 268 processor seconds, and did not end.

## The number comes from his bar

His bar is 3 processor seconds, not clock seconds. One law may spend at most the whole bar, counted in Z3 steps, so the count is the bar times the rate Z3 works at per processor second.

**The rate is measured on the efficiency cores, the slowest the Mac has,** so a law under the count fits 3 processor seconds on any core. The 830 laws are 884,501 Z3 steps. One thread under `taskpolicy -b` spent 3.580, 4.333, 3.780 and 3.335 solver check seconds on them, in four runs with the cache cold, median 3.68. That is about 240,000 steps per processor second, so 3 processor seconds is 720,000 steps. Load was 6 to 22 at the start of the runs. A fifth and sixth run were cut by the time limit or reused laws, and are not counted. One run on a performance core under load 25 gave 1.2 million, and 20 threads gave 3.5 million per clock second, so the efficiency cores make the count lowest. The CI Mac is not measured.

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

## What the laws cost, and what they do not

The laws of the large project take 1.191 processor seconds, six runs, range 1.168 to 1.286. The cold compile of the project is not 3 seconds today: it stops at 1,756 errors outside the laws, and three runs on 20 threads took 12 to 20 user and 11 to 15 system processor seconds with 1.5 to 2.6 GB resident. On one thread the same build took 12 user and 1.1 to 4.0 system seconds, so the system time comes from the 20 threads and not from the compile. Both ran at load 16 to 25, so neither is a quiet-host number. This design answers for the laws' 1.191 only.

## What the lower count costs, unmeasured

The rounds of `questions.md` now share 720,000 steps, so round 1's 600,000 leaves 120,000 for the rest. The search for a value on a false law took 799,007 steps for one false twin, so that twin is refused without values. I did not run the 830 false twins at this count.
