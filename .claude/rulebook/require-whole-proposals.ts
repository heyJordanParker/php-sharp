import { readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { defineRule } from '@cmodjs/rulebook'

const LOOP = `${homedir()}/.claude/orchestrate/php-sharp`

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

// The first line of each section a proposal shows: what PHP# does today, the design and its precedent.
function shownLines(): string[] {
  let state = ''
  try {
    state = readFileSync(`${LOOP}/state.md`, 'utf8')
  } catch {
    return []
  }
  const files = [...state.matchAll(/^- waiting: .*?\((proposals\/[\w.-]+\.md)\)/gm)].map((match) => match[1])
  return files.flatMap((file) => {
    let text = ''
    try {
      text = readFileSync(`${LOOP}/${file}`, 'utf8')
    } catch {
      return []
    }
    return ['Today', 'Design', 'Precedent'].flatMap((section) => {
      const body = text.split(`\n## ${section}\n`)[1]?.split('\n## ')[0] ?? ''
      const first = body.split('\n').find((line) => line.trim() !== '')
      return first ? [first.trim()] : []
    })
  })
}

// SKILL.md section 7: a proposal is shown whole, never linked. On 12-08 the language owner asked for the whole proposal
// three times, at 23:20Z, 23:21Z and 23:45Z, while replies gave its question and a link (retro 22:30Z, finding 3).
export default defineRule({
  description: 'Show a waiting proposal whole when the language owner asks about it.',
  message:
    "Quote the waiting proposal's `## Today`, `## Design` and `## Precedent` sections from its proposals/*.md file, as SKILL.md section 7 shows a proposal whole.",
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
    if (!/\bproposal/i.test(prompt) || prompt.startsWith('Maintainer ')) return {}
    const text = context.sourceCode.text
    if (shownLines().some((line) => !text.includes(line))) context.report({ node: context.sourceCode.ast })
    return {}
  },
})
