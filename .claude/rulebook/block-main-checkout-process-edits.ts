import { homedir } from 'node:os'
import { isAbsolute, relative, resolve } from 'node:path'
import { defineRule, type Shell } from '@cmodjs/rulebook'
import { MAIN_CHECKOUT } from '../rulebook-lib/private.ts'

// Every session's hooks, loop part and Skills load from the main checkout's .claude, so a process file there changes
// every lane the moment it is written. On 12-16 at 14:20Z the orchestrator rewrote intake_gate.py in place with a
// python script, the gate crashed on every Bash call of every lane until 14:22Z and again from 14:23Z, and the laws
// lane stopped building concurrency slice 2 to report it. A worktree's files change only its own tree until the pull
// request merges and the main checkout fast-forwards, as a GitHub Actions workflow runs only from the ref it is on.
const PROCESS = /^(\.claude\/(hooks|loop|skills|agents|rulebook|rulebook-lib)\/|\.claude\/settings\.json$|rulebook\.config\.ts$)/
const PATHS = /[~\w./-]*(\.claude\/[\w./-]+|rulebook\.config\.ts)/g
const SCRIPT_WRITES = /\.write\(|write_text\(|open\([^)]*['"][wa]\+?['"]/
const WRITERS = new Set(['tee', 'cp', 'mv', 'rm', 'touch', 'truncate'])

function live(path: string, folder: string): boolean {
  const named = relative(MAIN_CHECKOUT, resolve(folder, path.replace(/^~(?=\/)/, homedir())))
  return !named.startsWith('..') && !isAbsolute(named) && PROCESS.test(named)
}

export default defineRule({
  description: "Don't edit the loop's process files in the main checkout.",
  message:
    "Edit it in a worktree off origin/master and open a `chore:` pull request: every session's hooks run from the " +
    "main checkout's .claude, so an edit in progress there refuses or crashes every lane's calls.",
  files: ['.claude/**', 'rulebook.config.ts', '@command'],
  create(context) {
    const call = context.call
    const ast = context.sourceCode.ast as Partial<Shell>
    if (!ast.commands) {
      if (!call) return {}
      const path = typeof call.input.file_path === 'string' ? call.input.file_path : context.filename
      if (live(path, isAbsolute(path) ? '/' : context.root)) context.report({ node: context.sourceCode.ast })
      return {}
    }
    if ((ast.writes ?? []).some((path) => live(path, call?.cwd ?? process.cwd()))) context.report({ node: context.sourceCode.ast })
    const text = context.sourceCode.text
    return {
      Command(command) {
        const named = (words: readonly string[]) => words.some((word) => live(word, command.folder))
        const scripted = ['python', 'python3', 'perl'].includes(command.program) && SCRIPT_WRITES.test(text)
        if (scripted && named(text.match(PATHS) ?? [])) context.report({ node: command })
        const inPlace = command.program === 'sed' && command.args.some((arg) => arg.startsWith('-i'))
        if ((inPlace || WRITERS.has(command.program)) && named(command.program === 'cp' ? command.args.slice(-1) : command.args)) {
          context.report({ node: command })
        }
      },
    }
  },
})
