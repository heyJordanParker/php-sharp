// Does what the program of a page asks of the browser. `sharp build` joins this file, page.js and the module's own
// script into one, and no page without a part that reacts loads it.
const SVG = 'http://www.w3.org/2000/svg';
const HTML = 'http://www.w3.org/1999/xhtml';

// The page the server sent is not the one the program draws, so the program draws it anew.
class Mismatch extends Error {}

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
  const drawing = () => parent.namespaceURI === SVG && parent.localName !== 'foreignObject';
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

  const commands = {
    o: (id, tag, attributes) => {
      const frame = { html: document.documentElement, head: document.head, body: document.body }[tag];
      if (frame) {
        if (!sent && attributes) {
          for (const { name, value } of made(`<p${attributes}>`).firstChild.attributes) frame.setAttribute(name, value);
        }
        at[id] = frame;
        return go(frame, sent ? frame.firstChild : null, sent);
      }
      at[id] = take(
        (node) => node.localName === tag,
        () => {
          const inside = tag === 'svg' || drawing();
          if (attributes) return made(`<${tag}${attributes}></${tag}>`, inside).firstChild;
          return inside ? document.createElementNS(SVG, tag) : document.createElement(tag);
        },
      );
      go(at[id], sent ? at[id].firstChild : null, sent);
    },
    c: () => {
      const [element, taken] = back();
      // A choice stands only once its options do.
      if (element.$value !== undefined && !taken) element.value = element.$value;
    },
    h: (count, html) => {
      if (!sent) parent.insertBefore(made(html, drawing()), next);
      else if (count < 0) while (next && (next.nodeType !== 8 || next.data)) next = next.nextSibling;
      else for (; count > 0; count--) take(() => true);
    },
    t: (id, alone, text) => {
      if (alone === '1') {
        at[id] = parent.firstChild ?? parent.appendChild(document.createTextNode(''));
        next = null;
        if (at[id].nodeType !== 3) throw new Mismatch();
      } else {
        mark();
        // No parser makes a node of an empty text.
        if (sent && next?.nodeType === 8) next = parent.insertBefore(document.createTextNode(''), next);
        at[id] = take(
          (node) => node.nodeType === 3,
          () => document.createTextNode(''),
        );
        mark();
      }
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
      if (element.getAttribute(name) !== value) element.setAttribute(name, value);
    },
    r: (id, name) => {
      if (name === 'checked') at[id].checked = false;
      at[id].removeAttribute(name);
    },
    e: (id, name) => at[id].addEventListener(name, (event) => tell(+id, name, event)),
    '[': (id) => (at[id] = [mark()]),
    ']': (id) => at[id].push(mark()),
    '~': (id) => out(at[id][0].nextSibling, at[id][1]),
    '@': (id) => go(at[id][1].parentNode, at[id][1]),
    '<': (id, before) => go(at[id][1].parentNode, +before ? first(at[before]) : at[id][1]),
    '^': (id) => void back(),
    '-': (id) => {
      const node = at[id];
      delete at[id];
      if (Array.isArray(node)) out(node[0], node[1].nextSibling);
      else node.remove();
    },
    '>': (id, list, before) => {
      const node = at[id];
      const to = +before ? first(at[before]) : at[list][1];
      to.before(Array.isArray(node) ? out(node[0], node[1].nextSibling) : node);
    },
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
    /** Runs the commands. `root` and `before` say where a first drawing goes, and `taken` that the server sent it. */
    run: (text, root, before, taken) => {
      const fields = text.split('\0');
      if (root) {
        places.length = 0;
        [parent, next, sent] = [root, before, taken];
      }
      for (let i = 0; i < fields.length - 1; ) {
        const command = commands[fields[i++]];
        command(...fields.slice(i, (i += command.length)));
      }
    },
  };
};
