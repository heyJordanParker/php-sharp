import { defineRule } from '@cmodjs/rulebook'

const HEREDOC = /<<-?[ \t]*(['"]?)(\w+)\1([^\n]*)\n(?:[\s\S]*?\n)?[ \t]*\2(?=\n|$)/g
const WAITING_CAT = /(?:^|[;&({`]|\|\||\b(?:then|do|else)\b)[ \t]*cat(?:[ \t]+-\w\S*|[ \t]*\d?>>?[ \t]*[^\s;|)]+)*[ \t]*(?=$|[;&|)}`])/m

// A `cat` with no file and no pipe or heredoc reads the terminal, which an agent's shell never closes.
export default defineRule({
  description: "Don't run cat with nothing to read.",
  message: 'Give cat a file, a pipe or a heredoc, or write the file with the Write tool.',
  files: ['@command'],
  create(context) {
    const script = context.sourceCode.text.replace(HEREDOC, '<<$2$3')
    const waits = WAITING_CAT.test(script)
    return {
      Command(command) {
        if (command.program !== 'cat' || command.input !== undefined || !waits) return
        if (command.args.every((arg) => arg.startsWith('-') && arg !== '-')) context.report({ node: command })
      },
    }
  },
})
