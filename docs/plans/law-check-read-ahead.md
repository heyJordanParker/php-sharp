# The law checker's first run doesn't wait on the disk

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
├── read_ahead.rs                new: asks the system for each file of the list
├── lean.rs                      edit: starts it once a proof will run, beside the first runner
└── library.rs                   edit: gives the checker's folder and Lean's, which it finds already
sharp/mago/crates/sharp-lean/lean
├── Sharp/Lean/Imports.lean      edit: one list of modules with their files, in place of three
└── Sharp/Lean/Runner.lean       edit: `artifacts` reads that list. The generator writes it
```

- **When.** `Lean::check` knows that a proof will run once it passes `work.is_empty()`. A build with no law, or whose proofs are all kept, asks for nothing. It runs on a thread of its own, once for a build, and nothing waits for it.
- **Which files.** The checker's program, then every file its import reads, from one list both use. Today `Imports.lean` holds three lists of modules, and `artifacts` in `Runner.lean` decides from them which files of each to read: the statements of all, the proofs of 220, the compiled code of 677, and everything of PHP#'s own. The generator will write that decision down, and the three lists become one, a module and its files on each line:

```text
Init.Core olean
Init.Control.Reader olean server private
Lean.Compiler.LCNF.Basic olean ir.sig ir
```

  `artifacts` then reads the line and decides nothing, and `read_ahead.rs` reads the same lines from the same committed file, which `sharp` already holds. A Lean upgrade runs the generator, as it does today, and CI compares its result, so both follow it with no second change.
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

- `cargo test -p mago-sharp-lean`: every file the list names exists in the tests' library, and the CI step that compares `Imports.lean` with what the generator writes covers the files.
- The law tests pass, and the 8-law project prints what it prints today.
- `MAGO_LOG=debug` of a project with no law, and of a second build with every proof kept, shows no read-ahead.

## Done when

Before the push to `master`, on the `sharp` its CI run built, 8-law project, median of 5 in turn with the release before, memory cleared before each first build:

1. The law checker's first run takes at most 0.2 s more than its next one, on macOS and on Linux.
2. The next build takes no longer than before, within the spread of the runs.
3. A `perf:` commit with its changelog.
