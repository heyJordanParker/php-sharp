---
name: process-retro
description: Run PHP#'s 4-hourly process retro of the maintainer loop, a project manager's review of how the whole loop delivers the Goal, never a code review. TRIGGER when a `Loop retro` dispatch names it. DO NOT TRIGGER to review PHP#'s code or a diff.
---

# Process retro

- The retro judges whether the loop delivers the Goal fast: the server replaces Laravel, then the speed targets meet their goals. It reviews the whole process as a project manager does, never single slips.
- Its precedent is the Kanban Method's service delivery review: delivery against what the customer expects, lead time, where work waits, and work in progress, each change to the process made from those numbers.
- The window starts at what `python3 .claude/hooks/maintain_tick.py retro-window` prints and ends at the dispatch. Each finding also reads the 24 hours before it, since a process problem shows across days.
- It changes nothing: the orchestrator acts on each finding.

## 1. Read the window

- `~/.claude/orchestrate/php-sharp/log.md`, `state.md`, `proposals/laravel-parity.md` and the last `## Retro` entry in `intake.md`.
- The orchestrator's and each lane builder's session, through `cmod sessions read`.
- `gh pr list`, `gh run list`, `gh issue list` and `gh release list` for the window and the 24 hours before it.

Never read PHP#'s code for a finding. A bug in PHP# is no retro finding.

## 2. Measure the delivery

1. **The Goal.** Laravel capabilities shipped and still missing, each missing one's issue and stage, or `unfiled`. The runtime's time per request against its goal. Name each Goal item that made no progress in the 24 hours.
2. **Where the lanes' hours went.** For each lane, its hours on Goal work, on CI and loop work, on rework a brief update or a red check caused, and idle or blocked, from its dispatches and returns.
3. **Where the orchestrator's turns went.** Its turns on decisions that moved Goal work, against turns on gate refusals, intake boxes, rulings, reports and repeated status.
4. **Where an issue waits.** For each issue shipped in the window: filed to brief, brief to built, built to REVIEW, REVIEW to merged, merged to released, each in minutes, and the share of its lead time spent waiting.

## 3. Find the process's biggest problems

Rank by the hours each costs the Goal. A finding is a part of the process: a stage, a rule, a gate, a lane's plan or the order of work, never one slip. Name what it costs every day, and why the process lets it happen.

### Give each finding a change to the process
The change deletes a step, a rule or a gate check, moves work between lanes, changes what comes first, or replaces a stage with a program. Deleting comes first. A new sentence in loop.md is never the change: loop.md is one part, and hook.py refuses a longer one.

## 4. Report

Template:
  ## Retro <window start>Z to <window end>Z
  - The Goal: <capabilities shipped and missing, each missing one's stage; the runtime's time per request against its goal; what moved in 24 hours>
  - Last retro's changes: <each one, held or not, with what shows it>
  | lane | Goal hours | CI and loop hours | rework hours | idle hours |
  | stage | median minutes | longest, its issue |
  1. **<the part of the process that fails>.** Costs: <hours a day to the Goal>. Why the process lets it: <the cause>. Change: <the step to delete, the work to move, or the program to write>.
