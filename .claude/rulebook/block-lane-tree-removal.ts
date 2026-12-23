import { defineRule } from '@cmodjs/rulebook'

// A builder whose worktree is gone runs its next git in the main checkout and moves it off master. A lane's tree moves
// only to its lane's name.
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
