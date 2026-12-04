import { defineRule } from '@cmodjs/rulebook'

// A push to a pull request whose head passed CI starts a whole new run and discards the green one, as a push removes a
// pull request from GitHub's merge queue. Of the 23 extra runs the 54 pull requests merged from 12-02 19:30Z to 12-03
// 19:30Z took, 13 replaced a green run that needed no change: 6 next cuts pushed onto the open pull request, 5 GitHub
// update-branch merges of one master commit and 2 merges of master with no conflict, 238.6 runner-minutes (#1608
// part 2). A pull request GitHub can't merge has a conflict, a red check its lane fixes, so its push passes.
const BRANCH = /^(?:[^:]*:)?(?:refs\/heads\/)?((?:issue|blocking)\/[\w.-]+)$/

function greenAndMergeable(branch: string, folder: string): number | undefined {
  const view = Bun.spawnSync(
    ['gh', 'pr', 'view', branch, '--json', 'number,state,mergeable,statusCheckRollup'],
    { cwd: folder, env: process.env, timeout: 20_000 },
  )
  if (view.exitCode !== 0) return undefined
  const pull = JSON.parse(view.stdout.toString()) as {
    number: number
    state: string
    mergeable: string
    statusCheckRollup: { name?: string; context?: string; conclusion?: string; state?: string }[]
  }
  const passed = pull.statusCheckRollup.some(
    (check) => (check.name ?? check.context) === 'CI_PASSED' && (check.conclusion ?? check.state) === 'SUCCESS',
  )
  return pull.state === 'OPEN' && pull.mergeable !== 'CONFLICTING' && passed ? pull.number : undefined
}

export default defineRule({
  description: "Don't push to a pull request whose head passed CI.",
  message:
    'Its head passed CI, so this push would start a new run and discard the green one. A next cut waits for this pull request to merge, and a merge of master waits for a conflict GitHub reports.',
  files: ['@command'],
  create(context) {
    const folder = context.call?.cwd ?? process.cwd()
    return {
      Command(command) {
        let branch: string | undefined
        if (command.program === 'git' && command.args.includes('push')) {
          branch = command.args
            .slice(command.args.indexOf('push') + 1)
            .map((arg) => BRANCH.exec(arg)?.[1])
            .find((each) => each !== undefined)
        }
        if (command.program === 'gh' && command.args[0] === 'pr' && command.args[1] === 'update-branch') {
          branch = command.args[2]
        }
        if (branch !== undefined && greenAndMergeable(branch, command.folder ?? folder) !== undefined) {
          context.report({ node: command })
        }
      },
    }
  },
})
