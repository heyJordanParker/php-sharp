import { readFileSync } from 'node:fs'
import { defineRule } from '@cmodjs/rulebook'
import { setting } from '../rulebook-lib/private.ts'

// An entry's text parts: a prompt's string is its one part.
function partsOf(entry: { message?: { content?: unknown } }): string[] {
  const content = entry.message?.content
  if (typeof content === 'string') return [content.trim()]
  if (!Array.isArray(content)) return []
  return content.filter((part) => part?.type === 'text').map((part) => String(part.text).trim())
}

// Whether a `Loop tick` arrived after the last reply that gave the report. Only the newest prompt counted until 12-14:
// a Monitor event or a builder's mail that arrived during the tick's turn became the newest, so the 21:14Z and 21:42Z
// replies passed with a board pasted by hand and no targets, and the language owner asked "why the FUCK did you stop
// tracking your fucking GOALS?" (retro 18:47Z, finding 2).
function tickUnreported(transcript: string): boolean {
  const lines = readFileSync(transcript, 'utf8').trimEnd().split('\n')
  for (let index = lines.length - 1; index >= 0; index--) {
    let entry: { type?: string; message?: { content?: unknown } }
    try {
      entry = JSON.parse(lines[index])
    } catch {
      continue
    }
    if (entry.type === 'assistant' && partsOf(entry).some((part) => part.includes('Targets, worst first'))) return false
    if (entry.type === 'user' && partsOf(entry)[0] === 'Loop tick') return true
  }
  return false
}

// The decisions waiting on the language owner: each `- waiting:` line of state.md.
function waiting(): number {
  try {
    const state = readFileSync(`${setting("SHARP_LOOP")}/state.md`, 'utf8')
    return (state.match(/^- waiting: /gm) ?? []).length
  } catch {
    return 0
  }
}

// Whether the reply is the orchestrator's: state.md's `- orchestrator: session <id>` line names it. Lane builders work
// in the same repository, and on 12-13 from 19:3xZ their reports opened with the orchestrator's waiting line.
function fromOrchestrator(session: string | undefined): boolean {
  try {
    const state = readFileSync(`${setting("SHARP_LOOP")}/state.md`, 'utf8')
    const id = state.match(/^- orchestrator: session ([0-9a-f]{8})/m)?.[1]
    return !id || !session || session.startsWith(id)
  } catch {
    return true
  }
}

// loop.md section 9: a tick's reply gives what `maintain_tick.py report` printed, every line, so the language owner
// sees the bars and targets each tick. The maintainer left it out of every tick reply from 16:50Z to 18:50Z on 11-30,
// and the language owner hadn't seen the bars "in a long time". Every reply, a tick's or not, opens with each decision
// waiting on him: on 12-08 three waited while replies named none ("why the FUCK if you have fucking shit that you're
// WAITING FOR, this isn't FUKCING MENTIONED CONSTANTLY IN EVERY FUCKING MESSAGE??"), and the bars sat in a code block
// as text. On 12-13 10:43Z he asked between ticks and saw no report: "I also don't see a report here & charts". From
// 18:18Z to 18:45Z replies opened "Waiting on you" on a concurrency design state.md never named, so no check saw it.
// Every session reads the description, so it names the orchestrator: on 12-14 from 03:0xZ the builders opened each
// report with state.md's waiting lines and the laws builder printed the tick report (retro 06:47Z, finding 2).
export default defineRule({
  description: 'As the PHP# orchestrator, and never as a lane builder, open every reply with each decision waiting on the language owner, and give the tick report in every reply to a Loop tick.',
  message:
    'Open the reply with one `Waiting on you:` line per `- waiting:` line of state.md, and in a reply to a `Loop tick` give what `python3 .claude/hooks/maintain_tick.py report` prints, every line, its bars as `<progress>` lines (loop.md section 9).',
  files: ['@reply'],
  create(context) {
    if (!fromOrchestrator(context.call?.session)) return {}
    const text = context.sourceCode.text
    const asked = (text.match(/Waiting on you:/g) ?? []).length
    if (asked < waiting()) {
      context.report({ node: context.sourceCode.ast })
      return {}
    }
    const named = /Waiting on you:[*\s]*(?!nothing\b)[^*\s]/i.test(text)
    if (named && waiting() === 0) {
      context.report({
        node: context.sourceCode.ast,
        message:
          'state.md holds no `- waiting:` line, so nothing waits on him. Write `- waiting: <what> (proposals/<slug>.md)` in the turn whose reply shows its proposal, or open with `Waiting on you: nothing.` (loop.md section 9).',
      })
      return {}
    }
    const transcript = context.call?.transcriptPath
    if (!transcript) return {}
    let tick = false
    try {
      tick = tickUnreported(transcript)
    } catch {
      return {}
    }
    // Only a Loop tick gets the report: his own prompt gets its answer first, and on 12-14 his 11:59Z question got the
    // board twice before its answer (retro 14:47Z, finding 6, accepted by jarvis).
    if (!tick) return {}
    if (!text.includes('Targets, worst first') || !text.includes('<progress')) context.report({ node: context.sourceCode.ast })
    return {}
  },
})
