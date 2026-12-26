# Every break, and what a trial found

## The breaks

Each leaves one part of a changed statement out, except the last.

1. **A choice always goes one way.** The condition of an `if` or a `?:` becomes `true`, then `false`. A `while` becomes `false`. An arm of a `match` gives what the next arm gives. A `?:` and a `match` print as the arm that changes: `: asked` -> `: paid`.
2. **A statement is gone:** an assignment, a call whose result nobody uses, a `throw`, a `break`, an early `return`.
3. **One side of `&&`, `||`, `??` or arithmetic is gone:** `a + b` becomes `a`, then `b`.
4. **A call that returns its receiver's type is gone:** `text.trim()` becomes `text`.
5. **An edge moves by one:** `>` becomes `>=`, `<=` becomes `<`, and the other way round. In code the solver can't read, this one isn't made.

A condition that turns around, as `>` to `<`, isn't in the list. Whoever notices that a condition is always `true` or always `false` notices it too.

The body of an `if` isn't broken once the `if` itself broke unnoticed. A line that no law or test reaches gets its first break, and nothing runs.

## What counts as changed

- Every line of `app/` that differs from the commit where the branch left origin's default branch. Unsaved commits and new files count.
- Without a remote, from the last commit. Without git, every line.
- A changed law or test breaks nothing by itself. The code it is about has to be in the change.

## The trial

On 0.24.223, a script broke seven files of this repository, one break for each run of `sharp test`: the six machines of `benchmark/laws` with their laws, and `PriorityQueue` with its own test. The rest of the library's tests weren't there.

- **161 breaks:** the type checker refused 50, a law or the test noticed 58, and 53 went unnoticed.
- **The 53 stand in 21 statements.** Read one by one, 20 of them leave a rule open that nothing states. The other changes only the order of equal priorities, which the queue never promised.
- **Two of the 53 change nothing:** in `child > 0 && this.goesBefore(...)`, the first half is not needed. The same statement has breaks that do matter, so the agent still gets a line it can use.
- **Time:** 299 processor seconds, 241 of them for the laws of one file in Lean.

Measured apart from it:

- 300 more copies of an 11-line method add 0.28 processor seconds to a build, so a break costs about a thousandth of one.
- cvc5 answered 800 questions about the refund in 0.30 processor seconds.

Not measured: a test on a real database under a break. It runs as in `sharp test`, against the database the test module names.
