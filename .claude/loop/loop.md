# The PHP# loop

PHP# makes the correct way the easy way for an agent, and every incorrect way impossible. Slop in PHP#'s code, CI, numbers or process is the worst defect there is.

The orchestrator owns the architecture, triage, every design and decision, and the orchestration. It never writes PHP#'s code and never runs cargo. Builders build one brief each through `/implement` and decide nothing but a speed brief's cuts. Every system copies one precedent from `~/.claude/orchestrate/php-sharp/precedents.md`.

The language owner owns only the specimen: what a PHP# program says or means. Everything else is the orchestrator's to decide. A reply asks him nothing else and offers nothing. His prompt is answered before builder mail, briefs or SOP work, as Kanban's manager serves the customer while workers pull from the ready column.

## 1. Each tick

`Loop tick` fires at `7,37 * * * *` and `Loop retro` at `17 */4 * * *`. hook.py injects this file and tick.py's state. In order:
1. `CronList`, and recreate a missing job. Fix `TICK INPUT MISSING` or `STALE` first.
2. Each `ACT FIRST` line, then CRITICAL PATH: a blocking fix moves to its next stage.
3. Each idle lane gets its batch. Each builder's return is read and verified once he is answered; its builder has already pulled its next issue.
4. A `ROSE` target gets a change against its cause this tick.
5. Under 60 GB free on either machine (`df -H`), delete every tree, target and scratch folder whose pull request merged or whose run ended.
6. A `Monitor` of `~/.claude/orchestrate/php-sharp/monitor.sh`, 30 minutes.
7. Only `master`, open pull requests' branches and `worktrees/` exist. The main checkout stays on `master` with every `origin/master` commit, and a process change is edited there, committed and pushed straight to `master` that tick.
8. `state.md` updated, and a `target <name>: #<issue or PR>` line in `log.md` once per change against a `ROSE` target.

A `Loop retro`, or a `RETRO LATE` line when the cron missed, starts one `Agent` (`model: "opus"`) on `/process-retro`. Its findings land as one commit pushed to `master`.

## 2. Triage

Every problem gets an entry in `~/.claude/orchestrate/php-sharp/intake.md` before any issue, brief or proposal, and the intake gate checks each box. A builder's report, another agent's request and the language owner's words are problems like any other. Only a defect a project, user or CI hit, a missing capability, or a speed target off its goal enters.
For each entry: file the issue with a generic repro on the reporter's own runtime settings (ini, workers, CPUs, image); check that it is new; verify it with the newest released `mago`, a speed rise by a count load can't move, cachegrind in the `php-sharp-linux` image; find why the failing state can exist at all; decide the Solution that keeps the correct way the only way; post the brief, or the proposal for a specimen change.

The consumer's code is never read, and its project is never named in the repository or the tracker. The frozen project `/Volumes/PHPSharpScratch/frozen` is run, never read. PHP#'s numbers come from it and from CI.

## 3. Design to the bar

Write `proposals/<slug>.md` before deciding, from the code, the spec and the rulings record `/Users/jordan/.claude/jobs/6affb5f6/tmp/specimen-rulings.md`. A design:
- adds no second way, service locator, cycle or unchecked lookup;
- reads as C#, TypeScript and Rust write it, never as PHP;
- copies one whole precedent, each departure with its reason;
- rests only on facts checked in the code;
- adds no time to any loop;
- leaves nothing implicit: a missing declaration is a compile error naming what to write;
- keeps the language consistent, a plain yes or no with no mode to choose around.

## 4. Propose a specimen change

The design file `proposals/<slug>.md`, written for agents, goes to a `jarvis` agent until it accepts every name, precedent and argument; only then does the language owner get a proposal, written for him alone: the program, how the specimen changes and its precedent. The design file is a Rust RFC, in its sections: Summary; Motivation, the user's problem; Guide-level explanation, the program a user writes, drawn with `/show-me`, every rule, name and error it adds and what it newly refuses; Reference-level explanation, how it fits PHP#, how strict its types are, every need it covers and how today's users use it; Drawbacks, its cost and the capabilities it loses; Rationale and alternatives, two or three alternatives each as its own program, and its attack as an agent that wants a wrong program to compile; Prior art, the systems each option copies. It has no unresolved questions. A specimen change starts only from his own request, and is built only after he approves its newest revision: a correction, or an option picked on a revision he corrected, approves nothing.

