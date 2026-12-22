# The tests start one script, which macOS checks once

The thread is #th_bqhyu4lolexu.

## Problem

`lean_work_that_never_ends_stops_once_at_its_limit_or_deadline` fails when the Mac is busy: in 2 of 3 full runs in #th_jxxvaxpopzih, and since then in a full run of the speed lane and one of the engine lane. A failed run holds a land.

The test writes a runner script and gives it 8 seconds. macOS checks each new executable file the first time it starts, about a quarter of a second each and one at a time for the whole machine. The runner waits behind every build script and test program other lanes start, and its 8 seconds end before it runs: its `stalled` file is missing in each failure.

Run on the test host at a load of 12, scripts started at once, each in a folder of its own:

| Scripts | Each a new file | Each a link to one file |
| --- | --- | --- |
| 1 | 0.32 s | 0.02 s |
| 20 | 5.42 s | 0.04 s |
| 100 | 27.03 s | 0.17 s |

## Modules

- `sharp/mago`: no change to its Module.md. Only its tests change.
  - Capabilities: none.
  - Depends on: no change.

Overlaps: none.

## Capability changes

none

## UX changes

none. The user is a PHP# builder, whose land no longer fails on a busy machine.

## Precedent

rustup's proxies: `cargo`, `rustc` and the rest are links to one program, which reads the name it was started by to know what to do. No deviation.

## Architecture

```text
sharp/mago/tests/common/script             new: the one script, executable, checked in
sharp/mago/tests/common/compiling.rs       edit: cache_with_runner links it
sharp/mago/tests/compile.rs                edit: the `lake` on the PATH links it
sharp/mago/tests/task.rs                   edit: the package's program links it
sharp/mago/tests/publish.rs                edit: the engine host links it, from #th_dljnuvv3gz2s
sharp/mago/crates/sharp-lean/src/library.rs edit: lake_in, in its `#[cfg(all(test, unix))] mod tests`, links it
```

The script is two lines. It runs the shell file beside the link that started it:

```sh
#!/bin/sh
. "$0.steps"
```

One helper in `tests/common`, `script(path, steps)`, links `path` to the script and writes `<path>.steps`, which `sh` reads and macOS never checks. Each test that wrote an executable calls it, so no second way stays.

`lake_in` is a helper of that file's own unit tests, below `#[cfg(all(test, unix))]`, so the compiler leaves it out of every `sharp` a user runs. Nothing above that line changes. It is in another crate, so it links the same file by its path.

The link is symbolic, so `$0` is the link's own path and each test keeps its own steps. A checkout's script is checked on its first start alone.

Two tests keep an executable of their own, because the file is what they test: `process.rs` starts a program that is open for writing, on Linux only, and `lean_archive` unpacks one from an archive.

Rejected:

- **A longer deadline.** The wait grows with what else runs on the machine, so no number holds, and each run of the test would take longer.
- **The check turned off on our machines.** Then the tests pass only there.
- **Fewer tests at once.** Other lanes' builds fill the same queue.

## Verification

- The deadline test, started 10 times while 60 new scripts start beside it in a loop: it passes 10 times. Before the change it fails under the same load, which is posted first.
- `grep -rn 0o755 sharp/mago/tests sharp/mago/crates/sharp-lean/src` finds the helper's own files and `lean_archive`'s, and no test that writes a script to run.
- `git diff` of the commit names no line above `#[cfg(all(test, unix))]` in `library.rs`, and no other file outside `tests/`.

## Done when

1. The two whole test sets, `cargo test -p mago` and `cargo test -p mago-sharp-lean`, pass 5 times in a row on the test host, with the load of each run posted.
2. The time of `cargo test -p mago --test compile` before and after is posted, the median of 3.
3. A `test:` commit with no changelog, since no user runs it.
