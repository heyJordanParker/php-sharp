import { defineRule } from '@cmodjs/rulebook'
import { fromBuilder } from '../rulebook-lib/lanes.ts'

// /implement, "Where you work": a builder deletes only through the Trash, so a wrong path costs a restore, never the work. On
// 11-30 the engine builder removed a merged worktree with `rm -r`, which the global delete rule allows inside
// ~/Developer, the folder every lane's worktrees live in.
export default defineRule({
  description: "Don't delete with rm as a PHP# builder.",
  message: 'Move it to the Trash with `trash <path>`, as /implement says under "Where you work".',
  files: ['@command'],
  // Only the commands this rule guards read state.md, so a broken setting refuses those and no others.
  matchConditions: [{ name: 'names-rm', expression: (context) => /\brm\b/.test(context.sourceCode.text) }],
  create(context) {
    if (!fromBuilder(context.call)) return {}
    return {
      Command(command) {
        if (command.program.split('/').pop() === 'rm') context.report({ node: command })
      },
    }
  },
})
