# A land never fails on a copy of files through tar

## Request

none from the language owner. A builder's land failed for a reason its change did not hold, which `docs/how-we-work.md` makes a fault to fix.

## Related requests

> make the CORRECT way the ONLY way

A tar that reads a pipe has one way to end after this design: at the end of its input.

## Problem

A builder lands a thread whose change rebuilds the engine's objects. The land's Mac job built them for 947 s, packed four packages, and stopped at `tar: Write error` on the fifth, so nothing merged and the builder lost a whole CI run. Every builder whose change touches an `ext` header can hit it.

## Why

A land fails only for the change it holds.

## Goal

none

## Current state

PHP#'s scripts, its runtime image and its CI copy files 21 times through a pipe into `tar -x`: 15 times in `sharp/bin/build-mago`, twice each in `sharp/bin/check`, `sharp/bin/test` and `sharp.yml`, and once each in `sharp/bin/library-speed` and `runtime.Dockerfile`. A copy fails by chance when the extracting tar leaves before its writer has written its last block.

## Root cause

An extracting tar stops reading at the archive's end marker and exits 0, though its writer may still write the zero padding behind it. The writer's next write gets `EPIPE`. The CI runner ignores SIGPIPE in every step, so the writer prints `Write error`, and `pipefail` fails the step.

The decision behind it: PHP#'s copies end the reader at the end marker and the writer at the end of its output, two ends that are not the same byte.

The test host shows the reader leave. A 20,480-byte archive of one 9,000-byte file is followed by 30,720 more zero bytes and piped into tar:

```text
$ cat c.tar | { tar -xf - -C out; wc -c; }
30720
$ cat c.tar | { tar --ignore-zeros -xf - -C out; wc -c; }
0
```

bsdtar 3.5.3 on macOS leaves 30,720 bytes unread, and with `--ignore-zeros` it reads all of them. GNU tar 1.35 in the Linux image reads all of them with the flag too.

A writer held after byte 15,360 of the same archive shows the failure every time: once tar has exited, the writer's last 5,120 bytes fail with `Broken pipe`, and its exit is 1. The race on the runner is this case, where the writer's last block is split across two writes.

## Solution

Every tar that extracts from a pipe passes `--ignore-zeros`, which makes it read past each end marker to the end of its input. The reader then ends exactly when its writer does, so no write lands on a closed pipe. `--ignore-zeros` is the documented flag of both GNU tar and bsdtar for reading a stream to its end.

A check in `sharp/bin/check` refuses any pipe into `tar -x` that lacks the flag, as `local_sources` refuses a local source in a `Cargo.lock`. Its message names the flag to add.

## Ways

| Wanted | CURRENT | A: the reader reads to the end | B: no pipe in front of tar |
| --- | --- | --- | --- |
| A land fails only for the change it holds | no | yes | yes |
| make the CORRECT way the ONLY way | no | yes | no |
| A builder builds the engine and its packages | yes | yes | yes |
| A copy needs no more disk than today | yes | yes | no |

CURRENT fails the first row in run 52131349187.

B copies whole folders with `cp -R`, and writes every other archive to disk before extracting it. It leaves two ways to copy, and its archive files take disk the runner may not have: the runner had 30 GB free at its compile step, and each zstd package would sit on disk a second time, uncompressed. A writes nothing to disk and keeps each copy as it is.

## User's perspective

A builder's land no longer fails on a copy. They give up nothing, and each copy takes the time it takes today plus the read of at most one 10,240-byte block of padding.

## UX

none.

## Architecture

- A1. Each of the 21 pipes into `tar -x`, at the lines on master named in Current state, gets `--ignore-zeros` on its reading tar. In `build-mago` that is 393, 517, 786, 787, 802, 804, 1028, 1031, 1143, 1162, 1636, 1752 and 1766. In `check` 3023 and 3027, in `test` 1521 and 1692, in `library-speed` 34, in `runtime.Dockerfile` 348, and in `sharp.yml` 1715 and 2084.
- A2. `sharp/bin/check` gets `tar_reads_its_whole_input`, beside `local_sources`. It runs `git grep -nE` over `sharp/bin`, `sharp/docker` and `.github` for a `|` followed by a `tar` with `-x` and no `--ignore-zeros`, prints each line it finds, and fails with "A tar that reads a pipe stops at the archive's end marker. Pass --ignore-zeros, so it reads to the end of its input."
- A3. A test in `sharp/bin/test` pipes an archive with zero bytes behind its end marker through the extract `build-mago` runs, and asserts that no byte is left unread.

1. The Architecture copies tar's own documented flag for reading a stream to its end, whole. Nothing is bespoke.
2. `sharp/bin` names no Precedent, and this adds none.
3. A copy through a pipe needs its reader to end where its writer ends, at the end of the stream.
4. Today's scripts support it: each copy keeps its line, with one flag more. Nothing is worked around.
5. Each copy stays one line, and no script's own call changes.

## sharp's build scripts, `sharp/bin`

### Capabilities

unchanged: a builder builds the engine and its packages with `sharp/bin/build-mago`, and checks the repository with `sharp/bin/check`. It has no Module files.

### Precedent

none named. The flag is GNU tar's `--ignore-zeros`, which bsdtar takes under the same name.

### API

unchanged: `sharp/bin/build-mago`, `sharp/bin/check` and `sharp/bin/test` and their arguments. `sharp/bin/check` runs one check more.

### Depends on

unchanged: bsdtar on macOS, GNU tar on Linux, zstd.

## Related work

Decisions: none.
Designs: none.
Other projects: none.

## Overlaps

none.

## Verification

- `sharp/bin/check tar_reads_its_whole_input` fails on master, naming the 21 lines in Current state, and passes after A1.
- The test of A3 fails before A1, with 30,720 bytes left unread on macOS, and passes after it, on the Mac test host and on Linux. It runs in under a second.

## Done when

- A land that rebuilds every object package passes on the Mac runner.
- The check of A2 and the test of A3 pass on the Mac test host and on Linux.

## Revisions

- 1: first revision.
- 2: the reading tar passes `--ignore-zeros` and reads its whole input, in place of archive files and `cp -R`. It writes nothing more to disk, and covers every pipe into tar in the repository.
