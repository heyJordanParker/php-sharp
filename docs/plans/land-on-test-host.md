# A land takes a minute, because the slow check runs before it, on the test host

## Problem

`sharp/bin/land` checks and pushes whatever the lane's one worktree holds while it runs, and a run takes up to 28 minutes on a loaded MacBook, because it runs `sharp/bin/check pre-land` itself. A builder's next thread uses the same worktree, so a land either blocks its lane or breaks. Three land runs broke this way (Board thread th_wadcuzo7myl5).

The build record of both machines, `sharp/bin/check pre-land` by itself:

| Machine | Load | Time |
| --- | --- | --- |
| test host, 12-20 | 8 | 25 s |
| MacBook, 12-21 afternoon | 6 | 24 s |
| MacBook, 12-22, seven runs that ended by themselves | 91 to 221 | 1071, 956, 229, 1349, 1378, 1655 and 1086 s |

No check is dropped or weakened, and nothing new holds the GitHub login on the test host.

## Modules

- `sharp/bin`, the repository's own scripts. It has no Module files, since no user runs it.

Overlaps: none.

## Capability changes

none

## UX changes

none for a PHP# developer. A builder's land:

```diff
  MacBook     git rebase --force-rebase --no-keep-empty origin/master
  test host   sharp/bin/check pre-land        25 s, and writes the commit's note
  MacBook     git fetch <lane tree> +refs/notes/review:refs/notes/<thread id>
  MacBook     sharp/bin/land <thread id> <title>
-               runs pre-land itself, 229 to 1655 s, in the background
+               text checks, the note, the push, in the foreground, with no rebase
```

## Precedent

- The order: rust-lang's x.py tidy, which the script copies already. Fast checks before a push, the rest in CI.
- The note: Gerrit's review notes. Gerrit keeps what a review found about a commit as a Git note on it, in `refs/notes/review`, a line for each vote. The line here is `Verified+1: sharp/bin/check pre-land`.
- One deviation: Gerrit's notes ref has one writer. Each lane's tree writes its own, so a land fetches them into a ref named by its thread, and deletes it after its push.

## Architecture

- `sharp/bin/check`: `gate_pre_land` writes the note when every step passed, and only when the tree was clean and held the same commit at its start and at its end.
- `sharp/bin/land`: changed files, the changelog item, `cargo fmt`, `sharp format`, the fetch, the note, the release commit, the push. It refuses a commit that isn't on top of `origin/master`, or a branch that still holds an earlier land's release commit. Before the push it stops when the branch was switched or a file changed.
- The commit that is checked is the commit that is pushed. The builder rebases before the check, and the release commit is empty, so it changes no file.
- A land that lost the race rebases, checks and lands again. A note never moves to a commit it wasn't written for.

Rejected: a second checkout for each land, which fixes the clash and keeps the 20 minutes. Dropping the check and leaving it to CI, which costs a CI run for each stale file. Running `land` on the test host, which would need the login there.

## Verification

The `MAGO_CHECKS` gate's steps `land_refuses_a_commit_with_no_note`, `land_reads_its_own_threads_note`, `land_refuses_a_commit_not_on_master` and `pre_land_notes_only_the_commit_it_checked` pass.

## Done when

1. A land of a commit with the note reaches its push in under 60 s on the MacBook, at whatever load it has.
2. Tests in `sharp/bin/check`: no note is refused with the fetch command, a note on another commit is refused, two lanes' notes in one clone both land, a tree that changed during `pre-land` gets no note, a commit with no changelog item is refused before the note is read, a branch switched before the push stops the land, and a commit not on `origin/master` or a leftover release commit is refused.
3. `sharp/bin/check pre-land` on the test host takes at most 40 s, and its note reaches the MacBook with the one fetch.
4. A `chore:` commit, with no changelog.
