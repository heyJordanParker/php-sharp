// Times a program natively and as a module, each run in a process of its own, with its start:
// node speed.mjs <name> <native> <module.wasm>
import { spawnSync } from 'node:child_process';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';

const [name, native, module] = process.argv.slice(2);
const run = fileURLToPath(new URL('run.mjs', import.meta.url));
const time = (command, args) => {
  const rounds = [];
  let printed;
  for (let round = 0; round < 7; round++) {
    const began = performance.now();
    const ran = spawnSync(command, args);
    rounds.push(performance.now() - began);
    if (ran.status !== 0) throw new Error(`${command} ended with ${ran.status}: ${ran.stderr}`);
    printed = ran.stdout.toString();
  }

  return [rounds.sort((a, b) => a - b)[3], printed];
};
const [start] = time(process.execPath, ['-e', '0']);
const [natively, one] = time(native, []);
const [asModule, other] = time(process.execPath, [run, module]);
if (one !== other) throw new Error(`${name} prints something else as a module.`);
const ms = (value) => `${value.toFixed(0).padStart(6)} ms`;
console.log(
  `${name.padEnd(12)} native ${ms(natively)}, module ${ms(asModule - start)} after Node's own ${start.toFixed(0)} ms,`,
  `${((asModule - start) / natively).toFixed(2)} times`,
);
