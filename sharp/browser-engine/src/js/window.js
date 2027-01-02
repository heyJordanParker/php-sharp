// The document, the window and what they hold, then how a page starts.

class Document extends Node {
  get nodeName() { return "#document"; }
  get documentElement() { return at(native.root()); }
  get _sections() { return [...this.documentElement?.childNodes ?? []].filter(isElement); }
  get head() { return this._sections.find((one) => one.localName === "head") ?? null; }
  get body() { return this._sections.find((one) => one.localName === "body" || one.localName === "frameset") ?? null; }
  set body(element) { const old = this.body; old ? old.replaceWith(element) : this.documentElement.appendChild(element); }
  get doctype() { return { name: "html", publicId: "", systemId: "", nodeType: 10 }; }
  get compatMode() { return native.quirks() ? "BackCompat" : "CSS1Compat"; }
  get characterSet() { return "UTF-8"; }
  get charset() { return "UTF-8"; }
  get inputEncoding() { return "UTF-8"; }
  get contentType() { return "text/html"; }
  get defaultView() { return window; }
  get location() { return location; }
  set location(url) { location.href = url; }
  get URL() { return location.href; }
  get documentURI() { return location.href; }
  get domain() { return location.hostname; }
  set domain(_) {}
  get baseURI() { const base = this._base ??= live(() => all(native.query(0, "base[href]", true))); const given = base[0]?.getAttribute("href"); const own = world.base ?? location.href; return given ? native.url(given, own)?.[0] ?? own : own; }
  get referrer() { return native.referrer(); }
  get lastModified() { return new Date().toLocaleString("en-US"); }
  get readyState() { return this._ready ?? "complete"; }
  get hidden() { return false; }
  get visibilityState() { return "visible"; }
  get currentScript() { return this._script ?? null; }
  get activeElement() { return focus ? shadowed ? seenFrom(focus, this) : focus : this.body; }
  get scrollingElement() { return this.documentElement; }
  get fullscreenElement() { return null; }
  get fullscreenEnabled() { return false; }
  get pointerLockElement() { return null; }
  get designMode() { return "off"; }
  get title() { return (this._title ?? "").replace(/[\t\n\f\r ]+/g, " ").trim(); }
  get _title() { return at(native.query(0, "title", false)[0] ?? -1)?.textContent; }
  set title(text) { const old = this.querySelector("title"); if (old) old.textContent = text; else if (this.head) { const made = this.createElement("title"); made.textContent = text; this.head.appendChild(made); } }
  get cookie() { return native.cookies(); }
  set cookie(line) { native.setCookie(String(line)); }
  get scripts() { return this._scripts ??= live(() => all(native.query(0, "script", true))); }
  get forms() { return this._forms ??= live(() => all(native.query(0, "form", true))); }
  get images() { return this._images ??= live(() => all(native.query(0, "img", true))); }
  get links() { return this._links ??= live(() => all(native.query(0, "a[href],area[href]", true))); }
  get embeds() { return live(() => all(native.query(0, "embed", true))); }
  get anchors() { return live(() => all(native.query(0, "a[name]", true))); }
  get all() { return live(() => all(native.query(0, "*", true))); }
  get styleSheets() { return fixed(native.sheets().map((id) => sheetOf(at(id))), StyleSheetList); }
  get adoptedStyleSheets() { return this._adopted ??= sheetList(this); }
  set adoptedStyleSheets(sheets) { this._adopted = sheetList(this, sheets); }
  get fonts() { return fonts; }
  get timeline() { return { currentTime: clock.now - clock.origin }; }
  get implementation() { return { createHTMLDocument: (title = "") => inert(`<title>${title}</title>`), createDocument: () => inert(""), createDocumentType: (name) => ({ name, nodeType: 10 }), hasFeature: () => true }; }
  getElementById(id) { return at(native.byId(String(id))); }
  getElementsByName(name) { const selector = `[name="${CSS.escape(String(name))}"]`; return live(() => all(native.query(0, selector, true)), NodeList); }
  createElement(name, options) {
    name = String(name).toLowerCase();
    if (!/^[a-z_][^\s/>\0]*$/.test(name)) throw new DOMException(`The tag name provided ('${name}') is not a valid name.`, "InvalidCharacterError");
    const element = at(native.element(0, name));
    if (registry.size && (name.includes("-") || options?.is)) { if (options?.is) element._is = options.is; upgrade(element); }
    return element;
  }
  createElementNS(space, name) { const plain = String(name).replace(/^.*:/, ""); return space === HTML || space === null ? at(native.element(space === null ? 3 : 0, plain)) : at(native.element(space === SVG ? 1 : space === MATHML ? 2 : 3, plain)); }
  createTextNode(text) { return at(native.textNode(String(text))); }
  createComment(text) { return at(native.comment(String(text))); }
  createCDATASection(text) { return this.createTextNode(text); }
  createDocumentFragment() { return at(native.fragment()); }
  createAttribute(name) { return new Attr(null, String(name).toLowerCase(), ""); }
  createAttributeNS(_space, name) { return new Attr(null, String(name), ""); }
  createEvent(kind) { const name = { event: "Event", events: "Event", htmlevents: "Event", customevent: "CustomEvent", mouseevent: "MouseEvent", mouseevents: "MouseEvent", uievent: "UIEvent", uievents: "UIEvent", keyboardevent: "KeyboardEvent", messageevent: "MessageEvent" }[String(kind).toLowerCase()]; if (!name) throw new DOMException("The provided event type is invalid.", "NotSupportedError"); return new events[name](""); }
  createRange() { return new Range(); }
  createTreeWalker(root, show = -1, filter = null) { return new TreeWalker(root, show, filter); }
  createNodeIterator(root, show = -1, filter = null) { return new NodeIterator(root, show, filter); }
  importNode(node, deep) { const copy = node.cloneNode(deep); if (copy._world !== world) adopt(copy); return copy; }
  adoptNode(node) { if (node._world !== world) adopt(node); else remove(node); return node; }
  elementFromPoint(x, y) { return seenAt(x, y, this)[0] ?? null; }
  elementsFromPoint(x, y) { return seenAt(x, y, this); }
  getSelection() { return selection; }
  hasFocus() { return true; }
  getAnimations() { return [...playing]; }
  exitFullscreen() { return Promise.resolve(); }
  execCommand(name, _ui, value) { return execCommand(name, value); }
  queryCommandSupported() { return false; }
  write(...parts) { const html = parts.join(""); if (!native.write(html)) { if (this._ready === "complete") { this.open(); } this.body?.insertAdjacentHTML("beforeend", html); for (const script of this.body?.querySelectorAll("script") ?? []) { started.delete(script); runScript(script); } } }
  writeln(...parts) { this.write(...parts, "\n"); }
  open() { this.body?.replaceChildren(); return this; }
  close() {}
  startViewTransition(change) { const run = typeof change === "function" ? change : change?.update; const done = Promise.resolve().then(() => run?.()); return { ready: done.then(() => {}), updateCallbackDone: done, finished: done.then(() => {}), skipTransition() {} }; }
}
mix(Document, parentNode, byName);
handlers(Document, [...HANDLED, "readystatechange", "visibilitychange", "fullscreenchange", "pointerlockchange"]);
class HTMLDocument extends Document {}

