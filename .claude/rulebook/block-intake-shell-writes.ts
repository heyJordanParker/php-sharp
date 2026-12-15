import { homedir } from 'node:os'
import { defineRule } from '@cmodjs/rulebook'
import { setting } from '../rulebook-lib/private.ts'

// The intake gate runs on Edit and Write, and checks one entry in progress and every box before a brief. A script that
// writes intake.md skips it: on 11-24 the maintainer added entries with python and sed, and a second entry in progress
// went in unchecked. A command that changes into the loop's folder names only `intake.md`: on 12-13 a python script
// run after a `cd` there rewrote a ruling box the rule never saw.
export default defineRule({
  description: "Don't write the intake file from a shell command.",
  message: 'Change $SHARP_LOOP/intake.md with Edit or Write, so the intake gate checks the change.',
  files: ['@command'],
  // Only a command that names intake.md reads the loop's setting, so a broken setting refuses those commands and no others.
  matchConditions: [{ name: 'names-intake', expression: (context) => context.sourceCode.text.includes('intake.md') }],
  create(context) {
    const loop = setting('SHARP_LOOP')
    const names = [loop, loop.replace(homedir(), '~'), '$SHARP_LOOP', '${SHARP_LOOP}']
    const intake = (text: string) => text.includes('intake.md') && names.some((name) => text.includes(name))
    const shell = context.sourceCode.ast as { writes?: string[] }
    if ((shell.writes ?? []).some(intake)) context.report({ node: context.sourceCode.ast })
    return {
      Command(command) {
        if (!intake(context.sourceCode.text)) return
        const scripted = ['python', 'python3', 'perl'].includes(command.program)
        const inPlace = command.program === 'sed' && command.args.some((arg) => arg.startsWith('-i'))
        if (scripted || inPlace || command.program === 'tee') context.report({ node: command })
      },
    }
  },
})
