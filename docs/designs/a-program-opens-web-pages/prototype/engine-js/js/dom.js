// The page's objects over Blitz's tree, on Deno's events, timers, URLs, streams and messages.
import { core } from "ext:core/mod.js";
import { op_attribute_names, op_eval, op_kids, op_make, op_near, op_page_log, op_query, op_rect, op_set, op_source, op_str, op_url } from "ext:core/ops";
import standards from "ext:engine/reflect.js";

const web = (file) => core.loadExtScript(`ext:deno_web/${file}`);
const event = web("02_event.js");
const timers = web("02_timers.js");
const { setTimeout: setTimer, clearTimeout: clearTimer, setInterval: setRepeating, clearInterval: clearRepeating } = timers;
const url = web("00_url.js");
const streams = web("06_streams.js");
const encoding = web("08_text_encoding.js");
const abort = web("03_abort_signal.js");
const ports = web("13_message_port.js");
const base64 = web("05_base64.js");
const clone = web("02_structured_clone.js");
const performance = web("15_performance.js");
const file = web("09_file.js");
const { DOMException } = web("01_dom_exception.js");
const { Event, EventTarget, CustomEvent } = event;

const nodes = new Map();
const HTML = "http://www.w3.org/1999/xhtml";
const SVG = "http://www.w3.org/2000/svg";

function at(id) {
  if (id < 0) return null;
  let node = nodes.get(id);
  if (node) return node;
  const kind = op_near(5, id);
  let type = kind === 3 ? Text : kind === 8 ? Comment : kind === 9 ? Document : null;
  if (!type) {
    const space = op_str(1, id, "");
    type = space === SVG ? SVGElement : space !== HTML ? Element : kindOf(op_str(0, id, ""));
  }
  node = new type(made);
  node._i = id;
  nodes.set(id, node);
  return node;
}
const made = Symbol("made");
const all = (ids) => ids.map(at);

class NodeList extends Array {
  item(i) { return this[i] ?? null; }
  namedItem(name) { return this.find((e) => e.id === name || e.getAttribute("name") === name) ?? null; }
}
const list = (items) => NodeList.from(items);

const started = new WeakSet();
function inserted(node) {
  if (!node.isConnected) return;
  const scripts = node.localName === "script" ? [node] : node.querySelectorAll?.("script") ?? [];
  for (const script of scripts) if (!started.has(script)) setTimer(() => run(script), 0);
  if (node.localName === "link" && /stylesheet|preload|prefetch/.test(node.rel)) {
    setTimer(() => node.dispatchEvent(new Event("load")), 0);
  }
}

class Node extends EventTarget {
  get nodeType() { return op_near(5, this._i); }
  get parentNode() { return at(op_near(0, this._i)); }
  get parentElement() { const p = this.parentNode; return p?.nodeType === 1 ? p : null; }
  get firstChild() { return at(op_near(1, this._i)); }
  get lastChild() { return at(op_near(2, this._i)); }
  get nextSibling() { return at(op_near(3, this._i)); }
  get previousSibling() { return at(op_near(4, this._i)); }
  get childNodes() { return list(all(op_kids(this._i))); }
  get ownerDocument() { return document; }
  get isConnected() { return this.getRootNode() === document; }
  getRootNode() { let n = this, p; while ((p = n.parentNode)) n = p; return n; }
  hasChildNodes() { return this.firstChild !== null; }
  appendChild(child) {
    if (child.nodeType === 11) { for (const one of [...child.childNodes]) this.appendChild(one); return child; }
    op_set(3, this._i, "", "", child._i);
    inserted(child);
    return child;
  }
  insertBefore(child, before) {
    if (!before) return this.appendChild(child);
    if (child.nodeType === 11) { for (const one of [...child.childNodes]) this.insertBefore(one, before); return child; }
    op_set(4, before._i, "", "", child._i);
    inserted(child);
    return child;
  }
  removeChild(child) { op_set(5, child._i, "", "", 0); return child; }
  replaceChild(child, old) { this.insertBefore(child, old); this.removeChild(old); return old; }
  contains(other) { while (other) { if (other === this) return true; other = other.parentNode; } return false; }
  isEqualNode(other) {
    return !!other && this.nodeType === other.nodeType && (this.nodeType === 1 ? this.outerHTML === other.outerHTML : this.textContent === other.textContent);
  }
  compareDocumentPosition(other) {
    if (other === this) return 0;
    if (this.contains(other)) return 20;
    if (other.contains(this)) return 10;
    const order = [...document.querySelectorAll("*")];
    return order.indexOf(this) < order.indexOf(other) ? 4 : 2;
  }
  get textContent() { return this.nodeType === 9 ? null : op_str(3, this._i, ""); }
  set textContent(value) { op_set(0, this._i, "", value == null ? "" : String(value), 0); }
  cloneNode(deep) {
    const kind = this.nodeType;
    if (kind === 3) return document.createTextNode(this.data);
    if (kind === 8) return document.createComment(this.data);
    if (kind === 11) { const f = document.createDocumentFragment(); if (deep) for (const c of this.childNodes) f.appendChild(c.cloneNode(true)); return f; }
    const copy = document.createElementNS(this.namespaceURI, this.localName);
    for (const name of op_attribute_names(this._i)) copy.setAttribute(name, this.getAttribute(name));
    if (deep) for (const c of this.childNodes) copy.appendChild(c.cloneNode(true));
    return copy;
  }
}
Object.assign(Node, { ELEMENT_NODE: 1, TEXT_NODE: 3, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_FRAGMENT_NODE: 11 });