// A document no person sees, such as one a script parses text into.
class InertDocument extends DocumentFragment {
  get nodeType() { return 11; }
  get documentElement() { return this.firstElementChild; }
  get head() { return this.querySelector("head"); }
  get body() { return this.querySelector("body"); }
  get title() { return this.querySelector("title")?.textContent ?? ""; }
  get implementation() { return document.implementation; }
  get defaultView() { return null; }
  createElement(name) { return document.createElement(name); }
  createElementNS(space, name) { return document.createElementNS(space, name); }
  createTextNode(text) { return document.createTextNode(text); }
  createComment(text) { return document.createComment(text); }
  createDocumentFragment() { return document.createDocumentFragment(); }
  createTreeWalker(...given) { return document.createTreeWalker(...given); }
  createNodeIterator(...given) { return document.createNodeIterator(...given); }
  createRange() { return new Range(); }
  importNode(node, deep) { return node.cloneNode(deep); }
}
mix(InertDocument, globalNamed);
function inert(html) {
  const made = document.createDocumentFragment();
  Object.setPrototypeOf(made, InertDocument.prototype);
  native.setDocument(made._i, html);
  changes += 1;
  for (const script of made.querySelectorAll("script")) started.add(script);
  return made;
}
class DOMParser { parseFromString(text, type) { if (type === "text/html") return inert(String(text)); const made = document.createDocumentFragment(); Object.setPrototypeOf(made, InertDocument.prototype); parseInto(made, document.createElement("div"), String(text).replace(/^\s*<\?xml[^>]*>/, "")); return made; } }
class XMLSerializer { serializeToString(node) { return node.nodeType === 1 ? node.outerHTML : native.html(node._i, false); } }

// ---- Style sheets

class StyleSheetList { get length() { return this._items.length; } item(index) { return this[index] ?? null; } }
Object.defineProperty(StyleSheetList.prototype, Symbol.iterator, { value: Array.prototype.values });
class CSSRuleList { get length() { return this._items.length; } item(index) { return this[index] ?? null; } }
Object.defineProperty(CSSRuleList.prototype, Symbol.iterator, { value: Array.prototype.values });
class StyleSheet {}
class CSSRule {}
class CSSStyleRule extends CSSRule {}
class CSSStyleSheet extends StyleSheet {
  // Its text stands in a `<style>` of no document, which the engine reads.
  constructor(options = {}) { super(); this._made = true; this._element = document.createElement("style"); native.makeSheet(this._element._i); if (options.media) this._element.setAttribute("media", typeof options.media === "string" ? options.media : options.media.mediaText); if (options.disabled) this.disabled = true; }
  get type() { return "text/css"; }
  get ownerNode() { return this._made ? null : this._element ?? null; }
  get href() { return this._element?.localName === "link" ? this._element.href : null; }
  get disabled() { return !!this._off; }
  set disabled(value) { this._off = !!value; if (this._element) native.sheetOff(this._element._i, !!value); }
  get media() { return { mediaText: this._element?.getAttribute("media") ?? "", length: 0 }; }
  get cssRules() {
    const sheet = this, count = this._element ? native.ruleCount(this._element._i) : 0;
    return fixed(Array.from({ length: count }, (_, index) => {
      const [kind, text, selector] = native.rule(sheet._element._i, index);
      const rule = Object.create((kind === 1 ? CSSStyleRule : CSSRule).prototype);
      return Object.assign(rule, { type: kind, cssText: text, selectorText: selector ?? undefined, parentStyleSheet: sheet, parentRule: null });
    }), CSSRuleList);
  }
  get rules() { return this.cssRules; }
  insertRule(text, index = 0) { const wrong = native.insertRule(this._element._i, String(text), index); if (wrong) throw new DOMException(`Failed to parse the rule '${text}'.`, wrong); changes += 1; return index; }
  deleteRule(index) { const wrong = native.deleteRule(this._element._i, index); if (wrong) throw new DOMException("The index provided is larger than the maximum index.", wrong); changes += 1; }
  addRule(selector, text) { this.insertRule(`${selector} {${text}}`, this.cssRules.length); return -1; }
  removeRule(index = 0) { this.deleteRule(index); }
  replaceSync(text) {
    if (!this._made) throw new DOMException("Can't call replaceSync on non-constructed CSSStyleSheets.", "NotAllowedError");
    this._element.textContent = String(text);
    native.makeSheet(this._element._i);
  }
  replace(text) { this.replaceSync(text); return Promise.resolve(this); }
}
function sheetOf(element) {
  if (!native.hasSheet(element._i)) return null;
  if (!element._sheet) { element._sheet = new CSSStyleSheet(); element._sheet._element = element; }
  return element._sheet;
}
const CSS = {
  escape(text) {
    text = String(text);
    let out = "";
    for (let i = 0; i < text.length; i += 1) {
      const code = text.charCodeAt(i), letter = text[i];
      if (code === 0) out += "\ufffd";
      else if (code < 32 || code === 127 || (i === 0 && code >= 48 && code <= 57) || (i === 1 && code >= 48 && code <= 57 && text[0] === "-")) out += `\\${code.toString(16)} `;
      else if (i === 0 && text.length === 1 && letter === "-") out += "\\-";
      else out += code >= 128 || /[-\w]/.test(letter) ? letter : `\\${letter}`;
    }
    return out;
  },
  supports(name, value) { return value === undefined ? native.supports(String(name)) : native.supports(`(${name}: ${value})`); },
  registerProperty() {},
  px: (value) => ({ value, unit: "px", toString: () => `${value}px` }),
};
const fonts = Object.assign(new EventTarget(), { status: "loaded", size: 0, ready: null, load: () => Promise.resolve([]), check: () => true, add() { return this; }, delete: () => false, has: () => false, clear() {}, forEach() {}, *[Symbol.iterator]() {} });
class FontFace { constructor(family, source) { this.family = family; this.source = source; this.status = "loaded"; this.loaded = Promise.resolve(this); } load() { return this.loaded; } }

// ---- Walking the tree, and what a person selected

