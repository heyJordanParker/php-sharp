# A land never fails on a copy of files through tar

## Request

none from the language owner. A builder's land failed for a reason its change did not hold, which `docs/how-we-work.md` makes a fault to fix.

## Related requests

> make the CORRECT way the ONLY way

`sharp/bin/build-mago` copies files three ways today. This design leaves two, each for its own kind of copy, and neither has a pipe in front of `tar -x`.

## Problem

A builder lands a thread whose change rebuilds the engine's objects. The land's Mac job built them for 947 s, packed four packages, and stopped at `tar: Write error` on the fifth, so nothing merged and the builder lost a whole CI run. Every builder whose change touches an `ext` header can hit it.

## Why

A land fails only for the change it holds.

## Goal

none

## Current state

`sharp/bin/build-mago` copies files thirteen times through a pipe into `tar -xf -`. A copy fails by chance when the extracting tar leaves before its writer has written the archive's last block.

## Root cause

bsdtar's `tar -xf -` exits 0 at the archive's end marker and never reads the padding behind it. The writer's next write gets `EPIPE`. The CI runner ignores SIGPIPE in every step, so the writer prints `Write error` in place of dying quietly, and `pipefail` fails the step. On a machine with SIGPIPE at its default the writer dies, and the same race passes. The speed lane showed the reader's exit at byte 15,360 of a 20,480-byte archive on the test host.

The decision behind it: `build-mago` copies files with `tar | tar -xf -`, a pipe whose reader may stop before its writer.

## Solution

No `tar -x` in `build-mago` reads a pipe. A whole folder is copied with `cp -R <folder>/. <target>`, as `build-mago` already copies `library-code`. A list of files is archived to a file in the stage, and `tar -xf` reads that file. A zstd package is decompressed to a file first. Nothing is left to race.

Guarding the pipe, such as draining it with `cat > /dev/null` after tar, keeps the race and hides it, so it loses.

## Ways

| Wanted | CURRENT | A: no pipe in front of `tar -x` | B: drain each pipe after tar |
| --- | --- | --- | --- |
| A land fails only for the change it holds | no | yes | yes |
| make the CORRECT way the ONLY way | no | yes | no |
| A builder builds the engine and its packages | yes | yes | yes |

CURRENT fails the first row in run 52131349187. B keeps the race and hides it behind `cat > /dev/null`, so a copy still has two ways to end.

## User's perspective

A builder's land no longer fails on a copy. They give up nothing. A whole-folder copy gets faster, because one copy replaces an archive and an extract.

## UX

none.

## Architecture

Each of the thirteen pipes in `sharp/bin/build-mago`, by the line on master and what replaces it:

- B1. Whole folders, 786, 787, 1028 and 1031: `cp -R "$from/." "$to"`.
- B2. Named entries, 802, 1752 and 1765: archive with `tar -cf "$stage.tar"`, then `tar -xf "$stage.tar" -C "$to"`, then delete the archive. `cp` cannot keep a named file's parent folder on both macOS and Linux, so these stay with tar.
- B3. Lists, 516, 804, 1143 and 1162: as B2, with `tar --null -T "$list" -cf "$stage.tar"`.
- B4. zstd packages, 393 and 1636: `zstd -q -d --long=30 -o "$file.tar" "$file"`, then `tar -xf "$file.tar" -C "$target"`, then delete it.

Each archive file goes in `temporaries`, so a stopped build deletes it, as the packed packages' `.part` files do. The three packs that write into zstd, at 384 and 1628, stay: zstd reads its input to the end.

1. The Architecture copies coreutils' `cp -R` for folders and tar's file form for archives, each whole. Nothing is bespoke.
2. `sharp/bin` names no Precedent, and this adds none.
3. A copy needs the files and their target, and nothing between them that can end first.
4. Today's script supports it: it already copies `library-code` with `cp -R`. Nothing is worked around.
5. Each copy stays one line in the script, and the script's own call is unchanged.

## sharp's build scripts, `sharp/bin`

### Capabilities

unchanged: a builder builds the engine and its packages with `sharp/bin/build-mago`. It has no Module files.

### Precedent

none named. The copies follow coreutils' `cp -R`, and the archive the tar manual's own file form.

### API

unchanged: `sharp/bin/build-mago` and its arguments.

### Depends on

unchanged: bsdtar on macOS, GNU tar on Linux, zstd, cp.

## Related work

Decisions: none.
Designs: none.
Other projects: none.

## Overlaps

none.

## Verification

- A new check beside `sharp/bin/test` runs `build-mago`'s copy functions with SIGPIPE ignored, as the runner does, on a folder of the engine's real objects, 500 times. None fails. Today's code fails it on a loaded test host, which the builder shows before the change.
- `git grep -n "| *tar [^|]*-x\|-xf - " sharp/bin/build-mago` prints nothing.

## Done when

- A land that rebuilds every object package passes on the Mac runner.
- The check above passes on the Mac test host and on Linux.
- The `git grep` above prints nothing.

## Revisions

- 1: first revision.
