// The page's tree. Each node is a number of the engine's, and its object here is made when a script first asks for it.

const HTML = "http://www.w3.org/1999/xhtml", SVG = "http://www.w3.org/2000/svg", MATHML = "http://www.w3.org/1998/Math/MathML";
const nodes = [];
let changes = 0;
const classes = {};
const svgClasses = {};
const registry = new Map();
const upgrading = [];

function at(id) {
  if (id < 0) return null;
  const known = nodes[id];
  if (known) return known;
  const kind = native.kind(id);
  const type = kind === 1 ? elementClass(native.space(id), native.name(id)) : kind === 3 ? Text : kind === 8 ? Comment : kind === 11 ? native.host(id) < 0 ? DocumentFragment : ShadowRoot : Document;
  const node = Object.create(type.prototype);
  node._i = id;
  nodes[id] = node;
  return node;
}
function elementClass(space, name) {
  if (space === 0) return classes[name] ?? (name.includes("-") ? HTMLElement : HTMLUnknownElement);
  return space === 1 ? svgClasses[name] ?? SVGElement : Element;
}
const all = (ids) => {
  const found = new Array(ids.length);
  for (let i = 0; i < ids.length; i += 1) found[i] = at(ids[i]);
  return found;
};

// A list that stays as it was made.
class NodeList {
  get length() { return this._items.length; }
  item(index) { return this[index >>> 0] ?? null; }
  forEach(run, self) { for (let i = 0; i < this.length; i += 1) run.call(self, this[i], i, this); }
}
class HTMLCollection {
  get length() { return this._items.length; }
  item(index) { return this[index >>> 0] ?? null; }
  namedItem(name) { for (const one of this) if (one.id === name || (one.namespaceURI === HTML && one.getAttribute("name") === name)) return one; return null; }
}
for (const name of ["entries", "keys", "values", Symbol.iterator]) Object.defineProperty(NodeList.prototype, name, { value: Array.prototype[name], writable: true, configurable: true });
Object.defineProperty(HTMLCollection.prototype, Symbol.iterator, { value: Array.prototype.values, writable: true, configurable: true });

function fixed(items, type = NodeList) {
  const list = Object.create(type.prototype);
  Object.defineProperty(list, "_items", { value: items });
  for (let i = 0; i < items.length; i += 1) list[i] = items[i];
  return list;
}

// A list that follows the tree: it is read again after a change.
function live(read, type = HTMLCollection) {
  let seen = -1, items = [];
  const fresh = () => {
    if (seen !== changes) { seen = changes; items = read(); }
    return items;
  };
  const list = Object.create(type.prototype, { _items: { get: fresh, configurable: true } });
  return new Proxy(list, {
    get(target, key, receiver) {
      if (typeof key === "string") {
        const index = Number(key);
        if (Number.isInteger(index)) return fresh()[index];
        if (!(key in target) && type !== NodeList) return receiver.namedItem(key) ?? undefined;
      }
      return Reflect.get(target, key, target);
    },
    has: (target, key) => typeof key === "string" && /^\d+$/.test(key) ? Number(key) < fresh().length : key in target,
    ownKeys: () => [...fresh().keys()].map(String),
    getOwnPropertyDescriptor: (target, key) => typeof key === "string" && /^\d+$/.test(key) && Number(key) < fresh().length ? { value: fresh()[key], enumerable: true, configurable: true } : undefined,
  });
}

// ---- Watching changes

const observers = new Set();
let notified = false;
class MutationObserver {
  constructor(callback) { this._callback = callback; this._watched = new Map(); this._records = []; }
  observe(target, options = {}) {
    const o = { ...options };
    if (o.attributes === undefined && (o.attributeFilter || o.attributeOldValue)) o.attributes = true;
    if (o.characterData === undefined && o.characterDataOldValue) o.characterData = true;
    if (!o.childList && !o.attributes && !o.characterData) throw new TypeError("MutationObserver.observe takes childList, attributes or characterData");
    this._watched.set(target, o);
    observers.add(this);
  }
  disconnect() { this._watched.clear(); this._records = []; observers.delete(this); }
  takeRecords() { const records = this._records; this._records = []; return records; }
}
class MutationRecord {}
const NONE = [];
function record(type, target, more) {
  for (const observer of observers) {
    let node = target, chosen = null;
    while (node) {
      const o = observer._watched.get(node);
      if (o && o[type] && (node === target || o.subtree) && !(type === "attributes" && o.attributeFilter && !o.attributeFilter.includes(more.attributeName))) {
        chosen = { old: chosen?.old || (type === "attributes" ? o.attributeOldValue : o.characterDataOldValue) };
      }
      node = node.parentNode;
    }
    if (!chosen) continue;
    observer._records.push(Object.assign(new MutationRecord(), {
      type, target, addedNodes: fixed(NONE), removedNodes: fixed(NONE), previousSibling: null, nextSibling: null, attributeName: null, attributeNamespace: null,
      ...more, oldValue: chosen.old ? more.oldValue ?? null : null,
    }));
    if (!notified) { notified = true; queueMicrotask(notify); }
  }
}
function notify() {
  notified = false;
  for (const observer of [...observers]) {
    const records = observer.takeRecords();
    if (!records.length) continue;
    try { observer._callback(records, observer); } catch (error) { report(error); }
  }
}

// ---- Changing the tree

const SCRIPT = 1, CUSTOM = 2, LOADS = 4;
const started = new WeakSet();

function insert(parent, child, before) {
  if (child?._i === undefined) throw new TypeError("The child is no Node");
  if (child._world !== world) adopt(child);
  if (child === before) before = child.nextSibling;
  if (child.nodeType === 9) throw new DOMException("A document can't be a child.", "HierarchyRequestError");
  if (before && before.parentNode !== parent) throw new DOMException("The node before which the new node is to be inserted is not a child of this node.", "NotFoundError");
  if (child === parent || (child.firstChild && child.contains(parent))) throw new DOMException("The new child element contains the parent.", "HierarchyRequestError");
  const added = child.nodeType === 11 ? [...child.childNodes] : [child];
  const following = before ?? null, leading = observers.size ? (before ? before.previousSibling : parent.lastChild) : null;
  if (observers.size && child.nodeType === 11 && added.length) record("childList", child, { removedNodes: fixed(added) });
  const arrivals = [];
  for (const node of added) {
    if (node._owner) node._owner = undefined;
    const from = child.nodeType === 11 ? null : node.parentNode;
    const previous = observers.size ? node.previousSibling : null, next = observers.size ? node.nextSibling : null;
    const wasConnected = (registry.size > 0 || places.size > 0) && node._isIn;
    if (wasConnected && places.size) for (const [element, place] of places) if (node.contains(element)) { closeFrame(place); place.from = undefined; }
    if (followed.length) { const old = node.parentNode; if (old) beforeRemove(old, node); beforeInsert(parent, 1, before); }
    const holds = native.insert(parent._i, node._i, before ? before._i : -1);
    changes += 1;
    if (from && observers.size) record("childList", from, { removedNodes: fixed([node]), previousSibling: previous, nextSibling: next });
    if (holds) arrivals.push([node, holds, wasConnected]);
  }
  if (observers.size && added.length) record("childList", parent, { addedNodes: fixed(added), previousSibling: leading === child ? null : leading, nextSibling: following });
  for (const one of arrivals) arrived(...one);
  if (shadowed) tellSlots();
  return child;
}