const SHOW = (show, node) => show === -1 || show === 0xffffffff || !!(show & (1 << (node.nodeType - 1)));
const NodeFilter = { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xffffffff, SHOW_ELEMENT: 1, SHOW_TEXT: 4, SHOW_COMMENT: 128, SHOW_DOCUMENT: 256, SHOW_DOCUMENT_FRAGMENT: 1024 };
const judge = (walker, node) => !SHOW(walker.whatToShow, node) ? 3 : !walker.filter ? 1 : typeof walker.filter === "function" ? walker.filter(node) : walker.filter.acceptNode(node);
class TreeWalker {
  constructor(root, show, filter) { this.root = root; this.whatToShow = show; this.filter = filter; this.currentNode = root; }
  _to(node) { if (node) this.currentNode = node; return node; }
  parentNode() { let node = this.currentNode; while (node && node !== this.root) { node = node.parentNode; if (node && judge(this, node) === 1) return this._to(node); } return null; }
  _child(first) { const go = (parent) => { for (let node = first ? parent.firstChild : parent.lastChild; node; node = first ? node.nextSibling : node.previousSibling) { const answer = judge(this, node); if (answer === 1) return node; if (answer === 3) { const inner = go(node); if (inner) return inner; } } return null; }; return this._to(go(this.currentNode)); }
  firstChild() { return this._child(true); }
  lastChild() { return this._child(false); }
  _sibling(forward) { let node = this.currentNode; if (node === this.root) return null; for (;;) { let next = forward ? node.nextSibling : node.previousSibling; while (next) { node = next; const answer = judge(this, node); if (answer === 1) return this._to(node); next = answer === 2 ? null : forward ? node.firstChild : node.lastChild; if (!next) next = forward ? node.nextSibling : node.previousSibling; } node = node.parentNode; if (!node || node === this.root || judge(this, node) === 1) return null; } }
  nextSibling() { return this._sibling(true); }
  previousSibling() { return this._sibling(false); }
  nextNode() {
    let node = this.currentNode, answer = 1;
    for (;;) {
      while (answer !== 2 && node.firstChild) { node = node.firstChild; answer = judge(this, node); if (answer === 1) return this._to(node); }
      let up = node;
      for (;;) { if (!up || up === this.root) return null; if (up.nextSibling) { node = up.nextSibling; break; } up = up.parentNode; }
      answer = judge(this, node);
      if (answer === 1) return this._to(node);
    }
  }
  previousNode() {
    let node = this.currentNode;
    while (node !== this.root) {
      let before = node.previousSibling;
      while (before) { node = before; let answer = judge(this, node); while (answer !== 2 && node.lastChild) { node = node.lastChild; answer = judge(this, node); } if (answer === 1) return this._to(node); before = node.previousSibling; }
      if (node === this.root || !node.parentNode) return null;
      node = node.parentNode;
      if (judge(this, node) === 1) return this._to(node);
    }
    return null;
  }
}
const following = (node, root) => {
  if (node.firstChild) return node.firstChild;
  for (; node && node !== root; node = node.parentNode) if (node.nextSibling) return node.nextSibling;
  return null;
};
class NodeIterator {
  constructor(root, show, filter) { this.root = root; this.whatToShow = show; this.filter = filter; this.referenceNode = root; this.pointerBeforeReferenceNode = true; this._before = root; }
  nextNode() {
    let last = this.referenceNode, node = last;
    if (this.pointerBeforeReferenceNode) this.pointerBeforeReferenceNode = false;
    else {
      // A script may have taken out the node it was given, and then goes on from the one before that.
      if (last !== this.root && !this.root.contains(last)) last = this._before;
      node = following(last, this.root);
    }
    for (; node; last = node, node = following(node, this.root)) {
      if (judge(this, node) !== 1) continue;
      this._before = last;
      return this.referenceNode = node;
    }
    return null;
  }
  previousNode() {
    let node = this.referenceNode;
    while (node && node !== this.root) {
      if (node.previousSibling) { node = node.previousSibling; while (node.lastChild) node = node.lastChild; } else node = node.parentNode;
      if (node && judge(this, node) === 1) return this.referenceNode = node;
    }
    return null;
  }
  detach() {}
}

