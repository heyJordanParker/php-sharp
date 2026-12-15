import { defineRule } from '@cmodjs/rulebook'

// GitHub turns auto-merge off when a pull request closes, so a reopen turns it on again in the same command: on 12-15 at
// 09:25Z #2830 was closed and reopened to start its missing run, and sat without auto-merge until 09:30Z (retro 10:51Z,
// finding 3).
export default defineRule({
  description: "Don't turn off a pull request's auto-merge.",
  message:
    'Every stack pull request keeps auto-merge, so the stack lands the moment its top run passes. A commit that fails a check or needs a measurement is reverted on top of the stack by its lane (loop.md section 8). A reopen turns auto-merge off, so `gh pr reopen <n>` is followed in the same command by `&& gh pr merge <n> --auto --merge`.',
  files: ['@command'],
  create(context) {
    const text = context.sourceCode.text
    return {
      Command(command) {
        if (command.program !== 'gh') return
        const [group, verb] = command.args
        const disable = group === 'pr' && verb === 'merge' && command.args.includes('--disable-auto')
        const api = group === 'api' && command.args.some((arg) => /disablePullRequestAutoMerge/.test(arg))
        if (disable || api) context.report({ node: command })
        const number = group === 'pr' && verb === 'reopen' ? command.args.slice(2).find((arg) => /^\d+$/.test(arg)) : undefined
        if (number !== undefined && !new RegExp(`\\bgh pr merge ${number}\\b[^\\n;&|]*--auto\\b`).test(text)) {
          context.report({ node: command })
        }
      },
    }
  },
})