// What a subtree that came into the document starts: its custom elements, its scripts and its loads.
function arrived(node, holds, wasConnected) {
  if (!node._isIn) return;
  if (holds & CUSTOM && registry.size && !isOf(parsed, node)) for (const element of customs(node)) { if (wasConnected) left(element); upgrade(element); connected(element); }
  if (holds & LOADS) loads();
  if (holds & SCRIPT) for (const script of within(node, "script")) runScript(script);
}
// Fields say whether they are valid, and options whether they are chosen, only when somebody asks.
const ready = (selector) => { if (String(selector).includes("valid")) showValidity(); if (String(selector).includes("checked")) showChosen(); };
const within = (node, selector) => node.nodeType === 1 || node.nodeType === 11 || node.nodeType === 9
  ? [...(node.nodeType === 1 && node.matches(selector) ? [node] : []), ...all(native.query(node._i, selector, true))] : [];

function remove(node) {
  const parent = node.parentNode;
  if (!parent) return;
  const previous = observers.size ? node.previousSibling : null, next = observers.size ? node.nextSibling : null;
  const custom = registry.size > 0 && node._isIn ? customs(node) : NONE;
  const focused = focus && (focus === node || node.contains(focus));
  if (followed.length) beforeRemove(parent, node);
  native.remove(node._i);
  changes += 1;
  if (focused) focus = null;
  closeLost();
  if (observers.size) record("childList", parent, { removedNodes: fixed([node]), previousSibling: previous, nextSibling: next });
  for (const element of custom) left(element);
  if (shadowed) tellSlots();
}
// The custom elements of a subtree, also those in its shadow trees.
const customs = (node) => all(native.customs(node._i));

// The element that the parser makes now. What its constructor gives it starts once the element itself is in the page.
let parsed = null;
function isOf(element, node) {
  if (element) for (let one = node; one; one = above(one)) if (one === element) return true;
  return false;
}
// Starts the custom elements that the parser read since.
function wake() {
  if (registry.size) for (const element of customs(document)) {
    if (!element._custom) {
      native.microtasks();
      parsed = element;
      try { upgrade(element); } finally { parsed = null; }
      connected(element);
      if (shadowed) for (const inner of customs(element)) if (rootOf(inner) !== rootOf(element)) { upgrade(inner); connected(inner); }
    } else connected(element);
  }
}

function left(element) {
  if (!element._connected) return;
  element._connected = false;
  react(element, "disconnectedCallback");
}
function connected(element) {
  if (element._connected || !element._custom || !element._isIn) return;
  element._connected = true;
  react(element, "connectedCallback");
}
function react(element, name, ...given) {
  if (!element._custom || typeof element[name] !== "function") return;
  try { element[name](...given); } catch (error) { report(error); }
}
function upgrade(element) {
  const made = registry.get(element._is ?? element.localName);
  if (!made || element._custom) return;
  upgrading.push(element);
  try {
    new made.type();
    element._custom = made;
  } catch (error) {
    report(error);
    return;
  } finally {
    upgrading.pop();
  }
  for (const name of made.watched) if (element.hasAttribute(name)) react(element, "attributeChangedCallback", name, null, element.getAttribute(name), null);
}

const asNode = (item) => item?._i !== undefined ? item : document.createTextNode(String(item));
function together(items) {
  if (items.length === 1) return asNode(items[0]);
  const fragment = document.createDocumentFragment();
  for (const item of items) fragment.appendChild(asNode(item));
  return fragment;
}

function parseInto(target, context, html, makesShadows = false) {
  const removed = observers.size ? [...target.childNodes] : NONE;
  const custom = registry.size ? customs(target).filter((element) => element !== target && element._custom) : NONE;
  const focused = focus && target.contains(focus) && focus !== target;
  if (followed.length) eachEnd((node) => node === target || target.contains(node) ? [target, 0] : null);
  const holds = native.setHtml(target._i, context._i, String(html), makesShadows);
  changes += 1;
  if (focused) focus = null;
  closeLost();
  for (const element of custom) left(element);
  if (holds & SCRIPT) for (const script of within(target, "script")) started.add(script);
  if (observers.size) record("childList", target, { addedNodes: target.childNodes, removedNodes: fixed(removed) });
  if (makesShadows) shadowed = true;
  if (holds & ~SCRIPT) arrived(target, holds & ~SCRIPT, false);
  if (shadowed) tellSlots();
}

