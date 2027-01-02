// Runs the module of a PHP# program as its native executable runs, with its output and its exit code:
// node run.mjs <module> [<argument>...]
import * as files from 'node:fs';
import { pathToFileURL } from 'node:url';

const module = process.argv[2];
const { start } = await import(pathToFileURL(module.replace(/(\.wasm)?$/, '.js')));

await start(files.readFileSync(module), {
  write: (stream, bytes) => {
    for (let written = 0; written < bytes.length; ) written += files.writeSync(stream, bytes, written);
  },
  args: process.argv.slice(2),
  env: process.env,
  files,
  exit: (code) => {
    process.exitCode = code;
  },
});
