import { existsSync, readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { defineRule } from '@cmodjs/rulebook'
import { setting } from '../rulebook-lib/private.ts'
import { program } from '../rulebook-lib/taskpolicy.ts'

// A push whose commits CI refuses costs a whole run. So a push of Rust under sharp/mago waits for a Clippy run, and a push
// of docs/spec.md for a `sharp/bin/spec` run, each since the branch's newest commit, read from the session's record
// tool_record.py keeps. The Clippy run needs the test host: the MacBook's linker refuses the proc-macro dylibs cargo
// builds there ("mis-aligned LINKEDIT string pool"). While monitor.sh's host.down says the test host refuses ssh, only the
// pull request's MAGO_CHECKS can run it, so the Rust check waits for none. A commit whose PHP# run passed was checked by
// CI itself, so it needs no local rerun.
const CHECKS: { changed: RegExp; ran: RegExp; name: string; host?: true }[] = [
  { changed: /^sharp\/mago\/.*\.rs$/m, ran: /\bsharp\/bin\/build-mago\b(?![^\n]*--(?:bin|engine|test-run|profiling)\b)/, name: 'the lint CI runs (`sharp/bin/build-mago`, or `--crate <package>`)', host: true },
  { changed: /^docs\/spec\.md$/m, ran: /\bsharp\/bin\/spec\b/, name: '`php sharp/bin/spec --base origin/master`' },
]

function git(folder: string, ...args: string[]): string {
  const run = Bun.spawnSync(['git', '-C', folder, ...args], { env: process.env, timeout: 20_000 })
  return run.exitCode === 0 ? run.stdout.toString() : ''
}

// A push that only deletes refs, by `--delete` or by `:<ref>`, sends no commit, so there is nothing to check.
function onlyDeletes(args: string[]): boolean {
  if (args.includes('--delete') || args.includes('-d')) return true
  const refs = args.filter((arg) => !arg.startsWith('-')).slice(1)
  return refs.length > 0 && refs.every((ref) => ref.startsWith(':'))
}

function passedInCi(sha: string): boolean {
  const run = Bun.spawnSync(
    ['gh', 'run', 'list', '--repo', 'heyJordanParker/php-sharp', '--workflow', 'PHP#', '--commit', sha, '--status', 'success', '--json', 'databaseId', '--jq', 'length'],
    { env: process.env, timeout: 10_000 },
  )
  return run.exitCode === 0 && Number(run.stdout.toString().trim()) > 0
}

export default defineRule({
  description: 'Push Rust or spec changes only after their check ran on the newest commit.',
  message: 'Run the check this push needs on its newest commit first:',
  files: ['@command'],
  create(context) {
    const session = context.call?.session
    const records = `${homedir()}/.local/state/php-sharp/tool-calls/${session}.jsonl`
    if (!session || !existsSync(records)) return {}
    return {
      Command(command) {
        const { name, args } = program(command)
        if (name !== 'git' || args[0] !== 'push') return
        if (onlyDeletes(args.slice(1))) return
        const folder = command.folder ?? context.call?.cwd ?? ''
        if (!folder || !git(folder, 'remote', 'get-url', 'origin').includes('php-sharp')) return
        const [source, destination] = (args.slice(1).find((arg) => arg.indexOf(':') > 0) ?? 'HEAD:master').split(':')
        const sha = git(folder, 'rev-parse', '--verify', `${source}^{commit}`).trim()
        if (!sha || passedInCi(sha)) return
        const target = destination.replace(/^refs\/heads\//, '')
        const base = git(folder, 'rev-parse', '--verify', `origin/${target}^{commit}`).trim() ? `origin/${target}` : 'origin/master'
        const changed = git(folder, 'diff', '--name-only', `${base}...${sha}`)
        const since = Date.parse(git(folder, 'log', '-1', '--format=%cI', sha).trim())
        if (Number.isNaN(since)) return
        const ran = readFileSync(records, 'utf8')
          .split('\n')
          .filter((line) => line.trim() !== '')
          .map((line) => JSON.parse(line) as { at: string; name: string; isError?: boolean; input?: { command?: string } })
          .filter((call) => call.name === 'Bash' && !call.isError && Date.parse(call.at) >= since)
          .map((call) => call.input?.command ?? '')
          .join('\n')
        const hostDown = existsSync(`${setting("SHARP_LOOP")}/host.down`)
        const missing = CHECKS.filter((check) => !(check.host && hostDown) && check.changed.test(changed) && !check.ran.test(ran))
        if (missing.length > 0) context.report({ node: command, message: `Run ${missing.map((check) => check.name).join(' and ')} on this commit before the push.` })
      },
    }
  },
})
