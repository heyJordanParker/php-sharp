import { defineRule } from '@cmodjs/rulebook'

// Each lane's worktree and builder are fixed (the language owner, 12-16 23:2xZ: "our worktrees and agents are fixed.
// They don't change or get deleted. Ever."). At 22:38Z that day the maintainer removed the speed lane's worktrees/2851,
// and the builder's next git ran in the main checkout and moved it off master. Only a process change's own tree,
// worktrees/chore-<name>, is removed or moved. A lane's tree moves only to its lane's name, the layout the language
// owner approved on 12-22 ("sure that's all fine; get it done").
const NAMED_TREE = /(?:^|\/)worktrees\/(?:engine|laws|speed|bugs)\/?$/
const LANE_TREE = /(?:^|\/)worktrees\/(?!chore-)[^/\s]+\/?$/

export default defineRule({
  description: "Don't remove or move a lane's worktree.",
  message: "Each lane's worktree is fixed, at worktrees/engine, worktrees/laws, worktrees/speed or worktrees/bugs. Only a process change's own worktrees/chore-<name> is removed once merged.",
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        const words = command.argv
        const at = words.indexOf('worktree')
        if (at < 0 || !['remove', 'move'].includes(words[at + 1] ?? '')) return
        if (words[at + 1] === 'move' && NAMED_TREE.test(words.at(-1) ?? '')) return
        if (words.slice(at + 2).some((word) => LANE_TREE.test(word))) context.report({ node: command })
      },
    }
  },
})
