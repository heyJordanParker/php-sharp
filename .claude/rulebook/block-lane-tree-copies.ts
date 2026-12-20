import { defineRule } from '@cmodjs/rulebook'

const laneTree = /lanes\/[^/\s'"]+\/tree/
const copies = (segment: string) => /\brsync\b/.test(segment) || /\btar\b.*\s-[A-Za-z]*x/.test(` ${segment} `)

export default defineRule({
  description: "Don't copy files into a lane's test host tree with tar or rsync.",
  message:
    "A copy never deletes, so a lane tree filled by tar or rsync keeps every earlier thread's files: on 12-20 the engine tree held 1,657 changed or stray files, and a thread's host tests ran on files its commit lacked. Code reaches a lane tree only by git, as test-host.md says: git switch -c <thread> origin/master, then git apply of the patch, reversed with git apply -R before the next thread.",
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        if (!['ssh', 'tar', 'rsync'].includes(command.program)) return
        const segments = command.argv.join(' ').split(/\|\||&&|[|;]/)
        if (segments.some((segment) => laneTree.test(segment) && copies(segment))) context.report({ node: command })
      },
    }
  },
})