const sizeOf = (node) => node instanceof CharacterData ? node.length : node.childNodes.length;
const indexOf = (node) => [...node.parentNode.childNodes].indexOf(node);
class Range {
  constructor() { this.startContainer = this.endContainer = document; this.startOffset = this.endOffset = 0; }
  get collapsed() { return this.startContainer === this.endContainer && this.startOffset === this.endOffset; }
  get commonAncestorContainer() { let node = this.startContainer; while (node && !node.contains(this.endContainer)) node = node.parentNode; return node; }
  setStart(node, offset) { this.startContainer = node; this.startOffset = offset; if (this._order(node, offset, this.endContainer, this.endOffset) > 0) { this.endContainer = node; this.endOffset = offset; } }
  setEnd(node, offset) { this.endContainer = node; this.endOffset = offset; if (this._order(this.startContainer, this.startOffset, node, offset) > 0) { this.startContainer = node; this.startOffset = offset; } }
  setStartBefore(node) { this.setStart(node.parentNode, indexOf(node)); }
  setStartAfter(node) { this.setStart(node.parentNode, indexOf(node) + 1); }
  setEndBefore(node) { this.setEnd(node.parentNode, indexOf(node)); }
  setEndAfter(node) { this.setEnd(node.parentNode, indexOf(node) + 1); }
  _order(a, i, b, j) {
    if (a === b) return Math.sign(i - j);
    if (a.contains(b)) { let node = b; while (node.parentNode !== a) node = node.parentNode; return indexOf(node) < i ? 1 : -1; }
    if (b.contains(a)) return -this._order(b, j, a, i);
    return a.compareDocumentPosition(b) & 4 ? -1 : 1;
  }
  collapse(toStart = false) { if (toStart) { this.endContainer = this.startContainer; this.endOffset = this.startOffset; } else { this.startContainer = this.endContainer; this.startOffset = this.endOffset; } }
  selectNode(node) { this.startContainer = this.endContainer = node.parentNode; this.startOffset = indexOf(node); this.endOffset = this.startOffset + 1; }
  selectNodeContents(node) { this.startContainer = this.endContainer = node; this.startOffset = 0; this.endOffset = sizeOf(node); }
  cloneRange() { return Object.assign(new Range(), this); }
  detach() {}
  compareBoundaryPoints(how, other) { const [a, i] = how === 0 || how === 3 ? [this.startContainer, this.startOffset] : [this.endContainer, this.endOffset], [b, j] = how === 0 || how === 1 ? [other.startContainer, other.startOffset] : [other.endContainer, other.endOffset]; return this._order(a, i, b, j); }
  comparePoint(node, offset) { return this._order(node, offset, this.startContainer, this.startOffset) < 0 ? -1 : this._order(node, offset, this.endContainer, this.endOffset) > 0 ? 1 : 0; }
  isPointInRange(node, offset) { return this.comparePoint(node, offset) === 0; }
  intersectsNode(node) { const parent = node.parentNode; if (!parent) return true; const index = indexOf(node); return this._order(parent, index, this.endContainer, this.endOffset) < 0 && this._order(parent, index + 1, this.startContainer, this.startOffset) > 0; }
  // Each node that is inside from its start to its end, and the texts cut at both ends.
  _parts() {
    const texts = [], whole = [];
    const walk = (node) => {
      if (!this.intersectsNode(node) && node !== this.commonAncestorContainer) return;
      if (node instanceof CharacterData) { const from = node === this.startContainer ? this.startOffset : 0, to = node === this.endContainer ? this.endOffset : node.length; if (to > from) texts.push([node, from, to]); return; }
      const index = node.parentNode ? indexOf(node) : 0;
      if (node !== this.commonAncestorContainer && this.comparePoint(node.parentNode, index) === 0 && this.comparePoint(node.parentNode, index + 1) === 0) { whole.push(node); return; }
      for (const child of [...node.childNodes]) walk(child);
    };
    walk(this.commonAncestorContainer);
    return { texts, whole };
  }
  toString() { const out = []; const walk = (node) => { if (node instanceof Text) { if (this.intersectsNode(node)) out.push(node.data.slice(node === this.startContainer ? this.startOffset : 0, node === this.endContainer ? this.endOffset : undefined)); } else for (const child of node.childNodes) walk(child); }; walk(this.commonAncestorContainer); return out.join(""); }
  deleteContents() { const { texts, whole } = this._parts(); const { startContainer, startOffset } = this; for (const node of whole) remove(node); for (const [node, from, to] of texts) node.deleteData(from, to - from); this.setStart(startContainer, Math.min(startOffset, sizeOf(startContainer))); this.collapse(true); }
  cloneContents() { const fragment = document.createDocumentFragment(); const { texts, whole } = this._parts(); for (const node of whole) fragment.appendChild(node.cloneNode(true)); for (const [node, from, to] of texts) fragment.appendChild(document.createTextNode(node.data.slice(from, to))); return fragment; }
  extractContents() { const fragment = this.cloneContents(); this.deleteContents(); return fragment; }
  insertNode(node) { const { startContainer: into, startOffset: offset } = this; if (into instanceof Text) { const rest = into.splitText(offset); rest.parentNode.insertBefore(node, rest); } else into.insertBefore(node, into.childNodes[offset] ?? null); }
  surroundContents(node) { node.appendChild(this.extractContents()); this.insertNode(node); this.selectNode(node); }
  createContextualFragment(html) { const fragment = document.createDocumentFragment(); const context = isElement(this.startContainer) ? this.startContainer : this.startContainer.parentElement ?? document.body; parseInto(fragment, context, html); for (const script of fragment.querySelectorAll("script")) started.delete(script); return fragment; }
  getBoundingClientRect() { const boxes = [...this.getClientRects()]; if (!boxes.length) return new DOMRect(); const left = Math.min(...boxes.map((one) => one.left)), top = Math.min(...boxes.map((one) => one.top)); return new DOMRect(left, top, Math.max(...boxes.map((one) => one.right)) - left, Math.max(...boxes.map((one) => one.bottom)) - top); }
  getClientRects() {
    const { startContainer, startOffset } = this, boxes = [];
    const add = (found) => { for (const box of found) boxes.push(box instanceof DOMRect ? box : new DOMRect(...box)); };
    if (this.collapsed) { if (startContainer instanceof Text) add(native.textBoxes(startContainer._i, startOffset, startOffset)); return fixed(boxes); }
    const walk = (node) => {
      if (!this.intersectsNode(node)) return;
      if (node instanceof Text) {
        const from = node === this.startContainer ? this.startOffset : 0, to = node === this.endContainer ? this.endOffset : node.length;
        if (from < to) add(native.textBoxes(node._i, from, to));
        return;
      }
      if (isElement(node) && node !== this.commonAncestorContainer && !node.contains(this.startContainer) && !node.contains(this.endContainer)) add(node.getClientRects());
      for (const child of node.childNodes) walk(child);
    };
    walk(this.commonAncestorContainer);
    return fixed(boxes);
  }
}
Object.assign(Range, { START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 });
class Selection {
  _range = null;
  get rangeCount() { return this._range ? 1 : 0; }
  get anchorNode() { return this._range?.startContainer ?? null; }
  get anchorOffset() { return this._range?.startOffset ?? 0; }
  get focusNode() { return this._range?.endContainer ?? null; }
  get focusOffset() { return this._range?.endOffset ?? 0; }
  get isCollapsed() { return this._range?.collapsed ?? true; }
  get type() { return !this._range ? "None" : this._range.collapsed ? "Caret" : "Range"; }
  get direction() { return "none"; }
  _changed() { if (this._told) return; this._told = true; task(() => { this._told = false; dispatch(document, trusted("Event", "selectionchange")); }); }
  getRangeAt(index) { if (index !== 0 || !this._range) throw new DOMException(`${index} is not a valid index.`, "IndexSizeError"); return this._range; }
  addRange(range) { if (!this._range) { this._range = range; this._changed(); } }
  removeRange() { this.removeAllRanges(); }
  removeAllRanges() { if (this._range) { this._range = null; this._changed(); } }
  empty() { this.removeAllRanges(); }
  collapse(node, offset = 0) { if (!node) { this.removeAllRanges(); return; } const range = new Range(); range.startContainer = range.endContainer = node; range.startOffset = range.endOffset = offset; this._range = range; this._changed(); }
  setPosition(node, offset) { this.collapse(node, offset); }
  collapseToStart() { this._range?.collapse(true); }
  collapseToEnd() { this._range?.collapse(false); }
  extend(node, offset = 0) { this._range?.setEnd(node, offset); this._changed(); }
  setBaseAndExtent(from, i, to, j) { const range = new Range(); range.startContainer = range.endContainer = from; range.startOffset = range.endOffset = i; range._order(from, i, to, j) <= 0 ? range.setEnd(to, j) : range.setStart(to, j); this._range = range; this._changed(); }
  selectAllChildren(node) { const range = new Range(); range.selectNodeContents(node); this._range = range; this._changed(); }
  containsNode(node, partly = false) { return !!this._range && (partly ? this._range.intersectsNode(node) : this._range.comparePoint(node.parentNode, indexOf(node)) === 0 && this._range.comparePoint(node.parentNode, indexOf(node) + 1) === 0); }
  deleteFromDocument() { this._range?.deleteContents(); }
  modify() {}
  // What a person would copy, so without what isn't drawn.
  toString() {
    const range = this._range, holder = range?.startContainer;
    if (!range || range.collapsed) return "";
    const whole = holder === range.endContainer && holder instanceof HTMLElement && range.startOffset === 0 && range.endOffset === holder.childNodes.length;
    return whole ? holder.innerText : range.toString().replace(/\s+/g, " ");
  }
}
const selection = new Selection();

// ---- What watches boxes, sight and the screen

