import { defineRule } from '@cmodjs/rulebook'

// A lane's pull request refers to its issue, and the maintainer closes the issue once a release ships it. On 12-03
// #1582's body and #1585's commit said `Closes #N`, so a merge would have closed #1571 before its release and #938 with
// 459 of its tests left; a pushed commit's message can't change, so #1585 had to be made again on a new branch.
export default defineRule({
  description: "Don't write a closing keyword in a commit or a pull request.",
  message: 'Write `Refs #N`: the maintainer closes the issue once a release ships it.',
  files: ['@command'],
  create(context) {
    const { text } = context.sourceCode
    if (
      /\bgit\b[^\n]*\bcommit\b|\bgh\s+pr\s+(create|edit)\b/.test(text) &&
      /\b(close[sd]?|fix(e[sd])?|resolve[sd]?)\s+#\d+/i.test(text)
    ) {
      context.report({ node: context.sourceCode.ast })
    }
    return {}
  },
})
