import { existsSync, statSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { defineRule } from '@cmodjs/rulebook'
import { fromBuilder } from '../rulebook-lib/lanes.ts'
import { program } from '../rulebook-lib/taskpolicy.ts'

// The main checkout runs every loop hook and stays on master (loop.md section 1 step 7), and a builder works in its own
// worktree (/implement). On 12-14 at 16:28Z the speed builder ran `git checkout blocking/2686`, `git reset` and
// `git checkout issue/2686` in the main checkout, and the hooks ran a 15:36Z branch's code until the orchestrator
// switched it back. A worktree's `.git` is a file, and only the main checkout's is a folder.
const MOVES = new Set(['checkout', 'switch', 'reset', 'restore', 'rebase', 'merge', 'pull', 'stash', 'cherry-pick', 'revert', 'commit', 'am'])

function subcommand(args: readonly string[], folder: string): { verb?: string; folder: string } {
  for (let index = 0; index < args.length; index++) {
    const arg = args[index]!
    if (arg === '-C') folder = resolve(folder, args[++index] ?? '.')
    else if (arg === '-c' || arg === '--git-dir' || arg === '--work-tree' || arg === '--namespace') index++
    else if (!arg.startsWith('-')) return { verb: arg, folder }
  }
  return { folder }
}

function inMainCheckout(folder: string): boolean {
  for (let at = folder; ; at = dirname(at)) {
    const git = `${at}/.git`
    if (existsSync(git)) return statSync(git).isDirectory()
    if (dirname(at) === at) return false
  }
}

export default defineRule({
  description: "Don't change the main checkout's branch or commits as a PHP# builder.",
  message: 'Work in your own worktree, `git worktree add worktrees/<issue> issue/<issue>`, and leave the main checkout on master.',
  files: ['@command'],
  // Only the commands this rule guards read state.md, so a broken setting refuses those and no others.
  matchConditions: [{ name: 'names-git', expression: (context) => /\bgit\b/.test(context.sourceCode.text) }],
  create(context) {
    if (!fromBuilder(context.call)) return {}
    return {
      Command(command) {
        const run = program(command)
        if (run.name !== 'git') return
        const { verb, folder } = subcommand(run.args, command.folder)
        if (verb && MOVES.has(verb) && inMainCheckout(folder)) context.report({ node: command })
      },
    }
  },
})
