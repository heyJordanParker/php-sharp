# What limits a test run, measured

Times are processor time.

## Today, `sharp` 0.24.209

10,001 generated tests, on a Mac with 12 cores at a load of 82 to 217:

```text
every test, 12 processes                 4.8 to 5.3 s
every test, one process                  1.03 s
an edit that reaches 11 tests            1.6 to 1.8 s
the same with one process                0.7 to 0.9 s
no edit, so no test                      0.48 to 0.55 s
```

## PHP# tests as native code, in one process

1,000 real `[Test]` methods in 100 files, each with an object, a lambda, `map` and `Expect.that`. The native compiler of `master`, built for release, compiled them with `sharp debug native --tests`. A small program that holds PHP#'s runtime loaded the object with LLVM's in-memory linker and called it. Mac Studio, 20 cores, load 17, three runs of each, all 1,000 passed:

```text
                                       runtime for release   runtime for debugging
loading the object, ms                 101 to 108            103 to 107
running and reporting them, ms         39                    84 to 86
the same with each step recorded, ms   41 to 47              86 to 88
```

- **The recorder** was put in by that linker: it sent every call of the 1,300 methods of the app's and the test's classes through a stub. 6,000 calls from 4,000 places were recorded with their place and work. The object file was the same as without it.
- **All 10,001** are ten times that column.

## Compiling

```text
a test file of 10 tests, LLVM's fast writer     0.05 s, 0.35 billion instructions
the same, its normal writer, not optimized      0.13 s, 0.9 billion
the same, optimized                             1.1 s, 5.6 billion
an app's class of 10 methods with loops         0.04 s not optimized, 0.10 s optimized
```

Each is the difference between a small and a large project, by the number of files. The fast writer is one setting of LLVM, `OptimizationLevel::None`. Its 1,000 tests all passed, loaded in 107 to 108 ms and ran in 40 to 42.

## Keeping the runs

A SQLite file with 10,001 tests, 12 steps and 12 files each, on a Mac with 12 cores, with the steps and files of a run as one value each:

```text
writing the first run of all tests            245 to 263 ms, 9 MB
writing the run of one edit, 11 tests         0.43 ms
finding the default branch's run of 200       12 to 14 ms
after 3,500 edits, a week of 500 a day        37 MB
```

One row for each step took 433 to 464 ms and 48 MB.

## Not measured

- A web app. The native compiler refuses the web template's tests today, at a `lazy` property of a struct in `HttpRequest`. `php-leaves-the-compiler/design.md` ends that, and this design builds after it.
- One object file for each class. The compiler writes one for the whole program today, and `php-leaves-the-compiler/design.md` splits it.
- The recorder on a task that waits and goes on in another thread. What a wait costs is measured in `a-test-counts-processor-seconds/counts.md`: the loop works 8 microseconds for each. A step that never waits costs what stands above.
