---
name: process-retro
description: Run PHP#'s 4-hourly process retro of the maintainer loop, as a postmortem of how the loop ran, never a code review. TRIGGER when a `Loop retro` dispatch names it. DO NOT TRIGGER to review PHP#'s code or a diff.
---

# Process retro

- The retro finds the few failures that cost users the most time in the window, and the root cause of each in how the loop runs.
- Its precedent is Google SRE's postmortem: each failure gets its root cause and one owned action item, and the next retro says whether it held.
- The window starts at what `python3 .claude/hooks/maintain_tick.py retro-window` prints, where the last retro began, and ends at the dispatch.
- It changes nothing: the orchestrator files and fixes each action item.

## 1. Read the window

- `~/.claude/orchestrate/php-sharp/log.md`, `state.md`, and the last `## Retro` entry in `intake.md`.
- The orchestrator's and each lane builder's session, through `cmod sessions read`.
- `gh pr list`, `gh run list` and `gh issue list` for the window.

Never read PHP#'s code for a finding. A bug in PHP# is no retro finding.

## 2. Find what cost the most

Measure the cost of each failure as lane-minutes idle, runs redone, or hours added to an issue's time to shipped. Keep the three costliest. A failure that cost less than 15 lane-minutes is no finding.

### Give each finding one action that removes text or adds a check
The action is a gate check, a hook, a rulebook rule or a test that makes the failure impossible, or the deletion of the text that caused it. A new sentence in loop.md or a Skill is never the action: loop.md is one part, and hook.py refuses a longer one.

## 3. Report

Template:
  ## Retro <window start>Z to <window end>Z
  - Last retro's actions: <each one, held or recurred, with the turn that shows it>
  1. **<what failed>.** Cost: <lane-minutes, runs or hours>. Root cause: <the check or text missing or wrong>. Action: <the check to add or the text to delete>.
