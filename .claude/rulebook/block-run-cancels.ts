import { defineRule } from '@cmodjs/rulebook'

const CANCEL_ENDPOINT = /actions\/runs\/\d+\/(force-)?cancel(\/|$)/

// A builder never cancels a run: a run is superseded by the concurrency groups `sharp.yml` defines, and a run with a
// failed job runs on to report every failure. The maintainer may cancel a run hung past its job's time limit, which
// holds every landing behind it.
export default defineRule({
  description: "Don't cancel a CI run as a builder.",
  message:
    'A builder never cancels a run: the concurrency group replaces the older run of a land branch or a pull request, and a red run goes on to report every failure. Report a run hung past its time limit to the maintainer.',
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        if (!context.call?.agentType) return
        if (command.program !== 'gh') return
        if (command.args[0] === 'run' && command.args[1] === 'cancel') context.report({ node: command })
        if (command.args[0] === 'api' && command.args.some((arg) => CANCEL_ENDPOINT.test(arg))) context.report({ node: command })
      },
    }
  },
})
