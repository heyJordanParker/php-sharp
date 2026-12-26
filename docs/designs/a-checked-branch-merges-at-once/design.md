# A builder merges finished work the moment its own run passes

## Request

The language owner, 12-17:

> we shouldn't need pull requests & we shouldn't have a merge queue; the builder's task should only be finished AFTER their work lands in the shared code

> every builder should finish their code, then merge it (no squashing) to the development branch after the code is done & the work validation and then push it there

> First come first served

> if we end up finding issues with that, we will fix our validation before that merge happens

- "merge it (no squashing)": a merge commit, with the builder's commits under it as they were written.
- "after ... the work validation": the builder's own commits pass every check first, the Mac's included.
- "merge queue", "First come first served": no line, no turn, and no land that depends on another.
- "issues with that": two changes that each pass and fail together. He expects them, and answers each with a new check.

## Related requests

- "Make sure work isn't stalling."
- **12-20:** a merge train was taken out again for these words.

## Problem

A builder with finished work waits for `master`. Of the last 400 land runs, 178 were cancelled, after 2,377 minutes together. On 12-26, with one land at a time, 22 lands passed in 17 hours, while up to eight finished threads waited. The server lane stood idle for 17 minutes that day with its next task beside it.

### Cause

1. A builder's run passes, and the work can't land, because `master` moved while it ran.
2. So `sharp/bin/land-free` lets one builder send at a time, and the others stand in line.

**Root cause:** `master` takes a commit only when a run checked that exact commit. So every push by one builder undoes the check of every other.
**Also causes:** a change to `sharp/bin/spec`, which lands alone, cancels everyone.
**Proof:** GitHub's merge call, tried on a scratch branch of this repository with a ruleset of the same kind. It added a passed branch that stood behind the target, with status 201, and refused one whose check had failed, with 409.
**Decided by:** the PHP# orchestrator.

## Why

A builder starts its next task when the last one is finished.

## Goal

"Make sure work isn't stalling."

## Current state

A builder rebases on `master`, checks the commit on the test host, asks `sharp/bin/land-free`, and stops when another lane has the turn. After somebody else's push it does all of it again.

## Solution

A builder's branch is checked once. Then the builder merges it into whatever `master` is by then. `master`'s own run checks the sum, and a release ships only a sum that passed.

## Ways

| What has to hold | Merge, then check the sum | A train | One at a time, as today |
| --- | --- | --- | --- |
| "we shouldn't have a merge queue" | yes | no | no |
| "First come first served" | yes | no | no |
| "merge it (no squashing)" | yes | yes | no, a rebase |
| One lane's failure costs no other lane | yes | no | yes |
| A builder's commits pass every check before `master` | yes | yes | yes |
| A builder can withdraw a land | yes | no | yes |
| A release ships only a tree that passed whole | yes | yes | yes |

Two agents each worked out a way from this list alone, and both came to the first column.

## User's perspective

- **They can** send finished work at any moment, and merge it when its own run passes.
- **They no longer** ask for a turn, or check again because somebody else pushed.
- **Stays:** every check on the builder's own commits. A builder withdraws a land by not merging it.
- **Changes:** `master` can hold a sum no run has checked yet, for about 35 minutes on a busy day.
- **They give up** nothing.

## UX

The data lane and the speed lane finish within a minute.

1. Each runs `sharp/bin/land <thread id> <title>`. Both runs start.
2. The speed lane's run passes first. Its builder runs the line `land` printed:

```text
$ sharp/bin/merge th_speed "perf: read rows faster"
master holds land/th_speed-3c63fb9 as 91ab27c, version 0.24.226.
```

3. The data lane's run passes ten minutes later, and its builder does the same. Nothing runs again.
4. When both change the same lines, that builder rebases and lands again:

```text
$ sharp/bin/merge th_data "fix: keep a row's null"
land/th_data-d0fddaf conflicts with master's 91ab27c in sharp/runtime/src/rows.rs.
Rebase onto origin/master, and run sharp/bin/land again.
```

5. When the two break together, `master`'s run fails, and an issue names the merges since the last pass. The bugs lane takes the later of the two back, as Google's trunk does, and the others go on landing.

UX.md: none.

## Architecture

