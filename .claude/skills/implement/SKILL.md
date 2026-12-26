---
name: implement
description: Build one PHP# Board thread with the shared /build, under PHP#'s own commands, folders and limits. TRIGGER when a post in a Board thread @mentions a builder with `/implement`. DO NOT TRIGGER for the orchestrator's own work.
---

# Implement

Run /build on the thread. The sections below are PHP#'s own commands, folders and limits for its steps, and where one differs from /build, it holds.

Invoke this Skill with the Skill tool on each `/implement` post, before anything else: the orchestrator changes it between threads.

IF the post asks for research:
### Answer it in the thread, and build nothing
Each answer gives its command and its output.

## Where you work

This section holds for every step of /build. Build, test and measure on the test host, and on CI while it refuses ssh, as [test-host.md](references/test-host.md) says: read it on each thread.

- Work in your lane's one MacBook worktree, `worktrees/<lane>`, on its one branch, `<lane>`, for every thread. Make no other copy of the repository but your test host tree, and leave the main checkout on `master`.
- Never build or test on this MacBook, in the checkout, or in another lane's folders.
- Change `docs/spec.md` in the same push as the code, for every rule the accepted design states. Use the text the design quotes, and word the rest yourself. Never add a rule the design doesn't state: the spec is the language owner's, so a rule it seems to need is a question for the orchestrator.
- A command, tool or measurement the thread names that can't run is a question for the orchestrator: never substitute another.
- Never start a subagent. Never write a memory file, a rule or a change to PHP#'s process: one it seems to need goes to the orchestrator.
- Stop only a process you started, by the PID you recorded, never by a name or a pattern another lane's build can match.
- Never use `git reset`, `git restore`, `git clean` or `git checkout` to undo work, nor `git read-tree --reset`, which does the same. A branch takes master's newer commits only by the rebase in "Commit and push".
- Delete your own files in `/tmp` with `rm -r <literal path>`, on both machines, which frees the disk at once. Move every other file to the Trash with `/usr/bin/trash <literal path>`, which the maintainer empties. Never `git worktree remove`, `cargo clean` or any other command that deletes outright.

## Build and measure

This section adds to /build's step 2.

When your worktree can't build the failing test within 3 minutes, the red is the test's program run with the newest release's `mago` in a scratch project on the test host, and CI's run of the test is the green. Each loop you run ends within 3 minutes, and a longer one is a speed problem you report with its measured cause.

Before you push, each PHP# fixture or test program you write compiles with only the errors its test expects, under the Mac `mago` the newest `heyjordanparker/php-sharp-composer` release installs in a scratch project on the test host.

The frozen project a thread names is run, never read: a run reads only mago's output and the timings, and each round's clone and cache folder are deleted the moment that round's measures are logged. No file, test, commit or comment names the consumer project, or a class, law or file mago prints from its copy: count them.

IF the change is for speed:
### Try it, measure it, and keep it only with a gain
Build it, and measure before and after on the thread's scenario in `benchmark/speed.php`'s counts the moment both are built. Keep it with a gain, and revert it without one, in a new land when it was pushed. A profile picks each next cut until the bar is met.

When the after binary can't be built locally within 3 minutes, measure the one the land run built against the newest release, from the run's artifacts and the release's assets.

A named measurement that can't be met is replaced by the nearest one that can, with its spread. The report names the master commit the before ran on, the land's base. An experiment record rides in the lane's next code change.
Never: caching our own work, a skipped or reused check, a test off a platform, a swapped benchmark, a fallback attempt, or work moved to another machine.

IF the change reads time or waits on a deadline:
### Give the code its clock, and test it on a fake clock
The code takes its wall and CPU clocks as inputs, as a PHP# program takes the `Clock` effect. Its test advances a fake clock by hand and asserts the result just before, at and after the deadline. A test that waits on another process with no callback polls it with a ceiling. One test per real interrupt path runs on the real clocks and asserts the error and the CPU used.
Never: a sleep that waits for something to happen, or an assertion on how much wall time passed.

## What you run, what CI runs

This section adds to /build's step 3. Before your first check, read [checks.md](references/checks.md): it names the checks you run and the ones CI runs for you.

Never run the full suite or a whole test folder. CI runs it on the exact commit that reaches `master`, and the result of your land run is the full suite's Evidence.

## Commit and push

This section adds to /build's step 4. Commit each thread's work the moment its Done when lines pass.

1. In your worktree, on your branch, run `git add -- <files only you changed>`, then commit with `git commit -F <message-file>` as a call of its own, the message ending in `Refs <thread id>`.
2. Check that `git status --short` lists none of your files, and that `git log --oneline origin/master..HEAD` lists only this thread's commits and the chore commits the orchestrator told you to take.
3. In your worktree, run `git fetch origin master` and `git rebase --force-rebase --no-keep-empty origin/master`. Send the commit to your test host tree, as [test-host.md](references/test-host.md) says, and run `sharp/bin/check pre-land` there. When your commits change `.github/workflows/sharp.yml`, first run each step they change, with the command, the part names and the environment the workflow uses, on Linux and on the Mac.
4. Run `git fetch "$SHARP_HOST:lanes/<lane>/tree" +refs/notes/review:refs/notes/<thread id>`, then `sharp/bin/land <thread id> <title>` in the foreground. It pushes `land/<thread id>-<version>-<commit>`, the land branch, and prints the lines that watch its run and push it to `master`. The script alone decides whose turn it is and which version the push gets, so send as soon as your commit is ready, also when a post named another turn or version.
5. Keep your claim, and start /board's `gh run watch` line in the background.
6. Once that run passed, run `sharp/bin/land-push <land branch>` at once, since every other builder waits for it. It pushes to `master`, and you file each rise it prints with the command it gives. You wait for nobody's approval. When master moved first, repeat from step 3.
7. Then check every Done when line on the `sharp` that run built, and hand the thread over with /build's step 5. When a line fails, fix it from this thread before a release ships it.

When `sharp/bin/land` names a run or a thread ahead of yours, block your thread with
`cmod board tasks block <thread id> --by-check "<your worktree>/sharp/bin/land-free <thread id>" --every 1m`,
and go on with your next thread. That exact command holds your place in line: a higher priority goes first, then the longest wait. The block wakes you when you may land. Repeat from step 3 then.

When your run passed and you will not push it, delete its branch with
`git push origin --delete <land branch>`, so the next builder can start.

Start your next thread while CI runs, its commits on top of the land's: a failed job's fix goes first. A fix is a new commit, never a force-push.

IF a land needs a redo while your branch holds the next thread's commits:
### Redo it from its own branch
Run `git switch -c redo origin/<land branch>`. Then `git switch <lane>`, `git rebase --no-keep-empty origin/master` and `git branch -D redo`.

### Write the changelog for a user, and name nobody
The commit's `## Changelog`, the release notes, says what a user can do that the last release couldn't. A change no user sees has none, and a `ci`, `test`, `docs`, `build` or `refactor` title, never `feat`, `fix` or `perf`.

The repository is open source, so commits and docs never name a consumer project, the people behind PHP#, or another programming language as precedent.
