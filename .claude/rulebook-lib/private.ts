import { readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'

// The loop's private settings, which `.claude/settings.local.json`'s env holds outside the repository, so the
// repository names no machine, path or person (proposals/test-host.md, accepted by jarvis 12-14). Rulebook judges a
// call in a process of its own, whose environment is no session's, so a rule reads the file itself.
const FILE = join(import.meta.dir, '..', 'settings.local.json')

export function setting(key: 'SHARP_LOOP' | 'SHARP_HOST' | 'SHARP_FROZEN'): string {
  let value = process.env[key]
  if (!value) {
    try {
      value = (JSON.parse(readFileSync(FILE, 'utf8')) as { env?: Record<string, string> }).env?.[key]
    } catch {
      value = undefined
    }
  }
  if (!value) {
    throw new Error(
      `${key} is not set. Add it to .claude/settings.local.json's env, and in a worktree link that file from the main checkout's .claude/.`,
    )
  }
  return value.replace(/^~(?=\/|$)/, homedir())
}
