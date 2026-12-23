import { defineRule } from '@cmodjs/rulebook'

const AFTER_RELEASE = /\bon the published release\b/i

export default defineRule({
  description: "Don't plan a check on the published release.",
  message:
    'A developer already runs a published release, so a check there finds a fault too late. Run it before the push to ' +
    '`master`, on the `sharp` its CI run built, and check a production project on a test copy of its setup.',
  files: ['docs/designs/**/*.md', 'docs/plans/**/*.md'],
  create(context) {
    let inDoneWhen = false
    context.sourceCode.lines.forEach((line, at) => {
      if (/^#+ /.test(line)) inDoneWhen = false
      if (/^(#+ |\*\*)Done when/i.test(line)) inDoneWhen = true
      if (inDoneWhen && AFTER_RELEASE.test(line)) context.report({ loc: { start: { line: at + 1, column: 0 } } })
    })
    return {}
  },
})
