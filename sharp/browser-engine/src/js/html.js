// The elements of HTML: what each one's properties read, and what a click, a form and a script do.

class HTMLElement extends Element {
  get style() { return this._style ??= styleOf(INLINE, this); }
  set style(text) { this.setAttribute("style", text); }
  get dataset() {
    return this._data ??= new Proxy({}, {
      get: (_, key) => typeof key === "string" ? this.getAttribute("data-" + kebab(key)) ?? undefined : undefined,
      set: (_, key, value) => { this.setAttribute("data-" + kebab(key), value); return true; },
      has: (_, key) => typeof key === "string" && this.hasAttribute("data-" + kebab(key)),
      deleteProperty: (_, key) => { this.removeAttribute("data-" + kebab(key)); return true; },
      ownKeys: () => this.getAttributeNames().filter((name) => name.startsWith("data-")).map((name) => camel(name.slice(5))),
      getOwnPropertyDescriptor: (_, key) => this.hasAttribute("data-" + kebab(key)) ? { value: this.getAttribute("data-" + kebab(key)), enumerable: true, configurable: true, writable: true } : undefined,
    });
  }
  get innerText() { return native.innerText(this._i); }
  set innerText(text) {
    for (const child of [...this.childNodes]) remove(child);
    String(text).split("\n").forEach((line, index) => { if (index) this.appendChild(document.createElement("br")); if (line) this.appendChild(document.createTextNode(line)); });
  }
  get outerText() { return this.innerText; }
  set outerText(text) { const parent = this.parentNode, lines = String(text).split("\n"); lines.forEach((line, index) => { if (index) parent.insertBefore(document.createElement("br"), this); if (line || lines.length === 1) parent.insertBefore(document.createTextNode(line), this); }); remove(this); }
  get offsetParent() { return at(native.offsetParent(this._i)); }
  get offsetLeft() { return native.size(this._i, 8); }
  get offsetTop() { return native.size(this._i, 9); }
  get offsetWidth() { return native.size(this._i, 10); }
  get offsetHeight() { return native.size(this._i, 11); }
  get tabIndex() { const given = parseInt(this.getAttribute("tabindex"), 10); return Number.isNaN(given) ? (native.focusable(this._i, false) ? 0 : -1) : given; }
  set tabIndex(value) { this.setAttribute("tabindex", value); }
  get hidden() { const value = this.getAttribute("hidden"); return value === null ? false : value === "until-found" ? value : true; }
  set hidden(value) { value ? this.setAttribute("hidden", value === "until-found" ? value : "") : this.removeAttribute("hidden"); }
  get dir() { return (this.getAttribute("dir") ?? "").toLowerCase(); }
  set dir(value) { this.setAttribute("dir", value); }
  get draggable() { const value = this.getAttribute("draggable"); return value === "true" || (value !== "false" && (this.localName === "img" || (this.localName === "a" && this.hasAttribute("href")))); }
  set draggable(value) { this.setAttribute("draggable", String(!!value)); }
  get translate() { return this.getAttribute("translate") !== "no"; }
  set translate(value) { this.setAttribute("translate", value ? "yes" : "no"); }
  get spellcheck() { return this.getAttribute("spellcheck") !== "false"; }
  set spellcheck(value) { this.setAttribute("spellcheck", String(!!value)); }
  get contentEditable() { const value = this.getAttribute("contenteditable"); return value === null ? "inherit" : value === "" ? "true" : value; }
  set contentEditable(value) { value === "inherit" ? this.removeAttribute("contenteditable") : this.setAttribute("contenteditable", value); }
  get isContentEditable() { for (let node = this; isElement(node); node = node.parentNode) { const value = node.getAttribute("contenteditable"); if (value !== null) return value !== "false"; } return false; }
  get enterKeyHint() { return this.getAttribute("enterkeyhint") ?? ""; }
  set enterKeyHint(value) { this.setAttribute("enterkeyhint", value); }
  get inputMode() { return this.getAttribute("inputmode") ?? ""; }
  set inputMode(value) { this.setAttribute("inputmode", value); }
  get nonce() { return this._nonce ?? this.getAttribute("nonce") ?? ""; }
  set nonce(value) { this._nonce = String(value); }
  get popover() { const value = this.getAttribute("popover"); return value === null ? null : value === "" ? "auto" : value === "manual" || value === "hint" ? value : "manual"; }
  set popover(value) { value == null ? this.removeAttribute("popover") : this.setAttribute("popover", value); }
  showPopover(options) { showPopover(this, options?.source ?? null); }
  hidePopover() { hidePopover(this); }
  togglePopover(force) { const open = shown.includes(this), on = (typeof force === "object" ? force?.force : force) ?? !open; if (on && !open) showPopover(this, null); else if (!on && open) hidePopover(this); return on; }
  click() { clickOn(this, false); }
  focus(options) { focusOn(this, !options?.preventScroll); }
  blur() { if (focus === this) focusOn(null); }
  attachInternals() {
    const made = registry.get(this._is ?? this.localName);
    if (!made || this._is || this._internals || made.type.disabledFeatures?.includes("internals")) throw new DOMException(this._internals ? "ElementInternals for the specified element was already attached." : "Unable to attach ElementInternals to non-custom elements.", "NotSupportedError");
    return this._internals = inside().make(this);
  }
}
const MEDIA = ["abort", "canplay", "canplaythrough", "durationchange", "emptied", "ended", "loadeddata", "loadedmetadata", "loadstart", "pause", "play", "playing", "progress", "ratechange", "seeked", "seeking", "stalled", "suspend", "timeupdate", "volumechange", "waiting"];
const HANDLED = ["animationcancel", "animationend", "animationiteration", "animationstart", "auxclick", "beforeinput", "beforematch", "beforetoggle", "blur", "cancel", "change", "click", "close", "contextmenu", "copy", "cut", "dblclick", "drag", "dragend", "dragenter", "dragleave", "dragover", "dragstart", "drop", "error", "focus", "formdata", "gotpointercapture", "input", "invalid", "keydown", "keypress", "keyup", "load", "lostpointercapture", "mousedown", "mouseenter", "mouseleave", "mousemove", "mouseout", "mouseover", "mouseup", "paste", "pointercancel", "pointerdown", "pointerenter", "pointerleave", "pointermove", "pointerout", "pointerover", "pointerup", "reset", "resize", "scroll", "scrollend", "select", "selectionchange", "selectstart", "submit", "toggle", "transitioncancel", "transitionend", "transitionrun", "transitionstart", "wheel", ...MEDIA];
handlers(HTMLElement, HANDLED);

class SVGAnimatedString {}
Object.defineProperty(SVGAnimatedString.prototype, Symbol.toStringTag, { value: "SVGAnimatedString", configurable: true });
class SVGElement extends Element {
  get style() { return this._style ??= styleOf(INLINE, this); }
  set style(text) { this.setAttribute("style", text); }
  get className() { const element = this; return { __proto__: SVGAnimatedString.prototype, get baseVal() { return element.getAttribute("class") ?? ""; }, set baseVal(value) { element.setAttribute("class", value); }, get animVal() { return this.baseVal; } }; }
  get ownerSVGElement() { return this.parentElement?.closest("svg") ?? null; }
  get viewportElement() { return this.ownerSVGElement; }
  get tabIndex() { return Number(this.getAttribute("tabindex") ?? -1); }
  focus(options) { focusOn(this, !options?.preventScroll); }
  blur() { if (focus === this) focusOn(null); }
  getBBox() { return new DOMRect(...native.shape(this._i)); }
  getCTM() { const matrix = native.shapeMatrix(this._i); return matrix ? new (geometry().DOMMatrix)(matrix.slice(0, 6)) : null; }
  getScreenCTM() { const matrix = native.shapeMatrix(this._i); return matrix ? new (geometry().DOMMatrix)([1, 0, 0, 1, ...matrix.slice(6)]).multiply(this.getCTM()) : null; }
  getTotalLength() { return native.shapeLength(this._i, 0)[0]; }
  getPointAtLength(along) { const [, x, y] = native.shapeLength(this._i, along); return new (geometry().DOMPoint)(x, y); }
  getComputedTextLength() { return native.box(this._i)[2]; }
}
Object.defineProperty(SVGElement.prototype, "dataset", Object.getOwnPropertyDescriptor(HTMLElement.prototype, "dataset"));
handlers(SVGElement, HANDLED);
class SVGGraphicsElement extends SVGElement {}
class SVGSVGElement extends SVGGraphicsElement { createSVGPoint() { return new (geometry().DOMPoint)(); } createSVGMatrix() { return new (geometry().DOMMatrix)(); } createSVGRect() { return new DOMRect(); } }
class SVGGeometryElement extends SVGGraphicsElement {}
class SVGPathElement extends SVGGeometryElement {}
svgClasses.svg = SVGSVGElement;
svgClasses.path = SVGPathElement;
for (const name of ["g", "a", "use", "image", "text", "tspan", "foreignObject", "switch", "defs"]) svgClasses[name] = SVGGraphicsElement;
for (const name of ["rect", "circle", "ellipse", "line", "polygon", "polyline"]) svgClasses[name] = SVGGeometryElement;

