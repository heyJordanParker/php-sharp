import { defineRule, type SgNode } from '@cmodjs/rulebook'

const DECLARES = new Set(['local', 'declare', 'typeset'])
const SCOPES = new Set(['function_definition', 'subshell', 'command_substitution', 'process_substitution'])

// A shell function's variables are the script's globals unless declared `local`, so a loop variable named as a global
// overwrites it: on 12-08 build-mago's `for target in` inside `build_engine` replaced the script's mago build folder,
// and every local build with no prebuilt engine put cargo's output in `Zend/zend.lo` (#2138).
function declared(body: SgNode): Set<string> {
  const names = new Set<string>()
  for (const command of body.findAll({ rule: { kind: 'declaration_command' } })) {
    if (!DECLARES.has(command.child(0)?.text() ?? '')) continue
    for (const child of command.children()) {
      if (child.kind() === 'variable_name') names.add(child.text())
      if (child.kind() === 'variable_assignment') names.add(child.field('name')?.text() ?? '')
    }
  }
  return names
}

export default defineRule({
  description: "Declare a shell function's loop variable `local`.",
  message:
    "Declare this loop variable `local` in its function: a function's variables are the script's globals, so the loop overwrites any global of that name (#2138).",
  // PHP#'s own scripts only: build/ and scripts/ hold PHP's, libtool's ltmain.sh among them, vendored as they are.
  files: ['sharp/bin/*', 'sharp/docker/**', '{sharp,benchmark,.claude,docs}/**/*.{sh,bash}'],
  create(context) {
    return {
      for_statement(loop: SgNode) {
        const name = loop.field('variable')?.text()
        // `_` is bash's own discard variable, which no script reads.
        if (name === undefined || name === '_') return
        // A loop inside `( … )`, `$( … )` or `<( … )` runs in a subshell, whose variables never reach the function's.
        const scope = loop.ancestors().find((node) => SCOPES.has(node.kind()))
        if (scope === undefined || scope.kind() !== 'function_definition') return
        const functions = loop.ancestors().filter((node) => node.kind() === 'function_definition')
        if (functions.length === 0) return
        if (functions.some((each) => declared(each).has(name))) return
        context.report({ node: loop.field('variable') ?? loop })
      },
    }
  },
})
