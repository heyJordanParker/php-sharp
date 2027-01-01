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

- Work in your lane's one worktree, on this MacBook or on the Linux build host your session runs on, `worktrees/<lane>`, on a branch named after the thread: `git fetch origin master`, then `git switch -c <thread id> origin/master`. A thread that needs another one `master` doesn't hold yet starts from that thread's branch. Make no other copy of the repository but your test host tree, and leave the main checkout on `master`.
- Never build or test on this MacBook, in the main checkout, or in another lane's folders. On the build host, your worktree is your lane's one tree, and everything is built and tested in it.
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
Build it, and measure before and after on the thread's scenario in `sharp-perf`'s counts, as test-host.md says, the moment both are built. Keep it with a gain, and revert it without one, in a new thread when it was pushed. A profile picks each next cut until the bar is met.

When the after binary can't be built locally within 3 minutes, measure the one master's run of your commit built against the newest release, from the run's artifacts and the release's assets.

A named measurement that can't be met is replaced by the nearest one that can, with its spread. The report names the master commit the before ran on, the commit master held before your push. An experiment record rides in the lane's next code change.
Never: caching our own work, a skipped or reused check, a test off a platform, a swapped benchmark, a fallback attempt, or work moved to another machine.

IF the change reads time or waits on a deadline:
### Give the code its clock, and test it on a fake clock
The code takes its wall and CPU clocks as inputs, as a PHP# program takes the `Clock` effect. Its test advances a fake clock by hand and asserts the result just before, at and after the deadline. A test that waits on another process with no callback polls it with a ceiling. One test per real interrupt path runs on the real clocks and asserts the error and the CPU used.
Never: a sleep that waits for something to happen, or an assertion on how much wall time passed.

## What you run, what CI runs

This section adds to /build's step 3. Before your first check, read [checks.md](references/checks.md): it names the checks you run and the ones CI runs for you.

Never run the full suite or a whole test folder. CI runs it on the exact commit that merges into `master`, and master's run of your commit is the full suite's Evidence, which you read after the push.

## Commit and push

This section adds to /build's step 4. `master` takes a thread whole, once its proof is accepted, so submit only when all of the thread is built.

1. In your worktree, on your branch, run `git add -- <files only you changed>`, then commit with `git commit -F <message-file>` as a call of its own, the message ending in `Refs <thread id>`.
2. Check that `git status --short` lists none of your files, and that `git log --oneline origin/master..HEAD` lists only this thread's commits and the chore commits the orchestrator told you to take.
3. In your worktree, run `git fetch origin master` and `git rebase --force-rebase --no-keep-empty origin/master`. Send the commit to your test host tree, as [test-host.md](references/test-host.md) says, and run `sharp/bin/check pre-land` there. On the build host, run it in your worktree. When your commits change `.github/workflows/sharp.yml`, first run each step they change, with the command, the part names and the environment the workflow uses, on Linux and on the Mac.
4. Run `git fetch "$SHARP_HOST:lanes/<lane>/tree" +refs/notes/review:refs/notes/<thread id>`, or on the build host `git fetch . +refs/notes/review:refs/notes/<thread id>`, then post your Proof in the thread and hand it over with /build's step 7. Send as soon as the thread is built: no builder waits for another.
5. Once the orchestrator accepted the proof, run `sharp/bin/submit <thread id> <title>` in the foreground, then complete the thread. It squashes your branch into one commit on master's newest commit, titled with the thread, and fast-forwards master to it. It refuses a branch that conflicts with master's tip, or whose tree is not the one pre-land checked, and names the rebase: repeat from step 3, and the new commit needs a new accept.
6. Master's own run checks the push. Read its result with /board's `gh run watch` line, and when it fails for your change, take the commit back with `git revert` on a new branch before any other work, and submit that.

Start your next thread on its own branch while the proof is read. A fix is a new commit, never a force-push.

IF the thread is part of the native build:
### Bring it to the native build's branch, and not to `master`
No user can run a native build before the PHP engine is gone, so all of it reaches `master` in one submit. That branch is named after the thread that removes the engine, which your thread names. Start from it, and once your proof is accepted, push your commits to it.

### Write the changelog for a user, and name nobody
The commit's `## Changelog`, the release notes, says what a user can do that the last release couldn't. A change no user sees has none, and a `ci`, `test`, `docs`, `build` or `refactor` title, never `feat`, `fix` or `perf`.

The repository is open source, so commits and docs never name a consumer project, the people behind PHP#, or another programming language as precedent.
