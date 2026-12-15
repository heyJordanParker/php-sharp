import { readFileSync, statSync } from 'node:fs'
import { defineRule } from '@cmodjs/rulebook'
import { setting } from '../rulebook-lib/private.ts'

const LOOP = setting("SHARP_LOOP")
const SHOWN = ['Summary', 'Guide-level explanation', 'Prior art']
const COMPARED = ['C#', 'TypeScript', 'Rust']

type Entry = { type?: string; timestamp?: string; message?: { content?: unknown } }

function entries(transcript: string): Entry[] {
  return readFileSync(transcript, 'utf8')
    .trimEnd()
    .split('\n')
    .flatMap((line) => {
      try {
        return [JSON.parse(line) as Entry]
      } catch {
        return []
      }
    })
}

function words(content: unknown): string {
  if (typeof content === 'string') return content.trim()
  if (!Array.isArray(content)) return ''
  return content
    .filter((part) => part?.type === 'text')
    .map((part) => String(part.text))
    .join('\n')
    .trim()
}

function lastPrompt(log: Entry[]): string {
  for (let index = log.length - 1; index >= 0; index--) {
    if (log[index].type !== 'user') continue
    const text = words(log[index].message?.content)
    if (text) return text
  }
  return ''
}

function section(text: string, name: string): string {
  return text.split(`\n## ${name}\n`)[1]?.split('\n## ')[0] ?? ''
}

function firstLine(body: string): string {
  return body.split('\n').find((line) => line.trim() !== '')?.trim() ?? ''
}

function waiting(): string[] {
  try {
    const state = readFileSync(`${LOOP}/state.md`, 'utf8')
    return [...state.matchAll(/^- waiting: .*?(proposals\/[\w.-]+\.md)/gm)].map((match) => match[1])
  } catch {
    return []
  }
}

// loop.md section 4: the language owner's proposal is the design file's Summary, Guide-level explanation and Prior art,
// quoted. On 12-08 he asked for the whole proposal three times while replies linked it (retro 22:30Z, finding 3). On
// 12-13 18:45Z he asked "how the FUCK are you waiting on me if you haven't showed me the fucking design": replies from
// 18:42Z opened "Waiting on you" on a design jarvis had changed since he saw it, and none of this checked it, since it
// read sections no RFC has and the design had no `- waiting:` line (retro 14:52Z, finding 3). On 12-15 at 10:17Z and
// 10:19Z two replies showed a revised design as its one-line question, since the line read
// `(proposals/awaited-routes.md, accepted by jarvis 12-15 10:10Z)`, the stamp require-reviewed-proposals asks for, and
// this read only a file closed by its parenthesis (retro 10:51Z, finding 2).
export default defineRule({
  description: 'Show a waiting proposal whole when the language owner asks about it, and again each time its file changes.',
  message:
    "Quote the waiting proposal's `## Summary`, `## Guide-level explanation` and `## Prior art` from its proposals/*.md file, as loop.md section 4 gives him a proposal.",
  files: ['@reply'],
  create(context) {
    const transcript = context.call?.transcriptPath
    if (!transcript) return {}
    let log: Entry[] = []
    try {
      log = entries(transcript)
    } catch {
      return {}
    }
    const text = context.sourceCode.text
    const prompt = lastPrompt(log)
    const asked = /\bproposal/i.test(prompt) && !prompt.startsWith('Maintainer ')
    for (const file of waiting()) {
      const path = `${LOOP}/${file}`
      let design = ''
      let changed = 0
      try {
        design = readFileSync(path, 'utf8')
        changed = statSync(path).mtimeMs
      } catch {
        continue
      }
      const missing = SHOWN.filter((name) => !firstLine(section(design, name)))
      if (missing.length > 0) {
        context.report({ node: context.sourceCode.ast, message: `${file} has no ${missing.map((name) => `\`## ${name}\``).join(', ')}: write it as loop.md section 4's Rust RFC.` })
        continue
      }
      const uncompared = COMPARED.filter((language) => !section(design, 'Prior art').includes(language))
      if (uncompared.length > 0) {
        context.report({ node: context.sourceCode.ast, message: `${file}'s \`## Prior art\` shows no ${uncompared.join(', ')} program: write the same program in C#, TypeScript and Rust.` })
        continue
      }
      const lines = SHOWN.map((name) => firstLine(section(design, name)))
      const shows = (reply: string) => lines.every((line) => reply.includes(line))
      if (shows(text)) continue
      const shownSince = log.some(
        (entry) => entry.type === 'assistant' && Date.parse(entry.timestamp ?? '') >= changed && shows(words(entry.message?.content)),
      )
      if (asked || !shownSince) context.report({ node: context.sourceCode.ast })
    }
    return {}
  },
})
