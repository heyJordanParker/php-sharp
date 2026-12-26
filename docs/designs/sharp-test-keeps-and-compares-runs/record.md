# What a run leaves, and for how long

One SQLite file for each project, in the user's cache folder, shared by all its checkouts. CI keeps it between runs.

```text
run    commit, changed files, version of sharp, processor, cores, threads
test   name, hash, result, work, waiting, in line, most threads at once
step   place, called from, calls, work, waiting, longest
```

- **Work** is processor time. **Waiting** is time in which a task had nothing to work on. **In line** is time in which it could have worked and every processor was taken. It is kept, and counts toward no limit and no comparison.
- **Calls from one place are one step,** with their count. A test that calls a service a million times leaves one line.
- **The compiler writes each step's start and end** into the test's copy of the code. `app/` holds nothing of it, and `sharp build` leaves it out.
- **A commit's runs stay.** Every other run goes after 5 days, and so does the compiled code that no kept run names. Go's cache has that limit.
- **`sharp trace --json`** prints the same rows, and any SQL tool reads the file.

## How a regression is found

- **By count, from one run:** 41 queries where there was one.
- **By work, from many:** when a test works longer than in every kept run, the old and the new code run by turns, ten times each, and `benchstat`'s test decides.

## What a first run compares with

Nothing, so it prints results alone. A test that is new has no line for `slower`.

## A test on a real database

Its steps are compared by count alone. The old code may need other tables, so it never runs again there.
