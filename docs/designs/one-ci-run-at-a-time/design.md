# One builder's land run checks at a time

## Problem

#th_wep4t6uikx5q. PHP#'s four builders wait for a CI run before each change reaches `master`, and so does each project that waits for a fix.

A land run checks one exact commit on top of `master`, and `master` takes only that commit. When two builders' runs check on the same `master`, at most one gets in, and `CANCEL_STALE_LANDS` stops the other. On 12-23, from 00:30Z to 21:00Z, 35 of 70 land runs were cancelled.

The lost runs also slow down the one that wins, because they hold the Mac and the Linux machines it needs. The 34 green land runs of those hours:

| Other land runs beside it, on average | Green runs | Minutes, median | Longest |
| --- | --- | --- | --- |
| none | 14 | 16.4 | 24.1 |
| 1 or more | 10 | 31.5 | 51.5 |

The other 10 had one beside them for part of their time.

## sharp/bin

It has no Module files. #th_jif5tcvfqq43 holds that gap for the engine, and this change adds none.

### Capabilities

```diff
  - A builder can push a change to CI, which checks the exact commit `master` will hold.
+ - A builder can see which land run is ahead of theirs, before they start one that would be thrown away.
```

### Precedent

GitLab Flow, as today. The new part is GitLab CI's `resource_group` in its default mode, `unordered`: jobs that need one resource run one at a time, in no kept order. The resource here is `master`'s next commit.

Deviation: GitLab holds the second job until the first ends. `sharp/bin/land` stops instead, because a held run would still stand on the old `master`.

### API changes

```diff
  sharp/bin/land <thread id> <title>
+ sharp/bin/land-free <thread id>
```

`sharp/bin/land-free` exits 0 when the thread may start a land run. Otherwise it names the run ahead and exits 1:

```text
Run 51262855075 checks land/th_mxoecvugml7a on master d77adae6ffa, so only one of you can land.
```

`sharp/bin/land` keeps its arguments, and runs `land-free` before it makes the release commit. On exit 1 it makes no commit and pushes nothing.

Another thread's run is ahead when all of these hold:

1. Its head stands on `master`'s newest commit.
2. It is queued or running, or it passed less than 20 minutes ago.
3. Its `land/` branch still exists.
4. It is that thread's first run on this `master`.

So these runs keep nobody out:

- **A failed or cancelled run.** The next builder starts at once.
- **A passed run its builder will not push.** The builder deletes its `land/` branch. If it forgets, the 20 minutes end it. Of 26 pushes in those hours, 24 came within 20 minutes of the pass, and 2 minutes is the middle.
- **A builder's second try on the same `master`.** A builder who finds a fault in its own change gives up its turn.

### Depends on

unchanged

## Overlaps

`CANCEL_STALE_LANDS` in `landed.yml` keeps its job: it stops a run when two builders pushed in the same moment, or after a second try.

#th_qxth7y5icvig makes a run itself shorter. Neither waits for the other.

## UX changes

none

## Architecture

1. **One Precedent:** GitLab, for the flow and for the one resource.
2. **`sharp/bin`'s Precedent still holds.** Each builder still pushes its own commit to `master` by fast-forward.
3. **It needs one fact:** which run checks `master`'s next commit now. GitHub's list of runs holds it, so nothing new is stored.
4. **Today's Architecture supports it.** `sharp/bin/land` already asks GitHub for its own branch's runs in the same place.
5. **One call per action.** `land` lands, and `land-free` answers whether it can.

**It is no merge queue.** Nothing keeps an order, nothing pushes for a builder, and no commit is built on another builder's unfinished one.

**The builder's steps change** in `.claude/skills/implement/SKILL.md`, "Commit and push". Step 2 of `docs/how-we-work.md` names the check.

```diff
+ When `sharp/bin/land` names a run ahead of yours, block your thread with
+ `cmod board tasks block <thread id> --by-check "<your worktree>/sharp/bin/land-free <thread id>" --every 1m`,
+ and go on with your next thread. The block wakes you when you may land. Repeat from step 3 then.
+
+ When your run passed and you will not push it, delete its branch with
+ `git push origin --delete land/<thread id>`, so the next builder can start.
```

**What a builder waits.** Two changes finished at the same moment, with the medians above:

| | Today | With this |
| --- | --- | --- |
| The first reaches `master` after | 31.5 min | 16.4 min |
| The second, which starts again after the first | 48 to 63 min | 33 min |

These medians are no controlled test. A release run also holds the Mac, and some of the slow runs waited for one. This change does not remove that wait.

**What it costs:** when the run ahead does not get in, the next builder starts later than today. A replay on the 70 runs, counting each running or freshly passed run as ahead, refuses 36:

- 26 were cancelled anyway, after 410 minutes in all.
- 6 reached `master`, because the run ahead never did. Each would have come later. In 2 of them the run ahead was cancelled before it ended, and in 4 it passed and was never pushed.

A builder's second try and a deleted branch are not in that replay. Both let the next builder in earlier.

**No order also means no turn.** A builder can miss several openings in a row. Today the same builder loses a whole run each time.

**Rejected:**

- **A merge train:** "Never: a merge queue or a squash for our own work". One was reverted on 12-20 for it.
- **An order in posts:** two builders pushed on 12-23 before they read theirs.
- **Checking a change on an old `master` and rebasing it after:** `master` would hold a commit no run checked.
- **GitHub's `concurrency` group for all land runs:** the held run stands on the old `master` when its turn comes, and GitHub keeps only one waiting.

## Verification

Each check runs `land-free` with a recorded list of runs in place of GitHub's answer.

| The run ahead | Expected |
| --- | --- |
| another thread's, running on the newest `master` | exit 1, and the message names it |
| the same, and `sharp/bin/land` is started | exit 1, no commit made, no branch pushed |
| passed 5 minutes ago, not pushed | exit 1 |
| passed 21 minutes ago, not pushed | exit 0 |
| passed 5 minutes ago, its branch deleted | exit 0 |
| failed or cancelled | exit 0 |
| that thread's second run on this `master` | exit 0 |
| on an older `master` | exit 0 |
| the builder's own | exit 0 |

## Done when

Before the push to `master`, each check above gives its expected result. Today `sharp/bin/land` pushes a second run while another one checks.

After it, two counts over the next 24 hours are posted in the thread:

1. `CANCEL_STALE_LANDS` stops no run that started while a run was ahead of it, except two pushed in the same minute.
2. The median green land run is under 20 minutes. It was 31.5 with others beside it.

## Revisions

- 1: a second run is refused while another one checks. Rejected: it left the time between a pass and its push open, counted only failures as its cost, and did not show that a change arrives sooner.
- 2: a passed run counts for 20 minutes, a builder gives up its turn by a second try or by deleting its branch, the refused builder is woken, and the wait is measured from 34 green runs.
