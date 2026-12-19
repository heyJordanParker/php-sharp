# 103. Land branches form a merge train

Each land run tested a change on master as it was when its builder landed it, and master moves only by fast-forward. One
Mac runner takes a land run in about 32 minutes, so each landing left every other queued or passed land on an old base,
which had to land and run again: on 12-19 one change ran at least 5 times before it reached master, and master took about
one change an hour while 7 waited (#2427).

## Decision

Land branches form a merge train, copied from GitLab's merge trains, with `land/<thread id>` branches in place of merge
requests:

- **A change joins only once reviewed.** The builder pushes its branch, rebased onto master, to `review/<thread id>`,
  which runs no workflow, and the maintainer sets `REVIEW` on that head, as a merge request is approved before it joins
  a train. `sharp/bin/land` refuses a branch whose patch that head doesn't hold with `REVIEW`, and each car carries that
  `REVIEW` through every rebase, by its patch.
- **Each car runs on every car ahead of it.** `sharp/bin/land` rebases the change onto the last car, or onto master when
  the train is empty, and pushes it as `land/<thread id>`. Its run checks that commit, master and every car ahead of it,
  so with no failure each change runs once. The train's order is the order cars joined.
- **The train moves itself.** When a car's run ends, `sharp.yml`'s `TRAIN` job moves master by fast-forward to the front
  car once it passed, then to each car behind it that passed, since its commit already holds the cars ahead of it, and
  starts `landed.yml` with each commit, since its push starts no workflow. No builder pushes master.
- **A failed car leaves.** `TRAIN` drops it, rebases each car behind it onto the car ahead, and starts their runs again.
  A car whose rebase conflicts leaves too, and so does a car that changes `.github/workflows` behind a car that
  changed one, since the train's token can't push workflow files no branch holds. A car that leaves gets the commit
  status `TRAIN`, failure, on its head, naming why, the same line in the run's summary, and its land branch deleted.
  Its builder reads the status and runs `sharp/bin/land` again.

Kept: every check runs on the exact commit master becomes, and master moves only by fast-forward. Refused: pushing a
passed change rebased onto a newer master untested, since master would take a commit no run checked, and more runners,
which only run the same extra runs sooner.
