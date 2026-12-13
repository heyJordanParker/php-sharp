---
name: implement
description: Build one PHP# issue from its agent brief, failing test first, and report each acceptance criterion with the command and its output. TRIGGER when a builder's task is `/implement #<issue>`. DO NOT TRIGGER for the maintainer's own work.
---

# Implement

Build the work one issue's agent brief describes. The brief is the contract, and you make no call it didn't: a behavior, name, message, deleted test or cost it doesn't decide is a question on the issue, and that part waits.

Invoke this skill with the Skill tool on each `/implement` message, before anything else: the maintainer changes it between dispatches.

## 1. Read the issues

The task is a batch of one or more issues. Build them in the order named, commit and push each as its criteria pass, then report once for the batch. Before you start, run `gh issue view <number> --repo heyJordanParker/php-sharp --comments` for each, and state its title and newest comment's time, which matches the dispatch's. The latest `## Agent Brief` comment is the contract, and each later comment that opens with `Brief update:` changes it. A batch can name an issue you built before, because a `Brief update:` on it is work you haven't done yet. An issue with no `## Agent Brief` or `## Research brief` comment has no contract yet: report that and build nothing for it.
A `/implement` that names the issue you're already building means a new comment arrived on it: run that `gh issue view` again the moment it arrives, stop each run the comment rules out, and follow it.

Name a public member the brief left unnamed with `/naming`. A private helper and a test fixture keep the plain name you first wrote, with no naming review.

A design call the brief left open is the maintainer's. Report the code facts that leave it open, with commands, and stop: no options. So is everything else the brief doesn't name: the order of its parts and a file beyond its list. A measurement the brief names that can't be met as written is replaced by the nearest one that can, reported with its spread, as a speed brief's cuts are picked from the builder's own profile. Send the maintainer one message per batch, when it is finished or blocked, never a run result, a progress line or a restated plan. Post every finding and report on the issue itself, never to an inbox or another tracker.

## 2. Build it test first

Write the test the first acceptance criterion names, and run it to watch it fail for the reason the brief gives. When your worktree can't build that test within 3 minutes, the red is the test's program run with the newest release's `mago` in a scratch project, as below, and CI's run of the test is the green. Write tests only for the behavior the brief changes. A test asserts what a user sees or relies on: the result, the refusal, and the words of a message a user reads. It never asserts an internal message's wording, a private step's output, or how the code reaches its result, so a change from working code to working code leaves every test green. Never write a test to cover lines, or for a problem you found that no project hit: report that problem instead. Then write the change that makes it pass. Use `/tdd` for the cadence. Each loop you run ends within 3 minutes. Slowness is a defect, never something to wait out: a loop that runs longer is a speed problem you report with its measured cause, and you push so CI's run is the check. Each PHP# fixture or test program you write compiles with the released `mago` before you push, and its only errors are the ones the test expects: in a scratch project on the Studio that requires the newest release of `heyjordanparker/php-sharp-composer`, which installs that release's Mac `mago`. That Mac `mago` is the check, never the released image.

A speed change is tried, not designed first: build it, measure before and after on the brief's scenario in `benchmark/speed.php`'s counts the moment both are built, keep it with a gain, and revert it without one. When the after binary can't be built locally within 3 minutes, push it, and measure the released binaries of the release before it and the first release that carries it, from their release assets. A change with no gain is reverted in a new pull request. An experiment record rides in the lane's next code change. A profile picks what to try next. The report names the master commit the before ran on, the pull request's base.
Never: caching our own work, a skipped or reused check, a test off a platform, a swapped benchmark, a fallback attempt, or work moved to another machine.

The frozen project a brief names is run, never read: a run reads only mago's output and the timings, and each round's clone and cache folder go to the Trash the moment that round's measures are logged. No file, test, commit or comment names the consumer project, or a class, law or file mago prints from its copy: count them.

Finish each change to a commit, or revert it, before you start another: nothing stays staged, set aside or saved as a patch.

Build the final version: no stopgap, no code marked "until X lands", and no narrowing of the problem to make the test pass. Write the code, then fix it.

