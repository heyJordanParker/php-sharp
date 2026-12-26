# Each part of landing, whole

## Where a builder starts

The newest commit of `master` whose run passed. So a broken sum fails nobody else's land. A fix of the sum starts from the tip, which holds that commit too. `sharp/bin/land` also refuses a branch that conflicts with the tip, before it costs a run.

A thread that lands again replaces its older land branches. `sharp/bin/land` deletes them and cancels their runs, as the run's group does today.

## A failed sum

The change that broke it is taken back, as on Google's trunk. The bugs lane does it before any other work:

1. It runs the check that failed on the test host, on the tip and on the tip without the later merge. A check that passes on both failed for another reason, and nothing is taken back.
2. `git revert -m 1 <merge>` on a branch from the tip takes the later of the two merges out, since the first to land stays.
3. That branch lands as any other. Its own run checks everything else merged since, so a second break shows there and not after the fix. When there is one, the same branch takes that merge out too.
4. The thread of the merge goes back to its builder. The builder reverts the take-back, adds the fix, and lands again.

So `master` is red for the search and one land. A release needs no wait: it ships the newest commit that passed.

`red-master-issue` says today that nobody reverts, for three reasons. None holds here. Step 4 lands reverted work again, step 3 shows what stood on top of it, and step 1 finds a check that failed for the Mac's load.

## The version

It is worked out, not written: the newest `Version:` trailer on `master`'s first-parent history, plus one patch for each merge after it, or the next minor for a title with `!`. So two merges in one second can't take the same number. Each step that reads the trailer calls `sharp/bin/version`. A land's own build carries a number no release uses.

## SPEED

On a land it compares with the commit the branch started from, and fails as today. So a rise keeps the name of its change.

On `master` it compares with the last passed run of `master`, and opens an issue instead of failing. Three merges of half a percent each pass a bar of 1%, and their sum would not.

## A change to `sharp/bin/spec`

It still lands alone, because `SPEC_GUARD` compares a branch with the commit it started from. It no longer cancels anybody.

## The cases to check

- Two branches from one `master` both merge, each with its own version and its own commits.
- `merge` exits 1 for a branch whose check failed or still runs, and says which check.
- Of two branches that change one line, the second is refused with the file's name.
- `land` on a branch that lacks the newest passed commit prints the rebase. It takes one on a red tip.
- `sharp/bin/version` prints today's version for the last 20 commits of `master` that have a trailer, and the next numbers for three merges after them, one with `!`.
- A sum with two breaks: the take-back of the first fails its own run on the second, and passes once both are out. The work then lands again after `git revert` of the take-back.
- `sharp/bin/release` refuses a land run, a failed run of `master`, and a commit before `production`.

[counts.md](counts.md) says what our own runs show.
