import { defineRule } from '@cmodjs/rulebook'

// Every session posts to the tracker as the same account, so the last comment one session wrote may be another's. On
// 12-04 the engine builder's `gh issue comment --edit-last` on #1381 overwrote the maintainer's part 8 brief, which it
// then restored from GitHub's edit history. A comment is edited by its ID, `gh api -X PATCH .../issues/comments/<id>`.
export default defineRule({
  description: "Don't edit the last comment with gh's --edit-last.",
  message: 'Edit the comment by its ID with gh api -X PATCH repos/<owner>/<repo>/issues/comments/<id>.',
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        if (command.program.split('/').pop() !== 'gh') return
        if (command.args.some((arg) => arg === '--edit-last' || arg.startsWith('--edit-last='))) {
          context.report({ node: command })
        }
      },
    }
  },
})
