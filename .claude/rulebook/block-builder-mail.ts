import { defineRule } from '@cmodjs/rulebook'
import { fromBuilder } from '../rulebook-lib/lanes.ts'

// /build step 5 and /board: a builder reports, asks and hands off only in its thread. On 12-18 the engine builder mailed its
// #531 progress to the maintainer instead of replying in its claimed thread 6649fe37-ar (retro 0ab74aa1-…-25, finding 3).
export default defineRule({
  description: "Don't mail another session as a PHP# builder.",
  message: 'Post it in your thread with `cmod board reply <thread id>`, then go back to the claimed work.',
  files: ['@command', '@send-message'],
  create(context) {
    if (!fromBuilder(context.call)) return {}
    if (context.filename.startsWith('@send-message')) {
      context.report({ node: context.sourceCode.ast })
      return {}
    }
    return {
      Command(command) {
        if (command.program === 'cmod' && command.args[0] === 'sessions' && command.args[1] === 'send') {
          context.report({ node: command })
        }
      },
    }
  },
})
