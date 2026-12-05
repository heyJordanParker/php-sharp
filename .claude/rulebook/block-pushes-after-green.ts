import { defineRule } from '@cmodjs/rulebook'

// A push to a pull request whose head passed CI starts a whole new run and discards the green one, as a push removes a
// pull request from GitHub's merge queue. Of the 23 extra runs the 54 pull requests merged from 12-02 19:30Z to 12-03
// 19:30Z took, 13 replaced a green run that needed no change: 6 next cuts pushed onto the open pull request, 5 GitHub
// update-branch merges of one master commit and 2 merges of master with no conflict, 238.6 runner-minutes (#1608
// part 2). A pull request GitHub can't merge has a conflict, a red check its lane fixes, so its push passes. So does a
// head the queue's staging run failed alone, which queue.yml marks `<!-- queue: failed alone at <head> on <master> -->`
// and leaves out until its head moves: that green run can never land. #1740's image fix was refused on 12-04 18:1xZ
// after staging failed its head twice on a gcc error the pull request run doesn't build.
const BRANCH = /^(?:[^:]*:)?(?:refs\/heads\/)?((?:issue|blocking)\/[\w.-]+)$/

function greenAndMergeable(branch: string, folder: string): number | undefined {
  const view = Bun.spawnSync(
    ['gh', 'pr', 'view', branch, '--json', 'number,state,mergeable,statusCheckRollup,headRefOid,comments'],
    { cwd: folder, env: process.env, timeout: 20_000 },
  )
  if (view.exitCode !== 0) return undefined
  const pull = JSON.parse(view.stdout.toString()) as {
    number: number
    state: string
    mergeable: string
    headRefOid: string
    comments: { body: string }[]
    statusCheckRollup: { name?: string; context?: string; conclusion?: string; state?: string }[]
  }
  const passed = pull.statusCheckRollup.some(
    (check) => (check.name ?? check.context) === 'CI_PASSED' && (check.conclusion ?? check.state) === 'SUCCESS',
  )
  const failedInStaging = pull.comments.some((comment) =>
    comment.body.includes(`<!-- queue: failed alone at ${pull.headRefOid} on `),
  )
  return pull.state === 'OPEN' && pull.mergeable !== 'CONFLICTING' && passed && !failedInStaging
    ? pull.number
    : undefined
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
