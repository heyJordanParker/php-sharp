---
name: process-retro
description: Run PHP#'s 4-hourly process retro, a review of the orchestrator's own behavior and the SOPs that drive it, judged by results and against each SOP's precedent, never a code review. TRIGGER when a `Loop retro` dispatch names it. DO NOT TRIGGER to review PHP#'s code or a diff.
---

# Process retro

- The retro reviews the orchestrator, the one agent that decides and briefs. The lanes only build what it hands them, so their idle hours and rework are symptoms of its behavior, read second.
- It works backwards from results: what the Goal got in the window, then the orchestrator's behavior that produced it, then the SOP text or structure that produced the behavior.
- Its precedent is Toyota's review of standard work: the result, then the work method that made it, then the written standard behind the method, each step checked for waste against the reference it copies.
- The window starts at what `python3 .claude/hooks/maintain_tick.py retro-window` prints and ends at the dispatch, and each finding also reads the 24 hours before it.
- It changes nothing: the orchestrator acts on each finding.

## 1. Read the results

- The Goal: the server replaces Laravel, then concurrency, then the speed targets. Read the GOAL board `python3 ~/.claude/orchestrate/php-sharp/targets.py` prints: each goal item from `laravel-parity.md` and `concurrency-slices.md`, its design, lane, pull request and due date. Grade each item over the window: moved, stalled, or past due.
- What shipped: `gh release list`, `gh pr list --state merged` and `gh issue list --state closed` for the window, split into Goal work and loop or CI work.

## 2. Read the orchestrator's behavior

Read the orchestrator's session through `cmod sessions read`, and `log.md`. Count and name:
1. **Turns by purpose:** a decision that moved Goal work, a brief or dispatch, a gate refusal and its retry, a record box, a reply to the language owner, and repeated status.
2. **Prompts it wrote:** each brief, Brief update and research part. How many parts an issue took before a build, how many briefs came back as a Brief update, and which said too much or too little for the builder to act.
3. **How it organized work:** how long each lane waited between a return and its next dispatch, whether a lane ever held a queued brief, and which Goal items sat with no issue.
4. **Its replies to the language owner:** each one he had to correct or ask again, and why.

## 3. Read the SOPs that caused it

For each behavior above, find the SOP that produced it: `.claude/loop/loop.md`, `.claude/skills/implement/SKILL.md`, the hooks in `.claude/hooks/` and the gate checks in `intake_gate.py` and `maintain_tick.py`, and `~/.claude/orchestrate/php-sharp/precedents.md`. Judge each against the system it names as its precedent, never against PHP#'s code:
- **Bloated:** a step, box, rule or gate check that its precedent lacks and that cost turns without changing a result.
- **Slowing:** a stage that serializes work through the orchestrator where its precedent runs it in parallel or not at all.
- **Wrong:** a step that produced the behavior the language owner corrected.

## 4. Report

Each goal item that stalled or passed its due date is finding 1, with its cause. A target is a finding only when the board marks it ROSE, above its 7-day range. Then rank by turns or hours each costs the Goal. Each finding names the result, the behavior that caused it, the SOP line or check that caused the behavior, and its change: the text or check to delete, or the step to restructure as its precedent does. Deleting comes first. A new sentence in loop.md is never the change: loop.md is one part, and hook.py refuses a longer one.

Template:
  ## Retro <window start>Z to <window end>Z
  - The Goal: <each goal item: moved, stalled, or past due; time per request against its goal>
  - Last retro's changes: <each one, held or not, with what shows it>
  | orchestrator turns | Goal decisions | briefs and dispatches | gate refusals and retries | record boxes | replies | repeated status |
  1. **<the SOP part that fails>.** Result: <what the Goal lost>. Behavior: <what the orchestrator did, with counts>. Cause: <the SOP line or check, and how its precedent differs>. Change: <what to delete or restructure>.
