import { defineRule } from '@cmodjs/rulebook'
import { started } from '../rulebook-lib/taskpolicy.ts'

// Every verification loop ends within 5 minutes, since an agent can't debug a longer one (loop.md section 2). A script is
// one run, also when it chains several capped steps.
const LIMIT = 300

const seconds = (value: string): number | undefined => {
  const match = /^(\d+(?:\.\d+)?)([smh]?)$/.exec(value)
  return match ? Number(match[1]) * { '': 1, s: 1, m: 60, h: 3600 }[match[2] as '' | 's' | 'm' | 'h'] : undefined
}

const name = (path = ''): string => path.split('/').pop() ?? ''

// The argv `timeout` starts, and whether its limit is at most LIMIT; the parser sees `timeout` as the program.
const unbounded = (argv: readonly string[]): { rest: readonly string[]; bounded: boolean } => {
  if (name(argv[0]) !== 'timeout') return { rest: argv, bounded: false }
  let at = 1
  while (at < argv.length && argv[at]!.startsWith('-')) at += ['-s', '-k'].includes(argv[at]!) ? 2 : 1
  const limit = seconds(argv[at] ?? '')
  return { rest: argv.slice(at + 1), bounded: limit !== undefined && limit <= LIMIT }
}

const script = ([program = '', ...args]: readonly string[]): boolean =>
  /\.sh$/.test(program)
  || (['bash', 'zsh', 'sh'].includes(name(program)) && !args.includes('-n') && args.some((arg) => /\.sh$/.test(arg)))

export default defineRule({
  description: 'Run every script under a timeout of at most 5 minutes.',
  message: 'Run the script under `timeout 300`, and split a job that needs longer into commands that each end within 5 minutes.',
  files: ['@command'],
  create(context) {
    const commands: { bounded: boolean; runner?: number }[] = []
    return {
      Command(command) {
        // A command ssh runs on the test host is one string the parser never splits, so it is read as text.
        if (name(command.program) === 'ssh') {
          const remote = command.argv.join(' ')
          const limits = [...remote.matchAll(/\btimeout\s+(?:-[sk]\s+\S+\s+)*(\d+(?:\.\d+)?[smh]?)\b/g)]
          const runsScript = /(?:^|[;&|'"]\s*|\b(?:ba|z)?sh\s+)[^\s;&|'"]*\.sh\b/.test(remote)
            || /\b(?:python3?|perl|php)\s+(?:-\S+\s+)*[^\s;&|'"]*\.(?:py|pl|php)\b/.test(remote)
            || /\bvalgrind\b/.test(remote)
          const unbounded = runsScript && limits.length === 0
          if (unbounded || limits.some(([, value]) => (seconds(value!) ?? 0) > LIMIT)) context.report({ node: command })
        }
        const { rest, bounded } = unbounded(started(command.program, command.args, command.argv).argv)
        const inner = started(rest[0] ?? '', rest.slice(1), rest).argv
        commands.push({ bounded, runner: command.runner })
        if (bounded || !script(inner)) return
        let runner = command.runner
        while (runner !== undefined) {
          if (commands[runner]?.bounded) return
          runner = commands[runner]?.runner
        }
        context.report({ node: command })
      },
    }
  },
})
