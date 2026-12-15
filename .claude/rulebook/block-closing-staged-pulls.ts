import { defineRule } from '@cmodjs/rulebook'

// closed-pull-request.yml cancels every staging run whose batch merges a pull request closed unmerged, so a close while
// staging tests it cancels every other pull request of that batch: on 12-14 at 16:34Z closing #2714, whose commit had
// moved into #2743, cancelled staging run 49330514161 with #2737, #2741, #2716 and #2712 in it after 28 minutes.
function staged(number: string): boolean {
  const compare = Bun.spawnSync(
    ['gh', 'api', 'repos/{owner}/{repo}/compare/master...staging', '--jq', '.commits[].commit.message'],
    { cwd: import.meta.dir, env: process.env, timeout: 20_000 },
  )
  return compare.stdout.toString().split('\n').some((line) => line.startsWith(`Merge pull request #${number} from `))
}

export default defineRule({
  description: "Don't close a pull request a staging batch is testing.",
  message: 'Staging is testing this pull request, and closing it cancels the whole batch. Close it once that run ends.',
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        if (command.program !== 'gh' || command.args[0] !== 'pr' || command.args[1] !== 'close') return
        const number = command.args.slice(2).find((arg) => /^\d+$/.test(arg))
        if (number !== undefined && staged(number)) context.report({ node: command })
      },
    }
  },
})