// Each interface of HTML with the properties the standards say only read and write an attribute, and with what is defined
// for it below. Those that few pages use are made when a page first has one.
const interfaces = { Element, HTMLElement }, definitions = {}, interfaceNames = Object.create(null);
for (const [name, tags] of Object.entries(standards().tags)) for (const tag of tags.split(" ")) interfaceNames[tag] = name;
const address = (text) => { const found = native.url(text, document.baseURI); return found ? found[0] : text; };
const reflected = new Map();
function reflect(prototype, properties) {
  for (const one of properties) {
    const [property, attribute, kind] = one.split(" "), key = `${attribute} ${kind}`;
    if (Object.hasOwn(prototype, property)) continue;
    if (!reflected.has(key)) {
      const get = kind === "boolean" ? function () { return this.hasAttribute(attribute); }
        : kind === "number" ? function () { return parseInt(this.getAttribute(attribute), 10) || 0; }
        : kind === "nullable" ? function () { return this.getAttribute(attribute); }
        : kind === "url" ? function () { const value = this.getAttribute(attribute); return value === null ? "" : address(value); }
        : function () { return this.getAttribute(attribute) ?? ""; };
      const set = kind === "boolean" ? function (value) { this.toggleAttribute(attribute, !!value); }
        : kind === "nullable" ? function (value) { value == null ? this.removeAttribute(attribute) : this.setAttribute(attribute, value); }
        : function (value) { this.setAttribute(attribute, value); };
      reflected.set(key, { get, set, enumerable: true, configurable: true });
    }
    Object.defineProperty(prototype, property, reflected.get(key));
  }
}
reflect(Element.prototype, standards().reflect.Element);
reflect(HTMLElement.prototype, standards().reflect.HTMLElement);
function interfaceOf(name) {
  if (interfaces[name]) return interfaces[name];
  const above = interfaceOf(standards().parents[name] ?? "HTMLElement");
  const made = interfaces[name] = { [name]: class extends above {} }[name];
  reflect(made.prototype, standards().reflect[name] ?? NONE);
  for (const members of definitions[name] ?? NONE) {
    const all = Object.getOwnPropertyDescriptors(members(made.prototype));
    for (const [key, one] of Object.entries(all)) if (one.get && !one.set) one.set = Object.getOwnPropertyDescriptor(made.prototype, key)?.set;
    Object.defineProperties(made.prototype, all);
  }
  tagged([made]);
  return made;
}
// A property that reads in its own way still writes its attribute.
const define = (name, members) => { (definitions[name] ??= []).push(members); };

// ---- Links

const linkParts = new Map();
function linkPart(part) {
  if (!linkParts.has(part)) linkParts.set(part, {
    get() { try { return this.hasAttribute("href") ? new URL(this.href)[part] : ""; } catch { return ""; } },
    set(value) { const url = new URL(this.href); url[part] = value; this.href = url.href; },
    configurable: true,
  });
  return linkParts.get(part);
}
for (const name of ["HTMLAnchorElement", "HTMLAreaElement"]) {
  define(name, (prototype) => {
    for (const part of ["protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash"]) Object.defineProperty(prototype, part, linkPart(part));
    return {
    get href() { const value = this.getAttribute("href"); return value === null ? "" : address(value); },
    set href(value) { this.setAttribute("href", value); },
    get origin() { return this.hasAttribute("href") ? new URL(this.href).origin : ""; },
    get text() { return this.textContent; },
    set text(value) { this.textContent = value; },
    get relList() { return this._rel ??= new DOMTokenList(this, "rel"); }, set relList(value) { this.setAttribute("rel", value); },
    toString() { return this.href; },
    };
  });
}
define("HTMLLinkElement", () => ({ get relList() { return this._rel ??= new DOMTokenList(this, "rel"); }, set relList(value) { this.setAttribute("rel", value); }, get sheet() { return sheetOf(this); }, get as() { return this.getAttribute("as") ?? ""; }, set as(value) { this.setAttribute("as", value); } }));
define("HTMLStyleElement", () => ({ get sheet() { return sheetOf(this); }, get disabled() { return false; } }));
define("HTMLBaseElement", () => ({ get href() { return address(this.getAttribute("href") ?? ""); } }));
define("HTMLTemplateElement", () => ({ get content() { if (!this._content) { this._content = at(native.content(this._i)); this._content._owner = shelf(); } return this._content; } }));
define("HTMLTitleElement", () => ({ get text() { return this.textContent; }, set text(value) { this.textContent = value; } }));
define("HTMLSlotElement", () => ({
  assignedNodes(options) {
    const own = all(native.assigned(this._i));
    if (!options?.flatten) return own;
    // A slot in a slot gives what it got, and one with nothing what it holds itself.
    return (own.length ? own : [...this.childNodes].filter((one) => isElement(one) || one.nodeType === 3)).flatMap((one) => one.localName === "slot" && rootOf(one) instanceof ShadowRoot ? one.assignedNodes(options) : [one]);
  },
  assignedElements(options) { return this.assignedNodes(options).filter(isElement); },
  assign() { return lack("HTMLSlotElement.assign"); },
}));
define("HTMLSlotElement", (prototype) => { handlers(prototype, ["slotchange"]); return {}; });

// ---- Images and media, which load but never play

const isShown = (element) => element._isIn && element.getClientRects().length > 0;
define("HTMLImageElement", () => ({
  get complete() { return !this.getAttribute("src") || native.image(this._i) !== null || !!this._failed; },
  get naturalWidth() { return native.image(this._i)?.[0] ?? 0; },
  get naturalHeight() { return native.image(this._i)?.[1] ?? 0; },
  get currentSrc() { return this.src; },
  get width() { return isShown(this) ? Math.round(native.contentBox(this._i)[2]) : parseInt(this.getAttribute("width"), 10) || this.naturalWidth; },
  get height() { return isShown(this) ? Math.round(native.contentBox(this._i)[3]) : parseInt(this.getAttribute("height"), 10) || this.naturalHeight; },
  decode() { return this._failed ? Promise.reject(new DOMException("The source image cannot be decoded.", "EncodingError")) : Promise.resolve(); },
}));
define("HTMLMediaElement", () => ({
  get paused() { return this._paused ?? true; }, get ended() { return false; }, get duration() { return NaN; }, get readyState() { return 0; }, get networkState() { return 0; }, get error() { return null; },
  get currentTime() { return this._time ?? 0; }, set currentTime(value) { this._time = value; },
  get volume() { return this._volume ?? 1; }, set volume(value) { this._volume = value; task(() => dispatch(this, trusted("Event", "volumechange"))); },
  get muted() { return this._muted ?? this.hasAttribute("muted"); }, set muted(value) { this._muted = !!value; task(() => dispatch(this, trusted("Event", "volumechange"))); },
  play() { this._paused = false; task(() => { dispatch(this, trusted("Event", "play")); dispatch(this, trusted("Event", "playing")); }); return Promise.resolve(); },
  pause() { if (this.paused) return; this._paused = true; task(() => dispatch(this, trusted("Event", "pause"))); },
  load() {}, canPlayType() { return ""; }, addTextTrack() { return {}; },
}));
define("HTMLIFrameElement", () => ({
  get contentWindow() {
    if (!this._isIn) return null;
    const place = placeOf(this);
    // Until its own page comes, an empty one stands there.
    if (!place.world) { openFrame(this, { url: "about:blank" }); if (this.getAttribute("src") || this.hasAttribute("srcdoc")) place.from = undefined; }
    return windowOf(place);
  },
  get contentDocument() { const shown = this.contentWindow; return shown && isNear(placeOf(this).world) ? shown.document : null; },
  get sandbox() { return this._sandbox ??= new DOMTokenList(this, "sandbox"); }, set sandbox(value) { this.setAttribute("sandbox", value); } }));