class Node extends EventTarget {
  constructor() {
    super();
    const made = upgrading.at(-1);
    if (made) { Object.setPrototypeOf(made, new.target.prototype); return made; }
    for (const [name, one] of registry) {
      if (one.type !== new.target) continue;
      this._i = native.element(0, one.extends ?? name);
      this._custom = one;
      if (one.extends) this._is = name;
      nodes[this._i] = this;
      return this;
    }
    throw new TypeError("Illegal constructor");
  }
  // These stand here as the standard has it, since a sanitizer reads them by the getters of this class alone.
  get nodeType() { return this._nodeType ?? native.kind(this._i); }
  get nodeName() { return this._nodeName; }
  get nodeValue() { return this instanceof CharacterData ? this.data : null; }
  set nodeValue(value) { if (this instanceof CharacterData) this.data = value; }
  get baseURI() { return document.baseURI; }
  get parentNode() { return at(native.parent(this._i)); }
  get parentElement() { const parent = this.parentNode; return parent?.nodeType === 1 ? parent : null; }
  get firstChild() { return at(native.first(this._i)); }
  get lastChild() { return at(native.last(this._i)); }
  get nextSibling() { return at(native.next(this._i)); }
  get previousSibling() { return at(native.previous(this._i)); }
  get childNodes() { return this._childNodes ??= live(() => all(native.children(this._i)), NodeList); }
  get ownerDocument() {
    if (this._isIn) return this === document ? null : document;
    let root = this;
    for (let up; (up = root.parentNode);) root = up;
    return root.nodeType === 9 ? root === this ? null : root : root._owner ?? document;
  }
  // Whether the page holds the node. A script also calls one connected that another document holds.
  get _isIn() { return native.connected(this._i); }
  get isConnected() { return this._isIn || rootOf(this).nodeType === 9; }
  getRootNode(options) { const root = rootOf(this); return options?.composed && root instanceof ShadowRoot ? root.host.getRootNode(options) : root; }
  hasChildNodes() { return native.first(this._i) >= 0; }
  appendChild(child) { return insert(this, child, null); }
  insertBefore(child, before) { return insert(this, child, before ?? null); }
  removeChild(child) {
    if (child?.parentNode !== this) throw new DOMException("The node to be removed is not a child of this node.", "NotFoundError");
    remove(child);
    return child;
  }
  replaceChild(child, old) {
    if (old?.parentNode !== this) throw new DOMException("The node to be replaced is not a child of this node.", "NotFoundError");
    if (child !== old) { const next = old.nextSibling; remove(old); insert(this, child, next === child ? child.nextSibling : next); }
    return old;
  }
  contains(other) { return !!other && native.contains(this._i, other._i); }
  compareDocumentPosition(other) { return native.position(this._i, other._i); }
  isSameNode(other) { return this === other; }
  isEqualNode(other) {
    if (!other || this.nodeType !== other.nodeType) return false;
    return this.nodeType === 1 || this.nodeType === 11 ? native.html(this._i, true) === native.html(other._i, true) : this.nodeValue === other.nodeValue;
  }
  get textContent() { return this.nodeType === 9 ? null : native.text(this._i); }
  set textContent(value) {
    if (this instanceof CharacterData) { this.data = value; return; }
    const text = value == null ? "" : String(value);
    for (const child of all(native.children(this._i))) remove(child);
    if (text) insert(this, document.createTextNode(text), null);
  }
  normalize() {
    for (const child of [...this.childNodes]) {
      if (child.nodeType !== 3) { child.normalize(); continue; }
      const before = child.previousSibling;
      if (!child.data) remove(child);
      else if (before?.nodeType === 3) { const size = before.length; before.appendData(child.data); if (followed.length) eachEnd((node, offset) => node === child ? [before, size + offset] : null); remove(child); }
    }
  }
  cloneNode(deep = false) {
    const copy = at(native.clone(this._i, !!deep)), owner = this.ownerDocument;
    if (this.nodeType === 9) { Object.setPrototypeOf(copy, InertDocument.prototype); copy._kind = this._kind; copy._type = this._type; }
    else if (owner !== document) copy._owner = owner;
    if (owner !== document && (owner ?? this)._kind) sameNames(this, copy);
    if (registry.size) for (const element of customs(copy)) upgrade(element);
    const from = deep ? within(this, "input,textarea,select,option") : [this], to = deep ? within(copy, "input,textarea,select,option") : [copy];
    from.forEach((one, i) => { for (const name of ["_value", "_checked", "_selected"]) if (one[name] !== undefined) to[i][name] = one[name]; });
    return copy;
  }
  lookupNamespaceURI() { return this.namespaceURI ?? HTML; }
  lookupPrefix() { return null; }
  isDefaultNamespace(space) { return space === HTML; }
  get [Symbol.toStringTag]() { return this.constructor.name; }
}
for (const [name, value] of Object.entries({
  ELEMENT_NODE: 1, ATTRIBUTE_NODE: 2, TEXT_NODE: 3, CDATA_SECTION_NODE: 4, PROCESSING_INSTRUCTION_NODE: 7, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_TYPE_NODE: 10, DOCUMENT_FRAGMENT_NODE: 11,
  DOCUMENT_POSITION_DISCONNECTED: 1, DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4, DOCUMENT_POSITION_CONTAINS: 8, DOCUMENT_POSITION_CONTAINED_BY: 16,
})) {
  Object.defineProperty(Node, name, { value, enumerable: true });
  Object.defineProperty(Node.prototype, name, { value, enumerable: true });
}

const childNode = {
  before(...items) { const parent = this.parentNode; if (parent) insert(parent, together(items), this); },
  after(...items) { const parent = this.parentNode; if (parent) { const next = this.nextSibling; const added = together(items); insert(parent, added, next === added ? added.nextSibling : next); } },
  replaceWith(...items) { const parent = this.parentNode; if (!parent) return; const next = this.nextSibling; remove(this); const added = together(items); insert(parent, added, next === added ? null : next); },
  remove() { remove(this); },
};
const isElement = (node) => node?.nodeType === 1;
const sibling = {
  get nextElementSibling() { let node = this.nextSibling; while (node && !isElement(node)) node = node.nextSibling; return node; },
  get previousElementSibling() { let node = this.previousSibling; while (node && !isElement(node)) node = node.previousSibling; return node; },
};
const parentNode = {
  get children() { return this._children ??= live(() => all(native.children(this._i)).filter(isElement)); },
  get childElementCount() { return this.children.length; },
  get firstElementChild() { let node = this.firstChild; while (node && !isElement(node)) node = node.nextSibling; return node; },
  get lastElementChild() { let node = this.lastChild; while (node && !isElement(node)) node = node.previousSibling; return node; },
  append(...items) { insert(this, together(items), null); },
  prepend(...items) { insert(this, together(items), this.firstChild); },
  replaceChildren(...items) { for (const child of [...this.childNodes]) remove(child); if (items.length) this.append(...items); },
  querySelector(selector) { ready(selector); return at(native.query(this._i, String(selector), false)[0] ?? -1); },
  querySelectorAll(selector) { ready(selector); return fixed(all(native.query(this._i, String(selector), true))); },
};
const byName = {
  getElementsByTagName(name) { if (String(name).includes(":")) return live(() => all(native.query(this._i, "*", true)).filter((one) => one.tagName === name)); const selector = name === "*" ? "*" : CSS.escape(String(name)); return live(() => all(native.query(this._i, selector, true))); },
  getElementsByTagNameNS(_space, name) { return this.getElementsByTagName(name); },
  getElementsByClassName(name) { const selector = String(name).trim().split(/\s+/).map((one) => "." + CSS.escape(one)).join(""); return live(() => selector === "." ? [] : all(native.query(this._i, selector, true))); },
};
const mix = (type, ...members) => { for (const one of members) Object.defineProperties(type.prototype, Object.getOwnPropertyDescriptors(one)); };

class CharacterData extends Node {
  get data() { return native.text(this._i); }
  set data(value) { this._replace(0, this.length, value == null ? "" : String(value)); }
  _replace(from, count, text) {
    const old = this.data;
    if (from < 0 || from > old.length) throw new DOMException(`The offset ${from} is larger than the node's length (${old.length}).`, "IndexSizeError");
    count = Math.min(count, old.length - from);
    if (followed.length) beforeText(this, from, count, text.length);
    native.setText(this._i, old.slice(0, from) + text + old.slice(from + count));
    changes += 1;
    if (observers.size) record("characterData", this, { oldValue: old });
  }
  get length() { return this.data.length; }
  appendData(text) { this._replace(this.length, 0, String(text)); }
  deleteData(from, count) { this._replace(from, count, ""); }
  insertData(from, text) { this._replace(from, 0, String(text)); }
  replaceData(from, count, text) { this._replace(from, count, String(text)); }
  substringData(from, count) { return this.data.slice(from, from + count); }
}
mix(CharacterData, childNode, sibling);
class Text extends CharacterData {
  constructor(text = "") { return document.createTextNode(text); }
  get _nodeType() { return 3; }
  get _nodeName() { return "#text"; }
  get assignedSlot() { const slot = at(native.slotOf(this._i)); return slot && rootOf(slot).mode === "open" ? slot : null; }
  get wholeText() { let node = this, text = ""; while (node.previousSibling?.nodeType === 3) node = node.previousSibling; while (node?.nodeType === 3) { text += node.data; node = node.nextSibling; } return text; }
  splitText(from) {
    const rest = document.createTextNode(this.data.slice(from));
    if (this.parentNode) {
      insert(this.parentNode, rest, this.nextSibling);
      if (followed.length) eachEnd((node, offset) => node === this && offset > from ? [rest, offset - from] : null);
    }
    this._replace(from, this.length, "");
    return rest;
  }
}
class Comment extends CharacterData {
  constructor(text = "") { return document.createComment(text); }
  get _nodeType() { return 8; }
  get _nodeName() { return "#comment"; }
}
class DocumentFragment extends Node {
  constructor() { return at(native.fragment()); }
  get _nodeName() { return "#document-fragment"; }
  getElementById(id) { return this.querySelector("#" + CSS.escape(String(id))); }
}
mix(DocumentFragment, parentNode);
class ShadowRoot extends DocumentFragment {
  get host() { return at(native.host(this._i)); }
  get mode() { return native.isClosed(this._i) ? "closed" : "open"; }
  get delegatesFocus() { return !!this._options?.delegatesFocus; }
  get slotAssignment() { return "named"; }
  get clonable() { return !!this._options?.clonable; }
  get serializable() { return !!this._options?.serializable; }
  get activeElement() { const found = focus && seenFrom(focus, this); return found && rootOf(found) === this ? found : null; }
  get fullscreenElement() { return null; }
  get pointerLockElement() { return null; }
  get styleSheets() { return fixed(all(native.query(this._i, "style,link", true)).map(sheetOf).filter(Boolean), StyleSheetList); }
  get adoptedStyleSheets() { return this._sheets ??= sheetList(this); }
  set adoptedStyleSheets(sheets) { this._sheets = sheetList(this, sheets); }
  get innerHTML() { return native.html(this._i, false); }
  set innerHTML(html) { parseInto(this, this.host, html ?? ""); }
  setHTMLUnsafe(html) { parseInto(this, this.host, html, true); }
  getHTML() { return this.innerHTML; }
  elementFromPoint(x, y) { return seenAt(x, y, this)[0] ?? null; }
  elementsFromPoint(x, y) { return seenAt(x, y, this); }
  getSelection() { return selection; }
  getAnimations() { return [...playing]; }
}

