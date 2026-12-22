# PHP#'s /implement keeps only what PHP# alone needs

The thread is #th_acqsx4uvdyvo.

## Problem

A PHP# builder has two Skills for one step. The shared /build says how every builder takes a thread, builds it test first, proves it, pushes it and hands it over. PHP#'s /implement says the same in its own words, and the two already disagree: /implement reads its contract from an `## Agent Brief` post, where /build reads the accepted design.md and the thread's body. All four PHP# builders load it on every thread, until it is cut. Source: the language owner approved "What only one project needs stays in that project" in #th_bxqdq7h2f5xm.

## .claude/skills/implement

### Capabilities

none. It is an instruction for builders, and no PHP# user sees it.

### Precedent

pstack's poteto-mode, which #th_bxqdq7h2f5xm copies: one part holds one step, and another part names it and repeats none of it. No deviation.

### API changes

A builder still starts with `/implement`. Its first line runs /build, and each section after it adds PHP#'s own part to a step of /build:

```diff
- 1. Read the thread
- 2. Build it test first
- 3. Check only what the change reaches
- 4. Work in your lane's folders
- 5. Commit and land
- 6. Report
+ Run /build on the thread. These are PHP#'s own commands, folders and limits for its steps.
+ Where you work                 for every step of /build
+ Build and measure              for its step 2
+ What you run, what CI runs     for its step 3
+ Commit and push                for its step 4
```

Its two references, checks.md and test-host.md, stay, and name its sections in place of the old step numbers. Each part of today's file goes to one place:

| Today | After |
| --- | --- |
| Claim, renew, read the thread, ask in the thread, report, release the claim | Deleted. /build steps 1 and 5 hold it, with /board |
| `## Agent Brief` and `Brief update:` posts as the contract | Deleted. The contract is design.md and the thread's body |
| Test first, what a test asserts, no test to cover lines | Deleted. /tdd and /write-test hold it |
| No stopgap, finish or revert each change | Deleted. /build step 2 and collaboration.md hold it |
| `/implement handoff`, which writes a handoff file | Deleted. The thread is the record, and /catch-up reads it |
| No report on a GitHub issue, in an inbox or by mail | Deleted. /board and the rule `block-builder-mail` hold it |
| The red test through the newest release's `mago`, and the 3-minute limit | Stays, in Build and measure |
| How a speed change is tried, measured and reverted, and what it never does | Stays, in Build and measure |
| The frozen project is run and never read | Stays, in Build and measure |
| The fake clock for code that reads time | Stays, in Build and measure |
| Test host, worktree, spec.md, processes, git undo and Trash limits | Stays, in Where you work |
| Rebase, `pre-land`, `sharp/bin/land`, the push to `master`, the redo of a land | Stays, in Commit and push |
| The changelog, the commit types, and the names no commit holds | Stays, in Commit and push |

### Depends on

/build, /board and /commit, from the dotfiles.

## Overlaps

/prove says the agent that pushes runs the full suite. On PHP#, CI runs it on the exact commit that reaches `master`, and a builder never runs a whole test folder. The section "What you run, what CI runs" says so: the land run's result is the full suite's Evidence.

/build step 4 says a builder pushes without waiting for anyone. On PHP#, GitHub refuses a push to `master` with no `REVIEW` status, which only the orchestrator sets. "Commit and push" says which one holds: the builder pushes `land/<thread id>` without waiting, and pushes that commit to `master` once its run passed and `REVIEW` is on it. Until then it works on its next thread. #th_hyd6daiovxs4 removes the status, and deletes that sentence with it.

## UX changes

none.

## Architecture

1. One system Precedent: poteto-mode, and nothing from a second one.
2. No Module's Precedent changes.
3. From first principles, a step's shared part is stored once, in /build, and PHP#'s part once, in /implement.
4. Today's files store the shared part twice. This deletes PHP#'s copy.

```text
.claude/skills/implement/SKILL.md         edit: runs /build, and holds only PHP#'s own part
.claude/skills/implement/references/      edit: both name the old step numbers, and checks.md a `Brief update:` post
.agents/agents/php-sharp-builder.md       edit: a builder starts on a thread assigned to it at stage=build
.agents/agents/php-sharp-orchestrator.md  edit: names the Pipeline, where it names /plan-work, which is gone
.claude/rulebook/block-*.ts               edit: 5 rules name /implement's step numbers, and a sixth a `Brief update:` post
```

The commit goes on `chore/agent-files`, and reaches `master` in a builder's next push, as that branch's other commits do. A builder that is on a thread now ends it under today's file, since its checkout holds that one until it rebases.

## Verification

- Each row marked Stays is searched for in the new file by its command or path.
- A fresh agent gets the new file, /build and a thread's body, and says which command it runs at each step. It names one way to do each step, the wait for `REVIEW` at the push to `master` included, and no `## Agent Brief`.

## Done when

1. `/implement`'s first instruction runs /build: `grep -n '/build' .claude/skills/implement/SKILL.md`.
2. `grep -rn -E 'Agent Brief|Brief update|implement handoff|/plan-work' .claude .agents` finds nothing.
3. `grep -rn -E '(/implement|SKILL.md).{0,12}(step|section) [0-9]' .claude` finds nothing.
4. `rulebook check` shows no error it does not show today.
5. The commit is on `master`: checks 1 to 3 pass on `origin/master`, with `git grep` in place of `grep`.
6. Each builder's next thread after that is built under the new file: its worktree holds that commit before it starts.

## Revisions

1. The first one.
2. Overlaps says which push instruction holds on PHP#, and Done when checks `master` and each builder's worktree.