class CharacterData extends Node {
  get data() { return op_str(2, this._i, ""); }
  set data(value) { op_set(0, this._i, "", String(value), 0); }
  get nodeValue() { return this.data; }
  set nodeValue(value) { this.data = value; }
  get length() { return this.data.length; }
  remove() { op_set(5, this._i, "", "", 0); }
}
class Text extends CharacterData { get nodeName() { return "#text"; } }
class Comment extends CharacterData { get nodeName() { return "#comment"; } }

const parentNodeMembers = {
  querySelector(selector) { return this.querySelectorAll(selector)[0] ?? null; },
  querySelectorAll(selector) { return list(all(op_query(this._i, String(selector)))); },
  getElementsByTagName(name) { return this.querySelectorAll(name); },
  getElementsByClassName(name) { return this.querySelectorAll("." + name.trim().split(/\s+/).join(".")); },
  append(...items) { for (const item of items) this.appendChild(typeof item === "string" ? document.createTextNode(item) : item); },
  prepend(...items) { const first = this.firstChild; for (const item of items) this.insertBefore(typeof item === "string" ? document.createTextNode(item) : item, first); },
  replaceChildren(...items) { for (const c of [...this.childNodes]) this.removeChild(c); this.append(...items); },
};
const parentGetters = {
  children() { return list(this.childNodes.filter((c) => c.nodeType === 1)); },
  childElementCount() { return this.children.length; },
  firstElementChild() { return this.children[0] ?? null; },
  lastElementChild() { return this.children.at(-1) ?? null; },
};
function parentNode(type) {
  for (const [name, value] of Object.entries(parentNodeMembers)) Object.defineProperty(type.prototype, name, { value, writable: true, configurable: true });
  for (const [name, get] of Object.entries(parentGetters)) Object.defineProperty(type.prototype, name, { get, configurable: true });
}

const kebab = (name) => name.startsWith("--") ? name : name.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase());

function declarations(text) {
  const found = new Map();
  for (const part of text.split(/;(?![^(]*\))/)) {
    const colon = part.indexOf(":");
    if (colon > 0) found.set(part.slice(0, colon).trim(), part.slice(colon + 1).trim());
  }
  return found;
}

function style(element) {
  const read = () => declarations(element.getAttribute("style") ?? "");
  const write = (map) => element.setAttribute("style", [...map].map(([k, v]) => `${k}: ${v};`).join(" "));
  const members = {
    getPropertyValue: (name) => read().get(name) ?? "",
    setProperty(name, value) { const map = read(); value === "" || value == null ? map.delete(name) : map.set(name, String(value)); write(map); },
    removeProperty(name) { const map = read(); const old = map.get(name) ?? ""; map.delete(name); write(map); return old; },
  };
  return new Proxy(members, {
    get(target, key) {
      if (typeof key !== "string" || key in target) return target[key];
      if (key === "cssText") return element.getAttribute("style") ?? "";
      if (key === "length") return read().size;
      return read().get(kebab(key)) ?? "";
    },
    set(target, key, value) {
      if (key === "cssText") element.setAttribute("style", String(value));
      else target.setProperty(kebab(key), value);
      return true;
    },
  });
}

