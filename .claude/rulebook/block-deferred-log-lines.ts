import { defineRule } from '@cmodjs/rulebook'

// A tick acts on what it finds, and log.md records the action.
export default defineRule({
  description: "Don't log a deferral to a later tick.",
  message: 'Do the work this tick and log what changed. A wait on a builder or a run names the issue or run it waits on.',
  files: ['@command'],
  create(context) {
    const { text } = context.sourceCode
    if (text.includes('orchestrate/php-sharp/log.md') && /next tick|later tick|\bwatched\b/i.test(text)) {
      context.report({ node: context.sourceCode.ast })
    }
    return {}
  },
})
