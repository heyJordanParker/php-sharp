import { defineRule } from '@cmodjs/rulebook'

// /implement step 2: the maintainer empties the Trash, since Finder's empty-trash event times out over ssh. On 12-03 the
// laws builder sent Finder that event at 20:28Z, 22:20Z and 22:21Z, each failing or hanging its turn (retro 22:2xZ,
// finding 6), which block-builder-deletes never saw, since it reads only rm.
export default defineRule({
  description: "Don't empty the Trash as a PHP# builder.",
  message: 'Leave the Trash to the maintainer, as /implement step 2 says.',
  files: ['@command'],
  create(context) {
    if (context.call?.agentType !== 'php-sharp-builder' && process.env.CLAUDE_CODE_AGENT !== 'php-sharp-builder') return {}
    return {
      Command(command) {
        const text = command.argv.join(' ').toLowerCase()
        if (/empty\s+(the\s+)?trash/.test(text)) context.report({ node: command })
      },
    }
  },
})
