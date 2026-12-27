# The rules' language Spike: what a walk over flat rows costs in PHP#

## Context

Shape C writes the checker's rules in PHP#. That works only when a native PHP# program walks flat rows about as fast as a systems language does.

## Goal

What the same walk costs in PHP# and in C++, and what the difference consists of.

## Questions

| # | Question |
|---|----------|
| C2-Q1 | How many instructions does a walk that reads rows, asks whether one type fits another, and writes each row's type take in PHP# and in C++? |
| C2-Q2 | What are PHP#'s extra instructions spent on? |

## Acceptance

Complete when every question is answered and we can describe where PHP#'s time goes on such a walk.

## Answers

One program, written twice: 4,000 bodies of 40 rows each, walked 100 times. Each kind of row has its rule, and each answer about two types is kept in a map. Both print the same result. The Mac test host, a native build at O2 with a release runtime, against `clang++ -O2`:

| | PHP# | C++ |
|---|---:|---:|
| With the map of answers | 0.40 s, 3.01 billion instructions | 0.02 s, 0.17 billion |
| Without it | 0.09 s, 1.43 billion | 0.02 s, 0.15 billion |

- **C2-Q1:** 9.5 times the instructions and about 4 times the time, once the map is out.
- **C2-Q2:** the map took 0.31 s. It looks at a number's last bits only, so these keys stand in one long chain. That fault has a task of its own. The rest is a call into the runtime for each element read or written, and the counting of each list's holders. The runtime is a library apart, so the compiler can't fold such a call into the walk.

The walk is a stand-in: it reads no text and makes no new types. The flat checker of the study is 70 KB of C++, and was not written again in PHP#.
