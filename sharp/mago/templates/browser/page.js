// Starts the program of the pages that react, draws each island of the page, and opens the links of the site in place.
let program;
let happening = null;
let busy = false;
const timers = new Map();
const sockets = new Map();

// A number names what the program speaks of: the window is 0, the event that runs now is -1, and the rest are its own.
const named = (id) => (+id === 0 ? window : +id === -1 ? happening : (sockets.get(+id) ?? view.at[id]));
const reach = (id, path) => {
  const names = path.split('.');
  const last = names.pop();
  return [names.reduce((object, name) => object[name], named(id)), last];
};

const view = page((id, name, event, element) => {
  const { value, checked } = element;
  after(() => {
    happening = event;
    return program.happened(id, name, typeof value === 'string' ? value : '', checked === true, event.key ?? '');
  });
}, {
  write: (id, path, value) => {
    const [object, name] = reach(id, path);
    object[name] = value;
  },
  timer: (id, milliseconds, repeats) => {
    const ring = () => after(() => program.rang(+id));
    timers.set(id, repeats === '1' ? setInterval(ring, milliseconds) : setTimeout(ring, milliseconds));
  },
  cancel: (id) => clearTimeout(timers.get(id)),
  send: (id, method, address, body) => {
    // A form of another site can't send JSON, so the server takes it with no antiforgery token.
    const json = method === 'GET' ? {} : { 'content-type': 'application/json' };
    fetch(address, { method, headers: json, ...(body && { body }) }).then(
      async (answer) => [answer.status, await answer.text()],
      (error) => [0, `${error}`],
    ).then(([status, text]) => after(() => program.answered(+id, status, text)));
  },
  socket: (id, address) => {
    const socket = new WebSocket(new URL(address, location.href));
    const waiting = [];
    const send = socket.send.bind(socket);
    socket.send = (message) => (socket.readyState ? send(message) : waiting.push(message));
    socket.onopen = () => waiting.forEach((message) => send(message));
    socket.onmessage = ({ data }) => after(() => program.received(+id, `${data}`));
    sockets.set(+id, socket);
  },
  w: (milliseconds) => void (+milliseconds >= 0 && setTimeout(() => after(() => program.turn()), milliseconds)),
  x: (message) => reportError(new Error(message)),
});

// Runs the program and does what it says. What it does can start an event, which then waits its turn.
const waiting = [];
function after(call) {
  waiting.push(call);
  if (busy) return;
  busy = true;
  try {
    while (waiting.length) view.run(waiting.shift()());
  } finally {
    happening = null;
    busy = false;
  }
}

/** What the program asks at once: the commands it said before, and the question, a JSON list. */
const ask = (text) => {
  const [commands, question] = text.split('\u0001');
  view.run(commands);
  const [kind, id, path, ...values] = JSON.parse(question);
  if (kind === 'find') {
    const found = document.querySelector(path);
    if (found) view.at[id] = found;
    return found ? '"1"' : '';
  }
  const [object, name] = reach(id, path);
  const answer = kind === 'call' ? object[name](...values) : object[name];
  return ['string', 'number', 'boolean'].includes(typeof answer) ? JSON.stringify(`${answer}`) : '';
};

/** Each part of `root` the program draws, which ends with the script that says which it is. */
const islands = (root) =>
  [...root.querySelectorAll('script[data-island]')].map((script) => {
    if ('whole' in script.dataset) return { script };
    let start = script;
    for (let depth = 1; depth; ) {
      start = start.previousSibling;
      if (start.nodeType === 8 && start.data === 'island') depth--;
      else if (start.dataset?.island) depth++;
    }
    return { script, start };
  });

