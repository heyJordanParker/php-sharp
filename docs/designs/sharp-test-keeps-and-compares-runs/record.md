# What a run leaves, and for how long

One SQLite file for each project, in the user's cache folder, shared by all its checkouts. CI keeps it between runs.

```text
run    test, hash of its code, result, work, waiting, most threads at once, cores, day of its last use
step   run, and a JSON list: the step around it, place, calls, work, waiting, longest
file   run, path, git's id of the content
```

- **Work** is processor time. **Waiting** is counted as in `a-test-counts-processor-seconds/counts.md`.
- **Calls from one place are one step,** with their count. A test that calls a service a million times leaves one line.
- **The loader puts the recorder in.** It sends each call from one class to another through a few instructions that note the start, the end and the place. The compiled code is the app's own.
- **A run goes 7 days after its last use.** A skip, a comparison and `sharp trace` are uses. Datadog compares with one week too. Compiled code that no kept run names goes with it.
- **`sharp trace --json`** prints the same rows, and any SQL tool reads the file.

## What a test is compared with

1. Git names the commit where the branch left the default branch, and the files changed since.
2. The build names each test that reaches one of those files. Every other test is the same on both sides.
3. Its run there is the kept run whose files all have the content they have in that commit. A test whose files change and whose hash doesn't gets the new ids on its old run.
4. With no such run, `sharp test` makes it: it takes the changed files from git as they were, compiles them and runs those tests once. It is kept, so a branch pays once.
5. A test on a real database can't run on the old code, which may need other tables. Its line is `not compared`, until someone runs `sharp test` on the default branch. A new test has nothing to compare, and prints nothing.

It holds for a test that was skipped as for one that ran, because both have a run for their hash. So `slower` prints until the code is fixed, or is on the default branch.

## How a slowdown is found

- **By count:** more calls from one place, such as 41 queries where there was one.
- **By work:** when a test works twice as long as on the default branch, and at least a millisecond more, both codes run by turns, ten times each. The line prints when every new run is above every old one.
- **By waiting:** when a step waits twice as long as on the default branch, and at least 100 ms more. The test then runs twice more, and the line prints when each run waited that long. A busy database can still cause it, so it never fails a run.
- **A test on a real database** is compared by count and by waiting. The old code never runs again there.
- **One cause is one line:** tests slowed at the same place are counted in it, and the first is named.
