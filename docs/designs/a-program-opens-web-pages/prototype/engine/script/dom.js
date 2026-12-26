// the page's objects over one native call. Codes: 0 createElement 1 createText 2 setText 3 setAttribute 4 removeAttribute 5 append 6 insertBefore 7 remove
// 8 byId 9 parent 10 first 11 last 12 next 13 previous 14 kind 15 name 16 textContent 17 getAttribute 18 body 19 focus 20 root
const op = globalThis.__op, nodes = new Map()
const at = i => { if (i < 0) return null; let n = nodes.get(i); if (!n) { const k = op(14, i); const C = k === 3 ? Text : k === 9 ? Document : (kinds[op(15, i)] ?? HTMLElement); n = Object.create(C.prototype); n.i = i; nodes.set(i, n) } return n }
class EventTarget {
  addEventListener(t, f, o) { const l = (this.l ??= {}); (l[t] ??= []).push({ f, c: o === true || !!o?.capture, once: !!o?.once }) }
  removeEventListener(t, f, o) { const l = this.l?.[t]; if (l) this.l[t] = l.filter(x => !(x.f === f && x.c === (o === true || !!o?.capture))) }
  dispatchEvent(e) { const path = []; let n = this; while (n) { path.push(n); n = n.parentNode } if (this !== globalThis) path.push(globalThis); e.target = e.srcElement = this
    const run = (n, c) => { e.currentTarget = n; for (const x of [...(n.l?.[e.type] ?? [])]) { if (x.c !== c) continue; if (x.once) n.removeEventListener(e.type, x.f, x.c); globalThis.event = e; typeof x.f === 'function' ? x.f.call(n, e) : x.f.handleEvent(e); globalThis.event = undefined } }
    e.eventPhase = 1; for (let i = path.length - 1; i > 0 && !e.stopped; i--) run(path[i], true); e.eventPhase = 2; if (!e.stopped) { run(path[0], true); run(path[0], false) }
    e.eventPhase = 3; if (e.bubbles) for (let i = 1; i < path.length && !e.stopped; i++) run(path[i], false); return !e.defaultPrevented }
}
class Event { constructor(type, o = {}) { this.type = type; this.bubbles = !!o.bubbles; this.cancelable = !!o.cancelable; this.timeStamp = now; this.isTrusted = true; Object.assign(this, o) } preventDefault() { if (this.cancelable) this.defaultPrevented = true } stopPropagation() { this.stopped = true } stopImmediatePropagation() { this.stopped = true } composedPath() { return [] } getModifierState() { return false } }
class Node extends EventTarget {
  get nodeType() { return op(14, this.i) } get nodeName() { return this.tagName ?? '#text' }
  get parentNode() { return at(op(9, this.i)) } get parentElement() { const p = this.parentNode; return p?.nodeType === 1 ? p : null }
  get firstChild() { return at(op(10, this.i)) } get lastChild() { return at(op(11, this.i)) } get nextSibling() { return at(op(12, this.i)) } get previousSibling() { return at(op(13, this.i)) }
  get childNodes() { const a = []; for (let c = this.firstChild; c; c = c.nextSibling) a.push(c); return a } get ownerDocument() { return document } get isConnected() { return this.getRootNode() === document }
  getRootNode() { let n = this, p; while (p = n.parentNode) n = p; return n }
  appendChild(c) { op(5, this.i, c.i); return c } insertBefore(c, b) { b ? op(6, b.i, c.i) : op(5, this.i, c.i); return c } removeChild(c) { op(7, c.i); return c }
  contains(o) { while (o) { if (o === this) return true; o = o.parentNode } return false }
  get textContent() { return op(16, this.i) } set textContent(v) { op(2, this.i, String(v)) }
}
class Text extends Node { get nodeValue() { return op(16, this.i) } set nodeValue(v) { op(2, this.i, String(v)) } get data() { return this.nodeValue } set data(v) { this.nodeValue = v } }
class Element extends Node {
  get tagName() { return op(15, this.i).toUpperCase() } get localName() { return op(15, this.i) } get namespaceURI() { return 'http://www.w3.org/1999/xhtml' }
  setAttribute(k, v) { op(3, this.i, k, String(v)) } getAttribute(k) { return op(17, this.i, k) } hasAttribute(k) { return op(17, this.i, k) !== null } removeAttribute(k) { op(4, this.i, k) }
  get id() { return this.getAttribute('id') ?? '' } set id(v) { this.setAttribute('id', v) } get className() { return this.getAttribute('class') ?? '' } set className(v) { this.setAttribute('class', v) }
  get style() { const e = this; return this.s ??= new Proxy({}, { set(t, k, v) { t[k] = v; e.setAttribute('style', Object.entries(t).map(([k, v]) => k.replace(/[A-Z]/g, c => '-' + c.toLowerCase()) + ':' + v).join(';')); return true }, get(t, k) { return k === 'setProperty' ? (k, v) => { this.set(t, k, v) } : t[k] ?? '' } }) }
}
class HTMLElement extends Element { focus() { op(19, this.i); document.activeElement = this } blur() { document.activeElement = document.body } click() { this.dispatchEvent(new Event('click', { bubbles: true, cancelable: true })) } }
class HTMLInputElement extends HTMLElement {
  get value() { return this.v ?? this.getAttribute('value') ?? '' } set value(v) { this.v = String(v); op(3, this.i, 'value', this.v) } get defaultValue() { return this.d ?? '' } set defaultValue(v) { this.d = String(v) }
  get type() { return this.getAttribute('type') ?? 'text' } set type(v) { this.setAttribute('type', v) } get name() { return this.getAttribute('name') ?? '' } set name(v) { this.setAttribute('name', v) }
  get checked() { return !!this.c } set checked(v) { this.c = !!v } get defaultChecked() { return !!this.dc } set defaultChecked(v) { this.dc = !!v } get selectionStart() { return this.value.length } get selectionEnd() { return this.value.length } setSelectionRange() {}
}
class HTMLIFrameElement extends HTMLElement {}
class Document extends Node { get defaultView() { return globalThis } get documentElement() { return at(op(20)) } get body() { return at(op(18)) } getElementById(i) { return at(op(8, i)) }
  createElement(t) { return at(op(0, t.toLowerCase())) } createElementNS(n, t) { return at(op(0, t)) } createTextNode(t) { return at(op(1, String(t))) } createComment() { return at(op(1, '')) } querySelectorAll() { return [] } querySelector() { return null } getSelection() { return null } }