// ---- Shadow trees

// Whether the page has one yet. Most pages have none, and take the shorter way.
let shadowed = false;
function rootOf(node) { let up; while ((up = node.parentNode)) node = up; return node; }
// The node above this one as a person sees the page: its slot, its parent or the host of its tree.
const above = (node) => shadowed ? at(native.slotOf(node._i)) ?? node.parentNode ?? at(native.host(node._i)) : node.parentNode;
// The node that stands for `node` where `viewer` is: itself, or the host of the tree that hides it.
function seenFrom(node, viewer) {
  for (;;) {
    const root = rootOf(node);
    if (!(root instanceof ShadowRoot)) return node;
    for (let one = viewer; one; one = one instanceof ShadowRoot ? one.host : null) { one = rootOf(one); if (one === root) return node; }
    node = root.host;
  }
}
const seenAt = (x, y, viewer) => { const found = all(native.hit(x, y)); return shadowed ? [...new Set(found.map((one) => seenFrom(one, viewer)))].filter((one) => rootOf(one) === rootOf(viewer)) : found; };
// Tells each slot whose nodes changed.
const toTell = new Set();
function tellSlots() {
  for (const slot of all(native.changedSlots())) {
    if (!toTell.size) queueMicrotask(() => { const slots = [...toTell]; toTell.clear(); for (const one of slots) dispatch(one, trusted("Event", "slotchange", { bubbles: true })); });
    toTell.add(slot);
  }
}
// The sheets a script gave a document or a shadow root, which it may add to in place.
function sheetList(root, sheets = []) {
  const put = (all) => { for (const one of all) if (!(one instanceof CSSStyleSheet) || !one._made) throw new DOMException("Can't adopt non-constructed stylesheets.", "NotAllowedError"); native.adoptSheets(root._i, all.map((one) => one._element._i)); };
  const list = [...sheets];
  put(list);
  let waits = false;
  return new Proxy(list, { set(target, key, value) { target[key] = value; if (!waits) { waits = true; Promise.resolve().then(() => { waits = false; put([...target].filter(Boolean)); }); } return true; } });
}
// Each element under this one that fits, in the order of the page, also in shadow trees.
const pierced = (node, selector) => all(shadowed ? native.pierce(node._i, selector) : native.query(node._i, selector, true));

class DOMTokenList {
  constructor(element, name) { this._element = element; this._name = name; }
  _read() { return [...new Set((this._element.getAttribute(this._name) ?? "").split(/[\t\n\f\r ]+/).filter(Boolean))]; }
  _write(tokens) { const text = tokens.join(" "); if (text || this._element.hasAttribute(this._name)) this._element.setAttribute(this._name, text); }
  _check(tokens) {
    for (const token of tokens) {
      if (token === "") throw new DOMException("The token provided must not be empty.", "SyntaxError");
      if (/[\t\n\f\r ]/.test(token)) throw new DOMException(`The token provided ('${token}') contains HTML space characters, which are not valid in tokens.`, "InvalidCharacterError");
    }
  }
  get length() { return this._read().length; }
  get value() { return this._element.getAttribute(this._name) ?? ""; }
  set value(text) { this._element.setAttribute(this._name, text); }
  item(index) { return this._read()[index] ?? null; }
  contains(token) { return this._read().includes(String(token)); }
  add(...tokens) { tokens = tokens.map(String); this._check(tokens); this._write([...new Set([...this._read(), ...tokens])]); }
  remove(...tokens) { tokens = tokens.map(String); this._check(tokens); this._write(this._read().filter((one) => !tokens.includes(one))); }
  toggle(token, force) { token = String(token); this._check([token]); const on = force === undefined ? !this.contains(token) : !!force; if (on !== this.contains(token)) on ? this.add(token) : this.remove(token); return on; }
  replace(old, next) { this._check([old, next]); const tokens = this._read(); const index = tokens.indexOf(old); if (index < 0) return false; tokens[index] = next; this._write([...new Set(tokens)]); return true; }
  supports(token) { return ["stylesheet", "preload", "modulepreload", "prefetch", "icon", "noopener", "noreferrer", "allow-scripts", "allow-same-origin"].includes(token); }
  forEach(run, self) { this._read().forEach((one, index) => run.call(self, one, index, this)); }
  entries() { return this._read().entries(); }
  keys() { return this._read().keys(); }
  values() { return this._read().values(); }
  [Symbol.iterator]() { return this._read().values(); }
  toString() { return this.value; }
}

class Attr {
  constructor(element, name, value) { this._element = element; this.name = this.localName = this.nodeName = name; this._value = value; this.specified = true; this.namespaceURI = null; this.prefix = null; this.nodeType = 2; }
  get ownerElement() { return this._element; }
  get value() { return this._element?.getAttribute(this.name) ?? this._value; }
  set value(text) { if (this._element) this._element.setAttribute(this.name, text); this._value = String(text); }
  get nodeValue() { return this.value; }
  set nodeValue(text) { this.value = text; }
  get textContent() { return this.value; }
}
class NamedNodeMap {
  get length() { return native.attributes(this._element._i).length; }
  item(index) { const name = native.attributes(this._element._i)[index]; return name === undefined ? null : new Attr(this._element, name); }
  getNamedItem(name) { return this._element.getAttributeNode(name); }
  getNamedItemNS(_space, name) { return this._element.getAttributeNode(name); }
  setNamedItem(attribute) { return this._element.setAttributeNode(attribute); }
  removeNamedItem(name) { const attribute = this.getNamedItem(name); this._element.removeAttribute(name); return attribute; }
  *[Symbol.iterator]() { for (const name of native.attributes(this._element._i)) yield new Attr(this._element, name); }
}
// Live, as React empties an element by removing its first attribute until none is left.
const attributeMap = (element) => new Proxy(Object.create(NamedNodeMap.prototype, { _element: { value: element } }), {
  get(target, key) {
    if (typeof key === "string" && /^\d+$/.test(key)) return target.item(Number(key)) ?? undefined;
    return key in target ? Reflect.get(target, key, target) : typeof key === "string" ? target.getNamedItem(key) ?? undefined : undefined;
  },
});

