import { defineRule } from '@cmodjs/rulebook'

// loop.md section 10 forbids every force push, and no rule checked it: on 12-15 at 10:5xZ the engine builder force-pushed
// issue/2699 from 812546f5a6c to c92a2ef450f to move PR #2830 off issue/2703's commits. A branch rebuilt on another
// base goes to a new branch and a new pull request, and the old one closes.
export default defineRule({
  description: "Don't force-push.",
  message:
    'A pushed commit is never rewritten. Push the rebuilt commits to a new branch, open its pull request, and close the old one.',
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        if (command.program !== 'git') return
        const push = command.args.indexOf('push')
        if (push === -1) return
        const after = command.args.slice(push + 1)
        if (after.some((arg) => /^(-f|--force|--force-with-lease(=.*)?|--force-if-includes)$/.test(arg) || /^\+[^\s]/.test(arg))) {
          context.report({ node: command })
        }
      },
    }
  },
})