let made = 0;
const begin = ({ script, start }) => {
  const id = (script.id ||= `island-${++made}`);
  // The place comes first, since a page that asks the browser something draws what it said before.
  const draw = (...place) => {
    view.stand(...place);
    view.run(program.start(id, script.dataset.island, script.textContent));
    view.stand();
  };
  if (!start) {
    const given = [document, document.documentElement];
    try {
      // The script of a page the server sent no HTML of stands in its head.
      return draw(...given, document.body.contains(script) && document.body.firstElementChild !== script);
    } catch (error) {
      if (!(error instanceof Mismatch)) throw error;
      console.warn(`The server sent ${script.dataset.island} as the browser doesn't draw it, so it is drawn anew.`);
    }
    document.head.replaceChildren();
    document.body.replaceChildren(script);
    return draw(...given, false);
  }
  const parent = script.parentNode;
  for (let node = start; node !== script; node = node.nextSibling) {
    const held = node.dataset?.content;
    if (held === undefined) continue;
    const marks = [document.createComment(''), document.createComment('')];
    node.content.prepend(marks[0]);
    node.content.append(marks[1]);
    view.contents.set(`${id}/${held}`, marks);
  }
  const walker = document.createTreeWalker(parent, NodeFilter.SHOW_COMMENT);
  walker.currentNode = start;
  for (let node; (node = walker.nextNode()) && node.compareDocumentPosition(script) & 4; ) {
    const [, place] = /^content:(\d+)$/.exec(node.data) ?? [];
    if (place === undefined || view.contents.has(`${id}/${place}`)) continue;
    let end = node.nextSibling;
    for (let depth = 1; (depth += /^content:/.test(end.data) - (end.data === '/content')); ) end = end.nextSibling;
    view.contents.set(`${id}/${place}`, [node, end]);
  }
  const sent = start.nextSibling !== script;
  try {
    draw(parent, sent ? start.nextSibling : script, sent);
  } catch (error) {
    if (!(error instanceof Mismatch)) throw error;
    console.warn(`The server sent ${script.dataset.island} as the browser doesn't draw it, so it is drawn anew.`);
    while (start.nextSibling !== script) start.nextSibling.remove();
    draw(parent, script, false);
  }
};
const beginAll = (all) => all.forEach((island) => after(() => (begin(island), '')));

// The pages the links lead to, each asked for once the pointer is on its link.
const asked = new Map();
const fetched = (address) => {
  if (!asked.has(address)) {
    asked.set(address, fetch(address, { headers: { accept: 'text/html' } }));
    setTimeout(() => asked.delete(address), 5000);
  }
  return asked.get(address);
};

/** Opens a page of the site in this one. An island both pages have, given the same values, goes on as it is. */
let latest = 0;
async function open(address, moves) {
  const turn = ++latest;
  const answer = (await fetched(address)).clone();
  if (!answer.ok || !answer.headers.get('content-type')?.startsWith('text/html')) return location.assign(address);
  const next = new DOMParser().parseFromString(await answer.text(), 'text/html');
  if (turn !== latest) return;
  if (moves) history.pushState(null, '', answer.url + new URL(address).hash);
  const old = islands(document);
  const kept = new Set();
  for (const { script, start } of islands(next)) {
    const { island } = script.dataset;
    const at = old.findIndex((one) => one.script.dataset.island === island && one.script.textContent === script.textContent);
    if (at < 0 || !start || !old[at].start) continue;
    const [same] = old.splice(at, 1);
    while (start.nextSibling !== script) start.nextSibling.remove();
    for (let node = same.start.nextSibling; node !== same.script; node = same.start.nextSibling) script.before(node);
    script.id = same.script.id;
    kept.add(script.id);
  }
  for (const { script } of old) script.id && after(() => program.stop(script.id));
  document.title = next.title;
  for (const link of document.head.querySelectorAll('meta')) link.remove();
  for (const link of next.head.querySelectorAll('link[rel=stylesheet], style, meta')) {
    if (![...document.head.children].some((known) => known.isEqualNode(link))) document.head.append(link);
  }
  document.body.replaceWith(document.adoptNode(next.body));
  beginAll(islands(document).filter(({ script }) => !kept.has(script.id)));
  if (!moves) return;
  const target = location.hash && document.getElementById(decodeURIComponent(location.hash.slice(1)));
  if (target) target.scrollIntoView();
  else scrollTo(0, 0);
}

const inside = (event) => {
  const link = event.target.closest?.('a[href]');
  return link && !link.target && !link.download && link.origin === location.origin ? link : null;
};
addEventListener('pointerover', (event) => inside(event) && fetched(inside(event).href), { passive: true });
addEventListener('click', (click) => {
  const link = inside(click);
  if (!link || click.defaultPrevented || click.button || click.metaKey || click.ctrlKey || click.shiftKey || click.altKey) return;
  if (link.hash && link.pathname === location.pathname && link.search === location.search) return;
  click.preventDefault();
  open(link.href, true);
});
addEventListener('popstate', () => open(location.href, false));

program = await start(fetch(new URL('app.wasm', import.meta.url)), { ask });
beginAll(islands(document));
