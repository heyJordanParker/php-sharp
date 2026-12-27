# The save Spike: what one edit costs from the start of the program to its errors

## Context

R1 asks for 100 times less than now. Today's save took 1.08 s on the test Mac, so the limit there is 10.8 ms of processor time.

## Goal

What a save's parts take on that same Mac.

## Questions

| # | Question |
|---|----------|
| B1-Q1 | What do the program's start, the question which files changed, and one checked and compiled method take? |
| B1-Q2 | What can the parts that are not built yet take? |

## Acceptance

Complete when every part of a save has a run, or a run that bounds it.

## Answers

All on the Mac of the 1.08 s, with a load of 22 to 25 on 20 cores, in processor time:

| Part of a save inside one method | ms | |
|---|---:|---|
| Start, map 80 MB of rows, check and compile the method, print every error | 5.0 | run 300 times: least 2.9, median 5.0, 9 in 10 under 7.3 |
| Ask the system which files changed | 0.65 | run 1,800 times |
| The rules not yet written, for one body | 0.5 | bound: today's checker takes 3.5 million instructions for a body of the hard third |
| The project's own checks of the changed file | 2 | from a run: today they take 10 in PHP's engine, and the generator's code is 5 times faster on `fib(35)` |
| **Together** | **8.2** | **130 times less than 1.08 s** |

- **B1-Q1:** 5.7 of the 8.2 ms ran. An empty program took 3.4 of them at the median beside it, and 2.0 at the least, so macOS's own start is the largest part.
- **B1-Q2:** 2.6 ms are the room until the limit. A save that changes a declaration also asks the project-wide part of the project's checks, whose rules take 34 ms in PHP's engine today. Such a save takes about 15 ms, about 70 times less than now.
- **Linux** keeps no record of changed files, so a save lists them for 6.8 ms. That makes about 14.
