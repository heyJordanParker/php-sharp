---
name: docs-review
description: Review PHP#'s agent-facing text, its Claude.md files, skills, agent definitions, rulebook rules and the spec and architecture docs agents read, for what earns its context, and report what to delete, what to turn into a check, and what to keep. TRIGGER from /process-retro's last step, or when asked to review the agent docs. DO NOT TRIGGER to edit or delete docs.
---

# Docs review

- Agent-facing text costs context on every run, and a rule a program can check is followed only when a program checks it.
- The review measures and recommends. It deletes and edits nothing: the maintainer applies its actions.
- Its method is the language owner's of 12-04: every claim is restated code, a check a program can make, or a judgment call, and only a concise judgment call that agents read and that helps stays as text.

## 1. Inventory

List every agent-facing file with its bytes and how it loads: always loaded, loaded by a skill or command, or read on demand.

- `CLAUDE.md` and `Claude.md` files, `.claude/skills/**`, `.claude/agents/**`, `.claude/rulebook/**` messages, `rulebook.config.ts`
- `docs/spec.md`, `docs/decisions/**`, `docs/architecture/**`, `docs/how-we-work.md`, and every other `docs/**/*.md` a skill names
- `~/.claude/orchestrate/php-sharp/*.md` the maintain SOP reads: `precedents.md`, `bench.md`

## 2. Classify every claim

Template:
  | file | claim | class | evidence | action |
  where class is one of:
  - restates code: the line of code or type it restates; action: delete
  - checkable: the program that can check it, a rulebook rule, a hook, a type, a test or a CI step; action: convert, then delete the prose
  - judgment: no program can check it; action: keep only if concise
  - stale: the code that contradicts it; action: fix or delete

## 3. Measure what agents read

From the last 24 hours of the maintainer's and the three lane builders' sessions, through `cmod sessions read`:

- each file an agent opened, by `Read` or `trace read`, and how often
- each file that loaded but no turn acted on, and each that never loaded
- each rule an agent broke while its text was loaded, with the turn: text that loaded and didn't hold is a check to build

## 4. Plan the ablation, pre-registered

Write the eval the maintainer runs to prove which remaining text helps. The review writes the plan and its cost, and runs none of it.

- **Tasks:** 1 or 2 closed issues with an objective rubric: the brief's acceptance criteria and a probe test each.
- **Prune rule, written before any run:** drop the larger text set unless its median score beats the smaller set's by at least 2 points.
- **Conditions,** 3 fresh isolated replicates each, on clean commits that differ only in the text under test:
  - A: every current instruction and skill
  - B: the domain instructions only
  - C: the root instructions only, no skills or docs
- **Leak audit:** each replicate's transcript shows which files it opened, beside what sat in its system prompt.
- **Grading:** a separate judge model grades the diffs and built artifacts blinded, with branch names, SHAs and notes stripped, beside the probe tests.

## 5. Report

The scorecard: one row per file with its bytes, load, opens in 24 hours, claims by class, and its action. Then each file never opened, each place text hurt or helped, and each recurring failure as the test or lint that would catch it.

Never: a new sentence of prose as an action.
