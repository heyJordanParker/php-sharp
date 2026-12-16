import { readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join, resolve } from 'node:path'

// The loop's private settings, which `.claude/settings.local.json`'s env holds outside the repository, so the
// repository names no machine, path or person (proposals/test-host.md, accepted by jarvis 12-14). Rulebook judges a
// call in a process of its own, whose environment is no session's, so a rule reads the file itself. Every worktree
// reads the main checkout's one file: read beside each tree's own rules, a worktree with no copy skipped
// block-intake-shell-writes and block-working-builder-reloads 53 times in the speed lane from 12-14 20:31Z to 12-15 03:30Z.
const common = Bun.spawnSync(['git', '-C', import.meta.dir, 'rev-parse', '--path-format=absolute', '--git-common-dir'])
export const MAIN_CHECKOUT = resolve(common.stdout.toString().trim(), '..')
const FILE = join(MAIN_CHECKOUT, '.claude', 'settings.local.json')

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
      `${key} is not set. Add it to the main checkout's .claude/settings.local.json env.`,
    )
  }
  return value.replace(/^~(?=\/|$)/, homedir())
}