const camel = (name) => name.replace(/-([a-z])/g, (_, letter) => letter.toUpperCase());
const kebab = (name) => name.replace(/[A-Z]/g, (letter) => "-" + letter.toLowerCase());

// The styles of an element's `style`, of a rule, or as they came out.
class CSSStyleDeclaration {
  get cssText() { return this._text(); }
  set cssText(text) { this._replace(String(text)); }
  get length() { return this._names().length; }
  get parentRule() { return this._rule ?? null; }
  item(index) { return this._names()[index] ?? ""; }
  getPropertyValue(name) { return this._get(String(name)); }
  getPropertyPriority(name) { return new RegExp(`(^|;)\\s*${String(name).replace(/[^\w-]/g, "")}\\s*:[^;]*!important`).test(this._text()) ? "important" : ""; }
  setProperty(name, value, priority = "") { value == null || value === "" ? this._remove(String(name)) : this._set(String(name), String(value), priority === "important"); }
  removeProperty(name) { const old = this._get(String(name)); this._remove(String(name)); return old; }
  *[Symbol.iterator]() { yield* this._names(); }
}
for (const name of [...native.styleNames(), ...native.styleShorthands()]) {
  const member = { get() { return this._get(name); }, set(value) { this.setProperty(name, value); }, enumerable: true, configurable: true };
  Object.defineProperty(CSSStyleDeclaration.prototype, name, member);
  const short = camel(name.replace(/^-webkit-/, "webkit-"));
  if (short !== name) Object.defineProperty(CSSStyleDeclaration.prototype, short, member);
}
Object.defineProperty(CSSStyleDeclaration.prototype, "cssFloat", { get() { return this._get("float"); }, set(value) { this.setProperty("float", value); }, configurable: true });

const inlineStyle = (element) => Object.create(CSSStyleDeclaration.prototype, {
  _text: { value: () => { const text = element.getAttribute("style"); return text ? native.styleText(text) : ""; } },
  _replace: { value: (text) => { element.setAttribute("style", native.styleText(text)); } },
  _names: { value: () => { const text = element.getAttribute("style"); return text ? native.styleList(text) : []; } },
  _get: { value: (name) => { const text = element.getAttribute("style"); return text ? native.styleGet(text, name) : ""; } },
  _set: { value: (name, value, important) => { const old = element.getAttribute("style") ?? "", text = native.styleSet(old, name, value, important); if (text !== old) element.setAttribute("style", text); } },
  _remove: { value: (name) => { const old = element.getAttribute("style"); if (old) { const text = native.styleRemove(old, name); if (text !== old) element.setAttribute("style", text); } } },
});
const computedStyle = (element, pseudo) => {
  const refuse = () => { throw new DOMException("These styles are computed, and therefore read-only.", "NoModificationAllowedError"); };
  return Object.create(CSSStyleDeclaration.prototype, {
    _text: { value: () => "" }, _replace: { value: refuse }, _set: { value: refuse }, _remove: { value: refuse },
    _names: { value: () => native.styleNames() },
    _get: { value: (name) => native.computed(element._i, name, pseudo) },
  });
};

