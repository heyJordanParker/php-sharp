---
name: process-retro
description: Run PHP#'s 4-hourly process retro of the maintainer loop, as a postmortem of how the loop ran, never a code review. TRIGGER when a `Maintainer retro` dispatch names it. DO NOT TRIGGER to review PHP#'s code or a diff.
---

# Process retro

- The retro judges how PHP# is run: the maintainer's triage, architecture, orchestration and priorities, its precedents, and the SOP and docs it runs on.
- It finds causes and changes nothing: the maintainer turns each finding into an intake entry and fixes it.
- Its precedent is Google SRE's postmortem: each failure gets its root cause and an owned action item, and each later retro reports every earlier action item as held, recurred or unfixed.
- The window is the 4 hours before the dispatch, or the window the dispatch names.

## 1. Operate in /pstack:poteto-mode

Read the newest `~/.claude/plugins/cache/pstack-claude/pstack/<version>/skills/poteto-mode/worker.md`, then invoke `/pstack:poteto-mode`.

## 2. Read the window

- `~/.claude/orchestrate/php-sharp/intake.md`: every earlier `Retro` entry and its boxes, and every entry touched in the window.
- `~/.claude/orchestrate/php-sharp/log.md` and `state.md`, whose lane lines name each builder's session.
- The maintainer's session and each lane builder's session, through `cmod sessions read`, never the transcript files.
- The SOP's commits since the last retro: `git log` of `.claude/skills`, `.claude/hooks`, `.claude/rulebook` and `rulebook.config.ts`.
- The tracker and CI: `gh issue list`, `gh pr list` and `gh run list` for the window.

### Judge the loop, never PHP#'s code
A diff is read only to answer a question below, such as whether a merged change altered what a PHP# program means.
Never: a finding about a bug, a style or a test in PHP#'s code.

## 3. Answer the eight questions

1. **Triage reliability:** for each issue triaged in the window, whether each intake box holds a command run that turn and its output, whether `verified:` and `root cause:` come from a run, and how many briefs came back as a builder's question, a `Brief update:` or a missed file.
2. **Architecture ownership:** whether the maintainer made every design call from first principles and the code, or a builder's report, option or question decided it.
3. **Specimen changes without the language owner:** every change merged in the window that alters what a PHP# program says or means (`docs/spec.md`, `sharp/bin/spec`, a checker refusal, syntax), each with the language owner's own words approving it from `/Users/jordan/.claude/jobs/6affb5f6/tmp/specimen-rulings.md` or the issue, or `none found`.
4. **Orchestration:** each lane's idle minutes, each issue that sat with no next brief after the event it waited on, each dispatch the builder couldn't build, each run or round redone, and each Monitor or retro that started late or not at all.
5. **Prioritization and distribution:** whether each batch followed SKILL.md's rank order, the hours each open `blocking`, `server` or `bug` issue sat with no lane, each lane that did speed work while one sat, and how evenly the four lanes held buildable work.
6. **Precedent quality:** for each ruling in the window, its system and the precedent it cites against that system's one line in `~/.claude/orchestrate/php-sharp/precedents.md`. Flag a ruling that cites another system's precedent, mixes two, or picks a precedent to fit a shape already chosen.
7. **SOP fixes:** for each SOP commit since the last retro, the failure it fixes, whether it is a program check or a sentence, and whether the window shows it held, recurred or was worked around. A sentence a program could check is a finding.
8. **Docs quality:** run `/docs-review` last, and fold its scorecard into the report.

## 4. Report

Template:
  ## Retro <window start>Z to <window end>Z
  ### Earlier findings
  - <retro time> finding <n>: held | recurred (<turn>) | unfixed
  ### Findings, costliest first
  1. **<question number>: <what failed>.** Turn: <session, HH:MMZ>. Root cause: <the SOP sentence ignored, or the gap where none exists>. Cost: <lane-minutes, runs or hours to shipped>. Action: <the check, hook or SOP change that makes it impossible>.
  ### Docs scorecard
  <the /docs-review report>

### Prefer a program check over a sentence
An action item is a hook, a rulebook rule, a gate or a test whenever a program can catch the failure. A new SOP sentence is the action only for a judgment no program can make.
