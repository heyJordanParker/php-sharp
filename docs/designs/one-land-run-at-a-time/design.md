# A builder starts a land run only when no other one is checking on the same `master`

## Problem

#th_wep4t6uikx5q. PHP#'s four builders need each change on `master` after one CI run. From 01:00Z to 06:00Z on 12-23, `CANCEL_STALE_LANDS` stopped 8 of the 23 land runs because `master` had moved, after 80 minutes of running. The thread's goal is 1 run per change, and it was 2.33 on 12-21.

A land run checks one exact commit on top of `master`, and `master` takes only that commit. So when two builders' runs check at once, at most one can reach `master`, and `CANCEL_STALE_LANDS` stops the other. At 06:22Z on 12-23, four runs stood on `d77adae6ffa`, all sharing one Mac runner, and so did the release.

Starting the second run early gains nothing when the first one passes: the second starts again from zero. It gains time only when the first one fails.

Source, issue 2427:

> A merged pull request now takes 2.02 CI runs on average, against a goal of 1.

## sharp/bin

It has no Module files. #th_jif5tcvfqq43 holds that gap for the engine, and this change adds none.

### Capabilities

```diff
  - A builder can push a change to CI, which checks the exact commit `master` will hold.
+ - A builder can see which land run is ahead of theirs, before they start one that would be thrown away.
```

### Precedent

GitLab Flow, as today. The new part is GitLab CI's own `resource_group` in its default mode, `unordered`: jobs that need one resource run one at a time, in no kept order. The resource here is `master`'s next commit.

Deviation: GitLab holds the second job until the first ends. `sharp/bin/land` stops instead, because a held run would still stand on the old `master`.

### API changes

`sharp/bin/land <thread id> <title>` keeps its arguments. Just before it makes the release commit, it lists the `sharp.yml` push runs on other `land/` branches that have not completed. If the head of one holds `master`'s newest commit, it pushes nothing and exits 1:

```text
Run 51262855075 already checks land/th_mxoecvugml7a on master d77adae6ffa, so only one of you can land.
Watch it with gh run watch 51262855075 --interval 30, and land again once it ends.
```

- A run on an older `master` does not count. `CANCEL_STALE_LANDS` stops it.
- A run of the builder's own thread does not count. A new push replaces it, as today.
- A run that passed and was not pushed yet does not count. Its builder may still be measuring that build, or may
  keep it off `master`, and holds up nobody.

Of the 8 stopped runs, 5 started while another run was checking on the same `master`, so this stops them. A sixth started 5 seconds after another, which this can miss. The other 2 started 1 and 5 minutes after that run had passed, before its builder pushed it, and they stay possible.

### Depends on

unchanged

## Overlaps

`CANCEL_STALE_LANDS` in `landed.yml` keeps its job: it stops a run when two builders pushed in the same moment, or when `master` moved another way.

## UX changes

none

## Architecture

1. **One Precedent:** GitLab, for the flow and for the one resource.
2. **`sharp/bin`'s Precedent still holds.** Each builder still pushes its own commit to `master` by fast-forward, first come first served.
3. **From first principles** it needs one fact: which run checks `master`'s next commit now. GitHub's list of runs holds it, so nothing new is stored.
4. **Today's Architecture supports it.** The script already asks GitHub for its own branch's runs in the same place.

```diff
  sharp/bin/land                       one question to GitHub before the push
  .claude/skills/implement/SKILL.md    a builder told to watch a run watches it in the
                                       background, and goes on with its next thread
  docs/how-we-work.md                  step 2 names the check
```

**It is no merge queue.** Nothing keeps an order, nothing pushes for a builder, and no commit is built on another builder's unfinished one. A merge train did those things, and it was reverted on 12-20 for breaking "Never: a merge queue or a squash for our own work".

**What it costs:** when the run ahead fails, the next builder starts only then. On 12-23, three of the 23 runs failed on a test of their own, each after 11 to 13 minutes. A builder codes its next thread meanwhile.

**No order also means no turn.** A builder can miss several openings in a row. Today the same builder loses a whole run each time.

**Rejected:**

- **A merge train:** the rule above.
- **Checking a change on an old `master` and rebasing it after:** `master` would hold a commit no run checked.
- **GitHub's `concurrency` group for all land runs:** the held run stands on the old `master` when its turn comes, and GitHub keeps only one waiting.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| Another run is checking | `sharp/bin/land` while another thread's run checks on `master`'s newest commit | exit 1, the message above, no commit made and no branch pushed |
| None is | `sharp/bin/land` when the only other runs are complete, or on an older `master` | it pushes |
| Own run | `sharp/bin/land` on a new commit while the same thread's older commit is checking | it pushes, and the older run is cancelled |

## Done when

Before the push to `master`:

1. The three checks above give their expected results. Today the first one pushes a second run.

After it, the thread closes on a count: over the 24 hours that follow, `CANCEL_STALE_LANDS` stops no run that started while another one was checking on the same `master`, except two pushed in the same minute.

## Revisions

- 1: the first design.
- 2: the counts come from the workflow's own logs, and the 3 runs it may not save are named.