class DOMTokenList {
  constructor(element, name) { this.element = element; this.name = name; }
  read() { return (this.element.getAttribute(this.name) ?? "").split(/\s+/).filter(Boolean); }
  write(tokens) { this.element.setAttribute(this.name, tokens.join(" ")); }
  get length() { return this.read().length; }
  get value() { return this.element.getAttribute(this.name) ?? ""; }
  item(i) { return this.read()[i] ?? null; }
  contains(token) { return this.read().includes(token); }
  add(...tokens) { this.write([...new Set([...this.read(), ...tokens])]); }
  remove(...tokens) { this.write(this.read().filter((t) => !tokens.includes(t))); }
  toggle(token, force) { const on = force ?? !this.contains(token); on ? this.add(token) : this.remove(token); return on; }
  replace(old, next) { if (!this.contains(old)) return false; this.write(this.read().map((t) => t === old ? next : t)); return true; }
  forEach(f) { this.read().forEach(f); }
  [Symbol.iterator]() { return this.read()[Symbol.iterator](); }
  toString() { return this.value; }
}

// Live, as React empties an element by removing its first attribute until none is left
function attributes(element) {
  const names = () => op_attribute_names(element._i);
  const one = (name) => name === undefined ? null : { name, localName: name, value: element.getAttribute(name), ownerElement: element };
  const members = {
    item: (i) => one(names()[i]),
    getNamedItem: (name) => element.getAttributeNode(name),
    *[Symbol.iterator]() { for (const name of names()) yield one(name); },
  };
  return new Proxy(members, {
    get(target, key) {
      if (key === "length") return names().length;
      if (typeof key === "string" && /^\d+$/.test(key)) return one(names()[key]) ?? undefined;
      return key in target ? target[key] : element.getAttributeNode(key) ?? undefined;
    },
  });
}

function rect(element) {
  const [x, y, width, height] = op_rect(element._i);
  return { x, y, width, height, top: y, left: x, right: x + width, bottom: y + height, toJSON() { return this; } };
}

