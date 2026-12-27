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
- **Expected for a first build:** 0.65 for the search, up to 0.6 for the three, and 0.15 for solvers, so about 1.4 processor seconds. That sum is not a run.
