# How long a round of the tests takes

A round of the watch runs `sharp test --no-run`, so each number is that command right after one save.

## 2,000 classes, 40 tests that reach all of them

A release build of the walk's finished code, on a Linux host with 32 cores at a load of 50, with 8 threads. Seconds on the clock, then processor seconds:

- the first run, nothing kept: 0.97, 1.55
- a second run with no edit: 0.21, 0.23
- three edits of a test: 0.39, 0.29, 0.36, then 0.37, 0.33, 0.33
- three edits of a class every test reaches: 0.37, 0.29, 0.30, then 0.40, 0.32, 0.31
- a test whose method now returns `int`: 0.30, 0.32, and it prints that error

On 0.24.223, the second run with no edit took 7.6 processor seconds on a Mac.

## The web app

Its two runs with no edit between them took 46.7 s and 370 processor seconds each, on 2,638 PHP# files and 0.24.223. Its log gives 39 to 62 s to the step that walks what each test reaches.

## The large test project

After one changed line, 8 threads, on 0.24.224: 3.27 processor seconds after a build, and 3.70 when repeated alone. Medians of 6.

## Where the lines go

The errors go to the standard output. "changed.", "No issues found." and "Watching for changes." go to the standard error output. The command of a round ends before the watch prints its last line, so one pipe for both keeps their order.
