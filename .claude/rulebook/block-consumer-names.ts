import { defineRule } from '@cmodjs/rulebook'

const NAMES = [String.raw`\b${'De'}${'nt'}\b`, ['creator', 'income', 'blueprint'].join('-'), String.raw`\b${'dn'}t (start|stop|test)\b`]
const CONSUMER = new RegExp(NAMES.join('|'), 'i')

export default defineRule({
  description: "Don't name the consumer project in the repository or a reply.",
  message:
    'PHP# is built for every project: a file, a test, a benchmark, a commit, an issue comment or a reply never names the consumer project or its files, and never gives it as a reason. Rename the shape and keep the problem.',
  files: ['**', '@reply'],
  create(context) {
    context.sourceCode.lines.forEach((line, at) => {
      if (CONSUMER.test(line)) context.report({ loc: { start: { line: at + 1, column: 0 } } })
    })
    return {}
  },
})
