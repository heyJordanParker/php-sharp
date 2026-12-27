# The CI Mac checks two lands at once

## Request

> I want sub 2 minutes on this. A release shouldn't take hours. We want to compile fast, release, fast, move fast.

- He wants a finished change to reach `master` in minutes. Most of a land's hours are waiting, so this design ends the wait. The length of a run is two other designs, named under Related work.

> we shouldn't need pull requests & we shouldn't have a merge queue; the builder's task should only be finished AFTER their work lands in the shared code

- Each builder still merges their own land, and no land holds another's change.

> every builder should finish their code, then merge it (no squashing) to the development branch after th code is done & the work validation and then push it there; First come first served

- Lands get the Mac in the order they began to wait.

## Related requests

none

## Problem

A builder with a finished change waits hours for the CI Mac. In the 12 hours up to 2026-12-27 08:42 UTC, the lands that got the Mac had waited 41 minutes in the middle, and 232 at most. At that time ten runs were waiting, the oldest for 4 hours and 47 minutes.

## Why

A fix reaches the project that waits for it in minutes after its builder is done, and no builder's work stands still behind another lane's.

## Goal

none

## Current state

- **A land needs nobody's turn for `master`.** Since 0.24.228, GitHub merges a passed land into whatever `master` is by then. Two branches have merged that way.
- **A land's Linux jobs run beside those of other lands.** GitHub gives them up to 20 machines.
- **A land's Mac job is alone.** The build host runs one virtual machine at a time, and each takes one job. A job takes 14 to 24 minutes.
- **The jobs came faster than one machine takes them.** 69 Mac jobs began to wait in those 12 hours, and 43 ran.
- **The build host has room.** It has 20 cores and 128 GB. The machine has 8 cores and 16 GB. A whole job used 3,992 processor seconds in 848 seconds, so it kept 4.7 of the 20 cores at work. The host's memory was 83% free.

## Root cause

1. A land waits because the Mac works on another lane's land.
2. The host can't start a second machine for it, because `sharp/bin/mac-runner serve` starts the next only after the last ended.
3. It does so because GitHub allows one session for each registered runner, and the image holds one registration.

**Root cause:** the decision of 2026-12-01 that all Mac jobs run in one machine. It was made so that a job's file events come from a kernel the builders' work doesn't touch. One machine for each job gives that too, and later each job did get its own. The number stayed one.
**Also causes:** the lands' random order. GitHub promises none, and with one machine a land can wait for as long as newer ones arrive.
**Proof:** a replay of the 69 jobs, each with its real start and length, under Solution.
**Decided by:** the php# orchestrator.

## Solution

The build host runs two machines at once, each with a registration of its own. Every Mac job stands in one of two lines, and each line runs one job at a time in the order the jobs began to wait.

The replay of the 69 jobs, in minutes of waiting. It counts each job that was cancelled while it waited as a whole one.

| | Middle | Longest | Jobs that waited for none |
| --- | --- | --- | --- |
| One machine, oldest first | 231 | 368 | 2 of 69 |
| Two machines, two lines | 3 | 51 | 27 of 69 |
| Two machines, two lines, a job of 540 seconds | 0 | 12 | 56 of 69 |

The last row is this design with `the-macs-checks-share-one-pool`, which is accepted.

## Ways

| | One machine, a shorter job | GitHub's own Macs | The Mac's check after the merge | Two machines on the host |
| --- | --- | --- | --- | --- |
| Every check passes before `master` | yes | yes | no | yes |
| No machine is added or paid for | yes | no | yes | yes |
| Two lands at the same time don't wait for each other | no | yes | yes | yes |
| No rerun of a queue, no land that holds another's | yes | yes | yes | yes |

Three machines at once are not possible: macOS runs at most two macOS machines on one Mac.

## User's perspective

A builder sends a land and has the Mac's answer about as fast as when nobody else sends. A third land at the same moment still waits for the first of two to end. They give up nothing.

## UX

none

## Architecture

Before:

```mermaid
flowchart TB
  lands["Every land, master's run, LLVM, a release"] --> one["One machine, one job"]
```

After:

```mermaid
flowchart TB
  lands["Every land, master's run, LLVM, a release"] --> first["Line mac-1"]
  lands --> second["Line mac-2"]
  first --> one["Two machines on the build host, each takes one job"]
  second --> one
```

- **The boundary:** the workflow says in which order jobs run. The host says how many run at once.
- **It copies** GitHub's own runners: one fresh machine for each job, and as many at once as the host holds.
- **A machine's place** in `serve` is its number, 1 or 2. Its registration, its image and its log follow from it. Neither place knows of the other.
- **Decisions:** none.

## sharp/bin, `sharp/bin`

### Capabilities

```diff
- The build host runs one Mac job at a time.
+ The build host runs two Mac jobs at a time.
```

### Precedent

GitHub's hosted runners, as today.

### API

```diff
- sharp/bin/mac-runner serve
+ sharp/bin/mac-runner serve <1|2>
```

- `image` keeps its call and its token. It registers `php-sharp-mac-1` and `php-sharp-mac-2`, both with today's labels, and removes `php-sharp-mac`. Both images are clones on APFS, so the second costs only what differs.
- `launchd` keeps one job for each place.
- A rebuild needs one of the two machines macOS allows. So it takes place 2 once its job ended, and place 1 goes on.
- Each machine keeps 8 cores and 16 GB.

### Depends on

none

## GitHub's workflows, `.github/workflows`

### Capabilities

none

### Precedent

GitHub Actions' concurrency groups.

### API

```diff
  MAC_TESTS:
    concurrency:
-     group: mac
+     group: mac-${{ needs.CHANGES.outputs.mac }}
      queue: max
```

- `CHANGES` gives `mac` as 1 for an odd run number and 2 for an even one.
- A release's Mac job joins `mac-1`, and LLVM's joins `mac-2`. Both are rare or take under a minute.
- `MAC_TESTS` asks `sharp/bin/can-merge` first, which is built and not on `master` yet. A run that can't merge gives its machine up in seconds.
- One group for both machines would let one job run at a time, so the single group `mac` never reaches `master`.

### Depends on

`sharp/bin`

## Related work

Decisions: none
Designs: `the-macs-checks-share-one-pool`, which shortens the job to 540 seconds
Other projects: none

## Overlaps

The change that adds `sharp/bin/can-merge` puts every Mac job in the one group `mac`, and waits to land. The two lines replace that group in the same land.

## Verification

- **Two at once:** two land runs' `MAC_TESTS` have overlapping times, on `php-sharp-mac-1` and `php-sharp-mac-2`, and both pass.
- **Events of files:** the watch tests pass in both of those runs.
- **The cost:** the processor seconds of each job stay within 5% of a job that ran alone. Its clock seconds are reported beside those of a job alone.
- **A machine that never comes up:** `serve` replaces it at its place while the other place goes on.
- **The disk:** `df -H` on the host shows 60 GB free or more while both jobs run.
- **The order:** three lands that wait in one line start in the order they began to wait.

## Done when

- Over 20 land runs in a row after the change, the middle wait of `MAC_TESTS` is under 5 minutes and none is over 60, read with `gh run view <run> --json jobs`.
- No check that ran before the change is missing in those runs.

## Revisions

1. The first.
