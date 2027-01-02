// Does what the program of a page asks of the browser. `sharp build` joins this file, page.js and the module's own
// script into one, and no page without a part that reacts loads it.
const SVG = 'http://www.w3.org/2000/svg';
const HTML = 'http://www.w3.org/1999/xhtml';

// The page the server sent is not the one the program draws, so the program draws it anew.
class Mismatch extends Error {}

// The events that one listener of the document hears for every element, as Svelte's does. Any other event is heard by its
// own element.
const SHARED = new Set(
  ('beforeinput change click contextmenu dblclick focusin focusout input keydown keyup mousedown mousemove mouseout ' +
    'mouseover mouseup pointerdown pointermove pointerout pointerover pointerup reset submit').split(' '),
);

/**
 * Does the commands `Sharp.Web.Page` writes. `tell` is told each event of an element, and `asks` are the commands that
 * draw nothing.
 */
const page = (tell, asks) => {
  // What each number stands for: an element, a text, or the two comments around a block.
  const at = [];
  const places = [];
  // Where the next node goes: before `next` in `parent`, or, in a page the server sent, `next` itself.
  let parent;
  let next;
  let sent;

  const first = (node) => (Array.isArray(node) ? node[0] : node);
  const go = (to, before, taken = false) => {
    places.push([parent, next, sent]);
    [parent, next, sent] = [to, before, taken];
  };
  const back = () => {
    const [element, , taken] = [parent, next, sent];
    [parent, next, sent] = places.pop();
    return [element, taken];
  };
  const take = (fits, make) => {
    if (!sent) return parent.insertBefore(make(), next);
    const found = next;
    if (!found || !fits(found)) throw new Mismatch();
    next = found.nextSibling;
    return found;
  };
  const mark = () =>
    take(
      (node) => node.nodeType === 8 && !node.data,
      () => document.createComment(''),
    );
  // The nodes `html` makes inside `inside`, which says whether they are SVG.
  const made = (html, inside) => {
    const holder = document.createElementNS(inside ? SVG : HTML, inside ? 'g' : 'template');
    holder.innerHTML = html;
    if (holder.content) return holder.content;
    const all = document.createDocumentFragment();
    all.append(...holder.childNodes);
    return all;
  };
  const drawing = (inside = parent.$for ?? parent) => inside.namespaceURI === SVG && inside.localName !== 'foreignObject';
  // Takes the nodes from `from` to before `to` out of the page, still beside each other.
  const out = (from, to) => {
    const all = document.createDocumentFragment();
    while (from !== to) {
      const after = from.nextSibling;
      all.append(from);
      from = after;
    }
    return all;
  };
  const contents = new Map();
  // Has the text of the page that starts with that of `html` end with it.
  const cut = (html) => {
    if (!html || next?.nodeType !== 3) return;
    const text = html.includes('&') ? made(html, false).textContent : html;
    if (next.data.length > text.length && next.data.startsWith(text)) next.splitText(text.length);
  };

  // An element that is hearing, with the number the program knows it by.
  const shared = new Set();
  const share = (name) => {
    if (shared.has(name)) return;
    shared.add(name);
    document.addEventListener(name, (event) => {
      for (let node = event.target; node && !event.cancelBubble; ) {
        const after = node.parentNode;
        if (node.$hears?.includes(name) && !node.disabled) tell(node.$id, name, event, node);
        node = after;
      }
    });
  };
  const hear = (node, id, names, own) => {
    for (const name of own) node.addEventListener(name, (event) => tell(id, name, event, node));
    node.$id = id;
    node.$hears = names;
  };
  const divided = (names) => {
    const own = names.filter((name) => !SHARED.has(name));
    const all = names.filter((name) => SHARED.has(name));
    all.forEach(share);
    return [all, own];
  };
  // The element `html` makes, and where in it each element stands that something changes: inside which of them, and by
  // which steps.
  const stamps = [];
  const stamp = (number, html) => {
    const inside = drawing() ? 1 : 0;
    const known = (stamps[number] ??= { html, as: [] });
    if (known.as[inside]) return known.as[inside];
    const node = document.adoptNode(made(known.html, inside).firstChild);
    const all = [node, ...node.querySelectorAll('[\\#]')];
    const changing = all.map((element) => {
      const steps = [];
      let from = element;
      for (; from !== node && (from === element || !all.includes(from)); from = from.parentNode) {
        let step = 0;
        for (let before = from; (before = before.previousSibling); ) step++;
        steps.unshift(step);
      }
      const names = element.getAttribute('#');
      return { from: all.indexOf(from), steps, tag: element.localName, hears: names && divided(names.split(' ')) };
    });
    for (const element of all) element.removeAttribute('#');
    return (known.as[inside] = { node, changing });
  };

  const commands = {
    o: (id, tag, attributes) => {
      const frame = { html: document.documentElement, head: document.head, body: document.body }[tag];
      if (!sent && attributes) {
        for (const { name, value } of made(`<p${attributes}>`).firstChild.attributes) frame.setAttribute(name, value);
      }
      at[id] = frame;
      go(frame, sent ? frame.firstChild : null, sent);
    },
    n: (id, number, html) => {
      const base = +id;
      const { node, changing } = stamp(number, html);
      const root = take(
        (found) => found.localName === node.localName,
        () => node.cloneNode(true),
      );
      for (let place = 0; place < changing.length; place++) {
        const { from, steps, tag, hears } = changing[place];
        let element = place ? at[base + from] : root;
        for (let step of steps) {
          element = element.firstChild;
          while (step-- && element) element = element.nextSibling;
          if (!element) throw new Mismatch();
        }
        if (element.localName !== tag) throw new Mismatch();
        at[base + place] = element;
        if (hears) hear(element, base + place, hears[0], hears[1]);
      }
    },
    i: (id, clears) => {
      const element = at[id];
      if (clears === '1' && !sent) element.textContent = '';
      go(element, sent ? element.firstChild : null, sent);
    },
    // The one text an element holds. No parser makes a node of an empty one.
    v: (id, text) => {
      const shown = at[id].firstChild ?? at[id].appendChild(document.createTextNode(''));
      if (shown.nodeType !== 3) throw new Mismatch();
      if (shown.data !== text) shown.data = text;
    },
    c: () => {
      const [element, taken] = back();
      // A choice stands only once its options do.
      if (element.$value !== undefined && !taken) element.value = element.$value;
    },
    h: (count, html) => {
      if (!sent) parent.insertBefore(made(html, drawing()), next);
      else if (count < 0) while (next && (next.nodeType !== 8 || next.data)) next = next.nextSibling;
      else {
        // The text a view ends with and the text after the view are one node in a page a parser made.
        cut(html.split('<', 1)[0]);
        for (; count > 1; count--) take(() => true);
        cut(html.slice(html.lastIndexOf('>') + 1));
        if (count > 0) take(() => true);
      }
    },
    t: (id, text) => {
      mark();
      // No parser makes a node of an empty text.
      if (sent && next?.nodeType === 8) next = parent.insertBefore(document.createTextNode(''), next);
      at[id] = take(
        (node) => node.nodeType === 3,
        () => document.createTextNode(''),
      );
      mark();
      if (at[id].data !== text) at[id].data = text;
    },
    '=': (id, text) => (at[id].data = text),
    a: (id, name, value) => {
      const element = at[id];
      if (name === 'value' && 'value' in element && element.localName !== 'option') {
        if (element.localName === 'select') element.$value = value;
        // What a visitor typed before the program ran stays.
        if (!sent && element.value !== value) element.value = value;
        return;
      }
      if (name === 'checked' && !sent) element.checked = true;
      // An empty class styles nothing, and the browser would match the element's styles again for it.
      if (name === 'class' && !value && !element.hasAttribute(name)) return;
      if (element.getAttribute(name) !== value) element.setAttribute(name, value);
    },
    r: (id, name) => {
      if (name === 'checked') at[id].checked = false;
      at[id].removeAttribute(name);
    },
    e: (id, name) => {
      const node = at[id];
      const [all, own] = divided([name]);
      hear(node, +id, [...(node.$hears ?? []), ...all], own);
    },
    '[': (id) => (at[id] = [mark()]),
    ']': (id) => at[id].push(mark()),
    '~': (id) => {
      const [start, end] = at[id];
      // Markup a view was given stays beside itself, since the view may show it again.
      if (contents.size) return void out(start.nextSibling, end);
      // A browser empties an element at once, and takes the nodes of a part of it out one by one. An element beside the
      // part stays where it is, since it may have the focus.
      const around = [start, end];
      let alone = true;
      for (let node = start; alone && (node = node.previousSibling); around.unshift(node)) alone = node.nodeType !== 1;
      for (let node = end; alone && (node = node.nextSibling); around.push(node)) alone = node.nodeType !== 1;
      if (alone) return start.parentNode.replaceChildren(...around);
      const range = document.createRange();
      range.setStartAfter(start);
      range.setEndBefore(end);
      range.deleteContents();
    },
    // What is drawn from here to `^` is made apart from the page, and then goes into it at once.
    '<': (id, before) => {
      const to = +before ? first(at[before]) : at[id][1];
      const all = document.createDocumentFragment();
      all.$for = to.parentNode.$for ?? to.parentNode;
      all.$before = to;
      go(all, null);
    },
    '^': (id) => {
      const [all] = back();
      all.$before.before(all);
    },
    '-': (id) => {
      const node = at[id];
      if (Array.isArray(node)) out(node[0], node[1].nextSibling);
      else node.remove();
    },
    '>': (id, list, before) => {
      const node = at[id];
      const to = +before ? first(at[before]) : at[list][1];
      to.before(Array.isArray(node) ? out(node[0], node[1].nextSibling) : node);
    },
    d: (from, to) => at.fill(undefined, +from, +to + 1),
    // The markup a view was given, which the server sent: where it stands, or in a template until the view shows it.
    s: (island, place) => {
      const [start, end] = contents.get(`${island}/${place}`);
      if (sent) {
        if (next !== start) throw new Mismatch();
        next = end.nextSibling;
      } else parent.insertBefore(out(start, end.nextSibling), next);
    },
    ...asks,
  };

  return {
    at,
    contents,
    /**
     * Says where the next drawing goes: before `before` in `root`. `taken` says that the server sent it. With no root, the
     * drawing is done, and what follows changes it.
     */
    stand: (root, before, taken = false) => {
      places.length = 0;
      [parent, next, sent] = [root, before, taken];
    },
    run: (text) => {
      const fields = text.split('\0');
      let misses = null;
      for (let i = 0; i < fields.length - 1; ) {
        const name = fields[i++];
        const command = commands[name];
        // The program tells the markup of a stamp once, so it is kept for the drawing anew.
        if (misses && name === 'n') stamps[fields[i + 1]] ??= { html: fields[i + 2], as: [] };
        if (!misses) {
          try {
            command(fields[i], fields[i + 1], fields[i + 2], fields[i + 3]);
          } catch (error) {
            if (!(error instanceof Mismatch)) throw error;
            misses = error;
          }
        }
        i += command.length;
      }
      if (misses) throw misses;
    },
  };
};
