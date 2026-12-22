import { defineRule } from '@cmodjs/rulebook'
import { fromBuilder } from '../rulebook-lib/lanes.ts'

// A build that stops on `error[E0463]: can't find crate` leaves its only record in the target's `deps` and
// `.fingerprint` folders, which no run has reproduced since (#1986). On 12-07 a lane trashed the fingerprints to build
// on, and the record went again (retro 18:3xZ, then 22:3xZ finding 4: the implement reference sentence of 1448f210eb2 held no check).
// So a builder never moves or deletes one: it reports the failure with `ls -l` of both, and `cargo clean -p <crate>` or a
// fresh target folder is the maintainer's call in the thread.
const MOVE = /\b(trash|mv|rm)\b[^;&|]*\/mago\/[^\s;&|]*\/(\.fingerprint|deps)\b/

export default defineRule({
  description: "Don't move or delete a mago target's deps or .fingerprint files as a PHP# builder.",
  message: "Report the build's failure with `ls -l` of the target's deps/lib<crate>-* and .fingerprint/<crate>-*, as test-host.md says, and wait for the ruling in your thread.",
  files: ['@command'],
  // Only the commands this rule guards read state.md, so a broken setting refuses those and no others.
  matchConditions: [{ name: 'names-target', expression: (context) => /\b(trash|mv|rm|ssh)\b/.test(context.sourceCode.text) }],
  create(context) {
    if (!fromBuilder(context.call)) return {}
    return {
      Command(command) {
        if (!['trash', 'mv', 'rm', 'ssh'].includes(command.program.split('/').pop() ?? '')) return
        if (MOVE.test(`${command.program} ${command.argv.join(' ')}`)) context.report({ node: command })
      },
    }
  },
})
