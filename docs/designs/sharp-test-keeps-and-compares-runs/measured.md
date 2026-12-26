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

Real `[Test]` methods, each with an object, a lambda, `map` and `Expect.that`. The native compiler of `master` compiled them with `sharp debug native --tests`. A small C program that holds PHP#'s runtime loaded the object with LLVM's in-memory linker and called it. Mac Studio, 20 cores, load 8 to 14, three runs of each:

```text
                                  10 tests    200 tests    1,000 tests
optimized                         yes         yes          no
loading the object, ms            1.2         12.6 to 13.5 96 to 99
running and reporting them, ms    0.8 to 1.0  8.5 to 9.7   82 to 89
passed                            10          200          1,000
```

- **All 10,001** are ten times the last column: about 1.8 seconds.
- **The runtime was built for debugging,** with no optimizing, so running costs more here than it will.
- **Compiling one file of 10 tests with its class** took 1.0 billion instructions, about 0.13 seconds, without optimizing. That is the difference between 21 and 1 files, by twenty. The compiler too was built for debugging. With `-O1` the same difference is 1.2 seconds a file.
- **The runtime's variables of one thread work,** because the program that loads the tests holds the runtime.

## Keeping the runs

A SQLite file with 10,001 tests, 12 steps and 12 files each, on a Mac with 12 cores:

```text
writing the first run of all tests            584 ms, 11 MB
writing the run of one edit, 11 tests         1.05 ms
finding the default branch's run of 200       15 ms
after 3,500 edits, a week of 500 a day        48 MB
```

One reading of the time takes 0.2 microseconds, so a step costs about 0.4. The test with 41 queries pays 16 microseconds.

## Not measured

- A web app. The native compiler refuses the web template's tests today, at a `lazy` property of a struct in `HttpRequest`. `php-leaves-the-compiler/design.md` ends that, and this design builds after it.
- The recorder inside compiled code.
