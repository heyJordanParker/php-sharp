// The shell parser knows `nice` and `sudo` as runners and visits the program each one starts, but sees `taskpolicy`
// as the program itself, with what it starts among its arguments, `/usr/bin/time` and `nice` included. These read the
// program at the end of that chain back out, and whether `taskpolicy -c utility` started it.
const VALUED: Record<string, ReadonlySet<string>> = {
  taskpolicy: new Set(['-c', '-d', '-g', '-t', '-l', '-p', '-m']),
  time: new Set(['-o']),
  nice: new Set(['-n']),
}

export interface Started {
  argv: string[]
  utility: boolean
}

export function started(program: string, args: readonly string[], argv: readonly string[]): Started {
  let rest = [argv[0] ?? program, ...args]
  let utility = false
  for (let name = rest[0]?.split('/').pop() ?? ''; name in VALUED; name = rest[0]?.split('/').pop() ?? '') {
    let at = 1
    while (at < rest.length && rest[at]!.startsWith('-')) {
      if (name === 'taskpolicy' && rest[at] === '-c' && rest[at + 1] === 'utility') utility = true
      at += VALUED[name]!.has(rest[at]!) ? 2 : 1
    }
    rest = rest.slice(at)
  }
  return { argv: rest, utility }
}

// The argv the chain finally runs, past a `timeout` and its limit as well, which require-bounded-scripts puts in front
// of every script, so a rule about what runs still sees it.
export function runs(program: string, args: readonly string[], argv: readonly string[]): string[] {
  const outer = started(program, args, argv).argv
  if (outer[0]?.split('/').pop() !== 'timeout') return outer
  let at = 1
  while (at < outer.length && outer[at]!.startsWith('-')) at += ['-s', '-k'].includes(outer[at]!) ? 2 : 1
  const rest = outer.slice(at + 1)
  return started(rest[0] ?? '', rest.slice(1), rest).argv
}

// The program a command runs and its arguments, past those runners: on 12-16 at 22:48Z a builder's
// `timeout 60 taskpolicy -c utility git switch -c issue/2940-http-job origin/master` moved the main checkout off master,
// since every git rule read `taskpolicy` as the program.
export function program(command: { program: string; args: readonly string[]; argv: readonly string[] }): { name: string; args: string[] } {
  const [path = '', ...args] = runs(command.program, command.args, command.argv)
  return { name: path.split('/').pop() ?? '', args }
}
