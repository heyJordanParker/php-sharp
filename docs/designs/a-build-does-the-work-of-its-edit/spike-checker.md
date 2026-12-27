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

## A first build at the size of the large project

The flat checker read and checked 11 copies of the library, 5,929 files with 318,329 lines, on one Mac with a load of 50. The large project has 5,853 files.

| Part | Processor seconds | |
|---|---:|---|
| Listing, reading, rows and rules | 0.36 | run three times, 0.35 to 0.38, with 2.4 billion instructions and 54 MB held |
| 813 laws, each proven in a Z3 context of its own | 1.28 | run three times in three orders, `spike-laws.md` |
| Writing 54 MB of rows | 0.02 | run five times, 13 to 17 ms |
| **Together** | **1.7** | |

Not run: the 389 other codes, the third of the bodies the flat checker leaves out, and the project's own checks. They have 1.3 s until the limit.

- **The rules that ran** took 0.02 s, about 190 million instructions for 16,500 bodies. At 30 times that for the other codes, a first build takes 2.3 s. The limit is reached at 65 times.
- **The rules as they are written today** are the worst case. With hashing, allocating, copying, names and types free, today's checker still spends a quarter of its instructions on rules and syntax. On all bodies of this size that is about 1.9 s, and a first build would take 3.6. So a rule copied as it stands, asking the same thing of the tables again and again, misses the limit, and one that asks once meets it.
- **What the build watches:** the instructions a body, printed after each kind of code. The limit is 340,000 a body on average, where the rules that ran take 11,300.
