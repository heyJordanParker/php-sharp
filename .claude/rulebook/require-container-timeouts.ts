import { defineRule } from '@cmodjs/rulebook'

// A `timeout` before `docker run` stops the docker client, and the container runs on: its first process is PID 1, which
// ignores the SIGTERM docker passes on, so a run past its limit keeps the test host's CPU. On 12-16 the speed lane's
// frozen count ran 7 min 45 s under `timeout 280 … docker run` (09:52Z), and the engine lane's ran 7 min 43 s (11:3xZ).
// So the limit goes inside the container, as the command after the image: `docker run … php-sharp-linux timeout 290 …`.
const RUN = /\bdocker\s+run\b([^;&|]*)/g

export default defineRule({
  description: 'Bound every docker run with a timeout inside the container.',
  message: 'Put `timeout 290` right after the image, so the limit stops the container and not only the docker client.',
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        // ssh's remote command is one string the parser never splits, so it is read as text; a commit message that names
        // `docker run` is neither.
        const program = command.program.split('/').pop()
        if (program !== 'docker' && program !== 'ssh') return
        const text = command.argv.join(' ')
        for (const [, rest] of text.matchAll(RUN)) {
          if (!/\btimeout\s+(?:-[sk]\s+\S+\s+)*\d/.test(rest ?? '')) context.report({ node: command })
        }
      },
    }
  },
})