// ---- Forms

const TEXT = new Set(["text", "search", "url", "tel", "email", "password", "date", "month", "week", "time", "datetime-local", "number", ""]);
const KINDS = new Set(["hidden", "text", "search", "tel", "url", "email", "password", "date", "month", "week", "time", "datetime-local", "number", "range", "color", "checkbox", "radio", "file", "submit", "image", "reset", "button"]);
const isText = (element) => element?.localName === "textarea" || (element?.localName === "input" && TEXT.has(element.type));
const isControl = (element) => /^(button|input|select|textarea|fieldset|output|object)$/.test(element.localName);

const control = {
  get form() { const id = this.getAttribute("form"); return id ? document.getElementById(id) : this.closest("form"); },
  get disabled() { return this.hasAttribute("disabled"); },
  set disabled(value) { this.toggleAttribute("disabled", !!value); },
  get labels() { const found = this.type === "hidden" ? [] : [...document.querySelectorAll("label")].filter((label) => label.control === this); return fixed(found); },
  get willValidate() { return !isDisabled(this) && !this.readOnly && !["hidden", "button", "reset"].includes(this.type) && !["fieldset", "output", "object"].includes(this.localName); },
  get validity() { return validity(this); },
  get validationMessage() { return this.willValidate ? validationMessage(this) : ""; },
  setCustomValidity(message) { this._message = String(message ?? ""); changes += 1; native.touch(); },
  checkValidity() { if (!this.willValidate || validity(this).valid) return true; dispatch(this, trusted("Event", "invalid", { cancelable: true })); return false; },
  reportValidity() { const valid = this.checkValidity(); if (!valid) { focusOn(this); native.note(`the browser says "${validationMessage(this)}" at ${nameOf(this)}`); } return valid; },
};
const nameOf = (element) => element.labels?.[0]?.textContent.trim() || element.getAttribute("aria-label") || element.getAttribute("placeholder") || element.name || element.localName;
for (const name of ["HTMLInputElement", "HTMLTextAreaElement", "HTMLSelectElement", "HTMLButtonElement", "HTMLFieldSetElement", "HTMLOutputElement", "HTMLObjectElement"]) define(name, () => control);

function isDisabled(element) {
  if (element.hasAttribute("disabled")) return true;
  for (let up = element.parentElement; up; up = up.parentElement) {
    if (up.localName === "fieldset" && up.hasAttribute("disabled")) { const legend = [...up.children].find((one) => one.localName === "legend"); if (!legend?.contains(element)) return true; }
  }
  return false;
}

// Sets what a field holds, as a person's typing or a script does.
function setValue(element, text) {
  element._value = text;
  native.setValue(element._i, text);
}
function sanitized(element, text) {
  const type = element.type;
  if (element.localName === "textarea") return text.replace(/\r\n?/g, "\n");
  if (type === "number") return text === "" || Number.isFinite(Number(text)) && text.trim() === text ? text : "";
  if (type === "range") { const min = Number(element.min || 0), max = Number(element.max || 100), step = Number(element.step) || 1; let value = text === "" || Number.isNaN(Number(text)) ? min + (max - min) / 2 : Number(text); value = Math.min(Math.max(value, min), max); return String(Number((min + Math.round((value - min) / step) * step).toFixed(10))); }
  if (type === "color") return /^#[0-9a-f]{6}$/i.test(text) ? text.toLowerCase() : "#000000";
  const shape = { date: /^\d{4,}-\d\d-\d\d$/, month: /^\d{4,}-\d\d$/, week: /^\d{4,}-W\d\d$/, time: /^\d\d:\d\d(:\d\d(\.\d{1,3})?)?$/, "datetime-local": /^\d{4,}-\d\d-\d\d[T ]\d\d:\d\d(:\d\d(\.\d{1,3})?)?$/ }[type];
  if (shape) {
    const [year, month, day] = text.split(/[-T ]/).map(Number);
    const real = type === "time" || type === "week" || (month >= 1 && month <= 12 && (type === "month" || (day >= 1 && day <= new Date(Date.UTC(year, month, 0)).getUTCDate())));
    return shape.test(text) && real ? text.replace(" ", "T") : "";
  }
  text = text.replace(/[\r\n]/g, "");
  return type === "email" || type === "url" ? text.trim() : text;
}

const editing = {
  get selectionStart() { return isText(this) ? Math.min(this._start ?? 0, this.value.length) : null; },
  set selectionStart(value) { this.setSelectionRange(value, Math.max(value, this.selectionEnd)); },
  get selectionEnd() { return isText(this) ? Math.min(this._end ?? 0, this.value.length) : null; },
  set selectionEnd(value) { this.setSelectionRange(Math.min(this.selectionStart, value), value); },
  get selectionDirection() { return this._direction ?? "none"; },
  set selectionDirection(value) { this._direction = value; },
  setSelectionRange(start, end, direction = "none") { const size = this.value.length; this._end = Math.min(end ?? 0, size); this._start = Math.min(start ?? 0, this._end); this._direction = direction; },
  setRangeText(text, start = this.selectionStart, end = this.selectionEnd) { setValue(this, this.value.slice(0, start) + text + this.value.slice(end)); this.setSelectionRange(start + text.length, start + text.length); },
  select() { this.setSelectionRange(0, this.value.length); task(() => dispatch(this, trusted("Event", "select", { bubbles: true }))); },
};