class Element extends Node {
  get localName() { return op_str(0, this._i, ""); }
  get tagName() { return this.namespaceURI === HTML ? this.localName.toUpperCase() : this.localName; }
  get nodeName() { return this.tagName; }
  get nodeValue() { return null; }
  get namespaceURI() { return op_str(1, this._i, ""); }
  getAttribute(name) { return op_str(4, this._i, this.namespaceURI === HTML ? String(name).toLowerCase() : String(name)); }
  setAttribute(name, value) { op_set(1, this._i, this.namespaceURI === HTML ? String(name).toLowerCase() : String(name), String(value), 0); }
  setAttributeNS(_space, name, value) { this.setAttribute(name, value); }
  hasAttribute(name) { return this.getAttribute(name) !== null; }
  removeAttribute(name) { op_set(2, this._i, this.namespaceURI === HTML ? String(name).toLowerCase() : String(name), "", 0); }
  removeAttributeNS(_space, name) { this.removeAttribute(name); }
  toggleAttribute(name, force) { const on = force ?? !this.hasAttribute(name); on ? this.setAttribute(name, "") : this.removeAttribute(name); return on; }
  getAttributeNames() { return op_attribute_names(this._i); }
  getAttributeNode(name) { return this.hasAttribute(name) ? { name, value: this.getAttribute(name), ownerElement: this } : null; }
  removeAttributeNode(attribute) { this.removeAttribute(attribute.name); return attribute; }
  attachShadow() { const root = this.ownerDocument.createDocumentFragment(); root.host = this; return this.shadowRoot = root; }
  get attributes() { return attributes(this); }
  get classList() { return this._classes ??= new DOMTokenList(this, "class"); }
  get relList() { return this._relations ??= Object.assign(new DOMTokenList(this, "rel"), { supports: (token) => ["stylesheet", "preload", "modulepreload", "prefetch"].includes(token) }); }
  get className() { return this.getAttribute("class") ?? ""; }
  set className(value) { this.setAttribute("class", value); }
  get id() { return this.getAttribute("id") ?? ""; }
  set id(value) { this.setAttribute("id", value); }
  get style() { return this._style ??= style(this); }
  set style(value) { this.setAttribute("style", value); }
  get dataset() {
    const data = (key) => "data-" + kebab(key);
    return new Proxy({}, {
      get: (_, key) => typeof key === "string" ? this.getAttribute(data(key)) ?? undefined : undefined,
      set: (_, key, value) => { this.setAttribute(data(key), value); return true; },
      has: (_, key) => this.hasAttribute(data(key)),
      deleteProperty: (_, key) => { this.removeAttribute(data(key)); return true; },
    });
  }
  get innerHTML() { return op_str(5, this._i, ""); }
  set innerHTML(value) { op_set(6, this._i, "", String(value), 0); }
  get outerHTML() { return op_str(6, this._i, ""); }
  get nextElementSibling() { let n = this.nextSibling; while (n && n.nodeType !== 1) n = n.nextSibling; return n; }
  get previousElementSibling() { let n = this.previousSibling; while (n && n.nodeType !== 1) n = n.previousSibling; return n; }
  remove() { op_set(5, this._i, "", "", 0); }
  before(...items) { for (const item of items) this.parentNode?.insertBefore(typeof item === "string" ? document.createTextNode(item) : item, this); }
  after(...items) { const next = this.nextSibling; for (const item of items) this.parentNode?.insertBefore(typeof item === "string" ? document.createTextNode(item) : item, next); }
  replaceWith(...items) { this.before(...items); this.remove(); }
  matches(selector) { return [...document.querySelectorAll(selector)].includes(this); }
  closest(selector) { const found = new Set(document.querySelectorAll(selector)); let n = this; while (n && !found.has(n)) n = n.parentElement; return n; }
  getBoundingClientRect() { return rect(this); }
  getClientRects() { return list([rect(this)]); }
  get offsetWidth() { return Math.round(rect(this).width); }
  get offsetHeight() { return Math.round(rect(this).height); }
  get clientWidth() { return this.offsetWidth; }
  get clientHeight() { return this.offsetHeight; }
  get offsetTop() { return Math.round(rect(this).top); }
  get offsetLeft() { return Math.round(rect(this).left); }
  focus() { op_set(7, this._i, "", "", 0); document._focused = this; }
  blur() { document._focused = null; }
  click() { this.dispatchEvent(new Event("click", { bubbles: true, cancelable: true })); }
}
parentNode(Element);

class HTMLElement extends Element {}
class SVGElement extends Element {}
for (const name of ["click", "input", "change", "keydown", "keyup", "keypress", "submit", "focus", "blur", "load", "error", "pointerdown", "pointerup", "mousedown", "mouseup", "toggle", "scroll"]) {
  event.defineEventHandler(HTMLElement.prototype, name);
}

const interfaces = { HTMLElement, Element };
function classFor(name) {
  if (!name) return HTMLElement;
  if (interfaces[name]) return interfaces[name];
  const parent = standards.parents[name];
  const base = parent ? classFor(parent) : HTMLElement;
  return interfaces[name] = { [name]: class extends base {} }[name];
}
const kindOf = (tag) => classFor(standards.tags[tag] ?? "HTMLElement");
for (const name of new Set(Object.values(standards.tags))) classFor(name);
for (const [name, properties] of Object.entries(standards.reflect)) {
  const prototype = classFor(name).prototype;
  for (const [property, attribute, kind] of properties) {
    if (Object.getOwnPropertyDescriptor(prototype, property)) continue;
    const set = kind === "boolean" ? function (v) { v ? this.setAttribute(attribute, "") : this.removeAttribute(attribute); }
      : function (v) { v == null && kind === "nullable" ? this.removeAttribute(attribute) : this.setAttribute(attribute, v); };
    const get = kind === "boolean" ? function () { return this.hasAttribute(attribute); }
      : kind === "number" ? function () { return Number(this.getAttribute(attribute) ?? 0); }
      : kind === "nullable" ? function () { return this.getAttribute(attribute); }
      : kind === "url" ? function () { const v = this.getAttribute(attribute); return v === null ? "" : new url.URL(v, location.href).href; }
      : function () { return this.getAttribute(attribute) ?? ""; };
    Object.defineProperty(prototype, property, { get, set, configurable: true });
  }
}