```diff
  sharp/bin/land        checks the branch before it costs a run, and pushes it
-   asks for the turn, and adds a release commit
+   refuses a branch without the newest passed commit of master, or in conflict with its tip
+ sharp/bin/merge       GitHub's merge call. The ruleset refuses a branch whose checks haven't passed
  sharp.yml             every check on land/**, as today
+                       every check on master. One run goes, and one waits: the newest
  completes.yml         on land/**, as today
  landed.yml            counts what each merge cost, from the run of the merge's second parent
-   CANCEL_STALE_LANDS
+   opens the red-master issue when master's run fails. It asks for the take-back, no longer for a fix forward
  sharp/bin/release, release.yml
-   take a land run
+   take a passed run of master
- sharp/bin/land-free, sharp/bin/land-patch, refs/land/next, refs/land/turn/*
- sharp/bin/next-version
+ sharp/bin/version     prints a commit's version, worked out from history
```

**The rule:** a check belongs to the commit it ran on. A builder answers for its own commits, and `master`'s run answers for the sum. The ruleset 'master merge gate' already asks for just that, so it stays.

[parts.md](parts.md) holds each part whole: where a builder starts, a failed sum, the version and `SPEED`. [counts.md](counts.md) replays our own lands on the one Mac: on the four busiest days, half reach `master` within 54 minutes, and nine in ten within 128, with every second run after a conflict counted.

The five questions:

1. Yes: Google's trunk, with a check before the submit and one after it.
2. `sharp/bin` has no Precedent file. The way of working stays GitLab Flow, whose production branch only a release moves.
3. Which commit passed, which GitHub keeps, and what `master` holds, which git keeps. A version follows from that history.
4. Yes. The merge call and the ruleset are GitHub's own.
5. Yes. `land` sends, `merge` lands, `release` ships.

Decision, new:

```diff title="docs/decisions/112-a-checked-branch-merges-at-once.md"
+# 112. A checked branch merges at once
+
+A builder's branch passes every check once and then merges into whatever `master` is, modelled on Google's trunk. `master`'s own run checks the sum, and only a sum that passed is released.
+
+Rejected: a run on the exact commit `master` will hold. Each push then undoes every other run, and builders wait in line.
```

## The landing scripts, `sharp/bin`

It has no Module files, and this design writes none.

### Capabilities

none. PHP#'s builders use it.

### Precedent

Google's Test Automation Platform: a change is tested, submitted, and tested again with what else came in, and a release is cut from the newest commit that passed. [Software Engineering at Google, chapter 23](https://abseil.io/resources/swe-book/html/ch23.html).

- Deviation: every check runs before the submit, where Google runs the fast ones <- a builder's work is validated before it merges.
- Deviation: the version is worked out from history, as GitVersion does <- Google's trunk has no versions.

### API

```diff
  sharp/bin/land <thread id> <title>
- git push origin land/<thread id>-<version>-<commit>:master
+ sharp/bin/merge <thread id> <title>
- sharp/bin/land-free <thread id>
- sharp/bin/land-patch <commit>
- sharp/bin/next-version <title>
+ sharp/bin/version <commit>
  sharp/bin/check pre-land
- sharp/bin/release <land run id>
+ sharp/bin/release <run id of master>
```

### Depends on

git, and GitHub's API for the runs and the merge.

## Related work

Decisions: none on landing.
Designs: `one-ci-run-at-a-time` brought `land-free` and `refs/land/next`, and this deletes both.
Other projects: every project lands one way: check your work once, add it to what the others landed, push, and check it no second time. A project names its commands in its own `CLAUDE.md`. Elsewhere they are `git pull --rebase` and `git push`. Here it is `sharp/bin/merge`, because PHP#'s checks run on GitHub, for three platforms no one computer has, and GitHub knows a passed commit by its id. A rebase changes that id, and a merge keeps it. The shared text stays as it is. The rule that lets a builder land only for a thread at build reads `git push`, and has to read `sharp/bin/merge` too. The context engineer owns it.

## Overlaps

none

## Verification

`sharp/bin/check workflows` runs the cases in [parts.md](parts.md) on fixture repositories.

## Done when

- Two lands sent within a minute both reach `master` with one run each, shown by the two run ids.
- A release ships a commit that `master`'s own run checked, and its archive prints the version `sharp/bin/version` gives.
- A sum broken on purpose on a scratch branch opens the issue, with both merges named. Taking the later one back makes the next run pass.
- `git grep -E 'land-free|refs/land'` finds nothing outside `docs/designs`.

## Revisions

- 1 and 2: the first. A design before it, `a-land-builds-on-the-land-ahead`, stacked each land on the one ahead, which is the merge queue he refused.
- 3: a failed sum is taken back, the replay counts the second runs, and one way to land for every project.