define("HTMLInputElement", () => editing);
define("HTMLInputElement", () => ({
  get type() { const type = (this.getAttribute("type") ?? "text").toLowerCase(); return KINDS.has(type) ? type : "text"; },
  set type(value) { this.setAttribute("type", value); },
  get value() {
    const type = this.type;
    if (type === "file") return this._files?.length ? `C:\\fakepath\\${this._files[0].name}` : "";
    if (type === "checkbox" || type === "radio") return this.getAttribute("value") ?? "on";
    if (type === "submit" || type === "reset" || type === "button" || type === "image" || type === "hidden") return this.getAttribute("value") ?? "";
    return this._value === undefined || type === "range" ? sanitized(this, this._value ?? this.getAttribute("value") ?? "") : this._value;
  },
  set value(value) {
    const type = this.type, text = value == null ? "" : String(value);
    if (type === "file") { if (text === "") this._files = undefined; else throw new DOMException("This input element accepts a filename, which may only be programmatically set to the empty string.", "InvalidStateError"); return; }
    if (["checkbox", "radio", "submit", "reset", "button", "image", "hidden"].includes(type)) { this.setAttribute("value", text); return; }
    const next = sanitized(this, text);
    if (next !== this.value) { this._start = this._end = next.length; }
    setValue(this, next);
  },
  get defaultValue() { return this.getAttribute("value") ?? ""; },
  set defaultValue(value) { this.setAttribute("value", value); },
  get valueAsNumber() { const value = this.value; if (this.type === "number" || this.type === "range") return value === "" ? NaN : Number(value); if (["date", "month", "datetime-local"].includes(this.type)) return Date.parse(value + (this.type === "datetime-local" ? "Z" : "")); if (this.type === "time" && value) { const [h, m, s = 0] = value.split(":").map(Number); return ((h * 60 + m) * 60 + s) * 1000; } return NaN; },
  set valueAsNumber(value) { this.value = this.type === "date" ? new Date(value).toISOString().slice(0, 10) : String(value); },
  get valueAsDate() { const number = this.valueAsNumber; return Number.isNaN(number) ? null : new Date(number); },
  set valueAsDate(value) { this.valueAsNumber = value.getTime(); },
  get checked() { return this._checked ?? this.hasAttribute("checked"); },
  set checked(value) { check(this, !!value); },
  get defaultChecked() { return this.hasAttribute("checked"); },
  set defaultChecked(value) { this.toggleAttribute("checked", !!value); if (this._checked === undefined) check(this, !!value, true); },
  get indeterminate() { return !!this._indeterminate; },
  set indeterminate(value) { this._indeterminate = !!value; native.state(this._i, "indeterminate", !!value); },
  get files() { return this.type === "file" ? fileList(this._files ?? []) : null; },
  set files(value) { this._files = [...value]; },
  get list() { const id = this.getAttribute("list"); return id ? document.getElementById(id) : null; },
  get size() { return parseInt(this.getAttribute("size"), 10) || 20; },
  set size(value) { this.setAttribute("size", value); },
  get maxLength() { return this.hasAttribute("maxlength") ? parseInt(this.getAttribute("maxlength"), 10) : -1; },
  set maxLength(value) { this.setAttribute("maxlength", value); },
  get minLength() { return this.hasAttribute("minlength") ? parseInt(this.getAttribute("minlength"), 10) : -1; },
  set minLength(value) { this.setAttribute("minlength", value); },
  stepUp(count = 1) { step(this, count); },
  stepDown(count = 1) { step(this, -count); },
  showPicker() {},
}));
const step = (element, count) => { const size = Number(element.step) || 1, now = Number(element.value) || 0; let value = now + size * count; if (element.max !== "") value = Math.min(value, Number(element.max)); if (element.min !== "") value = Math.max(value, Number(element.min)); element.value = String(Number(value.toFixed(10))); };
const fileList = (files) => { const list = fixed(files, FileList); return list; };
class FileList { get length() { return this._items.length; } item(index) { return this[index] ?? null; } }
Object.defineProperty(FileList.prototype, Symbol.iterator, { value: Array.prototype.values });

// Checks a box or one radio button of its group.
function check(element, on, byAttribute) {
  if (on && element.type === "radio") for (const other of group(element)) if (other !== element && other.checked) { other._checked = false; native.setChecked(other._i, false); }
  if (!byAttribute) element._checked = on;
  native.setChecked(element._i, on);
}
function group(element) {
  const name = element.name;
  if (!name) return [element];
  const form = element.form, root = element.getRootNode();
  return [...root.querySelectorAll(`input[type=radio i][name="${CSS.escape(name)}"]`)].filter((one) => one.form === form);
}

define("HTMLTextAreaElement", () => editing);
define("HTMLTextAreaElement", () => ({
  get type() { return "textarea"; },
  get value() { return this._value ?? this.textContent.replace(/\r\n?/g, "\n"); },
  set value(value) { const text = value == null ? "" : String(value).replace(/\r\n?/g, "\n"); if (text !== this.value) this._start = this._end = text.length; setValue(this, text); },
  get defaultValue() { return this.textContent; },
  set defaultValue(value) { this.textContent = value; },
  get textLength() { return this.value.length; },
  get maxLength() { return this.hasAttribute("maxlength") ? parseInt(this.getAttribute("maxlength"), 10) : -1; },
  set maxLength(value) { this.setAttribute("maxlength", value); },
  get minLength() { return this.hasAttribute("minlength") ? parseInt(this.getAttribute("minlength"), 10) : -1; },
  get rows() { return parseInt(this.getAttribute("rows"), 10) || 2; },
  set rows(value) { this.setAttribute("rows", value); },
  get cols() { return parseInt(this.getAttribute("cols"), 10) || 20; },
  set cols(value) { this.setAttribute("cols", value); },
}));

const chosen = (select) => {
  const options = [...select.options], picked = options.filter((one) => one._selected ?? one.hasAttribute("selected"));
  if (select.multiple) return picked;
  if (picked.length) return [picked.at(-1)];
  if (select._none || select.size > 1) return [];
  const first = options.find((one) => !one.disabled);
  return first ? [first] : [];
};
function showChosen() {
  for (const select of all(native.query(document._i, "select", true))) { const on = new Set(chosen(select)); for (const one of select.options) native.state(one._i, "checked", on.has(one)); }
}
function choose(select, options) {
  const on = new Set(options);
  for (const one of select.options) one._selected = on.has(one);
  select._none = on.size === 0;
  native.setValue(select._i, chosen(select)[0]?.label ?? "");
}
define("HTMLSelectElement", () => ({
  get type() { return this.multiple ? "select-multiple" : "select-one"; },
  get options() { return this._options ??= live(() => all(native.query(this._i, "option", true)), HTMLOptionsCollection); },
  get length() { return this.options.length; },
  set length(wanted) { while (this.options.length > wanted) remove(this.options[this.options.length - 1]); while (this.options.length < wanted) this.appendChild(document.createElement("option")); },
  get selectedOptions() { return live(() => chosen(this)); },
  get value() { return chosen(this)[0]?.value ?? ""; },
  set value(value) { const found = [...this.options].find((one) => one.value === String(value)); choose(this, found ? [found] : []); },
  get selectedIndex() { const one = chosen(this)[0]; return one ? [...this.options].indexOf(one) : -1; },
  set selectedIndex(index) { const one = this.options[index]; choose(this, one ? [one] : []); },
  item(index) { return this.options[index] ?? null; },
  namedItem(name) { return this.options.namedItem(name); },
  add(option, before) { const next = typeof before === "number" ? this.options[before] : before; insert(next?.parentNode ?? this, option, next ?? null); },
  remove(index) { if (index === undefined) remove(this); else if (this.options[index]) remove(this.options[index]); },
  showPicker() {},
  *[Symbol.iterator]() { yield* this.options; },
}));
class HTMLOptionsCollection extends HTMLCollection {
  get selectedIndex() { return this[0]?.closest("select")?.selectedIndex ?? -1; }
  set selectedIndex(index) { const select = this[0]?.closest("select"); if (select) select.selectedIndex = index; }
  add(option, before) { this[0]?.closest("select")?.add(option, before); }
  remove(index) { const one = this[index]; if (one) remove(one); }
}
define("HTMLOptionElement", () => ({
  get value() { return this.getAttribute("value") ?? this.text; },
  set value(value) { this.setAttribute("value", value); },
  get text() { return this.textContent.replace(/[\t\n\f\r ]+/g, " ").trim(); },
  set text(value) { this.textContent = value; },
  get label() { return this.getAttribute("label") || this.text; },
  get index() { const select = this.closest("select"); return select ? [...select.options].indexOf(this) : 0; },
  get form() { return this.closest("select")?.form ?? null; },
  get disabled() { return this.hasAttribute("disabled") || (this.parentElement?.localName === "optgroup" && this.parentElement.hasAttribute("disabled")); },
  set disabled(value) { this.toggleAttribute("disabled", !!value); },
  get selected() { const select = this.closest("select"); return select ? chosen(select).includes(this) : this._selected ?? this.hasAttribute("selected"); },
  set selected(value) { const select = this.closest("select"); if (!select) { this._selected = !!value; return; } if (select.multiple) { const now = new Set(chosen(select)); value ? now.add(this) : now.delete(this); choose(select, now); } else choose(select, value ? [this] : chosen(select).filter((one) => one !== this)); },
  get defaultSelected() { return this.hasAttribute("selected"); },
  set defaultSelected(value) { this.toggleAttribute("selected", !!value); },
}));
define("HTMLButtonElement", () => ({
  get type() { const type = (this.getAttribute("type") ?? "submit").toLowerCase(); return ["submit", "reset", "button"].includes(type) ? type : "submit"; },
  set type(value) { this.setAttribute("type", value); },
  get popoverTargetElement() { const id = this.getAttribute("popovertarget"); return this._popover ?? (id ? document.getElementById(id) : null); },
  set popoverTargetElement(element) { this._popover = element; },
  get commandForElement() { const id = this.getAttribute("commandfor"); return this._command ?? (id ? document.getElementById(id) : null); },
  set commandForElement(element) { this._command = element; },
}));
define("HTMLLabelElement", () => ({
  get htmlFor() { return this.getAttribute("for") ?? ""; },
  set htmlFor(value) { this.setAttribute("for", value); },
  get control() { const id = this.getAttribute("for"); const found = id !== null ? document.getElementById(id) : [...this.querySelectorAll(`${controlNames},meter,progress`)].find((one) => one.type !== "hidden" && !/^(fieldset|object)$/.test(one.localName)); return found && (isControl(found) || /^(meter|progress)$/.test(found.localName) || isFormed(found)) ? found : null; },
  get form() { return this.control?.form ?? null; },
}));
define("HTMLFieldSetElement", () => ({ get type() { return "fieldset"; }, get elements() { return live(() => [...this.querySelectorAll(controlNames)]); }, checkValidity() { return true; } }));
define("HTMLOutputElement", () => ({ get type() { return "output"; }, get value() { return this.textContent; }, set value(value) { this.textContent = value; }, get htmlFor() { return this._for ??= new DOMTokenList(this, "for"); }, set htmlFor(value) { this.setAttribute("for", value); } }));
define("HTMLProgressElement", () => ({ get value() { return Number(this.getAttribute("value") ?? 0); }, set value(value) { this.setAttribute("value", value); }, get max() { return Number(this.getAttribute("max") ?? 1); }, set max(value) { this.setAttribute("max", value); }, get position() { return this.hasAttribute("value") ? this.value / this.max : -1; } }));
define("HTMLMeterElement", () => ({ get value() { return Number(this.getAttribute("value") ?? 0); }, set value(value) { this.setAttribute("value", value); }, get min() { return Number(this.getAttribute("min") ?? 0); }, get max() { return Number(this.getAttribute("max") ?? 1); } }));
define("HTMLLegendElement", () => ({ get form() { return this.closest("fieldset")?.form ?? null; } }));

