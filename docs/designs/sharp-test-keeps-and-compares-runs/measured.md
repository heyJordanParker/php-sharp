# What limits a test run, measured

Times are processor time, unless the clock is named.

## Today, `sharp` 0.24.209

10,001 generated tests, on a Mac with 12 cores at a load of 82 to 217:

```text
every test, 12 processes                 4.8 to 5.3 s
every test, one process                  1.03 s
an edit that reaches 11 tests            1.6 to 1.8 s
the same with one process                0.7 to 0.9 s
no edit, so no test                      0.48 to 0.55 s
```

## The parts of the new way

No PHP# test has run as native code yet. These are 10,000 small C tests in 1,000 files, built with LLVM 21:

```text
running all of them, one thread          1.6 ms on the clock
linking one edited file in memory        1 ms
linking all 1,000 files in memory        0.45 to 0.49 s
linking an executable after an edit      215 to 281 ms
first start of a new executable          230 to 256 ms on the clock
one reading of the time                  0.2 microseconds
```

An edit that reaches 11 tests should work about 0.2 seconds: 0.14 for the check, from the prototype of the save, 25 to 40 ms to compile the file, and 1 ms to link it.

## What could still fail

- Linking in memory crashed on variables that belong to one thread, which C packages use.
- A test of a whole web app reaches far more code than one file.
- A real test does more than a C one.