class DOMRectReadOnly {
  constructor(x = 0, y = 0, width = 0, height = 0) { this.x = x; this.y = y; this.width = width; this.height = height; }
  get left() { return Math.min(this.x, this.x + this.width); }
  get top() { return Math.min(this.y, this.y + this.height); }
  get right() { return Math.max(this.x, this.x + this.width); }
  get bottom() { return Math.max(this.y, this.y + this.height); }
  toJSON() { const { x, y, width, height, top, right, bottom, left } = this; return { x, y, width, height, top, right, bottom, left }; }
  static fromRect({ x, y, width, height } = {}) { return new this(x, y, width, height); }
}
class DOMRect extends DOMRectReadOnly {}
class DOMPointReadOnly {
  constructor(x = 0, y = 0, z = 0, w = 1) { Object.assign(this, { x, y, z, w }); }
  matrixTransform(matrix) { return DOMMatrix.fromMatrix(matrix).transformPoint(this); }
  toJSON() { const { x, y, z, w } = this; return { x, y, z, w }; }
  static fromPoint({ x, y, z, w } = {}) { return new this(x, y, z, w); }
}
class DOMPoint extends DOMPointReadOnly {}
// Sixteen numbers, a column after the other.
const FLAT = { a: 0, b: 1, c: 4, d: 5, e: 12, f: 13 }, SAME = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
const times = (one, other) => one.map((_, at) => { const row = at % 4, column = at - row; return one[row] * other[column] + one[row + 4] * other[column + 1] + one[row + 8] * other[column + 2] + one[row + 12] * other[column + 3]; });
const turned = (x, y, z, degrees) => {
  const long = Math.hypot(x, y, z), angle = degrees * Math.PI / 180, sin = Math.sin(angle), cos = Math.cos(angle), rest = 1 - cos;
  if (!long) return SAME;
  [x, y, z] = [x / long, y / long, z / long];
  return [cos + x * x * rest, y * x * rest + z * sin, z * x * rest - y * sin, 0, x * y * rest - z * sin, cos + y * y * rest, z * y * rest + x * sin, 0, x * z * rest + y * sin, y * z * rest - x * sin, cos + z * z * rest, 0, 0, 0, 0, 1];
};
const sixteen = (all) => all.length === 6 ? [all[0], all[1], 0, 0, all[2], all[3], 0, 0, 0, 0, 1, 0, all[4], all[5], 0, 1] : all;
const ANGLES = { deg: 1, rad: 180 / Math.PI, grad: 0.9, turn: 360 };
function matrixOf(text) {
  let all = SAME;
  for (const [, name, inner] of text.matchAll(/([a-z0-9]+)\(([^)]*)\)/gi)) {
    const [x = 0, y, z] = inner.split(",").map((one) => parseFloat(one) * (ANGLES[/[a-z]+$/.exec(one.trim())?.[0]] ?? 1)), skew = (angle) => Math.tan(angle * Math.PI / 180);
    const made = { matrix: () => sixteen(inner.split(",").map(Number)), matrix3d: () => inner.split(",").map(Number), translate: () => [...SAME.slice(0, 12), x, y ?? 0, 0, 1], translate3d: () => [...SAME.slice(0, 12), x, y, z, 1],
      translateX: () => [...SAME.slice(0, 12), x, 0, 0, 1], translateY: () => [...SAME.slice(0, 12), 0, x, 0, 1], translateZ: () => [...SAME.slice(0, 12), 0, 0, x, 1], scale: () => sixteen([x, 0, 0, y ?? x, 0, 0]), scaleX: () => sixteen([x, 0, 0, 1, 0, 0]), scaleY: () => sixteen([1, 0, 0, x, 0, 0]),
      rotate: () => turned(0, 0, 1, x), rotateZ: () => turned(0, 0, 1, x), rotateX: () => turned(1, 0, 0, x), rotateY: () => turned(0, 1, 0, x), skewX: () => sixteen([1, 0, skew(x), 1, 0, 0]), skewY: () => sixteen([1, skew(x), 0, 1, 0, 0]) }[name];
    if (!made) throw new DOMException(`Failed to parse '${text}'.`, "SyntaxError");
    all = times(all, made());
  }
  return all;
}
class DOMMatrixReadOnly {
  constructor(from) { const all = typeof from === "string" ? matrixOf(from) : from ? sixteen([...from]) : SAME; if (all.length !== 16) throw new TypeError("The sequence must contain 6 elements for a 2D matrix or 16 elements for a 3D matrix."); this._all = [...all]; }
  get is2D() { return [2, 3, 6, 7, 8, 9, 11, 14].every((at) => this._all[at] === 0) && this._all[10] === 1 && this._all[15] === 1; }
  get isIdentity() { return this._all.every((one, at) => one === SAME[at]); }
  multiply(other) { return new DOMMatrix(times(this._all, DOMMatrix.fromMatrix(other)._all)); }
  translate(x = 0, y = 0, z = 0) { return this.multiply(new DOMMatrix([...SAME.slice(0, 12), x, y, z, 1])); }
  scale(x = 1, y = x, z = 1, aroundX = 0, aroundY = 0, aroundZ = 0) { return this.translate(aroundX, aroundY, aroundZ).multiply(new DOMMatrix([x, 0, 0, 0, 0, y, 0, 0, 0, 0, z, 0, 0, 0, 0, 1])).translate(-aroundX, -aroundY, -aroundZ); }
  rotate(x = 0, y, z) { if (y === undefined && z === undefined) [x, z] = [0, x]; return this.rotateAxisAngle(0, 0, 1, z ?? 0).rotateAxisAngle(0, 1, 0, y ?? 0).rotateAxisAngle(1, 0, 0, x); }
  rotateAxisAngle(x = 0, y = 0, z = 0, angle = 0) { return this.multiply(new DOMMatrix(turned(x, y, z, angle))); }
  rotateFromVector(x = 0, y = 0) { return this.rotateAxisAngle(0, 0, 1, Math.atan2(y, x) * 180 / Math.PI); }
  skewX(angle = 0) { return this.multiply(new DOMMatrix([1, 0, Math.tan(angle * Math.PI / 180), 1, 0, 0])); }
  skewY(angle = 0) { return this.multiply(new DOMMatrix([1, Math.tan(angle * Math.PI / 180), 0, 1, 0, 0])); }
  flipX() { return this.multiply(new DOMMatrix([-1, 0, 0, 1, 0, 0])); }
  flipY() { return this.multiply(new DOMMatrix([1, 0, 0, -1, 0, 0])); }
  inverse() {
    // Gauss and Jordan: what makes this matrix the one that changes nothing makes that one the inverse.
    const rows = [0, 1, 2, 3].map((row) => [0, 1, 2, 3].map((column) => this._all[column * 4 + row]).concat([0, 1, 2, 3].map((column) => Number(row === column))));
    for (let at = 0; at < 4; at += 1) {
      const best = rows.reduce((found, row, place) => place >= at && Math.abs(row[at]) > Math.abs(rows[found][at]) ? place : found, at);
      if (!rows[best][at]) return new DOMMatrix(Array(16).fill(NaN));
      [rows[at], rows[best]] = [rows[best], rows[at]];
      const by = rows[at][at];
      rows[at] = rows[at].map((one) => one / by);
      rows.forEach((row, place) => { const much = row[at]; if (place !== at && much) rows[place] = row.map((one, column) => one - much * rows[at][column]); });
    }
    return new DOMMatrix([0, 1, 2, 3].flatMap((column) => rows.map((row) => row[column + 4])));
  }
  transformPoint({ x = 0, y = 0, z = 0, w = 1 } = {}) { const all = this._all; return new DOMPoint(...[0, 1, 2, 3].map((row) => all[row] * x + all[row + 4] * y + all[row + 8] * z + all[row + 12] * w)); }
  toFloat32Array() { return new Float32Array(this._all); }
  toFloat64Array() { return new Float64Array(this._all); }
  toString() { return this.is2D ? `matrix(${Object.values(FLAT).map((at) => this._all[at]).join(", ")})` : `matrix3d(${this._all.join(", ")})`; }
  toJSON() { return { ...Object.fromEntries(Object.entries(FLAT).map(([name, at]) => [name, this._all[at]])), ...Object.fromEntries(this._all.map((one, at) => [`m${(at >> 2) + 1}${at % 4 + 1}`, one])), is2D: this.is2D, isIdentity: this.isIdentity }; }
  static fromMatrix(from) { return from instanceof DOMMatrixReadOnly ? new this(from._all) : new this(from?.m11 === undefined ? [from?.a ?? 1, from?.b ?? 0, from?.c ?? 0, from?.d ?? 1, from?.e ?? 0, from?.f ?? 0] : SAME.map((one, at) => from[`m${(at >> 2) + 1}${at % 4 + 1}`] ?? one)); }
  static fromFloat32Array(all) { return new this(all); }
  static fromFloat64Array(all) { return new this(all); }
}
class DOMMatrix extends DOMMatrixReadOnly {
  _take(made) { this._all = made._all; return this; }
  multiplySelf(other) { return this._take(this.multiply(other)); }
  preMultiplySelf(other) { return this._take(DOMMatrix.fromMatrix(other).multiply(this)); }
  invertSelf() { return this._take(this.inverse()); }
  setMatrixValue(text) { return this._take(new DOMMatrix(text)); }
}
for (const name of ["translate", "scale", "rotate", "rotateAxisAngle", "rotateFromVector", "skewX", "skewY"]) DOMMatrix.prototype[`${name}Self`] = function (...given) { return this._take(this[name](...given)); };
for (const [name, at] of [...Object.entries(FLAT), ...SAME.map((_, at) => [`m${(at >> 2) + 1}${at % 4 + 1}`, at])]) {
  Object.defineProperty(DOMMatrixReadOnly.prototype, name, { get() { return this._all[at]; }, configurable: true, enumerable: true });
  Object.defineProperty(DOMMatrix.prototype, name, { get() { return this._all[at]; }, set(value) { this._all[at] = Number(value); }, configurable: true, enumerable: true });
}