const controls = (form) => [...form.getRootNode().querySelectorAll(controlNames)].filter((one) => formOf(one) === form);
// `form.email` is the control of that name.
define("HTMLFormElement", (prototype) => {
  Object.setPrototypeOf(prototype, new Proxy(HTMLElement.prototype, {
    get(target, key, form) { return key in target || typeof key !== "string" || key[0] === "_" || form._i === undefined ? Reflect.get(target, key, form) : form.elements.namedItem(key) ?? undefined; },
  }));
  return {};
});
define("HTMLFormElement", () => ({
  get elements() { return this._elements ??= live(() => controls(this).filter((one) => one.type !== "image"), HTMLFormControlsCollection); },
  get length() { return this.elements.length; },
  get method() { const method = (this.getAttribute("method") ?? "get").toLowerCase(); return ["post", "dialog"].includes(method) ? method : "get"; },
  set method(value) { this.setAttribute("method", value); },
  get action() { const value = this.getAttribute("action"); return value ? address(value) : location.href; },
  set action(value) { this.setAttribute("action", value); },
  get enctype() { const value = (this.getAttribute("enctype") ?? "").toLowerCase(); return ["multipart/form-data", "text/plain"].includes(value) ? value : "application/x-www-form-urlencoded"; },
  set enctype(value) { this.setAttribute("enctype", value); },
  submit() { submitForm(this, null); },
  requestSubmit(submitter = null) { send(this, submitter, this.noValidate || submitter?.hasAttribute("formnovalidate")); },
  reset() { if (dispatch(this, trusted("Event", "reset", { bubbles: true, cancelable: true }))) resetForm(this); },
  checkValidity() { return controls(this).map((one) => checkOf(one).checkValidity()).every(Boolean); },
  reportValidity() { const wrong = controls(this).filter((one) => !checkOf(one).checkValidity()); if (wrong.length) checkOf(wrong[0]).reportValidity(); return !wrong.length; },
  *[Symbol.iterator]() { yield* this.elements; },
}));
class HTMLFormControlsCollection extends HTMLCollection {
  namedItem(name) { const found = [...this].filter((one) => one.id === name || one.getAttribute("name") === name); return found.length > 1 ? radioList(found) : found[0] ?? null; }
}
class RadioNodeList extends NodeList { get value() { return [...this].find((one) => one.checked)?.value ?? ""; } set value(value) { for (const one of this) if (one.value === value) one.checked = true; } }
const radioList = (items) => fixed(items, RadioNodeList);

function resetForm(form) {
  for (const one of controls(form)) {
    if (isFormed(one)) { react(one, "formResetCallback"); continue; }
    if (one.localName === "select") { for (const option of one.options) option._selected = undefined; one._none = false; native.setValue(one._i, chosen(one)[0]?.label ?? ""); continue; }
    one._checked = one._files = undefined;
    if (one.type === "checkbox" || one.type === "radio") native.setChecked(one._i, one.hasAttribute("checked"));
    else if (isText(one) || one.type === "range" || one.type === "color") { one._value = undefined; native.setValue(one._i, one.value); }
  }
}

function send(form, submitter, unchecked) {
  if (!form._isIn || form._sending) return;
  form._sending = true;
  try {
    if (!unchecked) {
      const wrong = controls(form).filter((one) => !checkOf(one).checkValidity());
      if (wrong.length) { focusOn(wrong[0]); native.note(`the form wasn't sent: the browser says "${checkOf(wrong[0]).validationMessage}" at ${nameOf(wrong[0])}`); return; }
    }
    if (!dispatch(form, trusted("SubmitEvent", "submit", { bubbles: true, cancelable: true, submitter }))) return;
    submitForm(form, submitter);
  } finally { form._sending = false; }
}
function submitForm(form, submitter) {
  const given = (name) => submitter?.getAttribute("form" + name) ?? form.getAttribute(name);
  const method = (given("method") ?? "get").toLowerCase();
  if (method === "dialog") { form.closest("dialog")?.close(submitter?.value); return; }
  const data = new FormData(form, submitter);
  const action = given("action"), url = new URL(action ? address(action) : location.href);
  const target = given("target");
  if (method === "post") {
    const type = (given("enctype") ?? "").toLowerCase();
    const body = type === "multipart/form-data" ? multipart(data) : { type: "application/x-www-form-urlencoded", bytes: encoder.encode(new URLSearchParams([...data].map(([name, value]) => [name, typeof value === "string" ? value : value.name])).toString()) };
    navigate(url.href, { body, target });
  } else {
    url.search = new URLSearchParams([...data].map(([name, value]) => [name, typeof value === "string" ? value : value.name])).toString();
    navigate(url.href, { target });
  }
}

class ValidityState { get valid() { return !Object.values(this._wrong).some(Boolean); } }
for (const name of ["valueMissing", "typeMismatch", "patternMismatch", "tooLong", "tooShort", "rangeUnderflow", "rangeOverflow", "stepMismatch", "badInput", "customError"]) {
  Object.defineProperty(ValidityState.prototype, name, { get() { return this._wrong[name]; }, enumerable: true, configurable: true });
}

