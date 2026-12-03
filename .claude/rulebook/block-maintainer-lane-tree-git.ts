import { defineRule } from '@cmodjs/rulebook'

// Each lane's tree is its builder's alone (implement/references/studio.md). On 12-03 at 20:02Z the maintainer ran
// `git switch` in the CI lane's tree as its builder started a batch there, and the builder spent its first minutes
// undoing the half-done switch (retro 22:2xZ, finding 4).
const LANE_TREE = /\/lanes\/(engine|laws|ci|speed)\/tree\b/
const GIT_WRITE = /\bgit\b[^;&|]*\b(switch|checkout|reset|restore|clean|stash|merge|pull|rebase|commit|add)\b/

export default defineRule({
  description: "Don't change a lane's tree with git outside its builder.",
  message: "A lane's tree is its builder's: brief the change, or read it with git show and git log.",
  files: ['@command'],
  create(context) {
    if (context.call?.agentType === 'php-sharp-builder') return {}
    return {
      Command(command) {
        const program = command.program.split('/').pop()
        if (program !== 'ssh' && program !== 'git') return
        const text = command.argv.join(' ')
        if (LANE_TREE.test(text) && GIT_WRITE.test(text)) context.report({ node: command })
      },
    }
  },
})
