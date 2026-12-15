import { defineRule } from '@cmodjs/rulebook'

// A `cat` with no file and no pipe or heredoc reads the terminal, which an agent's shell never closes: on 12-14 18:38Z
// the orchestrator's `cat > <file>` with no input waited 120 s, the harness moved it to the background, and it was
// stopped by hand.
export default defineRule({
  description: "Don't run cat with nothing to read.",
  message: 'Give cat a file, a pipe or a heredoc, or write the file with the Write tool.',
  files: ['@command'],
  create(context) {
    const seen = new Map<number, number>()
    return {
      Command(command) {
        if (command.program !== 'cat') return
        const nth = seen.get(command.lineNumber) ?? 0
        seen.set(command.lineNumber, nth + 1)
        const line = context.sourceCode.lines[command.lineNumber - 1] ?? ''
        const own = line.split(/;|&&|\|\|?/).filter((part) => /\bcat\b/.test(part))[nth] ?? ''
        if (command.input !== undefined || own.includes('<')) return
        if (command.args.every((arg) => arg.startsWith('-') && arg !== '-')) context.report({ node: command })
      },
    }
  },
})
