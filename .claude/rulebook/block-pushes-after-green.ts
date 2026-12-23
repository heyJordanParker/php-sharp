import { defineRule } from '@cmodjs/rulebook'
import { program } from '../rulebook-lib/taskpolicy.ts'

// A push to a pull request whose head passed CI starts a whole new run and discards the green one, as a push removes a
// pull request from GitHub's merge queue. A pull request GitHub can't merge has a conflict its lane fixes, so its push
// passes. So does a head the queue's staging run failed alone, which queue.yml marks
// `<!-- queue: failed alone at <head> on <master> -->` and leaves out until its head moves: that green run can never land.
// A head whose tree is the tree that staging run tested failed too, though its sha differs.
const BRANCH = /^(?:[^:]*:)?(?:refs\/heads\/)?((?:issue|blocking)\/[\w.-]+)$/
const FAILED_RUN = /actions\/runs\/(\d+) failed with only this pull request in its batch/

function api(path: string, jq: string, folder: string): string {
  const call = Bun.spawnSync(['gh', 'api', path, '--jq', jq], { cwd: folder, env: process.env, timeout: 20_000 })
  return call.exitCode === 0 ? call.stdout.toString().trim() : ''
}

function treeFailedInStaging(head: string, comments: { body: string }[], folder: string): boolean {
  const tree = api(`repos/{owner}/{repo}/commits/${head}`, '.commit.tree.sha', folder)
  return comments.some((comment) => {
    const run = FAILED_RUN.exec(comment.body)?.[1]
    if (run === undefined || tree === '') return false
    const tested = api(`repos/{owner}/{repo}/actions/runs/${run}`, '.head_sha', folder)
    return tested !== '' && api(`repos/{owner}/{repo}/commits/${tested}`, '.commit.tree.sha', folder) === tree
  })
}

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
    statusCheckRollup: { name?: string; context?: string; conclusion?: string; state?: string; completedAt?: string }[]
  }
  // The head's newest CI_PASSED decides, as GitHub's merge gate reads it, because a head can also
  // hold another pull request's older run on the same commit.
  const newest = pull.statusCheckRollup
    .filter((check) => (check.name ?? check.context) === 'CI_PASSED')
    .sort((a, b) => (b.completedAt ?? '').localeCompare(a.completedAt ?? ''))[0]
  // Any other check whose newest run on the head failed blocks the merge too, such as SPEC_GUARD, a workflow of
  // its own.
  const newestOf = new Map<string, (typeof pull.statusCheckRollup)[number]>()
  for (const check of pull.statusCheckRollup) {
    const name = check.name ?? check.context ?? ''
    const kept = newestOf.get(name)
    if (!kept || (check.completedAt ?? '') > (kept.completedAt ?? '')) newestOf.set(name, check)
  }
  const anyFailed = [...newestOf.values()].some((check) => (check.conclusion ?? check.state) === 'FAILURE')
  const passed = (newest?.conclusion ?? newest?.state) === 'SUCCESS' && !anyFailed
  const failedInStaging =
    pull.comments.some((comment) => comment.body.includes(`<!-- queue: failed alone at ${pull.headRefOid} on `)) ||
    (passed && treeFailedInStaging(pull.headRefOid, pull.comments, folder))
  // A pull request the maintainer closed unmerged is refused too.
  return pull.state !== 'MERGED' && pull.mergeable !== 'CONFLICTING' && passed && !failedInStaging
    ? pull.number
    : undefined
}

export default defineRule({
  description: "Don't push to a pull request whose head passed CI and can still land.",
  message:
    'Its head passed CI and can still land, so this push would start a new run and discard the green one. A next cut waits for this pull request to merge, and a merge of master waits for a conflict GitHub reports. A head that staging failed alone takes the push: push the fix to this pull request, never a new one.',
  files: ['@command'],
  create(context) {
    const folder = context.call?.cwd ?? process.cwd()
    return {
      Command(command) {
        let branch: string | undefined
        const { name, args } = program(command)
        if (name === 'git' && args.includes('push')) {
          branch = args
            .slice(args.indexOf('push') + 1)
            .map((arg) => BRANCH.exec(arg)?.[1])
            .find((each) => each !== undefined)
        }
        if (name === 'gh' && args[0] === 'pr' && args[1] === 'update-branch') {
          branch = args[2]
        }
        if (branch !== undefined && greenAndMergeable(branch, command.folder ?? folder) !== undefined) {
          context.report({ node: command })
        }
      },
    }
  },
})
