// Events, and the one queue every task of a page runs in. `native` holds the functions src/natives.rs gives.

// A page may put its own in the place of this one.
const { Promise } = globalThis;

// Promises go on as soon as no script runs any more, as after each listener of a click.
const checkpoint = () => { if (!loop.busy) native.microtasks(); };
function calling(run) { loop.busy += 1; try { return run(); } finally { loop.busy -= 1; checkpoint(); } }

// An element moves from one document to another with its listeners.
const LISTENERS = Symbol.for("listeners");
const HANDLERS = Symbol.for("handlers");

class DOMException extends Error {
  #name;
  constructor(message = "", name = "Error") {
    super(message);
    this.#name = typeof name === "string" ? name : name?.name ?? "Error";
  }
  get name() { return this.#name; }
  get code() { return DOMException.codes[this.#name] ?? 0; }
  get [Symbol.toStringTag]() { return "DOMException"; }
  static codes = {
    IndexSizeError: 1, HierarchyRequestError: 3, WrongDocumentError: 4, InvalidCharacterError: 5, NotFoundError: 8, NotSupportedError: 9,
    InUseAttributeError: 10, InvalidStateError: 11, SyntaxError: 12, InvalidModificationError: 13, NamespaceError: 14, InvalidAccessError: 15,
    SecurityError: 18, NetworkError: 19, AbortError: 20, URLMismatchError: 21, QuotaExceededError: 22, TimeoutError: 23, DataCloneError: 25,
  };
}

// What a page asks for that the engine doesn't have. It ends the call that ran into it, with the name.
function lack(name) {
  native.lack(name);
  throw new DOMException(`PHP#'s browser doesn't have ${name}.`, "NotSupportedError");
}

const flag = (options, name) => typeof options === "boolean" ? name === "capture" && options : !!options?.[name];

class EventTarget {
  addEventListener(type, listener, options) {
    if (listener == null) return;
    // A script calls the window's own without naming it.
    const self = this ?? window;
    const signal = typeof options === "object" ? options?.signal : undefined;
    if (signal?.aborted) return;
    const capture = flag(options, "capture");
    const all = self[LISTENERS] ??= new Map();
    type = String(type);
    let list = all.get(type);
    if (!list) all.set(type, list = []);
    if (list.some((one) => one.listener === listener && one.capture === capture)) return;
    list.push({ listener, capture, once: flag(options, "once"), passive: flag(options, "passive"), removed: false });
    signal?.addEventListener("abort", () => self.removeEventListener(type, listener, options), { once: true });
  }
  removeEventListener(type, listener, options) {
    const list = (this ?? window)[LISTENERS]?.get(String(type));
    if (!list) return;
    const capture = flag(options, "capture");
    const at = list.findIndex((one) => one.listener === listener && one.capture === capture);
    if (at < 0) return;
    list[at].removed = true;
    list.splice(at, 1);
  }
  dispatchEvent(event) {
    if (event?._type === undefined) throw new TypeError("dispatchEvent takes an Event");
    if (event._on) throw new DOMException("The event is already being dispatched.", "InvalidStateError");
    event._trusted = false;
    return dispatch(this ?? window, event);
  }
}

class Event {
  _target = null;
  _current = null;
  _phase = 0;
  _path = null;
  _stop = false;
  _stopNow = false;
  _canceled = false;
  _trusted = false;
  _passive = false;
  _on = false;
  constructor(type, init) {
    if (arguments.length === 0) throw new TypeError("Event takes a type");
    this._type = String(type);
    this._bubbles = !!init?.bubbles;
    this._cancelable = !!init?.cancelable;
    this._composed = !!init?.composed;
    this._time = clock.now - clock.origin;
  }
  get type() { return this._type; }
  get target() { return this._target; }
  get srcElement() { return this._target; }
  get currentTarget() { return this._current; }
  get eventPhase() { return this._phase; }
  get bubbles() { return this._bubbles; }
  get cancelable() { return this._cancelable; }
  get composed() { return this._composed; }
  get defaultPrevented() { return this._canceled; }
  get isTrusted() { return this._trusted; }
  get timeStamp() { return this._time; }
  get returnValue() { return !this._canceled; }
  set returnValue(value) { if (!value) this.preventDefault(); }
  get cancelBubble() { return this._stop; }
  set cancelBubble(value) { if (value) this._stop = true; }
  composedPath() {
    if (!this._path || !this._on) return [];
    // What stands in a closed tree is there only for who stands in it too.
    return shadowed ? this._path.filter((one) => { if (one._i === undefined) return true; const root = rootOf(one); return !(root instanceof ShadowRoot) || root.mode === "open" || seenFrom(one, this._current?._i === undefined ? document : this._current) === one; }) : [...this._path];
  }
  stopPropagation() { this._stop = true; }
  stopImmediatePropagation() { this._stop = this._stopNow = true; }
  preventDefault() { if (this._cancelable && !this._passive) this._canceled = true; }
  initEvent(type, bubbles = false, cancelable = false) {
    if (this._on) return;
    this._type = String(type);
    this._bubbles = !!bubbles;
    this._cancelable = !!cancelable;
    this._canceled = this._stop = this._stopNow = false;
  }
  get [Symbol.toStringTag]() { return this.constructor.name; }
}
for (const [name, value] of Object.entries({ NONE: 0, CAPTURING_PHASE: 1, AT_TARGET: 2, BUBBLING_PHASE: 3 })) {
  Object.defineProperty(Event, name, { value, enumerable: true });
  Object.defineProperty(Event.prototype, name, { value, enumerable: true });
}

// Each other event is its parent's with these members, and their values when the page names none. Its class is made when a
// page or the browser first needs it.
const events = { Event }, eventKinds = {};
const eventClass = (name, parent, members, more) => { eventKinds[name] = { parent, members, more }; };
const eventMembers = new Map();
function eventMember(key) {
  if (!eventMembers.has(key)) eventMembers.set(key, { get() { return this["_" + key]; }, enumerable: true, configurable: true });
  return eventMembers.get(key);
}
function eventNamed(name) {
  if (events[name]) return events[name];
  const { parent, members, more } = eventKinds[name], keys = Object.keys(members), above = eventNamed(parent);
  const type = { [name]: class extends above {
    constructor(kind, init) {
      super(kind, init);
      for (const key of keys) this["_" + key] = init?.[key] === undefined ? members[key] : init[key];
    }
  } }[name];
  for (const key of keys) Object.defineProperty(type.prototype, key, eventMember(key));
  if (more) Object.defineProperties(type.prototype, Object.getOwnPropertyDescriptors(more));
  return events[name] = type;
}
const held = { ctrlKey: false, shiftKey: false, altKey: false, metaKey: false };
const modifier = { getModifierState(key) { return !!{ Control: this.ctrlKey, Shift: this.shiftKey, Alt: this.altKey, Meta: this.metaKey }[key]; } };
eventClass("CustomEvent", "Event", { detail: null }, {
  initCustomEvent(type, bubbles, cancelable, detail = null) { this.initEvent(type, bubbles, cancelable); this._detail = detail; },
});
eventClass("UIEvent", "Event", { view: null, detail: 0 }, { get which() { return this._which ?? 0; } });
eventClass("FocusEvent", "UIEvent", { relatedTarget: null });
eventClass("MouseEvent", "UIEvent", { screenX: 0, screenY: 0, clientX: 0, clientY: 0, button: 0, buttons: 0, relatedTarget: null, movementX: 0, movementY: 0, ...held }, {
  ...modifier,
  get x() { return this.clientX; },
  get y() { return this.clientY; },
  get pageX() { return this.clientX + window.scrollX; },
  get pageY() { return this.clientY + window.scrollY; },
  get offsetX() { return this._target?.getBoundingClientRect ? this.clientX - this._target.getBoundingClientRect().left : this.clientX; },
  get offsetY() { return this._target?.getBoundingClientRect ? this.clientY - this._target.getBoundingClientRect().top : this.clientY; },
  get layerX() { return this.offsetX; },
  get layerY() { return this.offsetY; },
  get which() { return this.button + 1; },
});
eventClass("PointerEvent", "MouseEvent", {
  pointerId: 0, width: 1, height: 1, pressure: 0, tangentialPressure: 0, tiltX: 0, tiltY: 0, twist: 0, pointerType: "", isPrimary: false,
}, { getCoalescedEvents() { return []; }, getPredictedEvents() { return []; } });
eventClass("WheelEvent", "MouseEvent", { deltaX: 0, deltaY: 0, deltaZ: 0, deltaMode: 0 });
eventClass("DragEvent", "MouseEvent", { dataTransfer: null });
eventClass("KeyboardEvent", "UIEvent", { key: "", code: "", location: 0, repeat: false, isComposing: false, charCode: 0, keyCode: 0, ...held }, {
  ...modifier,
  get which() { return this.keyCode || this.charCode; },
});
eventClass("InputEvent", "UIEvent", { data: null, isComposing: false, inputType: "", dataTransfer: null }, { getTargetRanges() { return (this._ranges ?? []).map((one) => ({ startContainer: one.startContainer, startOffset: one.startOffset, endContainer: one.endContainer, endOffset: one.endOffset, collapsed: one.collapsed })); } });
eventClass("CompositionEvent", "UIEvent", { data: "" });
eventClass("TouchEvent", "UIEvent", { touches: [], targetTouches: [], changedTouches: [], ...held });
eventClass("SubmitEvent", "Event", { submitter: null });
eventClass("FormDataEvent", "Event", { formData: null });
eventClass("ErrorEvent", "Event", { message: "", filename: "", lineno: 0, colno: 0, error: undefined });
eventClass("PromiseRejectionEvent", "Event", { promise: null, reason: undefined });
eventClass("MessageEvent", "Event", { data: null, origin: "", lastEventId: "", source: null, ports: [] });
eventClass("CloseEvent", "Event", { wasClean: false, code: 0, reason: "" });
eventClass("ProgressEvent", "Event", { lengthComputable: false, loaded: 0, total: 0 });
eventClass("PopStateEvent", "Event", { state: null, hasUAVisualTransition: false });
eventClass("HashChangeEvent", "Event", { oldURL: "", newURL: "" });
eventClass("PageTransitionEvent", "Event", { persisted: false });
eventClass("BeforeUnloadEvent", "Event", {});
eventClass("StorageEvent", "Event", { key: null, oldValue: null, newValue: null, url: "", storageArea: null });
eventClass("TransitionEvent", "Event", { propertyName: "", elapsedTime: 0, pseudoElement: "" });
eventClass("AnimationEvent", "Event", { animationName: "", elapsedTime: 0, pseudoElement: "" });
eventClass("AnimationPlaybackEvent", "Event", { currentTime: null, timelineTime: null });
eventClass("ToggleEvent", "Event", { oldState: "", newState: "", source: null });
eventClass("CommandEvent", "Event", { command: "", source: null });
eventClass("ClipboardEvent", "Event", { clipboardData: null });
eventClass("MediaQueryListEvent", "Event", { media: "", matches: false });
for (const name of ["CustomEvent", "UIEvent", "FocusEvent", "MouseEvent", "PointerEvent", "KeyboardEvent", "InputEvent", "SubmitEvent", "MessageEvent", "ProgressEvent"]) eventNamed(name);

/// An event of the browser's own, not of the page.
function trusted(name, type, init) {
  const event = new (eventNamed(name))(type, init);
  event._trusted = true;
  return event;
}

// Runs the listeners of one place on an event's way.
function call(target, event, capturing) {
  const list = target[LISTENERS]?.get(event._type);
  event._current = target;
  if (list) {
    for (const one of [...list]) {
      if (one.removed || one.capture !== capturing) continue;
      if (one.listener === HANDLERS) { handler(target, event); if (event._stopNow) return; continue; }
      if (one.once) target.removeEventListener(event._type, one.listener, one.capture);
      event._passive = one.passive;
      try {
        calling(() => { if (typeof one.listener === "function") one.listener.call(target, event); else one.listener.handleEvent(event); });
      } catch (error) {
        report(error);
      }
      event._passive = false;
      if (event._stopNow) return;
    }
  }
}

// An `onclick` of an element, its property or its attribute, which takes a listener's place.
function handler(target, event) {
  const value = target[HANDLERS]?.get(event._type);
  if (typeof value !== "function") return;
  event._current = target;
  try {
    const isError = event._type === "error" && event instanceof eventNamed("ErrorEvent") && target === window;
    const answer = calling(() => isError ? value.call(target, event.message, event.filename, event.lineno, event.colno, event.error) : value.call(target, event));
    if (event._type === "beforeunload" ? answer != null : isError ? answer === true : answer === false) event._canceled = event._cancelable;
  } catch (error) {
    report(error);
  }
}

// Who an event's target is to each place on its way, where the way leads through shadow trees: to who stands outside of
// one, its host. A way ends where the target and what the event tells of beside it are one.
function throughShadows(target, event, path) {
  const beside = event.relatedTarget, seen = [];
  const own = rootOf(target);
  path.length = 0;
  for (let node = target; node; node = node === own && own instanceof ShadowRoot && !event._composed ? null : above(node)) {
    const to = seenFrom(target, node);
    if (beside?._i !== undefined && beside !== target && seenFrom(beside, node) === to) break;
    path.push(node);
    seen.push(to);
  }
  return seen;
}

function dispatch(target, event) {
  event._target = target;
  event._on = true;
  const path = [target];
  let seen = null;
  if (target === window && document._i !== undefined && document.body) readHandlers(document.body, event._type);
  if (target._i !== undefined) {
    readHandlers(target, event._type);
    if (shadowed) seen = throughShadows(target, event, path);
    else for (let node = target; (node = node.parentNode);) path.push(node);
    if (path.at(-1) === document && event._type !== "load") { path.push(window); seen?.push(seen.at(-1)); }
  }
  else for (let node = target; (node = node._above);) path.push(node);
  event._path = path;
  const activation = event._type === "click" && event instanceof eventNamed("MouseEvent") ? activate(path) : null;
  const before = window.event;
  window.event = event;
  // A host stands where the target does, as its tree is hidden.
  const isAt = (at) => seen !== null && seen[at] === path[at];
  const beside = seen && event._relatedTarget?._i !== undefined ? event._relatedTarget : null;
  const step = (at) => { if (seen) { event._target = seen[at]; if (beside) event._relatedTarget = path[at]._i === undefined ? seenFrom(beside, document) : seenFrom(beside, path[at]); } };
  for (let at = path.length - 1; at > 0 && !event._stop; at -= 1) {
    event._phase = isAt(at) ? 2 : 1;
    step(at);
    call(path[at], event, true);
  }
  if (path.length) step(0);
  if (!event._stop) {
    event._phase = 2;
    call(target, event, true);
    if (!event._stopNow) call(target, event, false);
  }
  if (event._bubbles || seen) {
    for (let at = 1; at < path.length && !event._stop; at += 1) {
      if (!event._bubbles && !isAt(at)) continue;
      event._phase = isAt(at) ? 2 : 3;
      step(at);
      call(path[at], event, false);
    }
  }
  window.event = before;
  event._phase = 0;
  event._current = null;
  event._on = false;
  activation?.(event);
  return !event._canceled;
}

// An `on<event>` is called among the listeners, at the place it came to. An attribute was there before them.
function setHandler(target, type, value, isAttribute) {
  const all = target[HANDLERS] ??= new Map(), had = all.get(type) != null;
  all.set(type, value);
  if (had === (value !== null)) return;
  const places = target[LISTENERS] ??= new Map();
  if (!places.has(type)) places.set(type, []);
  const list = places.get(type);
  if (had) { const at = list.findIndex((one) => one.listener === HANDLERS); list[at].removed = true; list.splice(at, 1); return; }
  const one = { listener: HANDLERS, capture: false, once: false, passive: false, removed: false };
  isAttribute ? list.unshift(one) : list.push(one);
}

// Gives a class the `on<event>` properties of these events, which are the same ones in each class.
const handlerMembers = new Map();
function handlers(type, names) {
  for (const name of names) {
    if (!handlerMembers.has(name)) handlerMembers.set(name, {
      get() { if (this._i !== undefined) readHandlers(this, name); return this[HANDLERS]?.get(name) ?? null; },
      set(value) { setHandler(this, name, typeof value === "function" || typeof value === "object" ? value : null, false); },
      enumerable: true,
      configurable: true,
    });
    Object.defineProperty(type.prototype ?? type, "on" + name, handlerMembers.get(name));
  }
}
// A part of the browser that few pages use is made once a page asks for it.
const once = (make) => { let made; return () => made ??= make(); };
// Each class says its name, as `[object DOMRect]`.
function tagged(types) {
  for (const type of Object.values(types)) if (typeof type === "function" && type.prototype && /^[A-Z]/.test(type.name) && !Object.hasOwn(type.prototype, Symbol.toStringTag)) Object.defineProperty(type.prototype, Symbol.toStringTag, { value: type.name, configurable: true });
  return types;
}

// Compiles the `on<event>` attributes on an event's way, once for each text.
const ATTRIBUTE = Symbol("attribute");
function readHandlers(target, type) {
  for (const id of native.handlers(target._i, "on" + type)) {
    const element = at(id);
    if (world.lacksScripts) continue;
    const text = native.attribute(id, "on" + type);
    const read = element[ATTRIBUTE] ??= new Map();
    if (read.get(type) === text) continue;
    read.set(type, text);
    let compiled = null;
    try {
      const inner = new Function("document", "form", "element", "event", `with (document) with (form ?? {}) with (element) { return function on${type}(event) {${text}\n} }`);
      compiled = inner(document, element.form, element);
    } catch (error) {
      report(error);
    }
    // Errors and load events of the body belong to the window.
    const owner = element.localName === "body" && ["load", "error", "resize", "hashchange", "popstate", "beforeunload", "message", "storage"].includes(type) ? window : element;
    setHandler(owner, type, compiled, true);
  }
}

// ---- Time and tasks

// What a page shares with every frame and worker in it, which all take their turns in one order. `worlds` holds each of
// them, the page first.
let loop = { now: 0, busy: 0, ids: 0, order: 0, running: null, tasks: [], timers: new Map(), frames: [], worlds: [], channels: new Set() };
const clock = { get now() { return loop.now; }, origin: 0 };
// This document as the others know it. src/js/frames.js adds to it.
const world = { attempt, leaving: false, gone: false, loads: true, stale: () => native.version() !== drew, moving: () => { const own = nextAnimation(), at = native.moving(); return own && at ? Math.min(own, at) : own || at; }, draw: drawOne, turn: turnAnimations };
const isLeaving = () => loop.worlds[0].leaving;

function report(error) {
  const text = error instanceof Error || error?.stack ? String(error.stack ?? error) : `Uncaught ${describe(error)}`;
  const event = trusted("ErrorEvent", "error", { message: `Uncaught ${describe(error)}`, filename: location.href, error, cancelable: true });
  if (!dispatch(window, event)) return;
  // A worker's failure is its page's to handle.
  if (world.fail && !world.fail(event.message)) return;
  native.report(text);
}
function describe(value) {
  if (value instanceof Error) return String(value);
  if (typeof value === "string") return value;
  try { return JSON.stringify(value) ?? String(value); } catch { return String(value); }
}

const queueMicrotask = (run) => { native.microtask(() => { try { run(); } catch (error) { report(error); } }); };
const task = (run) => { loop.tasks.push({ run, order: loop.order += 1, world }); };

function attempt(run) {
  try { run(); } catch (error) { report(error); }
  checkpoint();
}

// Runs each task and each timer that is due now.
function drain() {
  checkpoint();
  let ran = 0;
  for (;;) {
    if (isLeaving()) return ran;
    // A timer that is due and a task run in the order they were started.
    const due = loop.timers.size ? nextTimer(loop.now, true) : null;
    if (!due && !loop.tasks.length) return ran;
    if (due && !(loop.tasks.length && loop.tasks[0].order < due.order)) due.world.attempt(() => fire(due));
    else { const next = loop.tasks.shift(); if (!next.world.gone && !next.world.leaving) next.world.attempt(next.run); }
    if ((ran += 1) > 100_000) throw new DOMException("The page never stops starting new tasks.", "TimeoutError");
  }
}

function fire(timer) {
  if (timer.every === null) loop.timers.delete(timer.id);
  else { timer.at = loop.now + Math.max(timer.every, 1); timer.order = loop.order += 1; }
  const before = loop.running;
  loop.running = timer;
  try { calling(timer.run); } finally { loop.running = before; }
}

// The timer that is next, no later than `until`. Without `all`, one that only comes back is left out.
function nextTimer(until, all) {
  let next = null;
  for (const timer of loop.timers.values()) {
    if (timer.at > until || (!all && (timer.every !== null || timer.returns > 2))) continue;
    if (!next || timer.at < next.at || (timer.at === next.at && timer.order < next.order)) next = timer;
  }
  return next;
}

function setTimer(run, wait, every, given) {
  if (typeof run !== "function") { const text = String(run); run = () => (0, eval)(text); }
  wait = Math.max(0, Number(wait) || 0);
  const id = loop.ids += 1, running = loop.running;
  // A callback that starts the same one again with the same wait comes back, as a countdown does.
  const source = run;
  const same = running && running.wait === wait && wait > 0 && (running.source === source || String(running.source) === String(source));
  loop.timers.set(id, {
    id, world, at: loop.now + wait, order: loop.order += 1, wait, every: every ? wait : null, source,
    returns: same ? running.returns + 1 : 0, run: () => run.apply(window, given),
  });
  return id;
}
const clearTimer = (id) => { loop.timers.delete(Number(id)); };

function requestFrame(run) {
  const id = loop.ids += 1;
  loop.frames.push({ id, world, run: () => calling(() => run(clock.now - clock.origin)) });
  return id;
}
const cancelFrame = (id) => { loop.frames = loop.frames.filter((frame) => frame.id !== id); };

// What the page looked like when it was last drawn, and how long a drawing loop may change nothing before it is left alone.
let drew = -1, patience = 60;

function setNow(now) {
  loop.now = Math.max(loop.now, now);
  native.now(loop.now);
}

// Draws one frame as a browser does: styles and boxes, the events these cause, then what observes them. A document comes
// before the frames in it, whose size it says.
function draw() { for (const one of [...loop.worlds]) if (!one.gone) one.draw(); }
const stale = () => { for (const one of loop.worlds) if (one.stale()) return true; return false; };
// When the next transition or animation turns, or 0.
function moving() {
  let first = 0;
  for (const one of loop.worlds) { const at = one.moving(); if (at && (!first || at < first)) first = at; }
  return first;
}
function drawOne() {
  turnAnimations();
  if (world.holder) resized();
  for (let round = 0; round < 16; round += 1) {
    drew = native.version();
    const found = native.draw();
    for (const [target, kind, type, init] of found) {
      const node = at(target);
      if (node) attempt(() => dispatch(node, trusted(kind, type, init)));
    }
    if (!observeSizes() && !found.length) break;
  }
  observeSight();
  watchMedia();
}

function callFrames() {
  for (const one of [...loop.worlds]) if (!one.gone) one.turn();
  const ready = loop.frames;
  loop.frames = [];
  for (const one of ready) if (!one.world.gone) one.world.attempt(one.run);
}

// When a transition or an animation that `moving` is the next turn of has turned. With no script that draws frames, nobody
// sees what is between a movement's start and its end.
const nextTurn = (moving) => moving ? Math.max(Math.floor(moving), clock.now) + 1 : Infinity;

// Moves the page's time only as far as it still has something to do: a task, a timer that runs once within a second,
// a drawing loop that changes something, or a transition on its way to its end.
function settle(limit) {
  const start = clock.now;
  let changed = start, drawn = 0, still = 0;
  for (;;) {
    drain();
    if (isLeaving()) return;
    if (stale() && drawn < 32) {
      drawn += 1;
      changed = clock.now;
      draw();
      continue;
    }
    if (clock.now - changed >= 1000 || clock.now - start >= limit) return;
    const timer = nextTimer(clock.now + 999, false);
    const drawing = loop.frames.length > 0 && still < patience;
    const turning = moving();
    if (!timer && !drawing && !turning) return;
    drawn = 0;
    const next = drawing ? clock.now + (clock.now - start > 1000 ? 100 : 16) : nextTurn(turning);
    if (timer && timer.at <= next) {
      // What only comes back still has its turns on the way.
      setNow(Math.min(timer.at, nextTimer(timer.at, true).at));
      continue;
    }
    setNow(next);
    callFrames();
    if (turning) {
      changed = clock.now;
      draw();
    }
    if (stale() || turning) still = 0;
    else if ((still += 1) === 60) patience = 4;
  }
}

// Moves the page's time to `until`, with every timer and frame on the way.
function advance(until) {
  for (;;) {
    drain();
    if (isLeaving()) return;
    const timer = nextTimer(until, true);
    const next = Math.min(timer?.at ?? Infinity, loop.frames.length ? clock.now + 16 : nextTurn(moving()));
    if (next > until) break;
    setNow(next);
    if (next !== timer?.at) { callFrames(); draw(); }
  }
  setNow(until);
  draw();
  drain();
}
