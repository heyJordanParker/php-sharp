import { defineRule } from '@cmodjs/rulebook'

// Each lane's worktree and builder are fixed (the language owner, 12-16 23:2xZ: "our worktrees and agents are fixed.
// They don't change or get deleted. Ever."). At 22:38Z that day the maintainer removed the speed lane's worktrees/2851,
// and the builder's next git ran in the main checkout and moved it off master. Only a process change's own tree,
// worktrees/chore-<name>, is removed or moved.
const LANE_TREE = /(?:^|\/)worktrees\/(?!chore-)[^/\s]+\/?$/

export default defineRule({
  description: "Don't remove or move a lane's worktree.",
  message: "Each lane's worktree is fixed. Only a process change's own worktrees/chore-<name> is removed once merged.",
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        const words = command.argv
        const at = words.indexOf('worktree')
        if (at < 0 || !['remove', 'move'].includes(words[at + 1] ?? '')) return
        if (words.slice(at + 2).some((word) => LANE_TREE.test(word))) context.report({ node: command })
      },
    }
  },
})
