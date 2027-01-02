// Starts a PHP# program compiled to WebAssembly, and calls the methods it exports. The compiler writes this file beside
// each module, with the program's own methods at its end.

//? raise
/** An exception that left a method of the program. `name` is its class, and `file` and `line` say where it was thrown. */
export class SharpError extends Error {
  constructor(name, message, file, line) {
    super(message);
    Object.assign(this, { name, file, line });
  }
}

//?
/** The program ended inside a call, which never returns. */
class Exit extends Error {}

//? given files takes ask
const encoder = new TextEncoder();
//? files gives
// Bytes that are no text are refused, as a replaced one would be lost without a word.
const decoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
//? takes gives
// A few letters take less time here than one call of the decoder.
const FEW = 24;
//? numbers
const number = (value) => {
  if (typeof value !== 'number') throw new TypeError(`A number is needed, and ${typeof value} is given.`);
};
//? booleans
const boolean = (value) => {
  if (typeof value !== 'boolean') throw new TypeError(`A boolean is needed, and ${typeof value} is given.`);
};
//? takes
const string = (value) => {
  if (typeof value !== 'string') throw new TypeError(`A string is needed, and ${typeof value} is given.`);
  if (!value.isWellFormed()) throw new TypeError('A string is needed, and it holds half of a character.');
};

//? sleep
const sleep = (milliseconds) => {
  try {
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, milliseconds);
  } catch {
    // The main thread of a page can't wait, so it runs until then.
    const end = performance.now() + milliseconds;
    while (performance.now() < end);
  }
};

//? files
/* files */
//?
const print = (decoders) => (stream, bytes) => {
  const text = (decoders[stream] ??= new TextDecoder()).decode(bytes, { stream: true }).replace(/\n$/, '');
  if (stream === 2) console.error(text);
  else console.log(text);
};

/**
 * Runs the program's `main`, and gives its exported methods.
 *
 * @param source the module: its bytes, a `Response` with them or the promise of one, or a `WebAssembly.Module`
 * @param host `write(stream, bytes)` takes what the program writes, standard error where `stream` is 2, and else the
 *   console does. `exit(code)` is told the exit code of a program that ended, where it is not 0 or the program chose it.
 *   `args` are the program's arguments, its own name first, and `env` holds its environment's variables. `files` are
 *   the files the program may reach: none, or `node:fs` or what has the same functions, as `memfs` does. `ask(text)`
 *   answers what a page's program asks the browser.
 */
export async function start(source, { write = print([]), exit = () => {}, args = [], env = {}, files, ask } = {}) {
  let memory;
  let bytes = new Uint8Array(0);
  //? takes gives
  let words = new Uint32Array(0);
  //?
  let thrown = null;
  //? ask
  let answer;
  //?
  // A call that never returned ended the program, or trapped and left its memory halfway.
  let running = false;

  const fresh = () => {
    if (bytes.length === 0) {
      bytes = new Uint8Array(memory.buffer);
      //? takes gives
      words = new Uint32Array(memory.buffer);
      //?
    }
  };
  const at = (start, length) => (fresh(), bytes.subarray(start >>> 0, (start >>> 0) + length));
  //? raise ask
  const decoded = (start, length) => new TextDecoder().decode(at(start, length));

  //?
  const imports = {
    //? write
    write: (stream, start, length) => write(stream, at(start, length)),
    //? exit
    exit: (code) => {
      exit(code);
      throw new Exit(`The program ended with the exit code ${code}.`);
    },
    //? now
    now: () => Date.now(),
    //? monotonic
    monotonic: () => performance.now(),
    //? sleep
    sleep,
    //? random
    random: (start, length) => {
      for (let done = 0; done < length; done += 65536) {
        crypto.getRandomValues(at(start + done, Math.min(65536, length - done)));
      }
    },
    //? given
    given: (environment, start, length) => {
      const texts = environment ? Object.entries(env).map(([name, value]) => `${name}=${value}`) : args;
      const all = encoder.encode(texts.map((text) => `${text}\0`).join(''));
      if (all.length <= length) at(start, length).set(all);
      return all.length;
    },
    //? ask
    ask: (start, length) => (answer = encoder.encode(ask(decoded(start, length)))).length,
    answer: (start) => at(start, answer.length).set(answer),
    //? raise
    raise: (name, nameLength, message, messageLength, file, fileLength, line) => {
      thrown = new SharpError(
        decoded(name, nameLength),
        decoded(message, messageLength),
        decoded(file, fileLength),
        line,
      );
    },
    //? refuse
    refuse: (place) => {
      const what = place < 0 ? 'The `int` the method gives' : `Argument ${place + 1}`;
      thrown = new RangeError(`${what} is no whole number from -(2 ** 53 - 1) to 2 ** 53 - 1.`);
    },
    //? files
    ...fileImports(files, at, (start, count) => new Float64Array(memory.buffer, start >>> 0, count)),
    //?
  };

  const given = await source;
  const loading =
    given instanceof Response
      ? WebAssembly.instantiateStreaming(given, { sharp: imports })
      : WebAssembly.instantiate(given, { sharp: imports });
  const loaded = await loading;
  const program = (loaded.instance ?? loaded).exports;
  memory = program.$memory;

  //? exports
  const enter = () => {
    if (running) throw new Error('The program ended, so none of its methods can run.');
    running = true;
  };
  const leave = (value) => {
    running = false;
    if (thrown !== null) {
      const error = thrown;
      thrown = null;
      throw error;
    }
    return value;
  };
  //? takes gives
  // A string of the program: a word with its length and whether its bytes are elsewhere, and then they or their place.
  const starts = (text) => (words[(text + 20) >>> 2] & 16 ? words[(text + 24) >>> 2] : text + 24);
  //? takes
  const pass = (value) => {
    const length = value.length;
    if (length <= FEW) {
      let all = 0;
      for (let i = 0; i < length; i++) all |= value.charCodeAt(i);
      if (all < 128) {
        const text = program.$room(length) >>> 0;
        fresh();
        for (let i = 0, to = starts(text); i < length; i++) bytes[to + i] = value.charCodeAt(i);
        return text;
      }
    }
    const encoded = encoder.encode(value);
    const text = program.$room(encoded.length) >>> 0;
    fresh();
    bytes.set(encoded, starts(text));
    return text;
  };
  //? gives
  const read = (given) => {
    const text = given >>> 0;
    if (text === 0) return null;
    fresh();
    const length = words[(text + 16) >>> 2];
    const from = starts(text);
    if (length <= FEW) {
      let letters = '';
      let i = 0;
      for (let byte; i < length && (byte = bytes[from + i]) < 128; i++) letters += String.fromCharCode(byte);
      if (i === length) return letters;
    }
    return decoder.decode(bytes.subarray(from, from + length));
  };

  //?
  running = true;
  try {
    const code = program.$main();
    running = false;
    if (code !== 0) exit(code);
  } catch (error) {
    if (!(error instanceof Exit)) throw error;
  }

  return {
    /* methods */
  };
}
