# A builder lands finished work without waiting for another lane's run

## Request

The project manager, 12-25: "What in the whole land makes one lane's failure cost every other lane its turn". Each commit keeps its check on the Mac before `master`.

- `sharp/bin/land` builds each land on the land ahead of it. So nobody waits for a turn, and a land that passes counts whatever happens to the one below.

The language owner asked for no change to landing. His words it serves: "Make sure work isn't stalling."

## Related requests

- **12-17:** each builder merges its own validated work into the development branch, first come first served, with no squash. The rule for agents in every project says so since, and adds "Never: a merge queue". All of it stays here: each builder sends and pushes its own commits, unsquashed, and nobody gives out turns.
- **12-20:** a merge train was taken out again for that rule. There CI moved `master`, a second branch held each change until its review, and a failed land made CI rebase everyone's commits. None of that comes back.

## Problem

A builder with finished work waits hours for `master`. From 12-24 22:46 to 12-25 17:58 UTC, 36 land runs ended and 10 reached `master`. 18 were cancelled, most because `master` moved first, and 8 failed. The fix of a data loss took three runs, and its builder says each took about 50 minutes. Seven lanes waited on 12-25, and the orchestrator gave out turns by hand.

### Cause

`master` takes only a commit that its own run checked, and every land starts from `master`. So of two lands sent together, one can win, and the other checks its commits again from the start. To save the Mac from that second run, `sharp/bin/land-free` lets one lane send at a time. A failed run then gives the turn away with nothing gained.

With it taken away: two lands, the second built on the first, need one run each. Git takes the second as a fast-forward whether the first was pushed or not.
With it back: run 51812054098 checked a finished fix for 17 minutes, `master` moved, and the run was cancelled.

## Why

Finished work reaches users the day it is finished, and a builder starts its next task instead of watching a turn.

## Goal

"Make sure work isn't stalling."

## Current state

A builder rebases on `master`, runs `sharp/bin/check pre-land` on that exact commit, and asks `sharp/bin/land-free`. When another lane has the turn it stops, and does all of it again later.

## Solution

`sharp/bin/land` puts the builder's commits on the newest land that is still running, or on `master` when none is. The run starts at once. When it is green, the builder pushes it.

## User's perspective

- **They can** send finished work at any moment, once.
- **They no longer** ask for a turn, check pre-land again after `master` moves, or lose a run to another lane's push.
- **Stays:** every check, on the exact commit that becomes `master`, the Mac's included. Each commit stays as it was written.
- **They give up** nothing.

## UX

A data lane and a speed lane finish within a minute:

1. The data lane runs `sharp/bin/land`. It prints "land/A holds 0.24.196, on master."
2. The speed lane runs it too. It prints "land/B holds 0.24.197, on land/A, which is still running."
3. Both runs are green. Each lane pushes its own branch to `master`, in either order. When B goes first, A is in `master` with it.
4. If A fails on a fault of its own, B fails on the same one. B's builder runs `sharp/bin/land` again, which now leaves A out.
5. If A failed by chance, such as an upload that found no host, B passes, and its push brings A along. A's builder sees its commits in `master` and is done.

UX.md: none.

## Architecture

```diff
  sharp/bin/land
-   refuses a branch that is not on origin/master
-   asks land-free, and stops while another run is ahead
+   finds the base: the newest land with a run in progress or passed, that holds master's tip
+     and no commit of a failed run. Without one, master
+   rebases the builder's own commits onto it, and stops on a conflict, naming the land it conflicts with
    adds `release: <version>`, one above the base's
    pushes land/<thread id>, and refs/land/next, in one atomic push
+     when another lane moved refs/land/next first, it starts over on that land
- sharp/bin/land-free           deleted
  sharp.yml, completes.yml      every check on the pushed commit, unchanged
  landed.yml                    on a push to master, cancels each run that lacks master's tip, unchanged
```