const define = (type, members) => Object.defineProperties(classFor(type).prototype, Object.getOwnPropertyDescriptors(members));
define("HTMLInputElement", {
  get value() { return this._value ?? this.getAttribute("value") ?? (this.type === "checkbox" || this.type === "radio" ? "on" : ""); },
  set value(v) { this._value = String(v); },
  get checked() { return this._checked ?? this.hasAttribute("checked"); },
  set checked(v) { this._checked = !!v; },
  get type() { return this.getAttribute("type") ?? "text"; },
  set type(v) { this.setAttribute("type", v); },
  get form() { return this.closest("form"); },
});
define("HTMLTextAreaElement", { get value() { return this._value ?? this.textContent; }, set value(v) { this._value = String(v); } });
define("HTMLSelectElement", {
  get options() { return this.querySelectorAll("option"); },
  get value() { const all = this.options; const one = all.find((o) => o._selected) ?? all.find((o) => o.hasAttribute("selected")) ?? all[0]; return one ? one.value : ""; },
  set value(v) { for (const o of this.options) o._selected = o.value === String(v); },
  get selectedIndex() { return this.options.findIndex((o) => o.value === this.value); },
});
define("HTMLOptionElement", { get value() { return this.getAttribute("value") ?? this.textContent; }, set value(v) { this.setAttribute("value", v); }, get selected() { return this._selected ?? this.hasAttribute("selected"); }, set selected(v) { this._selected = !!v; } });
// An image loads when its bytes were recorded. Nothing decodes them, so its own size is 1 by 1.
define("HTMLImageElement", {
  get src() { const v = this.getAttribute("src"); return v === null ? "" : new url.URL(v, location.href).href; },
  set src(v) {
    this.setAttribute("src", v);
    setTimer(() => { this._loaded = op_source(this.src) !== null; this.dispatchEvent(new Event(this._loaded ? "load" : "error")); }, 0);
  },
  get complete() { return this.getAttribute("src") === null || this._loaded !== undefined; },
  get naturalWidth() { return this._loaded ? 1 : 0; },
  get naturalHeight() { return this._loaded ? 1 : 0; },
});
// The URL parts of a link, which the standards give by a mixin and not by [Reflect]
for (const type of ["HTMLAnchorElement", "HTMLAreaElement"]) {
  const parsed = (element) => { const v = element.getAttribute("href"); return v === null ? null : new url.URL(v, location.href); };
  const part = (name) => [name, { get() { return parsed(this)?.[name] ?? ""; }, configurable: true }];
  Object.defineProperties(classFor(type).prototype, Object.fromEntries(["protocol", "host", "hostname", "port", "pathname", "search", "hash", "origin"].map(part)));
  Object.defineProperty(classFor(type).prototype, "href", { get() { return parsed(this)?.href ?? ""; }, set(v) { this.setAttribute("href", v); }, configurable: true });
}
define("HTMLScriptElement", {
  get text() { return this.textContent; }, set text(v) { this.textContent = v; },
  get src() { const v = this.getAttribute("src"); return v === null ? "" : new url.URL(v, location.href).href; }, set src(v) { this.setAttribute("src", v); },
  get crossOrigin() { return this.getAttribute("crossorigin"); }, set crossOrigin(v) { v == null ? this.removeAttribute("crossorigin") : this.setAttribute("crossorigin", v); },
});
define("HTMLElement", { get contentEditable() { return this.getAttribute("contenteditable") ?? "inherit"; }, set contentEditable(v) { this.setAttribute("contenteditable", v); } });
define("HTMLTemplateElement", { get content() { return this; } });

class DocumentFragment extends Element {
  constructor(token) { super(made); if (token !== made) { this._i = op_make(0, "div"); nodes.set(this._i, this); } }
  get nodeType() { return 11; }
  get nodeName() { return "#document-fragment"; }
}
class ShadowRoot extends DocumentFragment {}

