import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import oniguruma from 'vscode-oniguruma';
import textmate from 'vscode-textmate';

const [, , sharpPath] = process.argv;
if (!sharpPath) {
  console.error('usage: node sharp/grammar/check.mjs <sharp>');
  process.exit(2);
}
const sharp = resolve(sharpPath);

await oniguruma.loadWASM(readFileSync(createRequire(import.meta.url).resolve('vscode-oniguruma/release/onig.wasm')));
const registry = new textmate.Registry({
  onigLib: Promise.resolve({
    createOnigScanner: (patterns) => new oniguruma.OnigScanner(patterns),
    createOnigString: (text) => new oniguruma.OnigString(text),
  }),
  loadGrammar: async () =>
    textmate.parseRawGrammar(readFileSync(new URL('sharp.tmLanguage.json', import.meta.url), 'utf8'), 'sharp.json'),
});
const grammar = await registry.loadGrammar('source.sharp');

/** What the grammar's scopes make a character, from the innermost, as a theme reads them. */
function colored(scopes) {
  for (const scope of [...scopes].reverse()) {
    if (scope.startsWith('comment.')) return 'comment';
    if (scope.startsWith('string.') || scope.startsWith('constant.character.')) return 'string';
    if (scope.startsWith('constant.numeric.')) return 'number';
    if (scope.startsWith('entity.name.type.') || scope.startsWith('keyword.type.')) return 'type';
    if (scope.startsWith('keyword.operator.')) return 'operator';
    if (/^(keyword|storage|variable\.language|constant\.language)\./.test(scope)) return 'keyword';
    if (scope.startsWith('meta.interpolation.')) break;
  }

  return 'name';
}

/** Each line of `code` with the grammar's tokens of it. */
function colorLines(code) {
  let stack = textmate.INITIAL;

  return code.split('\n').map((text) => {
    const { tokens, ruleStack } = grammar.tokenizeLine(text, stack);
    stack = ruleStack;

    return { text, tokens };
  });
}

/** What differs between the colors and the parser's word, or null when they agree. */
function mismatch(lines, bytes, word) {
  const before = bytes.subarray(0, word.start).toString('utf8').split('\n');
  let line = before.length - 1;
  let column = before[line].length;
  const compared = ['comment', 'string', 'number', 'type', 'keyword'].includes(word.type);
  for (const character of word.text) {
    if (character === '\n') {
      line += 1;
      column = 0;
      continue;
    }
    if (!/\s/.test(character)) {
      const token = lines[line].tokens.find((each) => each.startIndex <= column && column < each.endIndex);
      const color = colored(token.scopes);
      // A name the parser doesn't call a keyword is never colored as one.
      if (compared ? color !== word.type : color === 'keyword') {
        return `the parser says ${word.type}, the grammar ${color}, on line: ${lines[line].text.trim()}`;
      }
    }
    column += character.length;
  }

  return null;
}

const spec = readFileSync(new URL('../../docs/spec.md', import.meta.url), 'utf8');
const work = mkdtempSync(join(tmpdir(), 'sharp-grammar-'));
const counts = {};
const failures = [];
let examples = 0;
let refused = 0;
// An example leaves out what surrounds it, as its marker says: its class, or for statements nothing or its method.
const members = [['public class Example\n{\n', '}\n']];
const statements = [['', ''], ['public class Example\n{\npublic void run()\n{\n', '}\n}\n']];

/** The words of `code` in the wrapping the parser refuses the least, and the first of its lines it refuses. */
function words(code, wrappings) {
  let best;
  for (const [head, tail] of wrappings) {
    writeFileSync(join(work, 'example.sharp'), head + code + tail);
    const run = spawnSync(
      sharp,
      ['--no-version-check', '--colors', 'never', 'debug', 'cst', 'example.sharp', '--tokens', '--json',
        '--reporting-target', 'stderr', '--reporting-format', 'short'],
      { cwd: work, encoding: 'utf8', maxBuffer: 1 << 26 },
    );
    const refusals = [...run.stderr.matchAll(/^example\.sharp:(\d+):/gm)];
    const above = head.split('\n').length - 1;
    const first = Math.min(...refusals.map((each) => Number(each[1]) - 1 - above), Infinity);
    if (!best || refusals.length < best.refusals) {
      best = {
        refusals: refusals.length,
        first,
        words: JSON.parse(run.stdout.slice(run.stdout.indexOf('['))).map((word) => ({ ...word, start: word.start - head.length })),
      };
    }
    if (best.refusals === 0) break;
  }

  return best;
}

for (const fence of spec.matchAll(/^```(?:csharp|sharp)\b[^\n]*\n([\s\S]*?)^```/gm)) {
  const code = fence[1];
  const opened = spec.slice(0, fence.index).split('\n').length;
  const isMembers = /<!-- example [^\n]*: *members\b[^`]*$/.test(spec.slice(0, fence.index));
  const read = words(code, isMembers ? members : statements);
  const lines = colorLines(code);
  // Past the first line the parser refuses it guesses, and a line the spec says doesn't compile may read otherwise.
  const trusted = lines.map((line, index) => index < read.first && !/(compile|parse) error/.test(line.text));
  refused += trusted.filter((each) => !each).length;
  const bytes = Buffer.from(code, 'utf8');
  for (const word of read.words) {
    if (word.start < 0 || word.start >= bytes.length) continue;
    const line = bytes.subarray(0, word.start).toString('utf8').split('\n').length - 1;
    if (!trusted[line]) continue;
    counts[word.type] = (counts[word.type] ?? 0) + 1;
    const difference = mismatch(lines, bytes, word);
    if (difference) failures.push(`docs/spec.md:${opened + line + 1}: \`${word.text}\`: ${difference}`);
  }
  examples += 1;
}

console.log(`${examples} examples, ${refused} lines the parser or the spec refuses skipped. Words: ${Object.entries(counts).map(([type, count]) => `${count} ${type}`).join(', ')}.`);
if (failures.length > 0) {
  console.error(failures.join('\n'));
  console.error(`${failures.length} words are colored as the parser doesn't read them.`);
  process.exit(1);
}
