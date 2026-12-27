import { defineRule } from '@cmodjs/rulebook'

export default defineRule({
  description: "Don't start release.yml by hand.",
  message:
    'Run `sharp/bin/release <run id of master>`. It asks `board-check release` about the commit before anything changes, then starts release.yml on the branch of that commit.',
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        if (command.program !== 'gh') return
        const [group, verb] = command.args
        const run = group === 'workflow' && verb === 'run' && command.args.some((arg) => /(^|\/)release\.yml$|^Release$/.test(arg))
        const api = group === 'api' && command.args.some((arg) => /\/actions\/workflows\/release\.yml\/dispatches$/.test(arg))
        if (run || api) context.report({ node: command })
      },
    }
  },
})