class Document extends Node {
  get nodeName() { return "#document"; }
  get documentElement() { return list(all(op_kids(this._i))).find((c) => c.nodeType === 1); }
  get head() { return this.documentElement.children.find((c) => c.localName === "head"); }
  get body() { return this.documentElement.children.find((c) => c.localName === "body"); }
  get defaultView() { return globalThis; }
  get location() { return location; }
  get URL() { return location.href; }
  get referrer() { return ""; }
  get activeElement() { return this._focused ?? this.body; }
  get scripts() { return this.querySelectorAll("script"); }
  get forms() { return this.querySelectorAll("form"); }
  get title() { return this.querySelector("title")?.textContent ?? ""; }
  set title(v) { const t = this.querySelector("title") ?? this.head.appendChild(this.createElement("title")); t.textContent = v; }
  getElementById(id) { return this.querySelector(`[id="${String(id).replace(/["\\]/g, "\\$&")}"]`); }
  getElementsByName(name) { return this.querySelectorAll(`[name="${name}"]`); }
  createElement(tag) { return at(op_make(0, String(tag).toLowerCase())); }
  createElementNS(space, tag) {
    const code = space === SVG ? 3 : space?.endsWith("MathML") ? 4 : 0;
    return at(op_make(code, String(tag)));
  }
  createTextNode(text) { return at(op_make(1, String(text))); }
  createComment(text) { return at(op_make(2, String(text))); }
  createDocumentFragment() { const f = new DocumentFragment(made); f._i = op_make(0, "div"); nodes.set(f._i, f); return f; }
  createEvent() { return new CustomEvent(""); }
  getSelection() { return null; }
  hasFocus() { return true; }
  get cookie() { return [...cookies].map(([k, v]) => `${k}=${v}`).join("; "); }
  set cookie(line) { const [pair] = line.split(";"); const eq = pair.indexOf("="); cookies.set(pair.slice(0, eq).trim(), pair.slice(eq + 1)); }
}
parentNode(Document);
for (const name of ["click", "input", "change", "keydown", "keyup", "submit", "focus", "blur"]) event.defineEventHandler(Document.prototype, name);
const cookies = new Map();

const document = new Document(made);
document._i = 0;
nodes.set(0, document);