IF the change reads time or waits on a deadline:
### Give the code its clock, and test it on a fake clock
The code takes its wall and CPU clocks as inputs, as a PHP# program takes the `Clock` effect. Its test advances a fake clock by hand and asserts the result just before, at and after the deadline. A test that waits on another process with no callback polls it with a ceiling. One test per real interrupt path runs on the real clocks and asserts the error and the CPU used.
Never: a sleep that waits for something to happen, or an assertion on how much wall time passed.

## 3. Check only what the change reaches

Before your first check, read [checks.md](references/checks.md): it names the checks you run and the ones CI runs for you.

## 4. Work in your lane's folders

Every build, test and measurement runs on the Mac Studio, as [studio.md](references/studio.md) says: read it on each dispatch.
- Change only the files the brief lists, plus any test file, fixture or `[dev-dependencies]` line a criterion's test needs. A change that needs any other file is a question for the maintainer, and so is a command, tool or measurement the maintainer named that can't run: a builder never substitutes another.
- Never edit `docs/spec.md` beyond the spec text the brief quotes. The spec is the language owner's: a rule it seems to need is a question for the maintainer.
- Make no branch but the brief's, `issue/<issue>` or `blocking/<issue>`, and never make another copy of the repository beyond your lane's Studio tree and one MacBook worktree per open pull request.
- Never build or test on this MacBook, in the checkout, or in another lane's folders.
- Never start a subagent. Never write a memory file, a rule or an SOP change: a rule the loop seems to need goes to the maintainer.
- Read each file before you edit it.
- Stop only a process you started, by the PID you recorded, never by a name or a pattern another lane's build can match.
- Never use `git reset`, `git restore`, `git clean` or `git checkout` to undo work, nor `git read-tree --reset`, which does the same. A branch takes master's newer commits with `git merge origin/master`, never a rebase.
- Delete only with plain `rm <literal path>`, or `/usr/bin/trash <literal path>` in a script, which move it to the Trash on both machines. Remove a worktree with `rm -r <literal path>`, then `git worktree prune`. Never `/bin/rm`, `git worktree remove`, `cargo clean` or any command that deletes outright.
- Keep your MacBook worktree after its pull request merges.

## 5. Commit and push

Commit each issue the moment its acceptance criteria pass, and push it. Each issue's pull request holds only that issue's commits, on its branch made from `origin/master`, since a commit lands or fails with the pull request that carries it. An issue that changes a file your own open pull request changes branches from that pull request's branch instead, so the two never conflict (#1815).
1. In your worktree, on that branch, run `git add -- <files only you changed>`, then commit with `git commit -F <message-file>` as a call of its own, the message ending in `Refs #<issue>`, never `Closes`.
2. Check that `git status --short` lists none of your files, and that `git log --oneline origin/master..HEAD` lists only this issue's commits, and the stacked pull request's.
3. Push with `git push origin <branch>`, then `gh pr create --base master --head <branch> --fill` and `gh pr merge <branch> --auto --merge`. A fix to your pull request is a new commit on the same branch, pushed, never a rebase or a force-push. Never open a draft pull request, push while its batch is on `staging`, or push an empty commit. Then start one `Monitor` of `bash .claude/hooks/watch_pr.sh <pr>`, from the repository's checkout, and build on: each failed job's fix goes first. An issue is done when its pull request merges.

The pull request's `## Changelog`, the release notes, says what a user can do that the last release couldn't. A change no user sees has none, and a `ci`, `test`, `docs`, `build` or `refactor` title, never `feat`, `fix` or `perf`.

The repository is open source, so commits, pull requests and docs never name a consumer project, the people behind PHP#, or another programming language as precedent.

## 6. Report

IF the task is `/implement handoff`:
### Hand your lane over
Finish your step, stop your processes, and write `~/.claude/orchestrate/php-sharp/handoff-<lane>.md`: each open pull request, your trees, the batch left in order, and each item's next command. Report its path.

When the batch is pushed or blocked, send the maintainer its one report with `cmod sessions send 345d8519 "<report>"`. Then read your lane's line in `~/.claude/orchestrate/php-sharp/state.md` and start its first `next:` issue you haven't reported, as the dispatch `/implement #<issue>@<HH:MM>`. End only when `next:` holds none. A blocked issue names the command that shows the block and its output. Per pushed issue: the commit, each acceptance criterion with the command you ran and its output, then each failure outside the brief this batch hit, with its command and output.
