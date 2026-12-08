import { defineRule, type SgNode } from '@cmodjs/rulebook'

const DECLARES = new Set(['local', 'declare', 'typeset'])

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
  files: ['sharp/bin/*', 'sharp/docker/**', '**/*.sh', '**/*.bash'],
  create(context) {
    return {
      for_statement(loop: SgNode) {
        const name = loop.field('variable')?.text()
        if (name === undefined) return
        const functions = loop.ancestors().filter((node) => node.kind() === 'function_definition')
        if (functions.length === 0) return
        if (functions.some((each) => declared(each).has(name))) return
        context.report({ node: loop.field('variable') ?? loop })
      },
    }
  },
})