class Element extends Node {
  get localName() { return this._name ??= native.name(this._i); }
  get namespaceURI() { if (this._space) return this._space; const space = native.space(this._i); return space === 0 ? HTML : space === 1 ? SVG : space === 2 ? MATHML : null; }
  get prefix() { return this._prefix ?? null; }
  get tagName() { return this._tag ??= native.space(this._i) === 0 && !this._isXml ? this.localName.toUpperCase() : this._prefix ? `${this._prefix}:${this.localName}` : this.localName; }
  get _nodeType() { return 1; }
  get _nodeName() { return this.tagName; }
  getAttribute(name) { return native.attribute(this._i, String(name)); }
  getAttributeNS(_space, name) { return native.attribute(this._i, String(name)); }
  hasAttribute(name) { return native.attribute(this._i, String(name)) !== null; }
  hasAttributeNS(_space, name) { return this.hasAttribute(name); }
  hasAttributes() { return native.attributes(this._i).length > 0; }
  getAttributeNames() { return native.attributes(this._i); }
  setAttribute(name, value) {
    name = String(name);
    if (!name || /[\s/>=]/.test(name)) throw new DOMException(`'${name}' is not a valid attribute name.`, "InvalidCharacterError");
    value = String(value);
    const watched = observers.size || this._custom;
    const old = watched ? this.getAttribute(name) : null;
    native.setAttribute(this._i, name, value);
    changes += 1;
    if (watched) this._attributeChanged(name.toLowerCase(), old, value);
    if (name === "src" && this.localName === "script" && this._isIn) runScript(this);
    if (shadowed && (name === "slot" || name === "name")) tellSlots();
    if (name === "src" && this.localName === "script") return;
    if (name === "src" || name === "href" || name === "srcset" || name === "rel" || name === "srcdoc") { if (this.localName === "iframe") placeOf(this).from = undefined; loads(); }
  }
  setAttributeNS(_space, name, value) { this.setAttribute(name, value); }
  removeAttribute(name) {
    name = String(name);
    const old = this.getAttribute(name);
    if (old === null) return;
    native.removeAttribute(this._i, name);
    changes += 1;
    if (observers.size || this._custom) this._attributeChanged(name.toLowerCase(), old, null);
    if (shadowed && (name === "slot" || name === "name")) tellSlots();
  }
  removeAttributeNS(_space, name) { this.removeAttribute(name); }
  _attributeChanged(name, old, value) {
    if (observers.size) record("attributes", this, { attributeName: name, oldValue: old });
    if (this._custom?.watched.includes(name)) react(this, "attributeChangedCallback", name, old, value, null);
  }
  toggleAttribute(name, force) { const on = force === undefined ? !this.hasAttribute(name) : !!force; if (!on) this.removeAttribute(name); else if (!this.hasAttribute(name)) this.setAttribute(name, ""); return on; }
  getAttributeNode(name) { return this.hasAttribute(name) ? new Attr(this, String(name)) : null; }
  setAttributeNode(attribute) { const old = this.getAttributeNode(attribute.name); this.setAttribute(attribute.name, attribute.value); attribute._element = this; return old; }
  removeAttributeNode(attribute) { this.removeAttribute(attribute.name); return attribute; }
  get attributes() { return this._attributes ??= attributeMap(this); }
  get id() { return this.getAttribute("id") ?? ""; }
  set id(value) { this.setAttribute("id", value); }
  get className() { return this.getAttribute("class") ?? ""; }
  set className(value) { this.setAttribute("class", value); }
  get classList() { return this._classes ??= new DOMTokenList(this, "class"); }
  set classList(value) { this.setAttribute("class", value); }
  get part() { return this._part ??= new DOMTokenList(this, "part"); }
  set part(value) { this.setAttribute("part", value); }
  get slot() { return this.getAttribute("slot") ?? ""; }
  set slot(value) { this.setAttribute("slot", value); }
  get assignedSlot() { const slot = at(native.slotOf(this._i)); return slot && rootOf(slot).mode === "open" ? slot : null; }
  attachShadow(options) {
    if (options?.mode !== "open" && options?.mode !== "closed") throw new TypeError("Failed to execute 'attachShadow' on 'Element': The provided value is not a valid enum value of type ShadowRootMode.");
    if (!this.localName.includes("-") && !/^(article|aside|blockquote|body|div|footer|h[1-6]|header|main|nav|p|section|span)$/.test(this.localName)) throw new DOMException("Failed to execute 'attachShadow' on 'Element': This element does not support attachShadow", "NotSupportedError");
    const old = this._shadow;
    if (old) {
      // What the page's HTML made waits for the element's own script.
      if (old._options) throw new DOMException("Failed to execute 'attachShadow' on 'Element': Shadow root cannot be created on a host which already hosts a shadow tree.", "NotSupportedError");
      old.replaceChildren();
      old._options = options;
      return old;
    }
    shadowed = true;
    const shadow = at(native.attachShadow(this._i, options.mode === "closed"));
    shadow._options = options;
    changes += 1;
    return shadow;
  }
  get _shadow() { return shadowed ? at(native.shadowRoot(this._i)) : null; }
  get shadowRoot() { const shadow = this._shadow; return shadow?.mode === "open" ? shadow : null; }
  get innerHTML() { return native.html((this._content ?? this)._i, false); }
  set innerHTML(html) { const target = this.localName === "template" ? this.content : this; parseInto(target, this, html ?? ""); }
  get outerHTML() { return native.html(this._i, true); }
  set outerHTML(html) { const parent = this.parentNode; if (!parent) return; const fragment = document.createDocumentFragment(); parseInto(fragment, parent.nodeType === 1 ? parent : this, html); const next = this.nextSibling; remove(this); insert(parent, fragment, next); }
  setHTMLUnsafe(html) { parseInto(this.localName === "template" ? this.content : this, this, html, true); }
  getHTML() { return this.innerHTML; }
  insertAdjacentHTML(where, html) {
    const place = String(where).toLowerCase(), outside = place === "beforebegin" || place === "afterend";
    const context = outside ? this.parentElement ?? this : this;
    const fragment = document.createDocumentFragment();
    parseInto(fragment, context, html);
    this._adjacent(place, fragment);
  }
  insertAdjacentElement(where, element) { this._adjacent(String(where).toLowerCase(), element); return element; }
  insertAdjacentText(where, text) { this._adjacent(String(where).toLowerCase(), document.createTextNode(text)); }
  _adjacent(place, node) {
    if (place === "beforebegin") insert(this.parentNode, node, this);
    else if (place === "afterbegin") insert(this, node, this.firstChild);
    else if (place === "beforeend") insert(this, node, null);
    else if (place === "afterend") insert(this.parentNode, node, this.nextSibling);
    else throw new DOMException(`The value provided ('${place}') is not one of 'beforebegin', 'afterbegin', 'beforeend', or 'afterend'.`, "SyntaxError");
  }
  matches(selector) { ready(selector); return native.matches(this._i, String(selector)); }
  webkitMatchesSelector(selector) { return this.matches(selector); }
  closest(selector) { return at(native.closest(this._i, String(selector))); }
  getBoundingClientRect() { const [x, y, width, height] = native.box(this._i); return new DOMRect(x, y, width, height); }
  getClientRects() { return fixed(native.boxes(this._i).map(([x, y, width, height]) => new DOMRect(x, y, width, height))); }
  get clientWidth() { return native.size(this._i, 0); }
  get clientHeight() { return native.size(this._i, 1); }
  get clientLeft() { return native.size(this._i, 2); }
  get clientTop() { return native.size(this._i, 3); }
  get scrollWidth() { return native.size(this._i, 4); }
  get scrollHeight() { return native.size(this._i, 5); }
  get scrollLeft() { return native.size(this._i, 6); }
  set scrollLeft(value) { scrollTo(this, Number(value) || 0, this.scrollTop); }
  get scrollTop() { return native.size(this._i, 7); }
  set scrollTop(value) { scrollTo(this, this.scrollLeft, Number(value) || 0); }
  scroll(x, y) { typeof x === "object" ? scrollTo(this, x?.left ?? this.scrollLeft, x?.top ?? this.scrollTop) : scrollTo(this, x, y); }
  scrollTo(x, y) { this.scroll(x, y); }
  scrollBy(x, y) { typeof x === "object" ? scrollTo(this, this.scrollLeft + (x?.left ?? 0), this.scrollTop + (x?.top ?? 0)) : scrollTo(this, this.scrollLeft + x, this.scrollTop + y); }
  scrollIntoView(options) { const o = typeof options === "object" && options ? options : { block: options === false ? "end" : "start" }; native.scrollIntoView(this._i, o.block ?? "start", o.inline ?? "nearest"); scrolled(); }
  scrollIntoViewIfNeeded() { native.scrollIntoView(this._i, "nearest", "nearest"); scrolled(); }
  checkVisibility(options = {}) { return native.visible(this._i, !!(options.checkVisibilityCSS ?? options.visibilityProperty), !!(options.checkOpacity ?? options.opacityProperty)); }
  setPointerCapture(pointer) { captured = this; this._pointer = pointer; }
  releasePointerCapture() { if (captured === this) captured = null; }
  hasPointerCapture() { return captured === this; }
  requestFullscreen() { return lack("Element.requestFullscreen"); }
  requestPointerLock() { return lack("Element.requestPointerLock"); }
  computedStyleMap() { const style = getComputedStyle(this); return { get: (name) => ({ toString: () => style.getPropertyValue(name), value: style.getPropertyValue(name) }) }; }
  animate(keyframes, options) { return animate(this, keyframes, options); }
  getAnimations() { return [...playing].filter((one) => one.effect.target === this); }
}
mix(Element, childNode, sibling, parentNode, byName);
let captured = null;