const sizes = new Set(), sights = new Set(), queries = new Set();
class ResizeObserverEntry {}
class ResizeObserver {
  constructor(callback) { this._callback = callback; this._targets = new Map(); }
  observe(target, options = {}) { this._targets.set(target, { box: options.box ?? "content-box", width: -1, height: -1 }); sizes.add(this); native.touch(); }
  unobserve(target) { this._targets.delete(target); if (!this._targets.size) sizes.delete(this); }
  disconnect() { this._targets.clear(); sizes.delete(this); }
}
function observeSizes() {
  let any = false;
  for (const observer of [...sizes]) {
    const entries = [];
    for (const [target, seen] of observer._targets) {
      const [width, height, innerWidth, innerHeight, left, top] = native.contentBox(target._i);
      const [w, h] = seen.box === "border-box" ? [width, height] : [innerWidth, innerHeight];
      if (w === seen.width && h === seen.height || (seen.width === -1 && w === 0 && h === 0)) continue;
      seen.width = w;
      seen.height = h;
      const inner = [{ inlineSize: innerWidth, blockSize: innerHeight }], outer = [{ inlineSize: width, blockSize: height }];
      entries.push(Object.assign(new ResizeObserverEntry(), { target, contentRect: new DOMRect(left, top, innerWidth, innerHeight), contentBoxSize: inner, borderBoxSize: outer, devicePixelContentBoxSize: inner }));
    }
    if (!entries.length) continue;
    any = true;
    attempt(() => observer._callback(entries, observer));
  }
  return any;
}
class IntersectionObserverEntry {}
class IntersectionObserver {
  constructor(callback, options = {}) {
    this._callback = callback;
    this.root = options.root ?? null;
    this.rootMargin = options.rootMargin ?? "0px 0px 0px 0px";
    this.thresholds = [].concat(options.threshold ?? 0);
    const [top = 0, right = top, bottom = top, left = right] = this.rootMargin.trim().split(/\s+/).map((one) => one.endsWith("%") ? { part: parseFloat(one) / 100 } : parseFloat(one) || 0);
    this._margin = { top, right, bottom, left };
    this._targets = new Map();
    this._records = [];
  }
  observe(target) { if (!this._targets.has(target)) { this._targets.set(target, -1); sights.add(this); native.touch(); } }
  unobserve(target) { this._targets.delete(target); if (!this._targets.size) sights.delete(this); }
  disconnect() { this._targets.clear(); sights.delete(this); }
  takeRecords() { return []; }
}
function observeSight() {
  for (const observer of [...sights]) {
    const root = observer.root && observer.root !== document ? observer.root.getBoundingClientRect() : new DOMRect(0, 0, window.innerWidth, window.innerHeight);
    const margin = (side, size) => { const value = observer._margin[side]; return typeof value === "object" ? value.part * size : value; };
    const bounds = new DOMRect(root.left - margin("left", root.width), root.top - margin("top", root.height), root.width + margin("left", root.width) + margin("right", root.width), root.height + margin("top", root.height) + margin("bottom", root.height));
    const entries = [];
    for (const [target, seen] of observer._targets) {
      const connected = target.isConnected && native.shown(target._i), box = target.getBoundingClientRect();
      const left = Math.max(box.left, bounds.left), top = Math.max(box.top, bounds.top), right = Math.min(box.right, bounds.right), bottom = Math.min(box.bottom, bounds.bottom);
      const inside = connected && right >= left && bottom >= top;
      const area = box.width * box.height, ratio = !inside ? 0 : area > 0 ? (right - left) * (bottom - top) / area : 1;
      const level = !inside ? 0 : 1 + observer.thresholds.filter((one) => ratio >= one && one > 0).length;
      if (level === seen) continue;
      observer._targets.set(target, level);
      entries.push(Object.assign(new IntersectionObserverEntry(), { target, isIntersecting: inside && (level > 1 || observer.thresholds.some((one) => one === 0)), intersectionRatio: ratio, boundingClientRect: box, intersectionRect: inside ? new DOMRect(left, top, right - left, bottom - top) : new DOMRect(), rootBounds: bounds, time: clock.now - clock.origin }));
    }
    if (entries.length) task(() => observer._callback(entries, observer));
  }
}
class MediaQueryList extends EventTarget {
  constructor(query) { super(); this.media = String(query); this._seen = this.matches; }
  get matches() { return native.media(this.media); }
  addListener(listener) { this.addEventListener("change", listener); }
  removeListener(listener) { this.removeEventListener("change", listener); }
  addEventListener(...given) { queries.add(this); super.addEventListener(...given); }
}
handlers(MediaQueryList, ["change"]);
function watchMedia() {
  for (const query of queries) {
    const now = query.matches;
    if (now === query._seen) continue;
    query._seen = now;
    task(() => dispatch(query, trusted("MediaQueryListEvent", "change", { media: query.media, matches: now })));
  }
}

// ---- Where the page is, and where it goes

class Location {
  constructor(href) { Object.defineProperty(this, "_url", { value: new URL(href), writable: true }); }
  get ancestorOrigins() { return fixed([]); }
  assign(url) { navigate(address(String(url))); }
  replace(url) { navigate(address(String(url)), { replace: true }); }
  reload() { leave({ kind: "reload" }); }
  toString() { return this.href; }
}
for (const part of PARTS) {
  Object.defineProperty(Location.prototype, part, {
    get() { return this._url[part]; },
    set: part === "origin" ? undefined : function (value) { if (part === "href") { navigate(address(String(value))); return; } const url = new URL(this.href); url[part] = value; navigate(url.href); },
    enumerable: true, configurable: true,
  });
}
let location;
function leave(where) {
  if (!world.holder) { world.leaving = true; native.leave(JSON.stringify(where)); } else if (where.kind !== "travel") { world.leaving = true; world.holder.go(where); }
}
// The page a link or a form names with its `target`, or null for a new window.
function named(target) {
  const own = target.toLowerCase();
  if (own === "" || own === "_self") return world;
  if (own === "_parent") return world.parent ?? world;
  if (own === "_top") return loop.worlds[0];
  return loop.worlds.find((one) => one.name === target && !one.isWorker) ?? null;
}
function navigate(href, { target, body, replace, download, from = location.href } = {}) {
  if (download !== undefined) { native.download(href, download); return; }
  const to = named(target ?? "");
  if (!to) { native.popup(href, body?.type ?? null, body ? body.bytes.slice().buffer : null); return; }
  if (to !== world) { to.navigate(href, { body, replace, from: location.href }); return; }
  const next = new URL(href), here = location._url;
  if (!body && next.hash && next.href.split("#")[0] === here.href.split("#")[0]) {
    const old = here.href;
    if (next.href !== old) { native.history(replace ? "replace" : "push", next.href, null); location._url = next; }
    history._state = null;
    toFragment();
    if (next.href !== old) task(() => { dispatch(window, trusted("PopStateEvent", "popstate", { state: null })); dispatch(window, trusted("HashChangeEvent", "hashchange", { oldURL: old, newURL: next.href })); });
    return;
  }
  // The page goes on until what runs now has ended.
  task(() => {
    const event = trusted("BeforeUnloadEvent", "beforeunload", { cancelable: true });
    dispatch(window, event);
    leave({ kind: "go", url: next.href, from, replace: !!replace, type: body?.type, body: body ? btoa(Array.from(body.bytes, (one) => String.fromCharCode(one)).join("")) : undefined });
  });
}
function toFragment() {
  const name = decodeURIComponent(location.hash.slice(1));
  const target = name ? document.getElementById(name) ?? document.querySelector(`a[name="${CSS.escape(name)}"]`) : null;
  native.target(target ? target._i : -1);
  if (target) { native.scrollIntoView(target._i, "start", "nearest"); scrolled(); if (native.focusable(target._i, false)) focusOn(target); }
  else if (!name || name === "top") scrollTo(null, 0, 0);
}
class History {
  constructor() { this.scrollRestoration = "auto"; }
  get length() { return native.historyLength(); }
  get state() { return this._state ?? null; }
  _put(how, state, url) {
    const next = url == null ? location._url : new URL(address(String(url)));
    if (next.origin !== location.origin) throw new DOMException(`A history state object with URL '${next.href}' cannot be created in a document with origin '${location.origin}'.`, "SecurityError");
    this._state = structuredClone(state ?? null);
    location._url = new URL(next.href);
    native.history(how, next.href, JSON.stringify(this._state ?? null));
  }
  pushState(state, _title, url) { this._put("push", state, url); }
  replaceState(state, _title, url) { this._put("replace", state, url); }
  back() { this.go(-1); }
  forward() { this.go(1); }
  go(by = 0) {
    if (!by) { location.reload(); return; }
    task(() => {
      const found = native.travel(by);
      if (!found) return;
      const [url, state, same] = found;
      if (!same) { leave({ kind: "travel", by }); return; }
      const old = location.href;
      location._url = new URL(url);
      this._state = state === null ? null : JSON.parse(state);
      dispatch(window, trusted("PopStateEvent", "popstate", { state: this._state }));
      if (old.split("#")[0] === url.split("#")[0] && old !== url) { dispatch(window, trusted("HashChangeEvent", "hashchange", { oldURL: old, newURL: url })); toFragment(); }
    });
  }
}
const history = new History();

