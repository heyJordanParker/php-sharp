import { defineRule } from '@cmodjs/rulebook'

// A tick acts on what it finds, and log.md records the action. On 12-03 the log took "design at the next tick" twice for
// #1555 and "next engine batch designed next tick" while the engine lane sat idle, and "one run, watched" for a step that
// took twice its time (retro 06:2x-10:2x): each line deferred work SKILL.md section 1 step 7 has done that tick.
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
