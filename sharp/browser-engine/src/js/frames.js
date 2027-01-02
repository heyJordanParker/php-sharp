// The pages in a page: what an iframe shows, and a worker, which is a world of scripts with nothing to see. Each has every
// part of src/js for itself, and takes its turns with the page it is in.

// Each iframe's place, which stays while one page after another stands in it. `world` is the page of now.
const places = new Map();
function placeOf(element) {
  let place = places.get(element);
  if (!place) { place = { world: null, element, from: undefined }; places.set(element, place); }
  return place;
}
const inFrame = (element) => places.get(element)?.world ?? null;
// Whether the document had an iframe yet, and the one a script names by its place or its name.
let framed = false;
const framesIn = () => framed ? all(native.query(0, "iframe", true)) : NONE;
const frameAt = (key) => /^\d+$/.test(key) ? framesIn()[key] : framesIn().find((one) => (inFrame(one)?.name || one.getAttribute("name")) === key);
const sourceOf = (element) => `${element.getAttribute("src")} ${element.getAttribute("srcdoc")}`;

// Joins the page this one is in. Without `link` it is the page the test opened.
function join(link) {
  Object.assign(world, { window, page, receive, navigate, stored, gained, lost, lacksScripts: false, origin: location.origin, parent: null, holder: null, name: "", frameAt, count: () => framesIn().length, children: () => [...places.values()].filter((one) => one.world) });
  world.place = { world };
  if (link) {
    loop = link.loop;
    Object.assign(world, { parent: link.parent, holder: link.holder, name: link.name, place: link.place, lacksScripts: link.lacksScripts });
    if (link.origin !== undefined) world.origin = link.origin;
    window.origin = world.origin;
    window.name = link.name;
    if (link.place.element) {
      const put = (name, get) => Object.defineProperty(window, name, { get, set: (value) => Object.defineProperty(window, name, { value, writable: true, configurable: true, enumerable: true }), configurable: true, enumerable: true });
      put("parent", () => windowOf(world.parent.place));
      put("top", () => windowOf(loop.worlds[0].place));
      put("frameElement", () => world.parent.origin === world.origin && world.origin !== "null" ? link.place.element : null);
    }
  }
  // A page with no origin of its own keeps nothing.
  if (world.origin === "null") for (const name of ["localStorage", "sessionStorage"]) Object.defineProperty(window, name, { get() { throw new DOMException(`Failed to read the '${name}' property from 'Window': The document is sandboxed and lacks the 'allow-same-origin' flag.`, "SecurityError"); }, configurable: true });
  Object.defineProperty(window, "length", { get: () => framesIn().length, configurable: true, enumerable: true });
  loop.worlds.push(world);
}

