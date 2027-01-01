// Runs a page's program: changes the page as the program says, and calls it for each event. It is the one script a
// PHP# app sends, and it knows nothing of the app.
const decoder = new TextDecoder();
const encoder = new TextEncoder();

/** Starts the program `module`, which draws in `root`. A program that draws the whole page is given the document. */
export const start = async (module, root = document, extend = undefined) => {
  // The nodes the program changes, by the numbers it gave them.
  const nodes = [undefined, root];
  const templates = [];
  const names = [];
  let program;
  let memory;
  let current;
  let timer;

  const read = (at, length) => decoder.decode(new Uint8Array(memory.buffer, at, length));
  const give = (bytes) => {
    const at = program.sharp_reserve(bytes.length);
    new Uint8Array(memory.buffer, at, bytes.length).set(bytes);
    return bytes.length;
  };

  // The steps from a template's root over the nodes its copies number: c goes into an element, s to the next node,
  // p back out, = numbers a node and ! keeps its number in it.
  const template = (structure, html) => {
    const element = document.createElement('template');
    const drawing = structure[0] === 'S';
    let content = element.content;
    if (html.startsWith('<html')) {
      // A template leaves out the element of a whole page.
      content = new DOMParser().parseFromString(html, 'text/html');
      content.doctype?.remove();
    } else {
      element.innerHTML = drawing ? `<svg>${html}</svg>` : html;
    }
    if (drawing) {
      const svg = content.firstChild;
      svg.replaceWith(...svg.childNodes);
    }
    const steps = [];
    let parent = content;
    let next = content.firstChild;
    let moves = [1];
    const pass = () => {
      steps.push(...moves);
      moves = [2];
      next = next.nextSibling;
    };
    for (let at = drawing ? 1 : 0; at < structure.length; at++) {
      switch (structure[at]) {
        case '.':
        case '$':
          pass();
          if (structure[at] === '$') steps.push(4);
          break;
        case '#':
          while (structure[at + 1] >= '0' && structure[at + 1] <= '9') at++;
          pass();
          break;
        case '~': {
          const empty = document.createTextNode('');
          next.replaceWith(empty);
          next = empty;
          pass();
          steps.push(4);
          break;
        }
        case '@': {
          // A comment kept the text before the region from the text after it.
          const mark = next;
          next = next.nextSibling;
          mark.remove();
          break;
        }
        case '(': {
          const last = next ? next.previousSibling : parent.lastChild;
          parent = last;
          next = last.firstChild;
          moves = [1];
          break;
        }
        case ')':
          // Steps that went into an element with nothing to number were never taken.
          if (moves[0] !== 1) steps.push(3);
          next = parent.nextSibling;
          parent = parent.parentNode;
          moves = [2];
          break;
        case '=':
          steps.push(4);
          break;
        case '!':
          steps.push(5);
          break;
      }
    }
    // A copy that a part is put in before the page has it needs a parent for both.
    const single = content.childNodes.length === 1 && !structure.startsWith('@');
    return { source: single ? content.firstChild : content, steps: single ? steps.slice(1) : steps };
  };

  const clone = ({ source, steps }, number) => {
    let node = document.importNode(source, true);
    for (let at = 0; at < steps.length; at++) {
      switch (steps[at]) {
        case 1:
          node = node.firstChild;
          break;
        case 2:
          node = node.nextSibling;
          break;
        case 3:
          node = node.parentNode;
          break;
        case 4:
          nodes[number++] = node;
          break;
        default:
          node.$sharp = number - 1;
      }
    }
  };

  // Puts a whole page in place of the one that stands, which keeps its styles.
  const turnTo = (page) => {
    const old = document.documentElement;
    const head = page.querySelector('head');
    for (const node of old.querySelectorAll('head > style, head > link, head > script')) {
      const same = [...head.children].find((other) => other.isEqualNode(node));
      if (same) same.replaceWith(node);
      else head.append(node);
    }
    old.replaceWith(page);
  };

  // Where a node is among the page's own, which a stand-in keeps while a component of a package has the node.
  const place = (node) => node?.$stand ?? node;
  const each = (first, last, run) => {
    for (let node = place(nodes[first]), end = place(nodes[last]), next; ; node = next) {
      next = node.nextSibling;
      run(node.$of ?? node);
      if (node === end || !next) return;
    }
  };
  const remove = (node) => {
    if (node.$stand) {
      node.$stand.remove();
      node.$stand = undefined;
    }
    node.remove();
  };

  const change = (at, count, from, length) => {
    const words = new Int32Array(memory.buffer, at, count);
    const text = length ? read(from, length) : '';
    let said = 0;
    const say = (units) => text.slice(said, (said += units));
    for (let i = 0; i < count; ) {
      switch (words[i]) {
        case 1:
          templates.push(template(say(words[i + 1]), say(words[i + 2])));
          i += 3;
          break;
        case 2:
          names.push(say(words[i + 1]));
          i += 2;
          break;
        case 3:
          clone(templates[words[i + 1]], words[i + 2]);
          i += 3;
          break;
        case 4:
          nodes[words[i + 1]].data = say(words[i + 2]);
          i += 3;
          break;
        case 5:
          nodes[words[i + 1]].data = words[i + 2];
          i += 3;
          break;
        case 6:
          nodes[words[i + 1]].setAttribute(names[words[i + 2]], say(words[i + 3]));
          i += 4;
          break;
        case 7:
          nodes[words[i + 1]].toggleAttribute(names[words[i + 2]], !!words[i + 3]);
          i += 4;
          break;
        case 8: {
          const node = nodes[words[i + 1]];
          const name = names[words[i + 2]];
          const value = say(words[i + 3]);
          // Writing the value a field holds already would move the cursor in it.
          if (node[name] !== value) node[name] = value;
          i += 4;
          break;
        }
        case 9:
          nodes[words[i + 1]][names[words[i + 2]]] = !!words[i + 3];
          i += 4;
          break;
        case 10: {
          const before = words[i + 4] ? place(nodes[words[i + 4]]) : null;
          // A part that isn't in the page yet takes its own parts where it is.
          const parent = before?.parentNode ?? nodes[words[i + 3]];
          // A document holds no text, so what marks the end of a part stays outside of it.
          if (parent === document) each(words[i + 1], words[i + 2], (node) => node.nodeType === 1 && turnTo(node));
          else {
            each(words[i + 1], words[i + 2], (node) => {
              if (node.$stand) remove(node);
              parent.insertBefore(node, before);
            });
          }
          i += 5;
          break;
        }
        case 11:
          // The next page takes the place of the whole one.
          if (nodes[words[i + 1]] === document.documentElement);
          else each(words[i + 1], words[i + 2], remove);
          i += 3;
          break;
        case 12:
          if (nodes[words[i + 1]] !== document) nodes[words[i + 1]].textContent = '';
          i += 2;
          break;
        case 13:
          nodes.fill(undefined, words[i + 1], words[i + 1] + words[i + 2]);
          i += 3;
          break;
        case 14: {
          const held = document.createElement('template');
          held.innerHTML = say(words[i + 4]);
          if (!held.content.firstChild) held.content.append('');
          nodes[words[i + 1]] = held.content.firstChild;
          nodes[words[i + 1] + 1] = held.content.lastChild;
          const before = words[i + 3] ? place(nodes[words[i + 3]]) : null;
          (before?.parentNode ?? nodes[words[i + 2]]).insertBefore(held.content, before);
          i += 5;
          break;
        }
        case 15:
          nodes[words[i + 1]].removeAttribute(names[words[i + 2]]);
          i += 3;
          break;
        default:
          listen(words[i + 1]);
          i += 2;
      }
    }
    extended?.changed();
  };

  const adopt = (at, count) => {
    const all = take(at, count);
    extended?.ready();
    return all;
  };
  const take = (at, count) => {
    const words = new Uint32Array(memory.buffer, at, count);
    let parent = root;
    let next = root.firstChild;
    let passed;
    let number;
    for (let i = 0; i < count; ) {
      switch (words[i++]) {
        case 1:
          while (next && (next.nodeType === 8 || next.nodeType === 10)) next = next.nextSibling;
          if (!next || next.nodeType !== 1) return false;
          passed = next;
          next = next.nextSibling;
          break;
        case 2:
          parent = passed;
          next = passed.firstChild;
          break;
        case 3:
          passed = parent;
          next = parent.nextSibling;
          parent = parent.parentNode;
          break;
        case 4:
          number = words[i++];
          nodes[number] = passed;
          break;
        case 5: {
          const length = words[i++];
          number = words[i++];
          if (!length) {
            passed = document.createTextNode('');
            if (parent !== document) parent.insertBefore(passed, next);
          } else {
            if (!next || next.nodeType !== 3 || next.length < length) return false;
            passed = next;
            next = next.length > length ? next.splitText(length) : next.nextSibling;
          }
          if (number) nodes[number] = passed;
          break;
        }
        case 6:
          passed.$sharp = number;
          break;
        default: {
          const held = document.createElement('template');
          held.innerHTML = read(words[i], words[i + 1]);
          number = words[i + 2];
          i += 3;
          const length = held.content.childNodes.length;
          if (!length) {
            nodes[number] = nodes[number + 1] = passed = document.createTextNode('');
            parent.insertBefore(passed, next);
            break;
          }
          nodes[number] = next;
          for (let node = 0; node < length; node++) {
            if (!next) return false;
            passed = next;
            next = next.nextSibling;
          }
          nodes[number + 1] = passed;
        }
      }
    }
    return true;
  };

  const listen = (name) => {
    const type = names[name];
    const probe = { focus: 1, blur: 1, scroll: 1, mouseenter: 1, mouseleave: 1, load: 1, error: 1, toggle: 1 };
    document.addEventListener(
      type,
      (event) => {
        const reached = [name];
        for (let node = event.target; node; node = probe[type] ? null : node.parentNode) {
          if (node.$sharp) reached.push(node.$sharp);
        }
        if (reached.length === 1) return;
        if (type === 'submit') event.preventDefault();
        current = event;
        give(new Uint8Array(new Uint32Array(reached).buffer));
        program.sharp_event();
        current = undefined;
      },
      !!probe[type],
    );
  };

  // The path and the query of the page that is shown.
  let shown;
  const address = () => location.pathname + location.search;
  const go = () => {
    if (address() === shown) return;
    shown = address();
    give(encoder.encode(shown));
    program.sharp_go();
  };
  // Opens the links of the app's own pages in the page that stands.
  const travel = () => {
    addEventListener('popstate', go);
    // The app's own handlers of the click ran by then.
    addEventListener('click', (event) => {
      const link = event.target.closest?.('a[href]');
      if (!link || event.defaultPrevented || event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      if (link.origin !== location.origin || (link.target && link.target !== '_self') || link.hasAttribute('download')) return;
      if (link.hash && link.pathname + link.search === address()) return;
      event.preventDefault();
      history.pushState(null, '', link.href);
      go();
      scrollTo(0, 0);
    });
  };
  // Shows the server's page of the address, for one the program has none for.
  const leave = async () => {
    const wanted = shown;
    const answer = await fetch(wanted, { headers: { accept: 'text/html' } });
    const page = new DOMParser().parseFromString(await answer.text(), 'text/html');
    if (wanted !== shown) return;
    if (answer.redirected) history.replaceState(null, '', answer.url);
    shown = address();
    page.querySelectorAll('script[src^="/_sharp/"], link[href^="/_sharp/app.wasm"], #sharp').forEach((node) => node.remove());
    program.sharp_left();
    turnTo(document.importNode(page.documentElement, true));
  };

  // A pattern with its delimiters and its modifiers, as PHP writes one, in JavaScript's own words.
  const expressions = new Map();
  const expression = (pattern) => {
    if (expressions.has(pattern)) return expressions.get(pattern);
    const open = pattern[0];
    const end = pattern.lastIndexOf({ '(': ')', '[': ']', '{': '}', '<': '>' }[open] ?? open);
    const modifiers = pattern.slice(end + 1);
    let source = pattern.slice(1, end).replace(/\(\?P</g, '(?<').replace(/\\A/g, '^').replace(/\\[zZ]/g, '$').replace(/\\h/g, '[ \\t]');
    if (modifiers.includes('x')) source = source.replace(/\\.|\[(?:\\.|[^\]])*\]|\s+|#.*$/gm, (part) => (/^[\s#]/.test(part) ? '' : part));
    const flags = `g${[...modifiers].filter((one) => 'ims'.includes(one)).join('')}`;
    let made;
    for (const unicode of ['u', '']) {
      try {
        made ??= new RegExp(source, flags + unicode);
      } catch {}
    }
    expressions.set(pattern, made);
    return made;
  };

  const fail = (at, length) => console.error(read(at, length));
  const imports = {
    change,
    adopt,
    fail,
    log: (at, length) => console.log(read(at, length)),
    end_with: (at, length) => {
      throw new Error(read(at, length));
    },
    now: () => performance.now(),
    random: () => Math.random(),
    write_number: (number, digits, out) => {
      const text = encoder.encode(number.toExponential(digits ? digits - 1 : undefined).replace('e+', 'e'));
      new Uint8Array(memory.buffer, out, text.length).set(text);
      return text.length;
    },
    read_number: (at, length) => Number(read(at, length)),
    find: (at, length, from, size, all) => {
      const regex = expression(read(at, length));
      if (!regex) return false;
      const text = read(from, size);
      const found = [];
      const number = (value) => found.push(new Uint8Array(new Int32Array([value]).buffer));
      const write = (value) => {
        if (value === undefined) return number(-1);
        const bytes = encoder.encode(value);
        number(bytes.length);
        found.push(bytes);
      };
      // The program counts in bytes, and JavaScript in units of UTF-16.
      let [units, bytes] = [0, 0];
      const place = (unit) => {
        bytes += encoder.encode(text.slice(units, unit)).length;
        units = unit;
        number(bytes);
      };
      for (const match of text.matchAll(regex)) {
        place(match.index);
        place(match.index + match[0].length);
        number(match.length);
        // A group is under its name where its place in the pattern says.
        const named = regex.source.match(/\\.|\[(?:\\.|[^\]])*\]|\((?!\?)|\(\?<(?![=!])[^>]+>/g)?.filter((part) => part[0] === '(') ?? [];
        match.forEach((value, group) => {
          write(group && named[group - 1]?.slice(0, 3) === '(?<' ? named[group - 1].slice(3, -1) : '');
          write(value);
        });
        if (!all) break;
      }
      const whole = new Uint8Array(found.reduce((sum, part) => sum + part.length, 0));
      found.reduce((sum, part) => (whole.set(part, sum), sum + part.length), 0);
      give(whole);
      return true;
    },
    change_case: (upper, at, length, out) => {
      const text = read(at, length);
      const bytes = encoder.encode(upper ? text.toUpperCase() : text.toLowerCase());
      if (out) new Uint8Array(memory.buffer, out, bytes.length).set(bytes);
      return bytes.length;
    },
    wake_in: (milliseconds) => {
      clearTimeout(timer);
      timer = setTimeout(() => program.sharp_wake(), milliseconds);
    },
    event: (at, length) => {
      const name = read(at, length);
      if (name === 'prevent') {
        current.preventDefault();
        return give(new Uint8Array());
      }
      const value = name.startsWith('target.') ? current.target[name.slice(7)] : current[name];
      return give(encoder.encode(value === undefined || value === null || value === false ? '' : `${value}`));
    },
    event_number: (at, length) => {
      const name = read(at, length);
      return Number(name.startsWith('target.') ? current.target[name.slice(7)] : current[name]);
    },
    leave: () => {
      leave();
    },
    request: async (number, at, length) => {
      const text = read(at, length);
      const line = text.indexOf('\n');
      const [method, path] = text.slice(0, line).split(' ');
      const headers = { accept: 'application/json' };
      let body;
      if (method !== 'GET') {
        headers['content-type'] = 'application/json';
        body = text.slice(line + 1);
      }
      let answer;
      try {
        const response = await fetch(path, { method, headers, body });
        answer = `${response.status}\n${await response.text()}`;
      } catch (error) {
        answer = `0\n${error.message}`;
      }
      give(encoder.encode(answer));
      program.sharp_answer(number);
    },
  };
  const extended = extend?.({
    read,
    give,
    nodes,
    get program() {
      return program;
    },
  });
  const { instance } = await WebAssembly.instantiateStreaming(module, { sharp: { ...imports, ...extended?.imports } });
  program = instance.exports;
  memory = program.memory;
  if (root === document) {
    give(encoder.encode(document.getElementById('sharp')?.textContent ?? ''));
    program.sharp_saved();
    shown = address();
    give(encoder.encode(shown));
    program.sharp_go();
    travel();
  }
  program.sharp_main();
  if (root !== document) extended?.ready();
};
