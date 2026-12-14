import { defineRule } from '@cmodjs/rulebook'

// The repository is open source, so its product files work on anyone's machines: on 12-14 a proposed gate named the
// maintainer's build machine by its ssh name in sharp/bin, and the language owner answered "make sure you're not
// hardcoding CURRENT setup specifics in an open source repository". The loop's own files under .claude/ describe this
// setup and stay out of this rule. The names are built from parts, so this file holds none of them whole.
const SPECIFICS = new RegExp(
  [
    String.raw`\bmac-${'studio'}\b`,
    String.raw`/Users/${'jordan'}\b`,
    String.raw`\b${'jordan'}-studio`,
    String.raw`\.claude/${'orchestrate'}`,
    String.raw`\bPHPSharp${'Scratch'}\b`,
  ].join('|'),
)

export default defineRule({
  description: "Don't name this setup's machines, people or home paths in the repository's product files.",
  message:
    'The repository is open source: a machine, a person or a home folder of today\'s setup goes in an argument, an environment variable or the loop\'s files under .claude/, never in a product file.',
  files: ['**'],
  create(context) {
    // The loop's files, and docs/agents/, the agents' untracked working folder, describe this setup.
    if (/(^|\/)(\.claude|docs\/agents)\//.test(context.filename)) return {}
    context.sourceCode.lines.forEach((line, at) => {
      if (SPECIFICS.test(line)) context.report({ loc: { start: { line: at + 1, column: 0 } } })
    })
    return {}
  },
})
