import { defineRule } from '@cmodjs/rulebook'
import { setting } from '../rulebook-lib/private.ts'

// A reload of a builder's plugins stops the turn it is in: on 12-14 at 11:03Z a reload left the engine lane idle for
// 17 to 26 minutes mid-turn (process review 12-14, P7). `maintain_tick.py lanes` prints the minutes since each
// builder's transcript last changed, so a builder changed in the last 3 minutes is working.
const BUILDERS = /^- (?:engine|laws|speed): agent ([0-9a-f]{8})/gm

function working(session: string, folder: string): boolean {
  const call = Bun.spawnSync(['python3', `${folder}/.claude/hooks/maintain_tick.py`, 'lanes'], { env: process.env, timeout: 60_000 })
  const row = call.stdout.toString().split('\n').find((line) => line.includes(session))
  const idle = / idle (\d+) min/.exec(row ?? '')
  return idle !== null && Number(idle[1]) < 3
}

export default defineRule({
  description: "Don't reload a working builder's plugins.",
  message: 'This builder is mid-turn, and a reload stops that turn. Reload it once `maintain_tick.py lanes` shows it idle.',
  files: ['@command'],
  // Only a plugin reload reads the loop's state, so a broken setting refuses reloads and no other command.
  matchConditions: [{ name: 'names-reload', expression: (context) => context.sourceCode.text.includes('reload-plugins') }],
  create(context) {
    const folder = `${import.meta.dir}/../..`
    const state = Bun.spawnSync(["cat", `${setting("SHARP_LOOP")}/state.md`]).stdout.toString()
    const builders = [...state.matchAll(BUILDERS)].map((found) => found[1])
    return {
      Command(command) {
        if (command.program !== 'cmod' || command.args[0] !== 'sessions' || !command.args.includes('reload-plugins')) return
        const session = builders.find((id) => command.args.some((arg) => arg.startsWith(id)))
        if (session !== undefined && working(session, folder)) context.report({ node: command })
      },
    }
  },
})
