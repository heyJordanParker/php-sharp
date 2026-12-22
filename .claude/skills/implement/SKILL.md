---
name: implement
description: Build one PHP# Board thread from its agent brief, failing test first, and report each acceptance criterion with the command and its output. TRIGGER when a post in a Board thread @mentions a builder with `/implement`. DO NOT TRIGGER for the orchestrator's own work.
---

# Implement

Build the work one thread's agent brief describes. The brief is the contract, and you make no call it didn't: a behavior, name, message, deleted test or cost it doesn't decide is a question in its thread, and that part waits.

Invoke this skill with the Skill tool on each `/implement` post, before anything else: the orchestrator changes it between hand-offs.

## 1. Read the thread

Each piece of work is one Board thread, its record. The orchestrator hands you a thread with a post that @mentions you with `/implement`, and each later post in it reaches you. Run `cmod board tasks claim <thread id> --lease 1h`, renewed hourly with `cmod board tasks renew <thread id> --lease 1h`, so the Board shows who builds it, then `cmod board read <thread id>` and state the thread's title and its newest post's time. The latest `## Agent Brief` post is the contract, and each later post that opens with `Brief update:` changes it. A thread with no `## Agent Brief` or `## Research brief` has no contract: report that and build nothing. A new post means a ruling arrived: read the thread again at once, stop each run the post rules out, and follow it.

Name a public member the brief left unnamed with `/naming`, and nothing else.

How your code meets the criteria is yours, from your runs, as a speed cut is from your profile (section 2). A call the brief left open is the orchestrator's: report its code facts, with commands, and stop: no options. So is everything else the brief doesn't name: the order of its parts and a file beyond its list. A named measurement that can't be met is replaced by the nearest one that can, with its spread. Post every finding and report in the thread, never on the GitHub issue, an inbox or by mail.

## 2. Build it test first

Write the test the first acceptance criterion names, and run it to watch it fail for the reason the brief gives. When your worktree can't build that test within 3 minutes, the red is the test's program run with the newest release's `mago` in a scratch project, as below, and CI's run of the test is the green. Write tests only for the behavior the brief changes. A test asserts what a user sees or relies on: the result, the refusal, and the words of a message a user reads. It never asserts an internal message's wording, a private step's output, or how the code reaches its result, so a change from working code to working code leaves every test green. Never write a test to cover lines, or for a problem you found that no project hit: report that problem instead. Then write the change that makes it pass. Use `/tdd` for the cadence. Each loop you run ends within 3 minutes, and a longer one is a speed problem you report with its measured cause. Before you push, each PHP# fixture or test program you write compiles with only the errors its test expects, under the Mac `mago` the newest `heyjordanparker/php-sharp-composer` release installs in a scratch project on the test host.

A speed change is tried, not designed first: build it, measure before and after on the brief's scenario in `benchmark/speed.php`'s counts the moment both are built, keep it with a gain, and revert it without one. When the after binary can't be built locally within 3 minutes, push it, and measure the released binaries of the release before it and the first release that carries it, from their release assets. A change with no gain is reverted in a new land. An experiment record rides in the lane's next code change. A profile picks each next cut until the bar is met. The report names the master commit the before ran on, the land's base.
Never: caching our own work, a skipped or reused check, a test off a platform, a swapped benchmark, a fallback attempt, or work moved to another machine.

The frozen project a brief names is run, never read: a run reads only mago's output and the timings, and each round's clone and cache folder go to the Trash the moment that round's measures are logged. No file, test, commit or comment names the consumer project, or a class, law or file mago prints from its copy: count them.

Finish each change to a commit, or revert it, before you start another: nothing stays staged, set aside or saved as a patch.

Build the final version: no stopgap, no code marked "until X lands", and no narrowing of the problem to make the test pass.

IF the change reads time or waits on a deadline:
### Give the code its clock, and test it on a fake clock
The code takes its wall and CPU clocks as inputs, as a PHP# program takes the `Clock` effect. Its test advances a fake clock by hand and asserts the result just before, at and after the deadline. A test that waits on another process with no callback polls it with a ceiling. One test per real interrupt path runs on the real clocks and asserts the error and the CPU used.
Never: a sleep that waits for something to happen, or an assertion on how much wall time passed.

## 3. Check only what the change reaches