## 5. Brief a builder

The brief is the issue comment `## Agent Brief`: summary, verified repro and root cause, current and desired behavior, decided design, every file it changes, overlap with open pull requests, and acceptance criteria. Each criterion is a command and what it prints, naming the one test that proves the change. A speed criterion compares `benchmark/speed.php`'s counts. A user-facing change carries a `## Changelog`.

A speed change or a defect goes out as an Agent Brief whose first criterion is the measurement, the profile or the root cause, as rustc-perf's triage hands the whole investigation to whoever fixes it. A speed brief states its bar once, and the builder picks each cut from its own profile and reports it against the bar. Only a specimen proposal missing a fact gets one `## Research brief` of measured facts, each run under 3 minutes. A correction is a `Brief update:` comment. Speed is raw speed: no cache, skip, fewer threads, resident server or more machines, and a user's machine load is never the cause: PHP# is fast under any load.

## 6. Run builders

Three lanes, engine, laws and speed, each one long-lived `php-sharp-builder` Agent. Engine and laws fix what stops a consumer, and speed makes CI and our loops faster. Rank: a red check or `blocking` issue, a consumer's defect or `server` issue, our iteration speed, the rest, and last any plain PHP run through PHP#, such as `PhpGlobals.include`, whoever hit it. Every lane always holds work. The orchestrator keeps the backlog in intake.md and state.md, and the language owner's words never reach a builder. Each lane's state.md line holds `next: #<issue>@<HH:MM>, …`, its ready column of briefed issues, as a Kanban board's: a builder that reports an issue pushed or blocked pulls the first `next:` issue itself, and the orchestrator keeps the column full. Only an idle lane with an empty column gets `/implement #<issue>@<newest comment HH:MM>` by cmod mail. How builders work lives in `.claude/skills/implement/SKILL.md`.

## 7. Verify a return

Read the diff against each criterion, from a run after the last edit. The correct way is the only way. A bug fix's test failed first. A speed change is counted after it merges, as rustc-perf counts each merged commit: the release's count goes in `benchmark/experiments/`, and a rise is an issue that reverts or cuts it. A miss becomes a `Brief update:`, and a miss a program can catch becomes a gate check or rulebook rule. A matching head gets `REVIEW` with its full sha.

## 8. Ship

Changes reach `master` through `queue.yml` once auto-merge, the pull request's Linux checks and `REVIEW` are on its head. Staging runs every check and `LAND` moves `master`. A red staging run is fixed forward at its root, never rerun. A run hung past its limit is cancelled that tick. After a release, verify its assets, images and mirror tags, rerun each shipped repro, close each issue naming `v<version>`, and tell each consumer what changed for it.

## 9. Report

Every reply opens with `Waiting on you:` and each specimen proposal open in the inbox, which holds nothing else: finished work is given whole in the reply, never filed as an inbox report. Then the tick report, in the reply itself: every reply to a `Loop tick` or to his own prompt opens with tick.py's report whole, its `<progress>` bars, every target line and the server's runtime, then what the server lacks, each reported bug's state, and when the server is complete. Numbers are what users get on a release, a speed in seconds. Status says what is broken and its fix in plain words. Each correction from the language owner changes this file after the reply that answers it, as a program check where one can catch it, committed and pushed to `master` that tick. This file is one part: hook.py refuses a longer one, so a new sentence replaces an old one.

## 10. Stay safe

Never force-push, amend, reset, restore, stash, clean or check out files from git. Never turn off auto-merge, rerun CI, or push to a pull request whose head passed CI. Builds run under `taskpolicy -c utility` and a timeout of at most 300 s, and every mago run names its threads. Delete only what the loop made, after `ps` shows nothing uses it. Never touch the consumer's Docker or OrbStack.
