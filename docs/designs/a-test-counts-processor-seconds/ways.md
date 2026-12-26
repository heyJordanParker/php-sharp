# The ways compared

- **A, chosen:** `using step = activities.startActivity(name)`, and one table.
- **B:** `Activity.run(name, call)`, a static call that takes the step's code.
- **C:** A, with one line of text for a command, and the table by `sharp trace` alone.

What each gives:

- "bring this shape in": A and B yes. C no, because the table he approved stands behind a second command.
- "all sub items adding up": all three.
- "something that we should support first party": all three.
- PHP#'s own rule that a class takes what it uses in its constructor: A and C yes. B no.

## The five questions

1. Yes: .NET's `Activity` for a step. The table is `clang -ftime-report`'s.
2. Yes, for every command and program.
3. The system knows a thread's work and its time in line. The developer knows a step's name and limit. The rest is worked out.
4. Yes. The runtime's own loop already sees each wait end.
5. Yes: `startActivity`.
