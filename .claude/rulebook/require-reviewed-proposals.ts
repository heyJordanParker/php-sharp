import { readFileSync, statSync } from 'node:fs'
import { homedir } from 'node:os'
import { defineRule } from '@cmodjs/rulebook'

const LOOP = `${homedir()}/.claude/orchestrate/php-sharp`
const ACCEPTED = /accepted by jarvis (\d\d)-(\d\d) (\d\d):(\d)([\dx])Z/i

// loop.md section 4: the language owner gets a proposal only after jarvis accepts its newest revision, and every reply
// opens with each `- waiting:` line of state.md. On 12-14 at 17:44Z and 17:49Z two replies showed him model options
// from a `- waiting:` line naming no design file and no acceptance, first EF Core beside Ecto, then three options,
// and he rejected both before asking for jarvis's critique himself.
// On 12-15 at 10:1xZ a waiting line asked him about async route and command handlers, a design that changed no
// keyword, syntax or type rule, only the standard library and the compiler's checks, which are the orchestrator's.
// So each line names the specimen part or the capability it decides, and a design with neither is built once jarvis accepts it.
function unreviewed(line: string): string | undefined {
  if (!/\b(specimen|capability): \S/.test(line)) {
    return `\`- waiting: ${line.slice(0, 60)}\` names no \`specimen: <the keyword, syntax or type rule it changes>\` or \`capability: <what PHP# gains or loses>\`: a design that changes neither is yours, built once jarvis accepts it.`
  }
  const file = line.match(/proposals\/[\w.-]+\.md/)?.[0]
  const accepted = line.match(ACCEPTED)
  if (!file || !accepted) {
    return `\`- waiting: ${line.slice(0, 60)}\` names no proposals/<slug>.md or no \`accepted by jarvis MM-DD HH:MMZ\`: send the design to jarvis, and write the waiting line once he accepts it.`
  }
  const [, month, day, hour, tens, minute] = accepted
  const at = Date.UTC(new Date().getUTCFullYear(), Number(month) - 1, Number(day), Number(hour), Number(tens) * 10 + (minute === 'x' ? 9 : Number(minute)), 59)
  let changed = 0
  try {
    changed = statSync(`${LOOP}/${file}`).mtimeMs
  } catch {
    return `${file}, which a \`- waiting:\` line names, doesn't exist.`
  }
  if (changed > at) return `${file} changed after jarvis accepted it: send this revision to jarvis, and restamp the waiting line once he accepts it.`
  return undefined
}

export default defineRule({
  description: 'Show the language owner a proposal only after jarvis accepted its newest revision.',
  files: ['@reply'],
  create(context) {
    let state = ''
    try {
      state = readFileSync(`${LOOP}/state.md`, 'utf8')
    } catch {
      return {}
    }
    const orchestrator = state.match(/^- orchestrator: session ([0-9a-f]{8})/m)?.[1]
    if (!orchestrator || !context.call?.session?.startsWith(orchestrator)) return {}
    for (const [, line] of state.matchAll(/^- waiting: (.+)$/gm)) {
      const message = unreviewed(line!)
      if (message) context.report({ node: context.sourceCode.ast, message })
    }
    return {}
  },
})
