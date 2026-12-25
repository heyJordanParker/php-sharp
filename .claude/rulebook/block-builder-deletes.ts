import { defineRule } from '@cmodjs/rulebook'
import { fromBuilder } from '../rulebook-lib/lanes.ts'

const SCRATCH = /^(?:\/private)?\/tmp\/(?!.*\.\.)[^*?$`{}[\]~]*[^*?$`{}[\]~/.]\/?$/

// /implement, "Where you work": a builder deletes its own scratch in /tmp outright, which frees the disk, and everything
// else only through the Trash, so a wrong path costs a restore, never the work.
// The global delete rule allows `rm` inside ~/Developer, the folder every lane's worktrees live in.
export default defineRule({
  description: "Don't delete with rm outside /tmp as a PHP# builder.",
  message:
    'Delete your own files in /tmp with `rm -r <literal path>`. Move any other to the Trash with `trash <path>`, as /implement says under "Where you work".',
  files: ['@command'],
  // Only the commands this rule guards read state.md, so a broken setting refuses those and no others.
  matchConditions: [{ name: 'names-rm', expression: (context) => /\brm\b/.test(context.sourceCode.text) }],
  create(context) {
    if (!fromBuilder(context.call)) return {}
    return {
      Command(command) {
        if (command.program.split('/').pop() !== 'rm') return
        const paths = command.args.filter((arg) => !arg.startsWith('-'))
        if (paths.length === 0 || !paths.every((path) => SCRATCH.test(path))) context.report({ node: command })
      },
    }
  },
})