Before your first check, read [checks.md](references/checks.md): it names the checks you run and the ones CI runs for you.

## 4. Work in your lane's folders

Build, test and measure on the test host, and on CI while it refuses ssh, as [test-host.md](references/test-host.md) says: read it on each dispatch.
- Change only the files the brief lists, plus any test file, fixture or `[dev-dependencies]` line a criterion's test needs. A change that needs any other file is a question for the orchestrator, and so is a command, tool or measurement the orchestrator named that can't run: a builder never substitutes another.
- Never edit `docs/spec.md` beyond the spec text the brief quotes. The spec is the language owner's: a rule it seems to need is a question for the orchestrator.
- Work in your lane's one MacBook worktree, `worktrees/<lane>`, on its one branch, `<lane>`, for every thread. Make no other copy of the repository but your test host tree, and leave the main checkout on `master`.
- Never build or test on this MacBook, in the checkout, or in another lane's folders.
- Never start a subagent. Never write a memory file, a rule or an SOP change: a rule PHP#'s process seems to need goes to the orchestrator.
- Stop only a process you started, by the PID you recorded, never by a name or a pattern another lane's build can match.
- Never use `git reset`, `git restore`, `git clean` or `git checkout` to undo work, nor `git read-tree --reset`, which does the same. A branch takes master's newer commits only by section 5's rebase.
- Delete only with plain `rm <literal path>`, or `/usr/bin/trash <literal path>` in a script, which move it to the Trash on both machines. Remove a worktree with `rm -r <literal path>`, then `git worktree prune`. Never `/bin/rm`, `git worktree remove`, `cargo clean` or any command that deletes outright.

## 5. Commit and land

Commit each thread's work the moment its acceptance criteria pass, and land it.
1. In your worktree, on your branch, run `git add -- <files only you changed>`, then commit with `git commit -F <message-file>` as a call of its own, the message ending in `Refs <thread id>`.
2. Check that `git status --short` lists none of your files, and that `git log --oneline origin/master..HEAD` lists only this thread's commits.
3. In your worktree, run `git fetch origin master` and `git rebase --force-rebase --no-keep-empty origin/master`. Send the commit to your test host tree, as [test-host.md](references/test-host.md) says, and run `sharp/bin/check pre-land` there.
4. Run `git fetch "$SHARP_HOST:lanes/<lane>/tree" +refs/notes/review:refs/notes/<thread id>`, then `sharp/bin/land <thread id> <title>` in the foreground. It pushes `land/<thread id>`. When that run passes and its head holds `REVIEW`, run `git push origin land/<thread id>:master`. When master moved first, repeat from step 3. A fix is a new commit, never a force-push. Start your next thread while CI runs, its commits on top of the land's: a failed job's fix goes first.
5. With the next thread's commits on your branch, redo a land from `git switch -c redo origin/land/<thread id>`. Then `git switch <lane>`, `git rebase --no-keep-empty origin/master` and `git branch -D redo`.

The commit's `## Changelog`, the release notes, says what a user can do that the last release couldn't. A change no user sees has none, and a `ci`, `test`, `docs`, `build` or `refactor` title, never `feat`, `fix` or `perf`.

The repository is open source, so commits and docs never name a consumer project, the people behind PHP#, or another programming language as precedent.

## 6. Report

IF the task is `/implement handoff`:
### Hand your lane over
Finish your step, stop your processes, and write `$SHARP_LOOP/handoff-<lane>.md`: each open land, your trees, the batch left in order, and each item's next command. Report its path.

When the work is landed, waiting or blocked, hand the thread back with one post that @mentions the orchestrator, its text passed as the argument: `cmod board reply <thread id> "<the report> @[person+345d8519-d589-441b-947d-8f4fe33a0768]"`. Keep your claim while its land run runs, and start /board's `gh run watch` line in the background, so the run's end wakes the orchestrator. Release it with `cmod board tasks release <thread id>` while it waits on a ruling. Report and ask only there, then go back to the claimed work. Open the report with `> *Built by the <lane> lane builder.*` and a blank line. A block names the command that shows it and its output. A pushed issue gives the commit, each acceptance criterion with the command you ran and its output, then each failure outside the brief you hit, with its command and output. Then end your turn: the orchestrator hands you your next thread.