const customElements = {
  define(name, type, options) {
    if (registry.has(name)) throw new DOMException(`the name "${name}" has already been used with this registry`, "NotSupportedError");
    if (!/^[a-z][^A-Z\s]*-[^A-Z\s]*$/.test(name)) throw new DOMException(`"${name}" is not a valid custom element name`, "SyntaxError");
    registry.set(name, { type, extends: options?.extends, watched: [...type.observedAttributes ?? []] });
    const made = options?.extends ? `${options.extends}[is="${name}"]` : name;
    for (const element of shadowed ? customs(document).filter((one) => one.matches(made)) : document.querySelectorAll(made)) { if (options?.extends) element._is = name; upgrade(element); connected(element); }
    waiting.get(name)?.resolve(type);
  },
  get: (name) => registry.get(name)?.type,
  getName: (type) => [...registry].find(([, one]) => one.type === type)?.[0] ?? null,
  whenDefined(name) { if (registry.has(name)) return Promise.resolve(registry.get(name).type); let one = waiting.get(name); if (!one) { one = {}; one.promise = new Promise((resolve) => { one.resolve = resolve; }); waiting.set(name, one); } return one.promise; },
  upgrade(root) { for (const element of customs(root)) { upgrade(element); connected(element); } },
};
const waiting = new Map();

// ---- The window

const window = globalThis;
class Window extends EventTarget {}
const shownAs = (value) => typeof value === "string" ? value : value instanceof Error ? value.stack ?? String(value) : value instanceof Node ? isElement(value) ? value.outerHTML.slice(0, 200) : value.nodeName : describe(value);
const log = (level) => (...given) => {
  let [first, ...rest] = given;
  if (typeof first === "string" && rest.length) first = first.replace(/%[sdifoOc]/g, (sign) => { if (!rest.length) return sign; const one = rest.shift(); return sign === "%c" ? "" : shownAs(one); });
  native.log(level, [first, ...rest].map(shownAs).join(" "));
};
const counts = new Map();
const ask = (kind, text, value) => { const answer = native.dialog(kind, String(text ?? ""), value == null ? null : String(value)); return answer; };

// Dates and random numbers come from the test.
const RealDate = Date;
let seed = 1;
class PageDate extends RealDate {
  constructor(...given) { given.length ? super(...given) : super(Math.floor(clock.now)); }
  static now() { return Math.floor(clock.now); }
}
function PageDateCall(...given) { return new.target ? Reflect.construct(PageDate, given, new.target === PageDateCall ? PageDate : new.target) : new PageDate().toString(); }
PageDateCall.prototype = PageDate.prototype;
Object.defineProperty(PageDate.prototype, "constructor", { value: PageDateCall, writable: true, configurable: true });
Object.assign(PageDateCall, { now: PageDate.now, parse: RealDate.parse, UTC: RealDate.UTC });
Object.defineProperty(PageDateCall, "name", { value: "Date" });
Math.random = () => { seed = seed + 0x6d2b79f5 | 0; let t = Math.imul(seed ^ seed >>> 15, 1 | seed); t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t; return ((t ^ t >>> 14) >>> 0) / 4294967296; };
const format = Intl.DateTimeFormat.prototype.formatToParts;
Object.defineProperty(Intl.DateTimeFormat.prototype, "formatToParts", { value(date) { return format.call(this, date ?? PageDate.now()); }, writable: true, configurable: true });
if (globalThis.Temporal) {
  const instant = () => Temporal.Instant.fromEpochMilliseconds(PageDate.now()), zone = () => "UTC";
  const now = { instant, timeZoneId: zone, zonedDateTimeISO: (where = zone()) => instant().toZonedDateTimeISO(where), plainDateTimeISO: (where = zone()) => instant().toZonedDateTimeISO(where).toPlainDateTime(), plainDateISO: (where = zone()) => instant().toZonedDateTimeISO(where).toPlainDate(), plainTimeISO: (where = zone()) => instant().toZonedDateTimeISO(where).toPlainTime() };
  for (const [name, value] of Object.entries(now)) Object.defineProperty(Temporal.Now, name, { value, writable: true, configurable: true });
}

function Image(width, height) { const image = document.createElement("img"); if (width !== undefined) image.width = width; if (height !== undefined) image.height = height; return image; }
Image.prototype = interfaces.HTMLImageElement.prototype;
function Option(text = "", value, selected = false, now = false) { const option = document.createElement("option"); if (text) option.textContent = text; if (value !== undefined) option.value = value; if (selected) option.defaultSelected = true; if (now) option._selected = true; return option; }
Option.prototype = interfaces.HTMLOptionElement.prototype;
function Audio(source) { const audio = document.createElement("audio"); if (source !== undefined) audio.src = source; return audio; }
Audio.prototype = interfaces.HTMLAudioElement.prototype;

const AGENT = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";
const navigator = {
  userAgent: AGENT, appVersion: AGENT.slice(8), appName: "Netscape", appCodeName: "Mozilla", product: "Gecko", vendor: "Google Inc.", platform: "Linux x86_64", language: "en-US", languages: Object.freeze(["en-US", "en"]),
  onLine: true, cookieEnabled: true, doNotTrack: null, hardwareConcurrency: 4, deviceMemory: 8, maxTouchPoints: 0, webdriver: true, pdfViewerEnabled: true, plugins: fixed([]), mimeTypes: fixed([]),
  clipboard: { writeText: async (text) => { native.clipboard(String(text)); }, readText: async () => native.clipboard(), write: async (items) => { for (const item of items) { const text = await item.getType?.("text/plain"); if (text) native.clipboard(await text.text()); } }, read: async () => lack("navigator.clipboard.read") },
  sendBeacon(url, body) { fetch(url, { method: "POST", body }).catch(() => {}); return true; },
  permissions: { query: async ({ name }) => Object.assign(new EventTarget(), { name, state: "prompt", onchange: null }) },
  vibrate: () => true, javaEnabled: () => false, getGamepads: () => [],
  get serviceWorker() { return Object.assign(new EventTarget(), { controller: null, ready: new Promise(() => {}), register: () => new Promise(() => {}), getRegistration: async () => undefined, getRegistrations: async () => [] }); },
  get geolocation() { return { getCurrentPosition: (_found, failed) => failed?.({ code: 1, message: "User denied Geolocation" }), watchPosition: () => 0, clearWatch() {} }; },
  get mediaDevices() { return lack("navigator.mediaDevices"); },
  get locks() { return { request: async (_name, ...rest) => rest.at(-1)({}) }; },
  get storage() { return { estimate: async () => ({ usage: 0, quota: 1e9 }), persist: async () => false, persisted: async () => false }; },
  userActivation: { isActive: true, hasBeenActive: true },
  userAgentData: undefined,
};
const document = Object.create(HTMLDocument.prototype);

