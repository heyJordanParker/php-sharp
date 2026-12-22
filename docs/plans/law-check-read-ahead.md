# The first build with laws is as fast as the next one

The thread is #th_xuec2l7qn4gt.

## Problem

The first `sharp build` of a project with laws, after a restart or on a new CI machine, waits on the disk. In the 8-law project on 0.24.112 the law checker takes 2.49 s when its files aren't in memory, and 0.82 s when they are. CI builds first every time, so it always waits.

The files aren't too big: their order is wrong. The checker maps 394 MB and touches it page by page as Lean's import walks its names, so the disk serves 16,000 small reads. One thread that reads the same files front to back takes 0.22 s (#th_xuec2l7qn4gt-30bqpj).

## Modules

- `sharp/mago`: no change to its Module.md.
  - Capabilities: "A PHP# developer can have a project's laws proven".
  - Depends on: no change.

Overlaps: none.

## Capability changes

none

## UX changes

none. The build prints what it prints today, sooner.

## Precedent

Chromium's `base::PreReadFile`, which its launcher calls on the browser's own library: it tells the system which file is needed next, `F_RDADVISE` on macOS and `posix_fadvise(WILLNEED)` on Linux, and goes on without waiting.

One deviation: on Linux the call is made for each 128 KB of a file. The kernel cuts a longer one to the disk's own read-ahead, and in the measurement one call per file brought in 390 of 613 MB.

## Architecture

```text
sharp/mago/crates/sharp-lean/src
├── read_ahead.rs     new: the files an import reads, and the call that asks for them
├── lean.rs           edit: starts it once a proof will run, beside the first runner
└── library.rs        edit: gives the checker's folder and Lean's, which it finds already
```

- **When.** `Lean::check` knows that a proof will run once it passes `work.is_empty()`. A build with no law, or whose proofs are all kept, asks for nothing. It runs on a thread of its own, once for a build, and nothing waits for it.
- **Which files.** The checker's program, then the modules `Imports.lean` lists, each with the parts the import reads of it. That committed file is what the checker itself imports by, and it is already inside `sharp`. So there is one list, and CI already compares it with what Lean loads. Which parts of a module are read is the rule `artifacts` in `Runner.lean` holds, written again in Rust, and the first test below fails when the two differ.
- **A file that is missing** or can't be opened is passed over. The checker reports it in its own words when it needs it.
- **No proof changes.** The checker reads the same bytes from the same files.

Measured with a throwaway program that makes these calls, median of 5 rounds in turn, memory cleared before each first build:

| | First build, today | First build, read ahead | Next build |
| --- | --- | --- | --- |
| macOS, law checker | 2.49 s | 0.96 s | 0.82 s |
| macOS, whole build | 3.06 s | 1.55 s | 1.03 s |
| Linux, law checker | 1.34 s | 0.81 s | 0.67 s |
| Linux, whole build | 1.54 s | 1.01 s | 0.78 s |

The next build doesn't change: 1.03 s with and without. The rest of the first build's difference is `sharp`'s own files, 0.46 s in a project with no law.

Rejected:

- **Asking at the build's start.** It gains 0.04 s, and a build with nothing to prove would read 400 MB for nothing.
- **One packed file** in place of Lean's. It reads as fast as this, and needs its own format, a copy of Lean's library and a changed import.
- **Several threads reading.** The disk is no longer what the checker waits for.

## Verification

- `cargo test -p mago-sharp-lean`: the files the module names equal those a traced import opens, for the tests' own library.
- The law tests pass, and the 8-law project prints what it prints today.
- `MAGO_LOG=debug` of a project with no law, and of a second build with every proof kept, shows no read-ahead.

## Done when

On the published release, 8-law project, median of 5 in turn with the release before, memory cleared before each first build:

1. The law checker's first run takes at most 0.2 s more than its next one, on macOS and on Linux.
2. The next build takes no longer than before, within the spread of the runs.
3. A `perf:` commit with its changelog.