// Opens what the iframe's attributes say, or what its page went to.
function openFrame(element, where) {
  const place = placeOf(element), old = place.world;
  const srcdoc = where ? null : element.getAttribute("srcdoc"), source = element.getAttribute("src");
  let url = where?.kind === "reload" ? old.window.location.href : where?.url ?? (srcdoc !== null ? "about:srcdoc" : source ? address(source) ?? "about:blank" : "about:blank");
  if (!/^(https?|about|data|blob):/.test(url)) url = "about:blank";
  closeFrame(place);
  place.from = sourceOf(element);
  const blob = url.startsWith("blob:") ? objects.get(url) : null;
  const text = srcdoc ?? (blob ? decoder.decode(blob._bytes) : null);
  const made = native.frame(element._i, url, text, where?.body ? where.type ?? "" : null, where?.body ?? "", where?.from ?? document.baseURI) ?? native.frame(element._i, "about:blank", "", null, "", "");
  const [page, at, number] = made, limits = element.hasAttribute("sandbox") ? new Set(element.getAttribute("sandbox").toLowerCase().split(/\s+/)) : null;
  const own = /^(about|blob):/.test(at) ? world.origin : undefined;
  page.start(at, clock.now, clock.now, Math.floor(Math.random() * 2 ** 31), null, {
    loop, parent: world, place, name: element.getAttribute("name") ?? "", origin: limits && !limits.has("allow-same-origin") || at.startsWith("data:") ? "null" : own, lacksScripts: !!limits && !limits.has("allow-scripts"),
    base: text !== null || at.startsWith("about:") ? document.baseURI : undefined,
    holder: {
      loaded: () => { if (!loaded) { loaded = true; loading -= 1; } if (place.world === child) attempt(() => dispatch(element, trusted("Event", "load"))); },
      go: (to) => task(() => { if (place.world === child) openFrame(element, to); }),
      focus: () => focusOn(element, false),
    },
  });
  let loaded = false;
  loading += 1;
  const child = place.world = page.world;
  child.number = number;
  child.finish = () => { if (!loaded) { loaded = true; loading -= 1; } };
  page.read();
  if (at === "about:blank") page.blank(); else if (!child.leaving) page.parsed();
  return child;
}
function closeFrame(place) {
  const old = place.world;
  if (!old) return;
  place.world = null;
  endWorld(old);
}
function endWorld(old) {
  for (const inner of old.children()) endWorld(inner.world);
  old.page.hide();
  old.gone = true;
  old.finish?.();
  loop.worlds = loop.worlds.filter((one) => one !== old);
  loop.tasks = loop.tasks.filter((one) => one.world !== old);
  loop.frames = loop.frames.filter((one) => one.world !== old);
  for (const [id, timer] of loop.timers) if (timer.world === old) loop.timers.delete(id);
  native.closeFrame(old.number);
}
// Closes what stood in iframes that left the document.
function closeLost() {
  if (places.size) for (const [element, place] of places) if (!element._isIn) { closeFrame(place); place.from = undefined; }
  if (modals.length || shown.length) lower((one) => !one._isIn);
}

// ---- A window as another page sees it

const windows = new Map();
function windowOf(place) {
  if (place.world === world) return window;
  let known = windows.get(place);
  if (!known) { known = new Proxy({}, far(place)); windows.set(place, known); }
  return known;
}
const isNear = (other) => other && other.origin === world.origin && world.origin !== "null";
const blocked = (what) => new DOMException(`Failed to read a named property '${String(what)}' from 'Window': Blocked a frame with origin "${world.origin}" from accessing a cross-origin frame.`, "SecurityError");
function far(place) {
  const shared = {
    postMessage: (data, target, ports) => sendTo(place, data, target, ports),
    close() {}, focus() {}, blur() {},
  };
  const common = {
    window: () => windowOf(place), self: () => windowOf(place), frames: () => windowOf(place),
    parent: () => windowOf((place.world.parent ?? place.world).place), top: () => windowOf(loop.worlds[0].place),
    closed: () => !place.world, opener: () => null, length: () => place.world?.count() ?? 0,
  };
  const where = { get href() { throw blocked("href"); }, set href(url) { place.world?.navigate(address(String(url)), {}); }, replace: (url) => place.world?.navigate(address(String(url)), { replace: true }) };
  const childAt = (key) => { const found = place.world?.frameAt(key); return found ? windowOf(found._world.placeOf(found)) : undefined; };
  return {
    get(_, key) {
      if (Object.hasOwn(shared, key)) return shared[key];
      if (Object.hasOwn(common, key)) return common[key]();
      const other = place.world;
      if (isNear(other)) return (typeof key === "string" ? childAt(key) : undefined) ?? Reflect.get(other.window, key);
      if (key === "location") return where;
      const inner = typeof key === "string" ? childAt(key) : undefined;
      if (inner || key === "then" || typeof key === "symbol") return inner;
      throw blocked(key);
    },
    set(_, key, value) {
      if (key === "location") { place.world?.navigate(address(String(value)), {}); return true; }
      if (!isNear(place.world)) throw blocked(key);
      return Reflect.set(place.world.window, key, value);
    },
    has: (_, key) => isNear(place.world) ? key in place.world.window : Object.hasOwn(shared, key) || Object.hasOwn(common, key) || key === "location",
    deleteProperty: (_, key) => { if (!isNear(place.world)) throw blocked(key); return Reflect.deleteProperty(place.world.window, key); },
    ownKeys: () => isNear(place.world) ? Reflect.ownKeys(place.world.window) : [],
    getOwnPropertyDescriptor(_, key) { if (!isNear(place.world)) return undefined; const one = Reflect.getOwnPropertyDescriptor(place.world.window, key); return one && { ...one, configurable: true }; },
    defineProperty(_, key, one) { if (!isNear(place.world)) throw blocked(key); return Reflect.defineProperty(place.world.window, key, one); },
    getPrototypeOf: () => isNear(place.world) ? Reflect.getPrototypeOf(place.world.window) : null,
  };
}

