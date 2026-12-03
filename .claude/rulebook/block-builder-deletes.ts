import { defineRule } from '@cmodjs/rulebook'

// /implement step 4: a builder deletes only through the Trash, so a wrong path costs a restore, never the work. On
// 11-30 the engine builder removed a merged worktree with `rm -r`, which the global delete rule allows inside
// ~/Developer, the folder every lane's worktrees live in.
export default defineRule({
  description: "Don't delete with rm as a PHP# builder.",
  message: 'Move it to the Trash with `trash <path>`, as /implement step 4 says.',
  files: ['@command'],
  create(context) {
    if (context.call?.agentType !== 'php-sharp-builder' && process.env.CLAUDE_CODE_AGENT !== 'php-sharp-builder') return {}
    return {
      Command(command) {
        if (command.program.split('/').pop() === 'rm') context.report({ node: command })
      },
    }
  },
})
