import { defineRule } from '@cmodjs/rulebook'
import { homedir } from 'node:os'
import { basename, dirname } from 'node:path'
import { setting } from '../rulebook-lib/private.ts'

// The repository is open source, so it names no machine, path or person of today's setup: the language owner, 12-14,
// "make sure you're not hardcoding CURRENT setup specifics in an open source repository". The values come from the
// private settings, as git-secrets keeps its patterns in local config, so this file holds none of them
// (proposals/test-host.md). Each value is matched whole: the host, the loop's folder, the frozen project and its volume,
// and the home folder and its owner's name, which the runner's old name and any home path hold.
const escape = (text: string): string => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')

const specifics = (): RegExp => {
  const frozen = setting('SHARP_FROZEN')
  const values = [
    setting('SHARP_HOST'),
    setting('SHARP_LOOP').replace(homedir(), '~'),
    frozen,
    basename(dirname(frozen)),
    homedir(),
    basename(homedir()),
  ]
  return new RegExp(values.map((value) => String.raw`(?<![A-Za-z0-9])${escape(value)}(?![A-Za-z0-9])`).join('|'), 'i')
}

export default defineRule({
  description: "Don't name this setup's machines, people or home paths in the repository.",
  message:
    "The repository is open source: name the role, as the test host, or read the value from .claude/settings.local.json's env, as `$SHARP_HOST`, `$SHARP_LOOP` or `$SHARP_FROZEN`.",
  files: ['**'],
  create(context) {
    // docs/agents/ is the agents' untracked working folder, and .claude/settings.local.json, which git ignores, is
    // where the values live: on 12-15 the rule refused pointing SHARP_FROZEN at a new snapshot there.
    if (/(^|\/)docs\/agents\/|(^|\/)\.claude\/settings\.local\.json$/.test(context.filename)) return {}
    const pattern = specifics()
    context.sourceCode.lines.forEach((line, at) => {
      if (pattern.test(line)) context.report({ loc: { start: { line: at + 1, column: 0 } } })
    })
    return {}
  },
})