// ---- Messages between them

function sendTo(place, data, target, ports) {
  const options = typeof target === "object" && target ? target : { targetOrigin: target, transfer: ports };
  const to = String(options.targetOrigin ?? "/");
  let wanted = null;
  if (to === "/") wanted = world.origin;
  else if (to !== "*") { const parts = native.url(to, ""); if (!parts) throw new DOMException(`Invalid target origin '${to}' in a call to 'postMessage'.`, "SyntaxError"); wanted = parts[1]; }
  const copy = structuredClone(data), from = world.place, origin = world.origin, given = portsOf(options.transfer);
  task(() => {
    const other = place.world;
    if (!other || (wanted !== null && other.origin !== wanted)) return;
    other.attempt(() => other.receive(copy, { origin, from, ports: given }));
  });
}
const portsOf = (transfer) => [...transfer ?? []].filter((one) => one?._isPort);
function receive(data, { origin = "", from = null, ports = [] }) {
  dispatch(window, trusted("MessageEvent", "message", { data: structuredClone(data), origin, source: from ? windowOf(from) : null, ports: Object.freeze([...ports]) }));
}
// Tells the other pages of this origin what this one stored.
function tellStored(kind, key, oldValue, newValue) {
  if (oldValue === newValue) return;
  for (const other of loop.worlds) if (other !== world && other.origin === world.origin && !other.isWorker) { const url = location.href; loop.tasks.push({ world: other, order: loop.order += 1, run: () => other.stored(kind, key, oldValue, newValue, url) }); }
}
function stored(kind, key, oldValue, newValue, url) { dispatch(window, trusted("StorageEvent", "storage", { key, oldValue, newValue, url, storageArea: kind === "local" ? window.localStorage : window.sessionStorage })); }

// ---- The focus, which one page of them has

function gained() { dispatch(window, trusted("FocusEvent", "focus")); }
function lost() {
  const old = focus;
  if (old) { focus = null; native.focus(-1, false); const inner = inFrame(old); if (inner) inner.lost(); else { committed(old); dispatch(old, trusted("FocusEvent", "blur", { view: window, composed: true })); dispatch(old, trusted("FocusEvent", "focusout", { view: window, composed: true, bubbles: true })); } }
  dispatch(window, trusted("FocusEvent", "blur"));
}

let size = null;
function resized() {
  const now = `${native.view(0)} ${native.view(1)}`;
  if (size !== null && size !== now) attempt(() => dispatch(window, trusted("Event", "resize")));
  size = now;
}

// ---- Nodes that move from one document to another

// Makes a node of another page's one of this document: the same object, with what it holds and its listeners.
function adopt(node) {
  const from = node._world;
  const before = from.listed(node);
  const ids = native.adopt(from.number ?? 0, node._i);
  from.release(node);
  before.forEach((one, index) => {
    for (const key of ["_childNodes", "_children", "_style", "_data", "_name", "_tag", "_classes"]) delete one[key];
    one._i = ids[index];
    const kind = native.kind(one._i);
    Object.setPrototypeOf(one, (kind === 1 ? elementClass(native.space(one._i), native.name(one._i)) : kind === 3 ? Text : kind === 8 ? Comment : DocumentFragment).prototype);
    nodes[one._i] = one;
  });
}
function listed(node) { const all = []; const walk = (one) => { all.push(one); for (const child of one.childNodes) walk(child); }; walk(node); return all; }
Object.assign(world, { listed, release: remove, placeOf });
Object.defineProperty(Node.prototype, "_world", { value: world });

// ---- Workers

