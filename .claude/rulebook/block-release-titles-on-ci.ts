import { defineRule } from '@cmodjs/rulebook'

// A `feat`, `fix` or `perf` pull request is a change users run, which needs a `## Changelog` for its release, and the
// COMPLETES check fails one without it. On 12-07 #2106, a change to sharp/bin/network, opened as `fix(ci): ...` and went
// back for its title after its run passed. A scope that names what no user runs means the type is wrong.
const titled = /(?:^|\s)--title[= ]\s*["']?(feat|fix|perf)\((ci|test|tests|docs|build|benchmark|bench|maintain)\)/

export default defineRule({
  description: "Don't title a change no user runs `feat`, `fix` or `perf`.",
  message: 'Title it `ci:`, `test:`, `docs:` or `build:`: a `feat`, `fix` or `perf` title is a change users run (/implement, "Commit and push").',
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        const opens = command.program === 'gh' && command.args[0] === 'pr' && ['create', 'edit'].includes(command.args[1])
        if (opens && titled.test(command.args.join(' '))) {
          context.report({ node: command })
        }
      },
    }
  },
})
