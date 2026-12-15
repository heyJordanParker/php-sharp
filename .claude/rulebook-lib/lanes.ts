import { readFileSync } from 'node:fs'
import { setting } from './private.ts'

// A lane builder runs as its session's main agent, whose tool calls report no agent type, and rulebook judges a call
// in a process of its own, whose environment is no session's: on 12-03 the lane-tree rule refused the CI builder's own
// fetch twice under each of those checks. The session is the call's one sure name, so a builder is a call from a session
// state.md lists as a lane's, as `- <lane>: agent <session> php-sharp-builder | …`.
// An unreadable state.md throws rather than naming no builder: read as no builder, a speed-lane `rm -rf` passed
// block-builder-deletes on 12-15 while its worktree had no settings file.
const lanes = (): string[] => {
  const state = readFileSync(`${setting("SHARP_LOOP")}/state.md`, 'utf8')
  return [...state.matchAll(/^- \w+: agent ([0-9a-f]{8}) php-sharp-builder\b/gm)].map((match) => match[1]!)
}

export function fromBuilder(call: { agentType?: string; session?: string } | undefined): boolean {
  if (call?.agentType === 'php-sharp-builder') return true
  const session = call?.session ?? ''
  return session !== '' && lanes().some((lane) => session.startsWith(lane))
}
