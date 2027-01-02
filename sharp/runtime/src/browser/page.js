// Runs a page's program: changes the page as the program says, and calls it for each event. It is the one script a
// PHP# app sends, and it knows nothing of the app.
const decoder = new TextDecoder();
const encoder = new TextEncoder();

// What a click acts on with no handler, so the browser did it already.
const acts =
  'a[href], label, summary, select, textarea, input:not([type=submit], [type=button], [type=reset]), [popovertarget], [commandfor]';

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
    const selects = new Map();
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
          let name = names[words[i + 2]];
          let value = say(words[i + 3]);
          // A field is tied to the value: a radio button stands for one, and any other field holds it.
          if (name === 'bound') {
            name = node.type === 'radio' ? 'checked' : 'value';
            if (node.type === 'radio') value = node.value === value;
            if (node.localName === 'select') selects.set(node, value);
          }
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
    // A select takes its value once it has its options.
    for (const [node, value] of selects) node.value = value;
    extended?.changed();
  };

  const adopt = (at, count) => {
    const all = take(at, count);
    // HTML has no way for a select to say what it holds, so the server's page says it in an attribute.
    for (const select of root.querySelectorAll('select[value]')) select.value = select.getAttribute('value');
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
    const hear = (event) => {
      // One that doesn't rise through the page, as a dialog's `close`, is heard on its way down.
      if (event.bubbles === (event.eventPhase === 1)) return;
      const reached = [name];
      for (let node = event.target; node; node = event.bubbles ? node.parentNode : null) {
        if (node.$sharp) reached.push(node.$sharp);
      }
      if (reached.length === 1) return;
      if (type === 'submit') event.preventDefault();
      current = event;
      give(new Uint8Array(new Uint32Array(reached).buffer));
      program.sharp_event();
      current = undefined;
    };
    document.addEventListener(type, hear);
    document.addEventListener(type, hear, true);
  };

  // The path and the query of the page that is shown.
  let shown;
  const address = () => location.pathname + location.search;
  const go = () => {
    if (address() === shown) return;
    shown = address();
    give(encoder.encode(shown));
    program.sharp_go();
    settle();
  };
  // How far each page of the browser's history was scrolled, by the number its entry holds.
  const scrolled = new Map();
  let entry = history.state?.sharp ?? 0;
  // Where the page that opens is scrolled to once it is long enough: how far, or the element an address names.
  let wanted;
  const settle = () => {
    if (wanted === undefined) return;
    if (typeof wanted === 'string') {
      const named = document.getElementById(wanted);
      if (!named) return;
      named.scrollIntoView();
    } else {
      scrollTo(0, wanted);
      if (Math.abs(scrollY - wanted) >= 1) return;
    }
    wanted = undefined;
  };
  // Opens the links of the app's own pages in the page that stands.
  const travel = () => {
    addEventListener('popstate', () => {
      if (address() === shown) return;
      entry = history.state?.sharp ?? 0;
      wanted = scrolled.get(entry) ?? 0;
      go();
    });
    addEventListener('scroll', () => wanted ?? scrolled.set(entry, scrollY), { passive: true });
    for (const type of ['wheel', 'touchstart', 'pointerdown', 'keydown']) {
      addEventListener(type, () => (wanted = undefined), { capture: true, passive: true });
    }
    // The app's own handlers of the click ran by then.
    addEventListener('click', (event) => {
      const link = event.target.closest?.('a[href]');
      if (!link || event.defaultPrevented || event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      if (link.origin !== location.origin || (link.target && link.target !== '_self') || link.hasAttribute('download')) return;
      if (link.hash && link.pathname + link.search === address()) return;
      event.preventDefault();
      visit(link.href);
    });
  };
  const visit = (to, replaces) => {
    const url = new URL(to, location);
    if (url.protocol === 'javascript:') throw new Error(`The page was sent to ${to}, which runs script in it.`);
    if (url.origin !== location.origin) return location.assign(url);
    if (replaces) {
      history.replaceState(history.state, '', to);
      return go();
    }
    scrolled.set(entry, scrollY);
    entry = Date.now();
    history.pushState({ sharp: entry }, '', to);
    scrollTo(0, 0);
    wanted = decoded(url.hash.slice(1)) || undefined;
    go();
  };
  // Shows the server's page of the address, for one the program has none for.
  const leave = async () => {
    const wanted = shown;
    const answer = await fetch(wanted, { headers: { accept: 'text/html' } });
    const page = new DOMParser().parseFromString(await answer.text(), 'text/html');
    if (wanted !== shown) return;
    if (answer.redirected) history.replaceState(history.state, '', answer.url);
    shown = address();
    page.querySelectorAll('script[src^="/_sharp/"], link[href^="/_sharp/app.wasm"], #sharp').forEach((node) => node.remove());
    program.sharp_left();
    turnTo(document.importNode(page.documentElement, true));
    settle();
  };

  // A pattern with its delimiters and its modifiers, as PHP writes one, in JavaScript's own words.
  const expressions = new Map();
  const expression = (pattern) => {
    if (expressions.has(pattern)) return expressions.get(pattern);
    const open = pattern[0];
    const end = pattern.lastIndexOf({ '(': ')', '[': ']', '{': '}', '<': '>' }[open] ?? open);
    const modifiers = pattern.slice(end + 1);
    let source = pattern.slice(1, end).replace(/\(\?P</g, '(?<').replace(/\\A/g, '^').replace(/\\[zZ]/g, '$').replace(/\\h/g, '[ \\t]').replace(/\\x\{/g, '\\u{');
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

  // The fields of a query, where `a[]` is a list and `a[b]` a map, as PHP reads one.
  const read_query = (query) => {
    const fields = {};
    for (const [name, value] of new URLSearchParams(query)) {
      const keys = [name.replace(/\[.*/s, ''), ...[...name.matchAll(/\[([^\]]*)\]/g)].map(([, key]) => key)];
      const last = keys.pop();
      const at = keys.reduce((held, key) => (held[key || Object.keys(held).length] ??= {}), fields);
      at[last || Object.keys(at).length] = value;
    }
    return fields;
  };
  const decoded = (text) => {
    try {
      return decodeURIComponent(text.replace(/\+/g, ' '));
    } catch {
      return text;
    }
  };
  const encoded = (text) => encodeURIComponent(text).replace(/[!'()*]/g, (one) => `%${one.charCodeAt().toString(16).toUpperCase()}`);
  // The parts of a route's pattern: text, or the name of the field that stands there.
  const parts = (pattern) =>
    pattern.split('/').map((part) => {
      const [, rest, name] = part.match(/^\{(\*\*)?([^:?}]+)/) ?? [];
      return { part, rest, name, optional: part.includes('?') };
    });
  const routed = (pattern, address) => {
    const [path, query] = address.split(/\?(.*)/s);
    const given = path.split('/');
    const fields = read_query(query);
    for (const { part, rest, name, optional } of parts(pattern)) {
      if (!name) {
        if (given.shift() !== part) return '';
      } else if (rest) fields[name] = decoded(given.splice(0).join('/'));
      else if (given.length) fields[name] = decoded(given.shift());
      else if (!optional) return '';
    }
    return given.length ? '' : JSON.stringify(fields);
  };
  const addressed = (pattern, fields) => {
    const text = (value) => (value === true ? '1' : value === false ? '0' : `${value}`);
    const path = [];
    for (const { part, rest, name } of parts(pattern)) {
      const value = fields[name] ?? undefined;
      if (!name) path.push(part);
      else if (value !== undefined) path.push(rest ? text(value).split('/').map(encoded).join('/') : encoded(text(value)));
      delete fields[name];
    }
    const query = new URLSearchParams(Object.entries(fields).filter(([, value]) => value !== null).map(([name, value]) => [name, text(value)]));
    return `${path.join('/') || '/'}${query.size ? `?${query}` : ''}`;
  };

  const forms = [];
  const told = new WeakSet();
  // What the visitor wrote in the form, as a query. A checkbox with no value of its own is true or false, and a number
  // or a date that was left out is missing.
  const written = (form, submitter) => {
    const fields = [...form.elements].filter((one) => one.name);
    const several = (name) => fields.filter((one) => one.name === name && one.type !== 'radio').length > 1;
    const flag = (one) => one?.type === 'checkbox' && !one.hasAttribute('value');
    const query = new URLSearchParams();
    for (const [name, value] of new FormData(form, submitter)) {
      const field = fields.find((one) => one.name === name);
      if (value === '' && /^(number|range|date|datetime-local|time|month|week)$/.test(field?.type)) continue;
      query.append(field?.multiple || several(name) ? `${name}[]` : name, flag(field) ? 'true' : value);
    }
    for (const one of fields) if (flag(one) && !one.checked) query.append(one.name, 'false');
    return query;
  };
  const words = (problem) =>
    /^missing|got (null|string '')/.test(problem)
      ? 'Fill this in.'
      : /^expected int/.test(problem)
        ? 'Write a whole number.'
        : /^expected (float|decimal)/i.test(problem)
          ? 'Write a number.'
          : /^expected /.test(problem)
            ? 'This does not fit here.'
            : problem;
  const clear = (field) => {
    if (!field.$error) return;
    if (field.$error === true) field.setCustomValidity('');
    else {
      field.$error.textContent = '';
      field.removeAttribute('aria-describedby');
    }
    field.removeAttribute('aria-invalid');
    field.$error = undefined;
  };
  // Shows each problem where the view says, and as the browser shows its own where the view doesn't say.
  const tell = (form, problems) => {
    const fields = [...form.elements].filter((one) => one.name);
    const before = (one, other) => one.compareDocumentPosition(other) & 4;
    fields.forEach(clear);
    const whole = form.querySelector('[data-form-error]');
    if (whole) whole.textContent = '';
    if (!told.has(form)) form.addEventListener('input', (event) => clear(event.target));
    told.add(form);
    let first;
    for (const [path, problem] of Object.entries(problems)) {
      const field = fields.find((one) => one.name === path.split(/[.[]/)[0]);
      const text = words(problem);
      if (!field && whole) {
        whole.textContent = text;
        continue;
      }
      const shown = field ?? fields[0];
      if (!shown) continue;
      const next = fields.find((one) => before(shown, one) && one.name !== shown.name);
      const place = [...form.querySelectorAll('[data-field-error]')].find(
        (one) => before(shown, one) && (!next || before(one, next)),
      );
      shown.setAttribute('aria-invalid', 'true');
      if (place) {
        place.id ||= `error-${forms.length}-${shown.name}`;
        place.textContent = text;
        shown.setAttribute('aria-describedby', place.id);
      } else shown.setCustomValidity(text);
      shown.$error = place ?? true;
      first ??= shown;
    }
    first?.focus();
    if (first?.$error === true) first.reportValidity();
  };
  // Empties a form that was sent, and tells the fields that are tied to a value of the page.
  const empty = (form) => {
    tell(form, {});
    const held = [...form.elements].map((one) => [one, one.type === 'checkbox' ? one.checked : one.value]);
    form.reset();
    for (const [one, value] of held) {
      if ((one.type === 'checkbox' ? one.checked : one.value) !== value) one.dispatchEvent(new Event('input', { bubbles: true }));
    }
  };

  const zones = {};
  const fail = (at, length) => console.error(read(at, length));
  const imports = {
    change: (...given) => {
      change(...given);
      settle();
    },
    adopt,
    fail,
    log: (at, length) => console.log(read(at, length)),
    end_with: (at, length) => {
      throw new Error(read(at, length));
    },
    now: () => performance.now(),
    epoch: () => Date.now(),
    random: () => Math.random(),
    write_number: (number, digits, out) => {
      const text = encoder.encode(number.toExponential(digits ? digits - 1 : undefined).replace('e+', 'e'));
      new Uint8Array(memory.buffer, out, text.length).set(text);
      return text.length;
    },
    write_float: (number, digits, out) => {
      let text = Number.isNaN(number) ? 'NAN' : number < 0 ? '-INF' : 'INF';
      if (Number.isFinite(number)) {
        const size = Math.abs(number);
        let [figures, exponent] = size.toExponential(digits ? digits - 1 : undefined).split('e');
        figures = figures.replace('.', '');
        // PHP rounds a tie to the even digit, and JavaScript away from zero.
        const [whole, held] = size.toExponential(60).split('e');
        const tie = digits && /^[02468]50*$/.test(whole.replace('.', '').slice(digits - 1));
        if (tie) [figures, exponent] = [whole.replace('.', '').slice(0, digits), held];
        if (!tie || held !== '+14' || size % 20 !== 5) figures = figures.replace(/(?!^)0+$/, '');
        const point = Number(exponent) + 1;
        text = number < 0 || Object.is(number, -0) ? '-' : '';
        if (point < -3 || point > (digits || 17)) {
          text += `${figures[0]}.${figures.slice(1) || 0}E${exponent}`;
        } else if (point < 1) text += `0.${'0'.repeat(-point)}${figures}`;
        else text += figures.padEnd(point, '0').slice(0, point) + (figures.length > point ? `.${figures.slice(point)}` : '');
      }
      const bytes = encoder.encode(text);
      new Uint8Array(memory.buffer, out, bytes.length).set(bytes);
      return bytes.length;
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
    entity: (at, length) => {
      const name = `&${read(at, length)};`;
      const held = document.createElement('textarea');
      held.innerHTML = name;
      if (held.value === name) return 0n;
      const [first, second] = [...held.value].map((one) => BigInt(one.codePointAt(0)));
      return first | ((second ?? 0n) << 32n);
    },
    zone_names: () => give(encoder.encode(['UTC', ...Intl.supportedValuesOf('timeZone')].join('\n'))),
    zone_offset: (at, length, seconds) => {
      const name = read(at, length);
      let text = name;
      if (!/^[+-]/.test(name)) {
        try {
          zones[name] ??= new Intl.DateTimeFormat('en', { timeZone: name, timeZoneName: 'longOffset' });
        } catch {
          return NaN;
        }
        text = zones[name].formatToParts(seconds * 1000).find((part) => part.type === 'timeZoneName').value.slice(3);
      }
      const [hours = 0, minutes = 0, rest = 0] = text.slice(1).split(':').map(Number);
      return (text[0] === '-' ? -1 : 1) * (hours * 3600 + minutes * 60 + rest);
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
      if (name === 'form') {
        return give(encoder.encode(`${forms.push(current.target) - 1}`));
      }
      if (name.startsWith('form ')) {
        const [, number, problems] = name.match(/^form (\d+) ?(.*)$/s);
        if (problems === 'fields') {
          return give(encoder.encode(JSON.stringify(read_query(written(forms[number], current.submitter)))));
        }
        if (problems) tell(forms[number], JSON.parse(problems));
        // The page is drawn before its form is emptied.
        else queueMicrotask(() => empty(forms[number]));
        return give(new Uint8Array());
      }
      const value = name.startsWith('target.') ? current.target[name.slice(7)] : current[name];
      return give(encoder.encode(value === undefined || value === null || value === false ? '' : `${value}`));
    },
    route: (at, length) => give(encoder.encode(routed(...read(at, length).split('\n')))),
    written: (at, length) => {
      const [pattern, fields] = read(at, length).split('\n');
      return give(encoder.encode(addressed(pattern, JSON.parse(fields))));
    },
    event_number: (at, length) => {
      const name = read(at, length);
      return Number(name.startsWith('target.') ? current.target[name.slice(7)] : current[name]);
    },
    leave: () => {
      leave();
    },
    navigate: (at, length, replaces) => {
      const to = read(at, length);
      queueMicrotask(() => visit(to, replaces));
    },
    // An element in an app with no package from npm: `v 12.focus` calls its method, and `g 12.value` reads it.
    element: (node) => node,
    ask: (at, length) => {
      const [, kind, node, name] = /^(\w) (\d+)\.(\w+)/.exec(read(at, length)) ?? [];
      let answer;
      try {
        const element = nodes[node];
        answer = JSON.stringify((kind === 'v' ? void element[name]() : element[name]) ?? null);
      } catch (error) {
        answer = `!${error.message}`;
      }
      return give(encoder.encode(answer));
    },
    request: async (number, at, length) => {
      const text = read(at, length);
      const line = text.indexOf('\n');
      const [method, address] = text.slice(0, line).split(' ');
      const path = method === 'GET' ? address : address.split('?')[0];
      const headers = { accept: 'application/json' };
      let body;
      if (method !== 'GET') {
        headers['content-type'] = 'application/json';
        body = text.slice(line + 1);
      }
      let answer;
      try {
        // No answer of a query is kept, so none waits for the browser's cache on the disk.
        const response = await fetch(path, { method, headers, body, cache: 'no-store' });
        answer = `${response.status}\n${await response.text()}`;
      } catch (error) {
        answer = `000\n${error.message}`;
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
  const replay = ({ type, target, submitter }) => {
    if (type === 'submit') target.requestSubmit(submitter);
    else if (type !== 'click') target.dispatchEvent(new Event(type, { bubbles: true }));
    else if (!target.closest(acts)) target.click();
  };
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
  // The page keeps what somebody does before the program is there, from its first line on.
  const early = globalThis.sharpEarly;
  for (const type of early?.types ?? []) removeEventListener(type, early.keep, true);
  for (const event of early?.events ?? []) if (event.target.isConnected) replay(event);
  if (root !== document) extended?.ready();
};
