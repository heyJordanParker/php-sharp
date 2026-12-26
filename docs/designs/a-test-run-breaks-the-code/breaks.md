# Every break, and what a trial found

## The breaks

Each leaves one part of a changed statement out, except the last.

1. **A choice always goes one way.** The condition of an `if` or a `?:` becomes `true`, then `false`. A `while` becomes `false`. An arm of a `match` gives what the next arm gives. A `match` arm that names several cases also loses each of them once, to another arm. A `?:` and a `match` print as the arm that changes: `: asked` -> `: paid`.
2. **A statement is gone:** an assignment, a call whose result nobody uses, a `throw`, a `break`, an early `return`.
3. **One side of `&&`, `||`, `??` or arithmetic is gone:** `a + b` becomes `a`, then `b`.
4. **A call that returns its receiver's type is gone:** `text.trim()` becomes `text`.
5. **An edge moves by one:** `>` becomes `>=`, `<=` becomes `<`, and the other way round. In code the solver can't read, this one isn't made.

A condition that turns around, as `>` to `<`, isn't in the list. Whoever notices that a condition is always `true` or always `false` notices it too.

The body of an `if` isn't broken once the `if` itself broke unnoticed. A line that no law or test reaches gets its first break, and nothing runs.

## What counts as changed

- Every line of `app/` that differs from the commit where the branch left origin's default branch. Unsaved commits and new files count.
- Without a remote, from the last commit. Without git, every line.
- A changed law or test, under `app/` or `tests/`, brings the breaks of the code it reaches. The methods it calls come first, then those they call, one break of each method at a time. For a test, only code it ran counts, which its first run records. The breaks judge that law or test alone, so code the agent didn't change is never named.

## What is a log or a cache

The effect says so, never the name of a class:

- A project's own logger or cache is an `effect class` that extends `Logger` or `Cache`, so it has that effect.
- A metrics class or a package's cache in plain PHP states it once, in the `extern` line every such class needs today: `extern Statsd uses Logger;`. All code that calls it has that effect.
- An effect class of the project's own counts as what its real implementation does, so a `Metrics` that calls `Statsd` is `Logger` too.
- Metrics sent through `Http` count as any request, because a test sees them in `FakeHttp.sent`.

A condition on what was read from a `Cache` isn't broken either, because the same answer comes without the cache.

## What is printed

- A statement is named once, with its first unnoticed break. After 20 the rest are counted, as `and 12 more`.
- With no change that can break, it prints `No line to break.`
- When a test fails before any break, it prints what `sharp test` prints, and breaks nothing.

## How the breaks run

- **Noticed** means that `sharp build` or `sharp test` would turn red: a law isn't proven, or a test fails or never ends.
- **One build, and no process for each break.** The test workers of today get the number with each test.
- **An endless break** ends as an endless test does, after ten times the processor time the test took unbroken, and at least 0.1 s.
- **A changed law or test** that notices nothing is named after 100 breaks, with that number.

## The trial

On 0.24.223, a script broke seven files of this repository, one break for each run of `sharp test`: the six machines of `benchmark/laws` with their laws, and `PriorityQueue` with its own test. The rest of the library's tests weren't there.

- **161 breaks:** the type checker refused 50, a law or the test noticed 58, and 53 went unnoticed.
- **The 53 stand in 21 statements.** Read one by one, 20 of them leave a rule open that nothing states. The other changes only the order of equal priorities, which the queue never promised.
- **Two of the 53 change nothing:** in `child > 0 && this.goesBefore(...)`, the first half is not needed. The same statement has breaks that do matter, so the agent still gets a line it can use.
- **Time:** 299 processor seconds, 241 of them for the laws of one file in Lean.

**Do the 14 laws of these files each notice something?** The same script noted who turned red:

- **13 did,** all of them within the first 8 breaks of their file. One of them, `aHeldPlanIsNotChargeable`, only turned red together with two others, until `Held` alone was moved out of an arm it shares with four cases. So the list has that break.
- **`aTrialPlanIsChargeable` did not at first,** because the script gave up when an arm's neighbour didn't compile there. With the next arm that does compile, the law fails.
- **Three of them never turned red alone** with the script's breaks: `aHeldPlanIsNotChargeable`, `aClosedPlanIsNotChargeable` and `anOfferNotStartedComesBeforeItsEnd`. Each states a rule of its own. So the command doesn't name a law or test for that, only for noticing nothing.
- **`sameTwice`, the law of the design's example,** held under each of three breaks of the refund.

Measured apart from it:

- 300 more copies of an 11-line method add 0.28 processor seconds to a build, so a break costs about a thousandth of one.
- cvc5 answered 800 questions about the refund in 0.30 processor seconds.

Not measured: a test on a real database under a break. It runs as in `sharp test`, against the database the test module names.