class WorkerGlobalScope extends EventTarget {}
class DedicatedWorkerGlobalScope extends WorkerGlobalScope {}
class Worker extends EventTarget {
  constructor(url, options = {}) {
    super();
    const href = address(String(url));
    if (!href) throw new DOMException(`Failed to construct 'Worker': Invalid URL '${url}'.`, "SyntaxError");
    const [page, number] = native.worker(href), owner = world;
    const place = { world: null };
    page.start(href, clock.now, clock.now, Math.floor(Math.random() * 2 ** 31), null, {
      loop, parent: world, place, name: String(options.name ?? ""), origin: world.origin, lacksScripts: false, holder: null,
    });
    const inner = this._inner = place.world = page.world;
    Object.assign(inner, { number, isWorker: true });
    page.work((data, ports) => this._tell(data, ports), () => this.terminate());
    this._owner = owner;
    workers.add(this);
    task(() => {
      const answer = request("GET", href, [], null, "worker");
      if (answer.failed || answer.status >= 400) { dispatch(this, trusted("Event", "error")); return; }
      if (!inner.gone) inner.attempt(() => page.begin(answer.text(), answer.url, options.type === "module", (message) => dispatch(this, trusted("ErrorEvent", "error", { message, filename: href, cancelable: true }))));
    });
  }
  _tell(data, ports) { task(() => { if (!this._inner.gone) dispatch(this, trusted("MessageEvent", "message", { data: structuredClone(data), ports })); }); }
  postMessage(data, options) {
    const inner = this._inner, copy = structuredClone(data), ports = portsOf(Array.isArray(options) ? options : options?.transfer);
    task(() => { if (!inner.gone) inner.attempt(() => inner.receive(copy, { ports })); });
  }
  terminate() { if (!this._inner.gone) endWorld(this._inner); workers.delete(this); }
}
handlers(Worker, ["message", "messageerror", "error"]);
const workers = new Set();
Object.defineProperty(window, "Worker", { value: Worker, writable: true, configurable: true });
const UNSEEN = ["window", "document", "parent", "top", "frames", "frameElement", "opener", "length", "localStorage", "sessionStorage", "alert", "confirm", "prompt", "print", "open", "history", "customElements", "getComputedStyle", "matchMedia", "screen", "visualViewport", "innerWidth", "innerHeight", "outerWidth", "outerHeight", "scrollX", "scrollY", "pageXOffset", "pageYOffset", "scroll", "scrollTo", "scrollBy", "getSelection", "Image", "Option", "Audio", "Document", "HTMLDocument", "Node", "Element", "HTMLElement", "Window", "DOMParser", "XMLSerializer", "MutationObserver", "ResizeObserver", "IntersectionObserver"];
Object.assign(page, {
  world,
  // Makes this world a worker's, where nothing of a page is.
  work(tell, close) {
    for (const name of UNSEEN) { delete window[name]; delete lates[name]; }
    for (const name in lates) if (/^(HTML|CSS|StyleSheet|MediaList|XPath|TreeWalker|NodeIterator)/.test(name)) delete lates[name];
    Object.setPrototypeOf(WorkerGlobalScope.prototype, new Proxy(EventTarget.prototype, {
      has: (target, key) => key in target || key in lates,
      get: (target, key, self) => key in target ? Reflect.get(target, key, self) : key in lates ? lateNamed(key) : undefined,
    }));
    Object.setPrototypeOf(window, DedicatedWorkerGlobalScope.prototype);
    Object.assign(window, {
      WorkerGlobalScope, DedicatedWorkerGlobalScope, close,
      postMessage: (data, options) => { const copy = structuredClone(data); tell(copy, portsOf(Array.isArray(options) ? options : options?.transfer)); },
      importScripts: (...urls) => { for (const url of urls) { const href = address(String(url)), answer = request("GET", href, [], null, "script"); if (answer.failed || answer.status >= 400) throw new DOMException(`Failed to execute 'importScripts': The script at '${href}' failed to load.`, "NetworkError"); native.run(answer.text(), href, 1); } },
    });
  },
  begin(code, url, isModule, fail) {
    world.fail = fail;
    if (isModule) { native.module(url, code).then(undefined, report); checkpoint(); } else calling(() => native.run(code, url, 1));
  },
});