- **Who writes what:** `refs/land/next` names the newest land. Only `sharp/bin/land` writes it, and git refuses the slower of two writers. It exists today for the same purpose.
- **The run already checks the sum.** A land's run builds the tree at its tip, so it checks the lands below too. That is why a green land can bring a failed one along: the commit `master` then holds passed every check.
- **pre-land is checked before the rebase.** It is an early check for the builder's own faults, such as formatting. The run repeats each of its steps on the final commit. So a moved `master` no longer costs a second pre-land.
- **A change to `sharp/bin/spec` lands beside the others, never below or on one.** `SPEC_GUARD` refuses that file together with any other change since `master`. That was 26 of the last 184 lands or fewer. The one of the two that passes later is sent again.
- **The Mac sets the pace.** `MAC_TESTS` takes 16 to 22 minutes, so about three lands reach `master` in an hour, where ten did in 19 hours. Making that job shorter is a task of its own.
- **`SPEED` compares with the newest counted land below it.** When the land below isn't counted yet, a rise can belong to either, and the issue names both.

The five questions:

1. Yes, GitLab's merge trains, with the deviations below.
2. Yes. `sharp/bin/land` is GitLab Flow's landing already, and `landed.yml` names merge trains for what it cancels.
3. The order of the lands, and which commit passed. The order is each land's parent commit, and GitHub keeps the result. Nothing else is stored.
4. Yes. `master`'s ruleset asks for a passed check on the pushed commit alone, and a fast-forward.
5. Yes. `sharp/bin/land` sends, and `git push` lands.

Decision, new:

```diff title="docs/decisions/112-a-land-builds-on-the-land-ahead.md"
+# 112. A land builds on the land ahead
+
+Many builders finish work at once, every commit needs the one Mac before `master`, and a run on `master`'s tip is worthless once another lands. So each land starts from the newest land still running, modelled on GitLab's merge trains, and one run is enough for each.
+
+Rejected: checking on the Mac after the push. Every lane would build on commits no Mac has tested.
+
+Rejected: one land at a time. Ten of 36 runs reached `master` that way.
```

## The landing scripts, `sharp/bin`

It has no Module files, and this design writes none.

### Capabilities

none. PHP#'s builders use it.

### Precedent

GitLab's merge trains: each merge request is checked on top of the ones ahead of it.

Deviations:

- No service keeps the train. The builder sends and pushes, because an agent has to see its own run.
- A failed land is not taken out while the ones above run. GitLab restarts them at once. Here at least 4 of the last 8 failures were not the change's fault, so the runs above go on and decide it.

### API

```diff
  sharp/bin/land <thread id> <title>
- sharp/bin/land-free <thread id>
  sharp/bin/check pre-land
  git push origin land/<thread id>:master
```

### Depends on

git, and GitHub's API for the state of each run, as today.

## Related work

Decisions: none on landing.

Designs: `one-ci-run-at-a-time/design.md` refused to build a commit on another builder's unfinished one, and brought `land-free` and `refs/land/next`. Two days of its use gave the numbers under `## Problem`. This one deletes the first and keeps the second.

## Overlaps

none

## Plan

1. `sharp/bin/land` finds its base and rebases, and `land-free` goes, with its tests in `sharp/bin/check`.
2. In the same push: `docs/how-we-work.md`, `CLAUDE.md`, the builders' `/implement`, and `sharp/README.md` say the new way.

## Verification

`sharp/bin/check workflows` runs the land tests on fixture repositories. New cases:

- Two lands: the second stands on the first, with the next version.
- Two at the same moment: one of them starts over, and stands on the other.
- The first failed: a new land stands on `master`.
- `master` moved past the first by its own push: the second is still a fast-forward.
- A change to `sharp/bin/spec` stands on `master` beside a running land.
- A conflict names the land it conflicts with, and pushes nothing.

## Done when

- Two lands sent within a minute both reach `master` with one run each, shown by the two run ids.
- A land whose lower land failed by chance reaches `master` with that one's commits, or a fixture shows it when no such failure comes within a day.
- `git grep land-free` finds nothing outside `docs/designs`.

## Revisions

- 1: the first.
