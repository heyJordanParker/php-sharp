import { defineRule } from '@cmodjs/rulebook'

export default defineRule({
  description: 'Count free disk space in GB with df -H.',
  message:
    "The 60 GB build floor is counted in GB, as Finder shows it. df -g and df -h count GiB, so 56 GiB reads as under the floor when Finder shows 60 GB. Use df -H.",
  files: ['@command'],
  create(context) {
    return {
      Command(command) {
        if (command.program !== 'df') return
        if (command.args.some((arg) => /^-[a-zA-Z]*[gh]/.test(arg) && !/H/.test(arg))) context.report({ node: command })
      },
    }
  },
})