const members = {
  window, self: window, top: window, parent: window, frames: window, name: "", closed: false, opener: null, frameElement: null, origin: "", isSecureContext: true, crossOriginIsolated: false, event: undefined,
  document, navigator, history, customElements, crypto, CSS, NodeFilter, performance: new Performance(), localStorage: storage("local"), sessionStorage: storage("session"), clientInformation: navigator, Intl,
  Date: PageDateCall, Image, Option, Audio, DOMException, EventTarget, ...events, Node, CharacterData, Text, Comment, DocumentFragment, ShadowRoot, Attr, NamedNodeMap, DOMTokenList, NodeList, HTMLCollection, HTMLOptionsCollection, HTMLFormControlsCollection, RadioNodeList, FileList,
  ...interfaces, SVGElement, SVGGraphicsElement, SVGGeometryElement, SVGPathElement, SVGSVGElement, MathMLElement: class MathMLElement extends Element {}, Document, HTMLDocument, XMLDocument: class XMLDocument extends Document {}, Window,
  MutationObserver, MutationRecord, ResizeObserver, ResizeObserverEntry, IntersectionObserver, IntersectionObserverEntry, PerformanceObserver, Performance, PerformanceEntry, PerformanceMark, PerformanceMeasure, MediaQueryList,
  CSSStyleDeclaration, CSSStyleSheet, StyleSheet, StyleSheetList, CSSRule, CSSStyleRule, CSSRuleList, FontFace, DOMRect, DOMRectReadOnly, DOMPoint, DOMPointReadOnly, DOMMatrix, DOMMatrixReadOnly, WebKitCSSMatrix: DOMMatrix, SVGMatrix: DOMMatrix, SVGPoint: DOMPoint, DOMParser, XMLSerializer, Range, Selection, TreeWalker, NodeIterator, Animation, KeyframeEffect,
  URL, URLSearchParams, TextEncoder, TextDecoder, AbortController, AbortSignal, Blob, File, FileReader, FormData, ReadableStream, WritableStream, TransformStream, TextDecoderStream, TextEncoderStream, Headers, Request, Response, XMLHttpRequest, XMLHttpRequestUpload, XMLHttpRequestEventTarget, EventSource, MessageChannel, MessagePort, BroadcastChannel, Storage, History, Location,
  WebSocket, SharedWorker: missing("SharedWorker"), RTCPeerConnection: missing("RTCPeerConnection"), Notification: Object.assign(missing("Notification"), { permission: "default", requestPermission: async () => "denied" }), DataTransfer: class DataTransfer { constructor() { this._data = new Map(); this._files = []; this.dropEffect = "none"; this.effectAllowed = "all"; const files = this._files; this.items = { get length() { return files.length; }, add(file) { files.push(file); } }; } get files() { return fileList(this._files); } get types() { return [...this._data.keys(), ...this._files.length ? ["Files"] : []]; } setData(kind, text) { this._data.set(kind, String(text)); } getData(kind) { return this._data.get(kind === "text" ? "text/plain" : kind) ?? ""; } clearData(kind) { kind === undefined ? this._data.clear() : this._data.delete(kind); } setDragImage() {} },
  ClipboardItem: class ClipboardItem { constructor(items) { this._items = items; this.types = Object.keys(items); } async getType(kind) { const one = await this._items[kind]; return typeof one === "string" ? new Blob([one], { type: kind }) : one; } },
  SVGAnimatedString: class SVGAnimatedString {}, 
  devicePixelRatio: 1, screenX: 0, screenY: 0, screenLeft: 0, screenTop: 0,
  atob, btoa, fetch, structuredClone, reportError: report, getSelection: () => selection, queueMicrotask,
  setTimeout: (run, wait, ...given) => setTimer(run, wait, false, given), clearTimeout: clearTimer, setInterval: (run, wait, ...given) => setTimer(run, wait, true, given), clearInterval: clearTimer,
  requestAnimationFrame: requestFrame, cancelAnimationFrame: cancelFrame,
  requestIdleCallback: (run) => setTimer(() => run({ didTimeout: false, timeRemaining: () => 50 }), 1, false, NONE), cancelIdleCallback: clearTimer,
  getComputedStyle: (element, pseudo) => element._world === world ? computedStyle(element, pseudo || null) : element._world.window.getComputedStyle(element, pseudo), matchMedia: (query) => new MediaQueryList(query),
  scrollTo: (x, y) => typeof x === "object" ? scrollTo(null, x?.left ?? window.scrollX, x?.top ?? window.scrollY) : scrollTo(null, x, y), scrollBy: (x, y) => typeof x === "object" ? scrollTo(null, window.scrollX + (x?.left ?? 0), window.scrollY + (x?.top ?? 0)) : scrollTo(null, window.scrollX + x, window.scrollY + y),
  postMessage: (data, target, ports) => sendTo(world.place, data, target, ports),
  alert: (text) => { ask("alert", text); }, confirm: (text) => ask("confirm", text) !== null, prompt: (text, value = "") => ask("prompt", text, value), print: () => { native.note("the page asked to print"); },
  open: (url, target) => { if (url) navigate(address(String(url)), { target: target || "_blank" }); return null; }, close() {}, stop() {}, focus() {}, blur() {}, moveTo() {}, resizeTo() {},
  console: {
    log: log("log"), info: log("info"), debug: log("debug"), warn: log("warning"), error: log("error"), trace: log("debug"), dir: log("log"), dirxml: log("log"), table: log("log"), group: log("log"), groupCollapsed: log("log"), groupEnd() {},
    assert: (fine, ...given) => { if (!fine) log("error")("Assertion failed:", ...given); }, count: (label = "default") => { counts.set(label, (counts.get(label) ?? 0) + 1); log("log")(`${label}: ${counts.get(label)}`); }, countReset: (label = "default") => { counts.delete(label); }, time() {}, timeEnd() {}, timeLog() {}, timeStamp() {}, clear() {}, profile() {}, profileEnd() {},
  },
};
members.scroll = members.scrollTo;
// What is made once a page asks for it.
function late(global) {
  for (const [make, names] of LATE) for (const name of names) {
    const settle = (value) => Object.defineProperty(global, name, { value, writable: true, configurable: true, enumerable: false });
    Object.defineProperty(global, name, { get() { const value = make()[name]; settle(value); return value; }, set: settle, configurable: true, enumerable: false });
  }
}
const LATE = [[drawing, ["CanvasRenderingContext2D", "OffscreenCanvasRenderingContext2D", "ImageBitmapRenderingContext", "CanvasGradient", "CanvasPattern", "TextMetrics", "Path2D", "ImageData", "ImageBitmap", "OffscreenCanvas", "WebGLRenderingContext", "WebGL2RenderingContext", "createImageBitmap"]], [indexing, ["DOMStringList", "IDBFactory", "IDBDatabase", "IDBTransaction", "IDBObjectStore", "IDBIndex", "IDBCursor", "IDBCursorWithValue", "IDBKeyRange", "IDBRequest", "IDBOpenDBRequest", "IDBVersionChangeEvent", "IDBRecord", "indexedDB"]]];
late(window);
for (const [name, value] of Object.entries(members)) Object.defineProperty(window, name, { value, writable: true, configurable: true, enumerable: typeof value !== "function" || !/^[A-Z]/.test(name) });
for (const type of Object.values({ ...members })) if (typeof type === "function" && type.prototype && /^[A-Z]/.test(type.name) && !Object.hasOwn(type.prototype, Symbol.toStringTag)) Object.defineProperty(type.prototype, Symbol.toStringTag, { value: type.name, configurable: true });
Object.defineProperties(window, {
  location: { get: () => location, set: (url) => { location.href = url; }, enumerable: true },
  innerWidth: { get: () => native.view(0), configurable: true, enumerable: true }, innerHeight: { get: () => native.view(1), configurable: true, enumerable: true },
  outerWidth: { get: () => native.view(0), configurable: true }, outerHeight: { get: () => native.view(1), configurable: true },
  scrollX: { get: () => native.view(2), configurable: true }, scrollY: { get: () => native.view(3), configurable: true }, pageXOffset: { get: () => native.view(2), configurable: true }, pageYOffset: { get: () => native.view(3), configurable: true },
  screen: { value: { get width() { return native.view(0); }, get height() { return native.view(1); }, get availWidth() { return native.view(0); }, get availHeight() { return native.view(1); }, colorDepth: 24, pixelDepth: 24, orientation: Object.assign(new EventTarget(), { type: "landscape-primary", angle: 0 }) }, configurable: true, writable: true },
  visualViewport: { value: Object.defineProperties(new EventTarget(), Object.getOwnPropertyDescriptors({ get width() { return native.view(0); }, get height() { return native.view(1); }, offsetLeft: 0, offsetTop: 0, pageLeft: 0, pageTop: 0, scale: 1 })), configurable: true, writable: true },
});
// An element with an id is a variable of that name, unless the page has its own.
function globalNamed(key) {
  if (typeof key !== "string" || key[0] === "_" || document._i === undefined) return null;
  const frame = framed ? frameAt(key) : null;
  if (frame) return frame.contentWindow;
  const id = native.byId(key);
  return at(id < 0 && /^[\w-]+$/.test(key) ? native.query(0, `form[name="${key}"],img[name="${key}"]`, false)[0] ?? -1 : id);
}
Object.setPrototypeOf(Window.prototype, new Proxy(EventTarget.prototype, {
  has: (target, key) => key in target || globalNamed(key) !== null,
  get: (target, key, self) => key in target ? Reflect.get(target, key, self) : globalNamed(key) ?? undefined,
}));
Object.setPrototypeOf(window, Window.prototype);
handlers(window, [...HANDLED, "hashchange", "popstate", "message", "messageerror", "storage", "beforeunload", "unload", "pagehide", "pageshow", "online", "offline", "unhandledrejection", "rejectionhandled", "DOMContentLoaded", "languagechange", "beforeprint", "afterprint"]);

