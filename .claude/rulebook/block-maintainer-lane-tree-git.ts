import { defineRule } from '@cmodjs/rulebook'
import { fromBuilder } from '../rulebook-lib/lanes.ts'
import { program } from '../rulebook-lib/taskpolicy.ts'

// Each lane's tree is its builder's alone (implement/references/test-host.md). On 12-03 at 20:02Z the maintainer ran
// `git switch` in the CI lane's tree as its builder started a batch there, and the builder spent its first minutes
// undoing the half-done switch (retro 22:2xZ, finding 4). A builder runs as its session's main agent, whose tool calls
// report no agent type, so the rule knows a builder by its session, as rulebook-lib/lanes.ts says.
const LANE_TREE = /\/lanes\/(engine|laws|ci|speed|bugs)\/tree\b/
const GIT_WRITE = /\bgit\b[^;&|]*\b(switch|checkout|reset|restore|clean|stash|merge|pull|rebase|commit|add)\b/

export default defineRule({
  description: "Don't change a lane's tree with git outside its builder.",
  message: "A lane's tree is its builder's: brief the change, or read it with git show and git log.",
  files: ['@command'],
  // Only the commands this rule guards read state.md, so a broken setting refuses those and no others.
  matchConditions: [{ name: 'names-git-or-ssh', expression: (context) => /\b(git|ssh)\b/.test(context.sourceCode.text) }],
  create(context) {
    if (fromBuilder(context.call)) return {}
    return {
      Command(command) {
        const { name } = program(command)
        if (name !== 'ssh' && name !== 'git') return
        const text = `${command.folder ?? ''} ${command.argv.join(' ')}`
        if (LANE_TREE.test(text) && GIT_WRITE.test(text)) context.report({ node: command })
      },
    }
  },
})
