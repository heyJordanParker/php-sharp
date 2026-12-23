import { defineRule } from '@cmodjs/rulebook'
import { program } from '../rulebook-lib/taskpolicy.ts'

export default defineRule({
  description: "Don't force-push.",
  message:
    'A pushed commit is never rewritten. Push the rebuilt commits to a new branch, open its pull request, and close the old one.',
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        const run = program(command)
        if (run.name !== 'git') return
        const push = run.args.indexOf('push')
        if (push === -1) return
        const after = run.args.slice(push + 1)
        if (after.some((arg) => /^(-f|--force|--force-with-lease(=.*)?|--force-if-includes)$/.test(arg) || /^\+[^\s]/.test(arg))) {
          context.report({ node: command })
        }
      },
    }
  },
})