// What the standard says is wrong with what a field holds.
function validity(element) {
  const type = element.type, value = element.localName === "select" || element.value !== undefined ? element.value ?? "" : "";
  const has = (name) => element.hasAttribute(name);
  const wrong = { valueMissing: false, typeMismatch: false, patternMismatch: false, tooLong: false, tooShort: false, rangeUnderflow: false, rangeOverflow: false, stepMismatch: false, badInput: false, customError: !!element._message };
  if (has("required") && !element.readOnly) {
    if (type === "checkbox") wrong.valueMissing = !element.checked;
    else if (type === "radio") wrong.valueMissing = !group(element).some((one) => one.checked);
    else if (type === "file") wrong.valueMissing = !element._files?.length;
    else wrong.valueMissing = value === "";
  }
  if (type === "radio" && !wrong.valueMissing) wrong.valueMissing = group(element).some((one) => one.required) && !group(element).some((one) => one.checked);
  if (value !== "" && (isText(element) || type === "range")) {
    if (type === "email") wrong.typeMismatch = !(element.multiple ? value.split(",") : [value]).every((one) => /^[a-zA-Z0-9.!#$%&'*+/=?^_`{|}~-]+@[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(?:\.[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*$/.test(one.trim()));
    if (type === "url") wrong.typeMismatch = !native.url(value, "");
    if (has("pattern")) { try { wrong.patternMismatch = !new RegExp(`^(?:${element.getAttribute("pattern")})$`, "v").test(value); } catch { /* A pattern that is no expression checks nothing. */ } }
    if (element._typed && element.maxLength >= 0) wrong.tooLong = value.length > element.maxLength;
    if (element._typed && element.minLength >= 0) wrong.tooShort = value.length < element.minLength;
    if (["number", "range", "date", "month", "week", "time", "datetime-local"].includes(type)) {
      const order = type === "number" || type === "range" ? Number : (text) => text;
      if (has("min") && element.min !== "") wrong.rangeUnderflow = order(value) < order(element.min);
      if (has("max") && element.max !== "") wrong.rangeOverflow = order(value) > order(element.max);
      if (type === "number" && element.step !== "any") { const size = Number(element.step) || 1, from = Number(element.min || 0), steps = (Number(value) - from) / size; wrong.stepMismatch = Math.abs(steps - Math.round(steps)) > 1e-9; }
    }
  }
  if (type === "number" && element._bad) wrong.badInput = true;
  return Object.assign(new ValidityState(), { _wrong: wrong });
}
// Chrome's own words.
function validationMessage(element) {
  const found = validity(element), type = element.type;
  if (found.valid) return "";
  if (found.customError) return element._message;
  if (found.valueMissing) return type === "checkbox" ? "Please check this box if you want to proceed." : type === "radio" ? "Please select one of these options." : type === "file" ? "Please select a file." : element.localName === "select" ? "Please select an item in the list." : "Please fill out this field.";
  if (found.badInput) return "Please enter a number.";
  if (found.typeMismatch) return type === "url" ? "Please enter a URL." : element.value.includes("@") ? "Please enter a part following '@'." : `Please include an '@' in the email address. '${element.value}' is missing an '@'.`;
  if (found.patternMismatch) return "Please match the requested format.";
  if (found.tooLong) return `Please shorten this text to ${element.maxLength} characters or less (you are currently using ${element.value.length} characters).`;
  if (found.tooShort) return `Please lengthen this text to ${element.minLength} characters or more (you are currently using ${element.value.length} characters).`;
  if (found.rangeUnderflow) return `Value must be greater than or equal to ${element.min}.`;
  if (found.rangeOverflow) return `Value must be less than or equal to ${element.max}.`;
  if (found.stepMismatch && type === "number") {
    const size = Number(element.step) || 1, from = Number(element.min || 0), below = from + Math.floor((Number(element.value) - from) / size) * size, above = below + size;
    const text = (number) => String(Number(number.toFixed(10))), fits = element.max === "" || above <= Number(element.max);
    return fits ? `Please enter a valid value. The two nearest valid values are ${text(below)} and ${text(above)}.` : `Please enter a valid value. The nearest valid value is ${text(below)}.`;
  }
  return "Please enter a valid value.";
}

// Tells the styles which fields hold what they should, when a style asks.
function showValidity() {
  for (const element of pierced(document, controlNames)) {
    if (element.localName === "fieldset" || element.localName === "output" || element.localName === "object") continue;
    const own = checkOf(element), can = own.willValidate, valid = can && own.validity.valid;
    native.state(element._i, "valid", valid);
    native.state(element._i, "invalid", can && !valid);
    native.state(element._i, "user-valid", valid && !!element._typed);
    native.state(element._i, "user-invalid", can && !valid && !!element._typed);
  }
  for (const holder of document.querySelectorAll("form,fieldset")) {
    const wrong = [...holder.elements].some((one) => one.localName !== "fieldset" && checkOf(one).willValidate && !checkOf(one).validity.valid);
    native.state(holder._i, "valid", !wrong);
    native.state(holder._i, "invalid", wrong);
  }
}

// Tells the styles which fields hold a number in their range, and what a form has before a person changes it.
function showRanges() {
  for (const element of pierced(document, "input")) {
    const hasRange = ["number", "range", "date", "month", "week", "time", "datetime-local"].includes(element.type) && (element.type === "range" || !!element.min || !!element.max) && element.willValidate;
    const found = hasRange ? validity(element) : null, isOut = !!found && (found.rangeUnderflow || found.rangeOverflow);
    native.state(element._i, "in-range", hasRange && !isOut);
    native.state(element._i, "out-of-range", isOut);
  }
  const first = new Set();
  for (const element of pierced(document, "button,input,option")) {
    const sends = element.type === "submit" || element.type === "image", form = sends ? element.form : null;
    native.state(element._i, "default", sends ? !!form && !first.has(form) : element.localName === "option" ? element.hasAttribute("selected") : (element.type === "checkbox" || element.type === "radio") && element.hasAttribute("checked"));
    if (form) first.add(form);
  }
}

// ---- Tables

const partOf = (table, name) => [...table.children].find((one) => one.localName === name) ?? null;
const rowsOf = (part) => [...part.children].filter((one) => one.localName === "tr");
define("HTMLTableElement", () => ({
  get tHead() { return partOf(this, "thead"); },
  set tHead(part) { this.deleteTHead(); if (part) this.insertBefore(part, [...this.children].find((one) => one.localName !== "caption" && one.localName !== "colgroup") ?? null); },
  get tFoot() { return partOf(this, "tfoot"); },
  set tFoot(part) { this.deleteTFoot(); if (part) this.appendChild(part); },
  get caption() { return partOf(this, "caption"); },
  set caption(part) { this.deleteCaption(); if (part) this.insertBefore(part, this.firstChild); },
  createCaption() { if (!this.caption) this.caption = document.createElement("caption"); return this.caption; },
  createTFoot() { if (!this.tFoot) this.tFoot = document.createElement("tfoot"); return this.tFoot; },
  deleteCaption() { const part = this.caption; if (part) remove(part); },
  deleteTHead() { const part = this.tHead; if (part) remove(part); },
  deleteTFoot() { const part = this.tFoot; if (part) remove(part); },
  get tBodies() { return live(() => [...this.children].filter((one) => one.localName === "tbody")); },
  get rows() { return live(() => [...this.tHead ? rowsOf(this.tHead) : [], ...[...this.children].flatMap((one) => one.localName === "tr" ? [one] : one.localName === "tbody" ? rowsOf(one) : []), ...this.tFoot ? rowsOf(this.tFoot) : []]); },
  createTBody() { return this.appendChild(document.createElement("tbody")); },
  createTHead() { if (!this.tHead) this.tHead = document.createElement("thead"); return this.tHead; },
  insertRow(index = -1) { const rows = this.rows, row = document.createElement("tr"); if (index < 0 || index >= rows.length) (this.tBodies[this.tBodies.length - 1] ?? this.createTBody()).appendChild(row); else rows[index].parentNode.insertBefore(row, rows[index]); return row; },
  deleteRow(index) { const rows = this.rows; const row = rows[index < 0 ? rows.length - 1 : index]; if (row) remove(row); },
}));
define("HTMLTableSectionElement", () => ({ get rows() { return live(() => rowsOf(this)); }, insertRow(index = -1) { const row = document.createElement("tr"); this.insertBefore(row, index < 0 ? null : this.rows[index] ?? null); return row; }, deleteRow(index) { const rows = this.rows; remove(rows[index < 0 ? rows.length - 1 : index]); } }));
define("HTMLTableRowElement", () => ({
  get cells() { return live(() => [...this.children].filter((one) => one.localName === "td" || one.localName === "th")); },
  get rowIndex() { return [...this.closest("table")?.rows ?? []].indexOf(this); },
  get sectionRowIndex() { return rowsOf(this.parentNode).indexOf(this); },
  insertCell(index = -1) { const cell = document.createElement("td"); this.insertBefore(cell, index < 0 ? null : this.cells[index] ?? null); return cell; },
  deleteCell(index) { const cells = this.cells; remove(cells[index < 0 ? cells.length - 1 : index]); },
}));
define("HTMLTableCellElement", () => ({ get cellIndex() { return [...this.parentNode.cells ?? []].indexOf(this); }, get colSpan() { return parseInt(this.getAttribute("colspan"), 10) || 1; }, set colSpan(value) { this.setAttribute("colspan", value); }, get rowSpan() { return parseInt(this.getAttribute("rowspan"), 10) || 1; }, set rowSpan(value) { this.setAttribute("rowspan", value); } }));

// ---- Dialogs, popovers and details

const modals = [], shown = [];
const toggled = (element, open) => task(() => dispatch(element, trusted("ToggleEvent", "toggle", { oldState: open ? "closed" : "open", newState: open ? "open" : "closed" })));
// What leaves the document leaves the top layer too, and tells nobody.
function lower(isGone) {
  for (const [all, state] of [[modals, "modal"], [shown, "popover-open"]]) for (const one of all.filter(isGone)) {
    all.splice(all.indexOf(one), 1);
    native.state(one._i, state, false);
    native.top(one._i, false);
  }
}
define("HTMLDialogElement", () => ({
  get returnValue() { return this._answer ?? ""; },
  set returnValue(value) { this._answer = String(value); },
  show() { if (this.open) return; this.setAttribute("open", ""); this._before = focus; toggled(this, true); focusFirst(this); },
  showModal() {
    if (this.open) { if (modals.includes(this)) return; throw new DOMException("Failed to execute 'showModal' on 'HTMLDialogElement': The element already has an 'open' attribute, and therefore cannot be opened modally.", "InvalidStateError"); }
    if (!this._isIn) throw new DOMException("The element is not in a Document.", "InvalidStateError");
    this.setAttribute("open", "");
    this._before = focus;
    modals.push(this);
    native.state(this._i, "modal", true);
    native.top(this._i, true);
    toggled(this, true);
    focusFirst(this);
  },
  close(answer) {
    if (!this.open) return;
    this.removeAttribute("open");
    const at = modals.indexOf(this);
    if (at >= 0) { modals.splice(at, 1); native.state(this._i, "modal", false); native.top(this._i, false); }
    if (answer !== undefined) this._answer = String(answer);
    toggled(this, false);
    const before = this._before;
    if (before?._isIn) focusOn(before, false);
    else if (focus && this.contains(focus)) focusOn(null);
    task(() => dispatch(this, trusted("Event", "close")));
  },
  requestClose(answer) { if (this.open && dispatch(this, trusted("Event", "cancel", { cancelable: true }))) this.close(answer); },
}));
function focusFirst(element) {
  const first = element.querySelector("[autofocus]") ?? [...element.querySelectorAll(FOCUSABLE)].find((one) => native.focusable(one._i, true));
  focusOn(first ?? element, true);
}
function showPopover(element, source) {
  if (element.popover === null) throw new DOMException("Not supported on elements that do not have a valid value for the 'popover' attribute.", "NotSupportedError");
  if (shown.includes(element)) return;
  if (!dispatch(element, trusted("ToggleEvent", "beforetoggle", { cancelable: true, oldState: "closed", newState: "open", source }))) return;
  if (element.popover === "auto") for (const other of [...shown].reverse()) if (other.popover === "auto" && !other.contains(element) && !other.contains(source)) hidePopover(other);
  shown.push(element);
  element._invoker = source;
  native.state(element._i, "popover-open", true);
  native.top(element._i, true);
  const first = element.querySelector("[autofocus]");
  if (first) focusOn(first);
  toggled(element, true);
}
function hidePopover(element) {
  const at = shown.indexOf(element);
  if (at < 0) return;
  dispatch(element, trusted("ToggleEvent", "beforetoggle", { oldState: "open", newState: "closed" }));
  shown.splice(shown.indexOf(element), 1);
  native.state(element._i, "popover-open", false);
  native.top(element._i, false);
  toggled(element, false);
}
define("HTMLDetailsElement", () => ({ get open() { return this.hasAttribute("open"); }, set open(value) { setDetails(this, !!value); } }));
function setDetails(details, open) {
  if (open === details.hasAttribute("open")) return;
  const name = details.getAttribute("name");
  if (open && name) for (const other of document.querySelectorAll(`details[open][name="${CSS.escape(name)}"]`)) setDetails(other, false);
  details.toggleAttribute("open", open);
  toggled(details, open);
}

// A click with no pointer: of a script, of the keyboard, or of a label for its control.
function clickOn(element, byPerson, detail = 0) {
  if (element._clicking || (element.disabled && /^(button|input|select|textarea)$/.test(element.localName))) return;
  element._clicking = true;
  const event = trusted("PointerEvent", "click", { bubbles: true, cancelable: true, composed: true, view: window, pointerId: -1, pointerType: "", detail });
  event._trusted = byPerson;
  try { dispatch(element, event); } finally { element._clicking = false; }
}

// ---- What a click does after its event, when no listener refused it

function activate(path) {
  for (let index = 0; index < path.length; index += 1) {
    const element = path[index];
    if (!isElement(element)) return null;
    const name = element.localName;
    if (name === "input") {
      if (isDisabled(element)) return null;
      const type = element.type;
      if (type === "checkbox" || type === "radio") {
        const before = element._checked, was = element.checked, unsure = element.indeterminate;
        const other = type === "radio" ? group(element).find((one) => one.checked) : null;
        if (type === "radio" && was) return null;
        check(element, type === "radio" || !was);
        if (unsure) element.indeterminate = false;
        return (event) => {
          if (event._canceled) { element._checked = before; native.setChecked(element._i, was); if (unsure) element.indeterminate = true; if (other) check(other, true); return; }
          if (!element._isIn) return;
          element._typed = true;
          dispatch(element, trusted("Event", "input", { bubbles: true, composed: true }));
          dispatch(element, trusted("Event", "change", { bubbles: true }));
        };
      }
      if (type === "submit" || type === "image") return unless(() => element.form && send(element.form, element, element.form.noValidate || element.hasAttribute("formnovalidate")));
      if (type === "reset") return unless(() => element.form?.reset());
      return null;
    }
    if (name === "button") {
      if (isDisabled(element)) return null;
      return unless(() => {
        const popover = element.popoverTargetElement, target = element.commandForElement;
        if (element.form && element.type === "submit" && (element.hasAttribute("type") || (!popover && !target))) { send(element.form, element, element.form.noValidate || element.hasAttribute("formnovalidate")); return; }
        if (element.form && element.type === "reset") { element.form.reset(); return; }
        if (target) { command(element, target); return; }
        if (!popover) return;
        const action = element.getAttribute("popovertargetaction") ?? "toggle", open = shown.includes(popover);
        if (open && action !== "show") hidePopover(popover);
        else if (!open && action !== "hide") showPopover(popover, element);
      });
    }
    if ((name === "a" || name === "area") && element.hasAttribute("href")) return unless((event) => follow(element, event));
    if (name === "summary" && element.parentNode?.localName === "details" && element.parentNode.querySelector(":scope > summary") === element) return unless(() => setDetails(element.parentNode, !element.parentNode.open));
    if (name === "label") {
      const target = element.control;
      const inside = path.slice(0, index).some((one) => /^(a|button|input|select|textarea)$/.test(one.localName));
      if (target && !inside && !isDisabled(target)) return unless((event) => { if ((event.pointerId !== -1 || isFormed(target)) && native.focusable(target._i, true)) focusOn(target); clickOn(target, event._trusted, event.detail); });
      return null;
    }
  }
  return null;
}
const unless = (run) => (event) => { if (!event._canceled) run(event); };
function command(button, target) {
  const name = button.getAttribute("command") ?? "";
  if (!dispatch(target, trusted("CommandEvent", "command", { cancelable: true, command: name, source: button }))) return;
  if (name === "show-modal") target.showModal?.();
  else if (name === "close") target.close?.(button.value);
  else if (name === "request-close") target.requestClose?.(button.value);
  else if (name === "toggle-popover") target.togglePopover({ source: button });
  else if (name === "show-popover") target.showPopover({ source: button });
  else if (name === "hide-popover") target.hidePopover();
}
function follow(link, event) {
  const href = address(link.getAttribute("href"));
  if (/^javascript:/i.test(href)) { const code = decodeURIComponent(href.slice(11)); task(() => (0, eval)(code)); return; }
  if (/^(mailto|tel|sms):/i.test(href)) { native.note(`the link opens ${href}, which leaves the browser`); return; }
  const target = event.ctrlKey || event.metaKey ? "_blank" : link.getAttribute("target") || document.querySelector("base[target]")?.getAttribute("target");
  navigate(href, { target, download: link.hasAttribute("download") ? link.getAttribute("download") : undefined });
}

// ---- Focus

const FOCUSABLE = "a[href],area[href],button,input,select,textarea,summary,iframe,[tabindex],[contenteditable],audio[controls],video[controls]";
let focus = null, byKeyboard = false;
function focusOn(element, scroll = true) {
  if (element && shadowed && element._shadow?.delegatesFocus) { if (focus && seenFrom(focus, element) === element) return; element = pierced(element, FOCUSABLE).find((one) => native.focusable(one._i, true)) ?? element; }
  if (element && !native.focusable(element._i, true)) return;
  if (element === focus) return;
  const old = focus;
  if (old) {
    focus = null;
    native.focus(-1, false);
    const inner = inFrame(old);
    if (inner) { inner.lost(); if (!inFrame(element)) gained(); }
    if (old._isIn && !inner) {
      committed(old);
      dispatch(old, trusted("FocusEvent", "blur", { relatedTarget: element, view: window, composed: true }));
      dispatch(old, trusted("FocusEvent", "focusout", { relatedTarget: element, view: window, composed: true, bubbles: true }));
    }
    if (focus) return;
  }
  if (!element?._isIn) return;
  // The pages around a frame have the focus in it.
  world.holder?.focus();
  focus = element;
  element._before = isText(element) ? element.value : undefined;
  native.focus(element._i, byKeyboard || isText(element) || element.isContentEditable);
  if (scroll) { native.scrollIntoView(element._i, "nearest", "nearest"); scrolled(); }
  const inner = inFrame(element);
  if (inner) { dispatch(window, trusted("FocusEvent", "blur")); inner.gained(); return; }
  dispatch(element, trusted("FocusEvent", "focus", { relatedTarget: old, view: window, composed: true }));
  if (focus === element) dispatch(element, trusted("FocusEvent", "focusin", { relatedTarget: old, view: window, composed: true, bubbles: true }));
}
// A field says that it changed once the person is done with it.
function committed(element) {
  if (!isText(element) || !element._edited || element._before === element.value) return;
  element._before = element.value;
  element._edited = false;
  dispatch(element, trusted("Event", "change", { bubbles: true }));
}

// ---- Scripts

const JAVASCRIPT = new Set(["", "text/javascript", "application/javascript", "text/ecmascript", "application/ecmascript", "application/x-javascript", "text/jscript"]);
const deferred = [];
let parsing = false, loading = 0;
define("HTMLScriptElement", () => ({
  get src() { const value = this.getAttribute("src"); return value === null ? "" : address(value); },
  set src(value) { this.setAttribute("src", value); },
  get text() { return this.textContent; },
  set text(value) { this.textContent = value; },
  get async() { return this._async ?? (this.hasAttribute("async") || !this._parsed); },
  set async(value) { this._async = !!value; this.toggleAttribute("async", !!value); },
  get noModule() { return this.hasAttribute("nomodule"); },
  get crossOrigin() { return this.getAttribute("crossorigin"); },
  set crossOrigin(value) { value == null ? this.removeAttribute("crossorigin") : this.setAttribute("crossorigin", value); },
}));
interfaceOf("HTMLScriptElement").supports = (kind) => ["classic", "module", "importmap"].includes(kind);

// Starts a script once: one of the parser where it stands, one a script made when it comes into the document.
function runScript(script, byParser) {
  if (started.has(script) || !script._isIn || world.lacksScripts) return;
  const type = (script.getAttribute("type") ?? (script.hasAttribute("language") ? "text/" + script.getAttribute("language") : "")).trim().toLowerCase();
  const source = script.getAttribute("src");
  if (source === null && !script.firstChild) return;
  const kind = JAVASCRIPT.has(type) ? "classic" : type === "module" || type === "importmap" ? type : null;
  if (!kind) return;
  started.add(script);
  script._parsed = !!byParser;
  if (kind === "classic" && script.hasAttribute("nomodule")) return;
  if (kind === "importmap") { try { native.importMap(script.textContent, document.baseURI); } catch (error) { report(error); } return; }
  const start = () => execute(script, kind, source);
  if (source === null && kind === "classic") { start(); return; }
  if (byParser && !script.hasAttribute("async") && (kind === "module" || script.hasAttribute("defer"))) deferred.push(start);
  else if (byParser && !script.hasAttribute("async")) start();
  else { loading += 1; task(() => { loading -= 1; start(); }); }
}
function execute(script, kind, source) {
  const url = source === null ? null : source === "" ? null : address(source);
  if (source !== null && url === null) { task(() => dispatch(script, trusted("Event", "error"))); return; }
  if (kind === "module") {
    const label = url ?? document.baseURI;
    const done = native.module(label, url === null ? script.textContent : null);
    done.then(() => { if (url) dispatch(script, trusted("Event", "load")); }, (error) => { report(error); dispatch(script, trusted("Event", "error")); });
    checkpoint();
    return;
  }
  let code = script.textContent, line = url === null ? native.line(script._i) : 1;
  if (url !== null) {
    const answer = request("GET", url, [], null, "script");
    if (answer.failed || answer.status >= 400) { dispatch(script, trusted("Event", "error")); return; }
    code = answer.text();
  }
  const before = document._script;
  document._script = script;
  try { calling(() => native.run(code, url ?? location.href, line)); } catch (error) { report(error); }
  document._script = before;
  checkpoint();
  if (url !== null) dispatch(script, trusted("Event", "load"));
}

// An image, a style sheet or a font that came tells its element.
function loads() {
  if (!native.loading()) return;
  loading += 1;
  framed ||= native.query(0, "iframe", false).length > 0;
  task(() => {
    loading -= 1;
    for (const [target, kind, type, init] of native.loaded()) {
      const node = at(target);
      if (!node) continue;
      if (type === "frame") { const place = placeOf(node); if (node._isIn && (!place.world || place.from !== sourceOf(node))) openFrame(node); continue; }
      if (type === "error") node._failed = true;
      else if (type === "load") node._failed = false;
      dispatch(node, trusted(kind, type, init));
    }
  });
}