// ---- How a page starts and loads. src/page.rs calls these.

const page = {
  start(href, now, origin, given, state, link) {
    steadyWebAssembly();
    if (!link) loop.now = now;
    clock.origin = origin;
    seed = given | 0;
    location = new Location(href);
    window.origin = location.origin;
    world.base = link?.base;
    join(link);
    history._state = state === null ? null : JSON.parse(state);
    document._i = 0;
    nodes[0] = document;
    document._ready = "loading";
    fonts.ready = Promise.resolve(fonts);
    parsing = true;
  },
  script(id) { changes += 1; shadowed ||= native.shadowed(); wake(); loads(); runScript(at(id), true); checkpoint(); },
  // Reads the page, and runs each script where it stands.
  read() { for (let id = native.nextScript(); id >= 0 && !world.leaving; id = native.nextScript()) this.script(id); },
  // The parser read the whole page.
  parsed() {
    if (!world.holder) drain();
    changes += 1;
    parsing = false;
    loads();
    document._ready = "interactive";
    dispatch(document, trusted("Event", "readystatechange"));
    shadowed ||= native.shadowed();
    wake();
    const ready = () => { dispatch(document, trusted("Event", "DOMContentLoaded", { bubbles: true })); task(loadedAll); };
    const next = () => { const start = deferred.shift(); if (!start) { ready(); return; } attempt(start); task(next); };
    task(next);
    const first = document.querySelector("[autofocus]");
    if (first) requestFrame(() => { if (!focus) focusOn(first); });
  },
  // An empty page is there at once.
  blank() {
    parsing = false;
    document._ready = "complete";
    task(() => { dispatch(window, trusted("Event", "load")); world.holder.loaded(); });
  },
  settle, advance, scrolled,
  // Moves to the next thing that happens by itself, no later than `until`, and says whether there was one.
  step(until) {
    drain();
    if (isLeaving()) return true;
    const timer = nextTimer(until, true);
    const next = Math.min(timer?.at ?? Infinity, loop.frames.length ? clock.now + 16 : nextTurn(moving()));
    if (next > until) return false;
    setNow(next);
    if (next !== timer?.at) callFrames();
    drain();
    draw();
    drain();
    return true;
  },
  go(by) { history.go(by); },
  // The page stays after all: what it asked for was a file, or nothing.
  stay() { world.leaving = false; },
  reject(promise, reason) { task(() => { const event = trusted("PromiseRejectionEvent", "unhandledrejection", { promise, reason, cancelable: true }); if (dispatch(window, event)) native.report(reason instanceof Error ? `Uncaught (in promise) ${reason.stack ?? reason}` : `Uncaught (in promise) ${describe(reason)}`); }); },
  validity: showValidity,
  // A picture shows what scripts keep to themselves.
  shown() { showChosen(); showCanvases(); },
  evaluate(code) { return calling(() => { const value = (0, eval)(code); return typeof value === "function" ? value() : value; }); },
  hide() { for (const type of ["pagehide", "unload"]) { try { dispatch(window, trusted("PageTransitionEvent", type, {})); } catch { /* The page is gone either way. */ } } },
};
function loadedAll() {
  if (loading > 0) { task(loadedAll); return; }
  document._ready = "complete";
  dispatch(document, trusted("Event", "readystatechange"));
  dispatch(window, trusted("Event", "load"));
  dispatch(window, trusted("PageTransitionEvent", "pageshow", { persisted: false }));
  if (location.hash) toFragment();
  world.holder?.loaded();
}
