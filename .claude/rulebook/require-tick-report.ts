import { readFileSync } from 'node:fs'
import { defineRule } from '@cmodjs/rulebook'

// The text of the last prompt a person or a cron typed in the transcript, skipping tool results.
function lastPrompt(transcript: string): string {
  const lines = readFileSync(transcript, 'utf8').trimEnd().split('\n')
  for (let index = lines.length - 1; index >= 0; index--) {
    let entry: { type?: string; message?: { content?: unknown } }
    try {
      entry = JSON.parse(lines[index])
    } catch {
      continue
    }
    if (entry.type !== 'user') continue
    const content = entry.message?.content
    if (typeof content === 'string') return content.trim()
    if (Array.isArray(content)) {
      const text = content.find((part) => part?.type === 'text')
      if (text) return String(text.text).trim()
    }
  }
  return ''
}

// SKILL.md section 7: a tick's reply gives what `maintain_tick.py report` printed, every line, so the language owner
// sees the bars and targets each tick. The maintainer left it out of every tick reply from 16:50Z to 18:50Z on 11-30,
// and the language owner hadn't seen the bars "in a long time".
export default defineRule({
  description: 'Give the tick report in every Maintainer tick reply.',
  message:
    'A `Maintainer tick` reply opens with what `python3 .claude/hooks/maintain_tick.py report` prints, every line, with Now and Next filled in (SKILL.md section 7).',
  files: ['@reply'],
  create(context) {
    const transcript = context.call?.transcriptPath
    if (!transcript) return {}
    let prompt = ''
    try {
      prompt = lastPrompt(transcript)
    } catch {
      return {}
    }
    if (prompt !== 'Maintainer tick') return {}
    const text = context.sourceCode.text
    if (!text.includes('Targets, worst first') || !text.includes('Progress')) context.report({ node: context.sourceCode.ast })
    return {}
  },
})
