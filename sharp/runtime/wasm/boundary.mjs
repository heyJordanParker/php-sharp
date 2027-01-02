// Checks what crosses between JavaScript and the counter program, and then times each call of it:
// node boundary.mjs <counter's module.js> <kept's module.js>
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { performance } from 'node:perf_hooks';
import { pathToFileURL } from 'node:url';

const [script, keeps] = process.argv.slice(2);
const { start, SharpError } = await import(pathToFileURL(script));
const source = readFileSync(script.replace(/\.js$/, '.wasm'));
const counter = await start(source);
const kept = await (await import(pathToFileURL(keeps))).start(readFileSync(keeps.replace(/\.js$/, '.wasm')));

let checks = 0;
const gives = (given, wanted) => {
  assert.deepEqual(given, wanted);
  checks += 1;
};
const throws = (call, wanted) => {
  assert.throws(call, wanted);
  checks += 1;
};

gives(counter.increment(), 1);
gives(counter.add(41), 42);
gives(counter.add(-0), 42);
gives(counter.isEven(), true);
gives(counter.half(5), 2.5);
// A list holds any number the host gives, though the program itself never writes one into it.
gives([1, 418, 2 ** 40].map((value) => kept.keep(value)), [1, 418, 2 ** 40]);
gives(counter.half(Infinity), Infinity);
gives(Object.is(counter.half(-0), -0), true);
gives(Number.isNaN(counter.half(NaN)), true);
gives(counter.shout(null), null);
gives(counter.shout('hey'), 'hey!');
for (const name of ['World', '', 'Zoë 🎉', '\0', '\uFEFFmark', 'x'.repeat(24), 'x'.repeat(25), 'é'.repeat(100_000)]) {
  gives(counter.greet(name), `Hello ${name}, 42 times.`);
}
// A number that no `int` is, or that JavaScript rounds, is refused before the program sees it.
for (const by of [1.5, NaN, Infinity, 2 ** 53, -(2 ** 53), 1e300]) throws(() => counter.add(by), RangeError);
for (const by of ['1', 1n, undefined, null]) throws(() => counter.add(by), TypeError);
for (const name of [1, null, undefined, '\uD800']) throws(() => counter.greet(name), TypeError);
gives(counter.add(0), 42);
// An `int` that JavaScript would round is refused on its way out too, and the program goes on.
counter.add(2 ** 53 - 1 - 42);
throws(() => counter.add(1), RangeError);
gives(counter.add(-(2 ** 53 - 1)), 1);
throws(
  () => counter.fail('héllo'),
  (error) => error instanceof SharpError && error.name === 'InvalidOperationException' && error.message === 'héllo'
    && error.file.endsWith('Counter.sharp') && error.line > 0,
);
// What an exception leaves behind would show as memory that grows, or as a stack that ends.
for (let i = 0; i < 200_000; i++) {
  try {
    counter.fail('again');
  } catch (error) {
    if (!(error instanceof SharpError)) throw error;
  }
}
gives(counter.increment(), 2);
// Two starts share nothing.
const other = await start(source);
gives(other.increment(), 1);
gives(counter.increment(), 3);
console.log(`${checks} checks of what crosses the boundary passed.`);

// The time of one call is the median of 15 rounds, and the least of them stands beside it. Each result is used, so no
// engine leaves a call out. The plain method and the empty function of WebAssembly say what the loop and a bare crossing
// cost in this engine.
const empty = new WebAssembly.Instance(
  new WebAssembly.Module(
    // (func (export "f") (param f64) (result f64) local.get 0)
    Uint8Array.of(
      0, 97, 115, 109, 1, 0, 0, 0, 1, 6, 1, 96, 1, 124, 1, 124, 3, 2, 1, 0, 7, 5, 1, 1, 102, 0, 0, 10, 6, 1, 4, 0, 32, 0, 11,
    ),
  ),
).exports.f;
const plain = { count: 0, increment: () => (plain.count += 1) };
let used = 0;
const time = (name, calls, call) => {
  const rounds = [];
  for (let round = 0; round < 15; round++) {
    const began = performance.now();
    for (let i = 0; i < calls; i++) used += call(i);
    rounds.push(((performance.now() - began) * 1e6) / calls);
  }
  rounds.sort((a, b) => a - b);
  console.log(`${name.padEnd(40)} ${rounds[7].toFixed(1).padStart(8)} ns, least ${rounds[0].toFixed(1)}`);
};
const long = 'x'.repeat(1000);
time('a method of JavaScript', 5e6, () => plain.increment());
time('an empty function of WebAssembly', 5e6, (i) => empty(i));
time('increment(): int', 5e6, () => counter.increment());
time('add(int): int', 5e6, () => counter.add(1));
time('half(float): float', 5e6, (i) => counter.half(i));
time('isEven(): bool', 5e6, () => +counter.isEven());
time('greet(5 letters): string', 5e5, () => counter.greet('World').length);
time('greet(1,000 letters): string', 1e5, () => counter.greet(long).length);
time('fail(string), caught', 5e4, () => {
  try {
    counter.fail('no');
  } catch {
    return 1;
  }
});
if (!(used > 0)) throw new Error('No call ran.');
const began = performance.now();
for (let i = 0; i < 20; i++) await start(source);
console.log(`${'a start of the module'.padEnd(40)} ${((performance.now() - began) / 20).toFixed(2).padStart(8)} ms`);