// Where a page scrolled to since its last frame, which tells it then.
const moved = new Set();
function scrolled() {
  for (const id of native.scrolled()) {
    const node = at(id);
    if (moved.has(node)) continue;
    moved.add(node);
    task(() => { moved.delete(node); dispatch(node, trusted("Event", "scroll", { bubbles: node === document })); dispatch(node, trusted("Event", "scrollend", { bubbles: node === document })); observeSight(); });
  }
}
function scrollTo(element, x, y) { native.scroll(element ? element._i : -1, Number(x) || 0, Number(y) || 0); scrolled(); }

// ---- An animation a script starts. The engine runs the styles' own; this one goes to its end at its time.

const playing = new Set();
class KeyframeEffect {
  constructor(target, keyframes, options) { this.target = target; this._keyframes = keyframes; this._options = typeof options === "number" ? { duration: options } : options ?? {}; }
  getKeyframes() { return Array.isArray(this._keyframes) ? this._keyframes : [this._keyframes]; }
  getTiming() { return { delay: 0, endDelay: 0, duration: 0, iterations: 1, easing: "linear", fill: "auto", direction: "normal", ...this._options }; }
  getComputedTiming() { const timing = this.getTiming(); return { ...timing, endTime: timing.delay + timing.duration * timing.iterations + timing.endDelay, activeDuration: timing.duration * timing.iterations, progress: null }; }
  updateTiming(options) { Object.assign(this._options, options); }
}
class Animation extends EventTarget {
  constructor(effect) { super(); this.effect = effect; this.playState = "idle"; this.playbackRate = 1; this.id = ""; this.pending = false; this.timeline = null; this.startTime = null; this._at = 0; this._reset(); }
  _reset() { this.finished = new Promise((resolve, reject) => { this._resolve = resolve; this._reject = reject; }); this.finished.catch(() => {}); this.ready = Promise.resolve(this); }
  get currentTime() { return this.playState === "running" ? this._at + (clock.now - this._from) * this.playbackRate : this._at; }
  set currentTime(value) { this._at = Number(value) || 0; this._from = clock.now; if (this.playState === "running") this._wait(); }
  play() { if (this.playState === "finished") { this._at = 0; this._reset(); } this.playState = "running"; this._from = clock.now; this.startTime = clock.now - clock.origin; playing.add(this); this._show(0); this._wait(); }
  _wait() { clearTimer(this._timer); const end = this.effect.getComputedTiming().endTime; if (Number.isFinite(end)) this._timer = setTimer(() => this.finish(), Math.max(0, end - this.currentTime), false, NONE); }
  pause() { this._at = this.currentTime; this.playState = "paused"; clearTimer(this._timer); }
  finish() {
    clearTimer(this._timer);
    this._at = this.effect.getComputedTiming().endTime;
    this.playState = "finished";
    playing.delete(this);
    const fill = this.effect.getTiming().fill;
    fill === "forwards" || fill === "both" ? this._show(1) : this._restore();
    this._resolve(this);
    task(() => { const event = trusted("AnimationPlaybackEvent", "finish", { currentTime: this._at }); this.onfinish?.(event); dispatch(this, event); });
  }
  cancel() {
    clearTimer(this._timer);
    if (this.playState === "idle") return;
    this.playState = "idle";
    playing.delete(this);
    this._restore();
    this._reject(new DOMException("The user aborted a request.", "AbortError"));
    this._reset();
    task(() => { const event = trusted("AnimationPlaybackEvent", "cancel", {}); this.oncancel?.(event); dispatch(this, event); });
  }
  reverse() { this.play(); }
  commitStyles() { this._before = null; }
  persist() {}
  updatePlaybackRate(rate) { this.playbackRate = rate; }
  _styles(end) {
    const frames = this.effect._keyframes;
    if (!frames) return {};
    if (Array.isArray(frames)) return frames.at(end ? -1 : 0) ?? {};
    return Object.fromEntries(Object.entries(frames).map(([name, value]) => [name, Array.isArray(value) ? value.at(end ? -1 : 0) : value]));
  }
  _show(end) {
    const element = this.effect.target;
    if (!element?.style) return;
    this._before ??= element.getAttribute("style");
    for (const [name, value] of Object.entries(this._styles(end))) if (!["offset", "easing", "composite"].includes(name)) element.style.setProperty(kebab(name), value);
  }
  _restore() {
    const element = this.effect.target;
    if (!element || this._before === undefined) return;
    for (const name of Object.keys(this._styles(0))) if (!["offset", "easing", "composite"].includes(name)) element.style.removeProperty(kebab(name));
    const old = this._before;
    this._before = undefined;
    if (old) for (const name of Object.keys(this._styles(0))) { const value = native.styleGet(old, kebab(name)); if (value) element.style.setProperty(kebab(name), value); }
  }
}
function animate(element, keyframes, options) {
  const animation = new Animation(new KeyframeEffect(element, keyframes, options));
  if (typeof options === "object" && options?.id) animation.id = options.id;
  animation.play();
  return animation;
}
