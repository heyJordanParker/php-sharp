import { readFileSync, statSync } from 'node:fs'
import { homedir } from 'node:os'
import { defineRule } from '@cmodjs/rulebook'

const LOOP = `${homedir()}/.claude/orchestrate/php-sharp`

// loop.md section 4: the language owner gets a proposal only after jarvis accepts its newest revision, and every reply
// opens with each `- waiting:` line of state.md. On 12-14 at 17:44Z and 17:49Z two replies showed him model options
// from a `- waiting:` line naming no design file and no acceptance, first EF Core beside Ecto, then three options,
// and he rejected both before asking for jarvis's critique himself.
// On 12-15 at 10:1xZ a waiting line asked him about async route and command handlers, a design that changed no
// keyword, syntax or type rule, only the standard library and the compiler's checks, which are the orchestrator's.
// So each line names the specimen part or the capability it decides, and a design with neither is built once jarvis accepts it.
// On 12-16 the async-lambda change that unblocks the consumer waited from 09:27Z to 12:3xZ for jarvis to accept it, through
// four rejected revisions, while concurrency stood at 1 of 3 slices; the language owner ruled: "if the language needs a
// change PROPOSE IT & LETS GET GOING". So a specimen change goes to him the turn its design file exists, and jarvis
// reviews it in parallel, each correction landing as a revision he sees.
// On 12-18 at 09:41Z he refused a design a waiting line named only by its file: "the design should be HERE, PRESENTED
// to me visually". So each line also names the Board thread where the design is drawn.
function unreviewed(line: string): string | undefined {
  if (!/\b(specimen|capability): \S/.test(line)) {
    return `\`- waiting: ${line.slice(0, 60)}\` names no \`specimen: <the keyword, syntax or type rule it changes>\` or \`capability: <what PHP# gains or loses>\`: a design that changes neither is yours, built once jarvis accepts it.`
  }
  const file = line.match(/proposals\/[\w.-]+\.md/)?.[0]
  if (!file) return `\`- waiting: ${line.slice(0, 60)}\` names no proposals/<slug>.md: write the design there, and draw it in its Board thread.`
  try {
    statSync(`${LOOP}/${file}`)
  } catch {
    return `${file}, which a \`- waiting:\` line names, doesn't exist.`
  }
  if (!/\b[0-9a-f]{8}-[0-9a-z]+\b/.test(line)) {
    return `\`- waiting: ${line.slice(0, 60)}\` names no Board thread: draw the design in its thread, with its HTML page attached, and name that thread.`
  }
  return undefined
}

export default defineRule({
  description: 'Name the design file, its Board thread and the specimen part or capability on every waiting line.',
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