class Storage {
  #items = new Map();
  get length() { return this.#items.size; }
  key(i) { return [...this.#items.keys()][i] ?? null; }
  getItem(k) { return this.#items.get(String(k)) ?? null; }
  setItem(k, v) { this.#items.set(String(k), String(v)); }
  removeItem(k) { this.#items.delete(String(k)); }
  clear() { this.#items.clear(); }
}

let location;
class History {
  state = null;
  length = 1;
  scrollRestoration = "auto";
  replaceState(state, _title, to) { this.state = state; if (to != null) location.href = new url.URL(to, location.href).href; }
  pushState(state, title, to) { this.length += 1; this.replaceState(state, title, to); }
  back() {}
  forward() {}
  go() {}
}

function matches(query) {
  return String(query).split(",").some((one) => {
    let answer = true;
    for (const [, feature, value] of one.matchAll(/\(\s*([a-z-]+)\s*(?::\s*([^)]+))?\)/g)) {
      const px = parseFloat(value) * (/r?em/.test(value) ? 16 : 1);
      answer &&= feature === "min-width" ? 1280 >= px : feature === "max-width" ? 1280 <= px
        : feature === "prefers-color-scheme" ? value.trim() === "light" : feature === "prefers-reduced-motion" ? value?.trim() === "no-preference"
        : feature === "hover" || feature === "any-hover" ? value?.trim() !== "none" : feature === "pointer" ? value?.trim() === "fine" : false;
    }
    return answer;
  });
}
class MediaQueryList extends EventTarget {
  constructor(query) { super(); this.media = query; this.matches = matches(query); this.onchange = null; }
  addListener() {}
  removeListener() {}
}

// Each reports what it observes once, as laid out now. Later changes are not reported.
const observer = (entry) => class {
  constructor(callback, options) { this.callback = callback; const [t = 0, r = t, b = t, l = r] = String(options?.rootMargin ?? "0").trim().split(/\s+/).map(parseFloat); this.margin = { t, r, b, l }; this.pending = new Set(); }
  observe(target) { this.pending.add(target); setTimer(() => { if (this.pending.delete(target)) this.callback([entry(target, this.margin)], this); }, 16); }
  unobserve(target) { this.pending.delete(target); }
  disconnect() { this.pending.clear(); }
  takeRecords() { return []; }
};
const ResizeObserver = observer((target) => {
  const box = rect(target), size = [{ inlineSize: box.width, blockSize: box.height }];
  return { target, contentRect: box, borderBoxSize: size, contentBoxSize: size, devicePixelContentBoxSize: size };
});
const IntersectionObserver = observer((target, margin) => {
  const box = rect(target), seen = box.bottom >= -margin.t && box.top <= 720 + margin.b && box.right >= -margin.l && box.left <= 1280 + margin.r;
  return { target, isIntersecting: seen, intersectionRatio: seen ? 1 : 0, boundingClientRect: box, intersectionRect: box, rootBounds: null, time: performance.performance.now() };
});
class MutationObserver { observe() {} disconnect() {} takeRecords() { return []; } }
function Image(width, height) {
  const image = document.createElement("img");
  if (width !== undefined) image.width = width;
  if (height !== undefined) image.height = height;
  return image;
}

function report(error) {
  op_page_log(`uncaught ${error?.stack ?? error}`);
}

async function run(script) {
  if (started.has(script)) return;
  started.add(script);
  const type = (script.getAttribute("type") ?? "").toLowerCase();
  if (type && !["text/javascript", "application/javascript", "module"].includes(type)) return;
  if (script.hasAttribute("nomodule")) return;
  const from = script.getAttribute("src");
  const address = from === null ? location.href : new url.URL(from, location.href).href;
  if (type === "module" && from !== null) {
    try { await import(address); script.dispatchEvent(new Event("load")); } catch (error) { report(error); script.dispatchEvent(new Event("error")); }
    return;
  }
  const code = from === null ? script.textContent : op_source(address);
  if (code === null) {
    op_page_log(`not recorded: ${address}`);
    script.dispatchEvent(new Event("error"));
    return;
  }
  document.currentScript = script;
  const thrown = op_eval(code, address);
  document.currentScript = null;
  if (thrown !== null) op_page_log(`uncaught ${thrown}`);
  if (from !== null) script.dispatchEvent(new Event("load"));
}

const turn = () => new Promise((done) => setTimer(done, 0));

async function open() {
  const scripts = [...document.scripts];
  const later = (s) => s.hasAttribute("src") && (s.hasAttribute("defer") || s.hasAttribute("async") || s.getAttribute("type") === "module");
  document.readyState = "loading";
  for (const script of scripts.filter((s) => !later(s))) { await run(script); await turn(); }
  for (const script of scripts.filter((s) => later(s) && !s.hasAttribute("async"))) { await run(script); await turn(); }
  document.readyState = "interactive";
  document.dispatchEvent(new Event("readystatechange"));
  document.dispatchEvent(new Event("DOMContentLoaded", { bubbles: true }));
  globalThis.dispatchEvent(new Event("DOMContentLoaded"));
  for (const script of scripts.filter((s) => later(s) && s.hasAttribute("async"))) { await run(script); await turn(); }
  document.readyState = "complete";
  document.dispatchEvent(new Event("readystatechange"));
  globalThis.dispatchEvent(new Event("load"));
}

const SKIP = ["script", "style", "link", "meta", "noscript", "template", "next-route-announcer"];
function dump() {
  const out = [];
  const walk = (node, depth) => {
    for (const child of node.childNodes) {
      if (child.nodeType === 1) {
        if (SKIP.includes(child.localName)) continue;
        out.push(`${depth} <${child.localName}>`);
        walk(child, depth + 1);
      } else if (child.nodeType === 3) {
        const text = child.nodeValue.replace(/\s+/g, " ").trim();
        if (text) out.push(`${depth} ${text}`);
      }
    }
  };
  walk(document.body, 0);
  return out.join("\n");
}

// Deno's measure knows marks only, and a page may name a navigation timing such as navigationStart.
const measure = performance.Performance.prototype.measure;
performance.Performance.prototype.measure = function (name, start, ...rest) {
  if (typeof start === "string" && /Start$|End$|^dom|^response/.test(start) && !this.getEntriesByName(start, "mark").length) return measure.call(this, name);
  return measure.call(this, name, start, ...rest);
};

// Answers from what was recorded, with the parts of a Response that pages read. deno_fetch is not wired in.
function fetch(input) {
  const address = new url.URL(input.url ?? input, location.href).href, body = op_source(address);
  if (body === null) return Promise.reject(new TypeError(`not recorded: ${address}`));
  return Promise.resolve({ ok: true, status: 200, url: address, headers: new Map(), text: async () => body, json: async () => JSON.parse(body), clone() { return this; } });
}
class SVGAnimatedString {}

globalThis.__dump = dump;
globalThis.__start = (scripts = true) => {
  delete globalThis.__start;
  location = new url.URL(op_url());
  location.assign = location.replace = location.reload = () => {};
  const window = globalThis;
  event.setEventTargetData(window);
  const webidl = core.loadExtScript("ext:deno_webidl/00_webidl.js");
  window[webidl.brand] = webidl.brand;
  Object.setPrototypeOf(window, Object.create(EventTarget.prototype));
  event.saveGlobalThisReference(window);
  const value = (v) => ({ value: v, writable: true, configurable: true, enumerable: false });
  const globals = {
    window, self: window, top: window, parent: window, frames: window, document, location,
    Node, CharacterData, Text, Comment, Element, HTMLElement, SVGElement, Document, DocumentFragment, ShadowRoot, DOMTokenList,
    NodeList, HTMLCollection: NodeList, ...interfaces, Storage, History, MediaQueryList,
    Event, EventTarget, CustomEvent, ErrorEvent: event.ErrorEvent, MessageEvent: event.MessageEvent, ProgressEvent: event.ProgressEvent,
    DOMException, AbortController: abort.AbortController, AbortSignal: abort.AbortSignal,
    URL: url.URL, URLSearchParams: url.URLSearchParams, Blob: file.Blob, File: file.File,
    ReadableStreamDefaultController: streams.ReadableStreamDefaultController, ReadableStreamDefaultReader: streams.ReadableStreamDefaultReader,
    ReadableStream: streams.ReadableStream, WritableStream: streams.WritableStream, TransformStream: streams.TransformStream,
    TextEncoder: encoding.TextEncoder, TextDecoder: encoding.TextDecoder,
    TextEncoderStream: encoding.TextEncoderStream, TextDecoderStream: encoding.TextDecoderStream,
    MessageChannel: ports.MessageChannel, MessagePort: ports.MessagePort, structuredClone: clone.structuredClone,
    atob: base64.atob, btoa: base64.btoa, Performance: performance.Performance, performance: performance.performance,
    setTimeout: setTimer, clearTimeout: clearTimer, setInterval: setRepeating, clearInterval: clearRepeating,
    queueMicrotask: (f) => { Promise.resolve().then(f).catch(report); },
    requestAnimationFrame: (f) => setTimer(() => f(performance.performance.now()), 16),
    cancelAnimationFrame: clearTimer,
    history: new History(), localStorage: new Storage(), sessionStorage: new Storage(),
    navigator: {
      userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36",
      platform: "Linux x86_64", language: "en-US", languages: ["en-US", "en"], maxTouchPoints: 0, webdriver: false, onLine: true, cookieEnabled: true,
    },
    innerWidth: 1280, innerHeight: 720, outerWidth: 1280, outerHeight: 720, devicePixelRatio: 1,
    scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0, scrollTo: () => {}, scroll: () => {}, scrollBy: () => {},
    screen: { width: 1280, height: 720, availWidth: 1280, availHeight: 720 },
    matchMedia: (query) => new MediaQueryList(query),
    Image, ResizeObserver, IntersectionObserver, MutationObserver, fetch, SVGAnimatedString,
    getComputedStyle: (element) => style(element),
    getSelection: () => null,
    reportError: report,
    console: Object.fromEntries(["log", "warn", "error", "info", "debug", "trace"].map((n) => [n, (...a) => { if (n === "error") op_page_log(`console.error ${a.map((x) => x?.stack ?? String(x)).join(" ")}`); }])),
  };
  Object.defineProperties(window, Object.fromEntries(Object.entries(globals).map(([k, v]) => [k, value(v)])));
  for (const name of ["load", "error", "resize", "popstate", "message"]) event.defineEventHandler(window, name);
  if (scripts) open().catch(report);
};
