import { defineRule } from '@cmodjs/rulebook'

// A lane's pull request refers to its issue, and the maintainer closes the issue once a release ships it. On 12-03
// #1582's body and #1585's commit wrote a closing keyword, so a merge would have ended issue 1571 before its release
// and issue 938 with 459 of its tests left; a pushed commit's message can't change, so #1585 had to be made again.
const closing = /\b(close[sd]?|fix(e[sd])?|resolve[sd]?)\s+#\d+/i

export default defineRule({
  description: "Don't write a closing keyword in a commit or a pull request.",
  message: 'Write `Refs #N`: the maintainer closes the issue once a release ships it.',
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        const commits = command.program === 'git' && command.args.includes('commit')
        const opens = command.program === 'gh' && command.args[0] === 'pr' && ['create', 'edit'].includes(command.args[1])
        if ((commits || opens) && closing.test(command.args.join(' '))) {
          context.report({ node: command })
        }
      },
    }
  },
})
