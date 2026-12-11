import { homedir } from 'node:os'
import { defineRule } from '@cmodjs/rulebook'

const CONSUMER = `${homedir()}/Developer/${['creator', 'income', 'blueprint'].join('-')}`
const FROZEN = '/private/tmp/sharp-bench/'

export default defineRule({
  description: "Don't read the consumer project's files.",
  message:
    "The consumer's code is never read: its feedback comes from its agent. The one command that reaches it is the maintainer's rsync of a frozen copy into /private/tmp/sharp-bench/.",
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        const words = [command.program, ...command.args].join(' ')
        // A frozen copy is the consumer's code too, so it is only copied or deleted: on 12-11 an `ls -d` of a new copy,
        // which tracer turned into a listing with the nearest docs file, printed the consumer's Claude.md.
        if (words.includes(FROZEN)) {
          if (command.program !== 'rsync' && command.program !== 'rm') context.report({ node: command })
          return
        }
        if (!words.includes(CONSUMER)) return
        const freezing = command.program === 'rsync' && command.args.some((arg) => arg.startsWith(FROZEN))
        if (!freezing) context.report({ node: command })
      },
    }
  },
})
