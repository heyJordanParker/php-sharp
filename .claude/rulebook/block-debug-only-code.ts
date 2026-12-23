import { defineRule } from '@cmodjs/rulebook'

const DEBUG_ONLY = /#\[cfg\(\s*debug_assertions\s*\)\]/

export default defineRule({
  description: "Don't put Rust code behind #[cfg(debug_assertions)].",
  message:
    'Write `if cfg!(debug_assertions)`, or `#[cfg_attr(not(debug_assertions), ignore = "...")]` on a test: clippy runs in the test-run profile, which compiles a `#[cfg(debug_assertions)]` item out.',
  files: ['sharp/mago/**/*.rs'],
  create(context) {
    context.sourceCode.lines.forEach((line, index) => {
      if (DEBUG_ONLY.test(line)) context.report({ loc: { start: { line: index + 1, column: 0 } } })
    })
    return {}
  },
})
