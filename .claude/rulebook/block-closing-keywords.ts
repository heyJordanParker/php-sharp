import { defineRule } from '@cmodjs/rulebook'
import { program } from '../rulebook-lib/taskpolicy.ts'

// GitHub closes the issue at the merge, before a release ships it, and a pushed commit's message can't change.
const closing = /\b(close[sd]?|fix(e[sd])?|resolve[sd]?)\s+#\d+/i

export default defineRule({
  description: "Don't write a closing keyword in a commit or a pull request.",
  message: 'Write `Refs #N`: the maintainer closes the issue once a release ships it.',
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        const { name, args } = program(command)
        const commits = name === 'git' && args.includes('commit')
        const opens = name === 'gh' && args[0] === 'pr' && ['create', 'edit'].includes(args[1] ?? '')
        if ((commits || opens) && closing.test(args.join(' '))) {
          context.report({ node: command })
        }
      },
    }
  },
})
