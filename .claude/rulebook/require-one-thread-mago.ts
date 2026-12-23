import { defineRule } from '@cmodjs/rulebook'
import { runs } from '../rulebook-lib/taskpolicy.ts'

// A lane runs a mago copy named for its build, such as mago-v055, as often as one named mago. Cargo names the mago crate's
// test binary mago-<16 hex digits>, which runs libtest, takes --test-threads and no --threads.
const MAGO = /(^|\/)mago(-[\w.-]+)?$/
const TEST_BINARY = /(^|\/)mago-[0-9a-f]{16}$/
const ASKS = new Set(['--version', '--help', '-h', '-V'])

export default defineRule({
  description: 'Name the worker threads every mago run uses.',
  message: 'Pass `--threads 1` to mago: a measurement counts instructions and heartbeats, which one thread keeps exact, and the shared machine keeps its other cores. Pass a larger count only to measure a cost that exists only across threads.',
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        const [path = '', ...args] = runs(command.program, command.args, command.argv)
        if (!MAGO.test(path) || TEST_BINARY.test(path)) return
        const names = args.some((arg) => arg === '--threads' || arg.startsWith('--threads=') || ASKS.has(arg))
        if (!names) context.report({ node: command })
      },
    }
  },
})