for (const t of ['input','change','click','focus','blur','keydown','keyup','submit']) Node.prototype['on' + t] = null
const kinds = { input: HTMLInputElement, iframe: HTMLIFrameElement }
// one clock, moved by the program
let now = 0, seq = 0; const timers = new Map(), tasks = []
const setTimeout = (f, ms = 0, ...a) => { timers.set(++seq, { at: now + Math.max(0, +ms || 0), f: () => f(...a) }); return seq }, clearTimeout = i => { timers.delete(i) }
class MessageChannel { constructor() { const p = this.port1 = {}; this.port2 = { postMessage: d => { tasks.push(() => p.onmessage?.({ data: d })) } } } }
const step = ms => { const to = now + ms; for (; ;) { __micro(); const t = tasks.shift(); if (t) { t(); continue } let b = null, bi; for (const [i, x] of timers) if (x.at <= to && (!b || x.at < b.at)) { b = x; bi = i } if (!b) break; timers.delete(bi); now = Math.max(now, b.at); b.f() } now = to; __micro() }
const fire = (i, type, o) => { const n = at(i); if (type === 'focusin') document.activeElement = n; return n.dispatchEvent(new Event(type, { bubbles: true, cancelable: true, button: 0, buttons: 0, detail: 1, ...o })) }
const typed = (i, s) => { const n = at(i); if (!fire(i, 'beforeinput', { data: s, inputType: 'insertText' })) return; n.value; const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(n, n.v ? n.v + s : s); fire(i, 'input', { data: s, inputType: 'insertText', cancelable: false }) }
const document = Object.create(Document.prototype); document.i = 0; nodes.set(0, document)
Object.assign(globalThis, { window: globalThis, self: globalThis, document, Node, Text, Element, HTMLElement, HTMLInputElement, HTMLIFrameElement, Document, Event, EventTarget, MessageChannel, setTimeout, clearTimeout, setInterval: () => 0, clearInterval() {}, navigator: { userAgent: '', platform: '' }, location: { protocol: 'http:', href: 'http://app.test/' }, performance: { now: () => now }, queueMicrotask: f => { Promise.resolve().then(f) }, requestAnimationFrame: f => setTimeout(() => f(now), 16), cancelAnimationFrame: clearTimeout, __step: step, __fire: fire, __typed: typed })
globalThis.addEventListener = EventTarget.prototype.addEventListener; globalThis.removeEventListener = EventTarget.prototype.removeEventListener; globalThis.dispatchEvent = EventTarget.prototype.dispatchEvent
