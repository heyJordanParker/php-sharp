import { defineRule } from '@cmodjs/rulebook'

export default defineRule({
  description: 'Watch a CI run with gh run watch --interval 30 or slower.',
  message:
    "gh run watch polls GitHub's Actions API every 3 s by default, and four such watches at once exhausted the account's Actions API limit on 12-20 at 02:47Z, so every watch posted a false end. Pass --interval 30, as /board's CI line does.",
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        if (command.program !== 'gh' || command.args[0] !== 'run' || command.args[1] !== 'watch') return
        const at = command.args.findIndex((arg) => arg === '--interval' || arg === '-i' || arg.startsWith('--interval='))
        const value = at < 0 ? undefined : command.args[at].includes('=') ? command.args[at].split('=')[1] : command.args[at + 1]
        if (!(Number(value) >= 30)) context.report({ node: command })
      },
    }
  },
})
