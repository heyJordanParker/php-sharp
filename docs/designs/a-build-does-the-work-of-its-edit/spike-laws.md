# The laws Spike: what a proof costs beside its search

## Context

R3 gives a first build 3 processor seconds with its laws. The solver's prototype uses 1.9 to 2.1 of them on the large project's 830 laws.

## Goal

Which part of that time is the search for a proof, and which part goes with the new form.

## Questions

| # | Question |
|---|----------|
| B6-Q1 | How is the time of the recorded laws divided between starting a solver, reading the question and searching? |
| B6-Q2 | Which laws hold most of the search? |

## Acceptance

Complete when every question is answered and we can describe what a law costs once its question comes straight from the rows.

## Answers

817 recorded questions of the prototype, each in a solver of its own, on one busy Mac with Z3 4.15:

| Part | Processor seconds |
|---|---:|
| Starting 814 solvers | 0.67 |
| Reading the questions, 22 MB of text | 0.5 |
| Searching | 0.65 |
| Freeing the solvers | 0.12 |

- **B6-Q1:** two thirds of the time is no search. The prototype shares a solver between 16 laws. In the new form a question is built from rows, with no text between.
- **B6-Q2:** three laws were stopped after 4 seconds each. This older set of questions lacks the prototype's later facts, with which every one is proven and the slowest takes 0.2. Of the others, 50 hold a third of the time.
- **What a first build pays:** 813 of the questions, all that this older set can prove, took 1.28 processor seconds: 0.44 for the contexts, 0.44 for reading text and 0.36 for the search. Three runs in three orders gave the same 813 proofs. The 0.44 for text goes with the new form, and is counted here.
- **One context for many laws is out.** With 64 laws in one, the whole took 0.87 s in one order. In four other orders one or two laws were no longer proven, and it took up to 3.4. A law's answer then depends on its neighbours, so each law gets a context of its own.
