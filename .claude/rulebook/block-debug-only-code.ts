import { defineRule } from '@cmodjs/rulebook'

const DEBUG_ONLY = /#\[cfg\(\s*debug_assertions\s*\)\]/

// sharp/bin/check's clippy runs in the test-run profile, which compiles `debug_assertions` out, so an item behind
// `#[cfg(debug_assertions)]` is never linted (#1394). `if cfg!(debug_assertions)` and
// `#[cfg_attr(not(debug_assertions), ignore = "...")]` keep the code compiled, and linted, in every profile.
export default defineRule({
  description: "Don't put Rust code behind #[cfg(debug_assertions)].",
  message:
    'Write `if cfg!(debug_assertions)`, or `#[cfg_attr(not(debug_assertions), ignore = "...")]` on a test: clippy runs in the test-run profile, which compiles a `#[cfg(debug_assertions)]` item out (#1394).',
  files: ['sharp/mago/**/*.rs'],
  create(context) {
    context.sourceCode.lines.forEach((line, index) => {
      if (DEBUG_ONLY.test(line)) context.report({ loc: { start: { line: index + 1, column: 0 } } })
    })
    return {}
  },
})
