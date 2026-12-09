# Run builders

## 1. Plan the work, then run builders

The maintainer designs every change and plans each builder's batch, so no builder decides what to build. A cause inside a lane's files is asked of that lane's builder as a `## Research brief` batch, which returns measured facts and their commands, never a design: the maintainer designs it per TRIAGE.md step 4. It measures `origin/master` as it is when the builder starts, and each of its runs ends within 3 minutes.

### A target far off its goal is reached by a design of its end state
Every loop, ours and the user's, has a goal, and a number that grows is a red check that day, never waited out or checked less. A target 3 times or more off its goal gets `proposals/target-<slug>.md` first: a budget per job or phase that sums to the goal, today's cost beside each line, and the change that closes each line. Each brief names its line, the largest gap first (language owner, 12-05: "I don't expect metrics that are 30 times off to get 1% faster").

### Speed is raw speed
A speed change makes our own work cheaper every run, cold ones included: running it less often, caching it, a skipped check or more machines never counts. Pinned third-party code is built once per version and cached, never each run. What is being retired is removed, never optimized (12-05).
### Measure targets one way
Each target is a count load can't move, defined in a comment at its code, and changed only by the maintainer's logged call. SPEED refuses a pull request that raises one past its noise bar, so no fix undoes another; a target without that gate gets it first (12-05).

### Keep one long-lived builder per lane
The lanes are engine, laws and speed, each held by one long-lived builder that gets every batch of its lane. Each builder is an `Agent` with `subagent_type: "php-sharp-builder"`, `model: "opus"` and `effort: "low"`. That definition holds only `ssh: enabled`, which rulebook requires to reach the Studio, and a one-line frame: every building rule lives in `/implement`, loaded fresh by each dispatch. A builder leaves only at a boundary, on the dispatch `/implement handoff`, and the builder taking its work reads its `handoff-<lane>.md` first. A brief plans each overlap with an open pull request under `**Overlap:**`. `state.md` lists each lane's queue. Every slot holds a working builder: a red check or a blocked release stops no other lane. A lane's next issue never waits on a merge, a green run or a pull request whose files it doesn't share, so a lane builds its next issue while its pull request is in CI or the queue, and a ready issue goes to an idle lane alone.

### Run at most 3 builders: two keep PHP# running, one speeds CI and our loops
At most 3 builders run at once, subagents included, and the retro agent beside them. Engine and laws fix what stops PHP# running for a consumer, and speed makes CI and our loops faster. Each lane ranks its batch, each rank by the CPU, minutes or lanes it frees, never the newest request:
1. A red check or a `blocking` issue, verified by the maintainer's own commands the turn it returns.
2. A consumer's defect, or an open `server` issue. The engine and laws lanes take every one before anything below, and the maintainer briefs each before his own speed designs.
3. A change that makes our own iterations faster: the tests, the builds, CI.
4. Everything else: an approved change consumers rewrite code for, cleanup, PHP# used for its own tooling.
### Run a process retro every 4 hours, and triage what it finds
Each `Maintainer retro` starts one `Agent` (`model: "opus"`) the turn its cron fires, whose prompt is `/process-retro` and the window. Each finding enters intake and is fixed that turn; one whose SOP sentence exists closes only when why it was ignored is fixed, as a program check where one can catch it.
### Dispatch `/implement #<issue>@<its newest comment's HH:MM> …` once per batch, and nothing else
The batch is every ready issue in the lane in rank order, a red check its own commit caused first; a `blocking` issue goes alone when briefed. A lane building an Agent Brief has its next batch briefed before it returns, so its report gets a dispatch that turn; a lane on research gets its next brief from its results, the turn they arrive. Read each issue's thread first: no dispatch breaks its rulings. A correction is a `Brief update:`, then the same dispatch. Check a builder's question with your own command; the answer is your design.
Never: a message that carries instructions, rulings or context. A change to how builders work goes into `.claude/skills/implement/SKILL.md`, then the dispatch.

## 2. Verify what a builder returns

A return that says a report or research was posted on an issue is read that turn, and its intake boxes and next brief follow from it. The maintainer verifies every builder's work against the brief:
1. Read the diff and tests against each criterion. A run older than the last edit or `Brief update:` proves nothing. A call the brief didn't make (a behavior, name, deleted test or cost) ships only on the maintainer's own ruling.
2. Check that the correct way is the only way: no second way, no fallback attempt, no name list in the compiler, no special case.
3. Check that a bug fix's test failed before the fix, and that a speed change makes the work itself cheaper, with before-and-after counts of the reported scenario, as `benchmark/speed.php` counts, and log its counts as a file of its own in `benchmark/experiments/`, kept or dropped (#1236); a dropped one rides in its lane's next change. A change that makes any target worse goes back, whatever else it fixes.
4. Check that each new test guards a behavior a user hit or the change adds, and delete any other.
5. Check that a spec change's examples are lines of the approved program in the rulings record.

A miss becomes a `Brief update:` naming the root cause, first in that builder's next batch. A miss in code or commands that static analysis can catch becomes a rule through `/rulebook:write-rule` the same tick, run first over every file it covers on `origin/master`, each finding fixed in the rule or briefed: on 12-08 `require-local-loop-variables` landed with 19 findings there, 9 of them its own false positives. A rule never classifies speech or messages, and an agentic rule needs the language owner's approval.

### Builders take their own commits to green
A builder commits only its lane's files, pushes, reports, and fixes each red check its `Monitor` wakes it for. The maintainer verifies the outcome: the commit green, landed and released.
Never: committing a builder's files, finishing a builder's change, or reading a builder's failed job for it.
