# The checker Spike: what a check over flat rows costs on real code

## Context

Parts B3 and C2 write 94,000 lines of rules again over rows of numbers. Their gain rests on the cost of one method.

## Goal

What such a check costs on the standard library, and whether that holds for the methods that need more rules.

## Questions

| # | Question |
|---|----------|
| B3-Q1 | How many instructions does a method take, with the same errors found as today? |
| B3-Q2 | How does the cost of a method change when a new kind of code gets its rule? |
| B3-Q3 | What does today's check spend its instructions on? |

## Acceptance

Complete when every question is answered and we can describe what decides the cost of a method.

## Answers

A flat checker with 22 of today's 411 error codes, run on the 539 files of the standard library:

| | Bodies checked | Instructions a body |
|---|---:|---:|
| Today's checker, on the bodies of the row below | 1,230 | 895,000 |
| Flat, without `async` | 1,315 of 2,293 | 11,035 |
| Flat, with `async` and `await` | 1,502 of 2,293 | 11,268 |

- **B3-Q1:** about 80 times fewer. On 2,137 planted mistakes, both tools report 2,037 lines, only today's reports 117, and only the flat one 3. The 117 are mostly rules it doesn't have. On the clean library it gives one false error.
- **B3-Q2:** the 187 bodies that came with `async` take about 12,900 each, and brought no false error. The rule is 12 changed lines.
- **B3-Q3:** hashing and lookups 24%, allocating 19%, copying 17%, names as text 12%, comparing types 8%.
- **Reading a file into rows** takes 1,888 instructions a line.
- **Still unmeasured:** 791 bodies, most of which call a PHP function or a plain PHP class whose declaration the program doesn't read. They take 3.5 million instructions each today. The 389 other codes are unmeasured too. The estimate of a first build gives them five times the cost above.
