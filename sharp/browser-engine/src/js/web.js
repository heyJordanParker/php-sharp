// What the web gives a script beside the page: addresses, text, files, streams, requests and storage.

// ---- Addresses

const PARTS = ["href", "origin", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash"];
class URL {
  constructor(text, base) {
    const parts = native.url(String(text), base === undefined ? "" : String(base));
    if (!parts) throw Object.assign(new TypeError(`Failed to construct 'URL': Invalid URL`), { code: "ERR_INVALID_URL", input: String(text) });
    this._parts = parts;
  }
  static canParse(text, base) { return !!native.url(String(text), base === undefined ? "" : String(base)); }
  static parse(text, base) { try { return new URL(text, base); } catch { return null; } }
  static createObjectURL(blob) { const url = `blob:${location.origin}/${crypto.randomUUID()}`; objects.set(url, blob); return url; }
  static revokeObjectURL(url) { objects.delete(url); }
  get searchParams() { return this._params ??= Object.assign(new URLSearchParams(this.search), { _url: this }); }
  toString() { return this.href; }
  toJSON() { return this.href; }
  _change(part, value) {
    const parts = native.urlSet(this._parts[0], part, String(value));
    if (parts) this._parts = parts;
    if (this._params && part !== "hash") this._params._pairs = parsePairs(this.search);
  }
}
const objects = new Map();
PARTS.forEach((part, index) => Object.defineProperty(URL.prototype, part, {
  get() { return this._parts[index]; },
  set: part === "origin" ? undefined : function (value) { if (part === "href") { this._parts = new URL(value)._parts; this._params &&= Object.assign(this._params, { _pairs: parsePairs(this.search) }); } else this._change(part, value); },
  enumerable: true, configurable: true,
}));

const decodeForm = (text) => { text = text.replaceAll("+", " "); try { return decodeURIComponent(text); } catch { return decoder.decode(percentBytes(text)); } };
const percentBytes = (text) => { const bytes = []; for (const part of text.match(/%[0-9a-f]{2}|[^%]+|%/gi) ?? []) part.length === 3 && part[0] === "%" ? bytes.push(parseInt(part.slice(1), 16)) : bytes.push(...encoder.encode(part)); return new Uint8Array(bytes); };
const encodeForm = (text) => encodeURIComponent(text).replace(/%20/g, "+").replace(/[!'()~]/g, (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase());
const parsePairs = (text) => text.replace(/^\?/, "").split("&").filter(Boolean).map((one) => { const eq = one.indexOf("="); return eq < 0 ? [decodeForm(one), ""] : [decodeForm(one.slice(0, eq)), decodeForm(one.slice(eq + 1))]; });
class URLSearchParams {
  constructor(init = "") {
    if (typeof init === "string") this._pairs = parsePairs(init);
    else if (init?.[Symbol.iterator]) this._pairs = [...init].map((pair) => { const [name, value] = pair; return [String(name), String(value)]; });
    else this._pairs = Object.entries(init ?? {}).map(([name, value]) => [name, String(value)]);
  }
  _changed() { if (this._url) { const text = this.toString(); const parts = native.urlSet(this._url._parts[0], "search", text); if (parts) this._url._parts = parts; } }
  get size() { return this._pairs.length; }
  append(name, value) { this._pairs.push([String(name), String(value)]); this._changed(); }
  delete(name, value) { this._pairs = this._pairs.filter((pair) => pair[0] !== String(name) || (value !== undefined && pair[1] !== String(value))); this._changed(); }
  get(name) { return this._pairs.find((pair) => pair[0] === String(name))?.[1] ?? null; }
  getAll(name) { return this._pairs.filter((pair) => pair[0] === String(name)).map((pair) => pair[1]); }
  has(name, value) { return this._pairs.some((pair) => pair[0] === String(name) && (value === undefined || pair[1] === String(value))); }
  set(name, value) { const at = this._pairs.findIndex((pair) => pair[0] === String(name)); if (at < 0) { this.append(name, value); return; } this._pairs[at] = [String(name), String(value)]; this._pairs = this._pairs.filter((pair, index) => index <= at || pair[0] !== String(name)); this._changed(); }
  sort() { this._pairs.sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0); this._changed(); }
  forEach(run, self) { for (const [name, value] of [...this._pairs]) run.call(self, value, name, this); }
  *entries() { for (const [name, value] of this._pairs) yield [name, value]; }
  *keys() { for (const pair of this._pairs) yield pair[0]; }
  *values() { for (const pair of this._pairs) yield pair[1]; }
  [Symbol.iterator]() { return this.entries(); }
  toString() { return this._pairs.map(([name, value]) => `${encodeForm(name)}=${encodeForm(value)}`).join("&"); }
}

// ---- Text

class TextEncoder {
  get encoding() { return "utf-8"; }
  encode(text = "") { return new Uint8Array(native.encode(String(text))); }
  encodeInto(text, into) { const bytes = this.encode(text).subarray(0, into.length); into.set(bytes); return { read: text.length, written: bytes.length }; }
}
class TextDecoder {
  constructor(label = "utf-8", options = {}) { this.encoding = String(label).trim().toLowerCase().replace(/^utf8$/, "utf-8"); this.fatal = !!options.fatal; this.ignoreBOM = !!options.ignoreBOM; this._kept = NO_BYTES; }
  decode(input, options = {}) {
    let bytes = input === undefined ? NO_BYTES : bytesOf(input);
    if (this.encoding === "latin1" || this.encoding === "iso-8859-1" || this.encoding === "windows-1252" || this.encoding === "ascii") return String.fromCharCode(...bytes);
    if (this.encoding !== "utf-8") return lack(`TextDecoder of ${this.encoding}`);
    if (this._kept.length) bytes = joined([this._kept, bytes]);
    this._kept = NO_BYTES;
    if (options.stream) {
      // The start of a character whose rest comes with the next piece.
      let end = bytes.length, back = 0;
      while (back < 4 && end - back > 0 && (bytes[end - back - 1] & 0xc0) === 0x80) back += 1;
      const lead = bytes[end - back - 1], size = lead >= 0xf0 ? 4 : lead >= 0xe0 ? 3 : lead >= 0xc0 ? 2 : 1;
      if (size > back + 1) { end -= back + 1; this._kept = bytes.slice(end); bytes = bytes.subarray(0, end); }
    }
    const text = native.decode(bytes.buffer, bytes.byteOffset, bytes.byteLength, this.fatal);
    if (text === null) throw new TypeError("The encoded data was not valid.");
    return !this.ignoreBOM && text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
  }
}
const NO_BYTES = new Uint8Array(0);
const encoder = new TextEncoder(), decoder = new TextDecoder();
const bytesOf = (input) => input instanceof ArrayBuffer ? new Uint8Array(input) : ArrayBuffer.isView(input) ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength) : new Uint8Array(0);
const joined = (parts) => { const whole = new Uint8Array(parts.reduce((size, part) => size + part.length, 0)); let at = 0; for (const part of parts) { whole.set(part, at); at += part.length; } return whole; };

const BASE64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
function btoa(text) {
  text = String(text);
  let out = "";
  for (let i = 0; i < text.length; i += 3) {
    const [a, b, c] = [text.charCodeAt(i), text.charCodeAt(i + 1), text.charCodeAt(i + 2)];
    if (a > 255 || b > 255 || c > 255) throw new DOMException("The string to be encoded contains characters outside of the Latin1 range.", "InvalidCharacterError");
    out += BASE64[a >> 2] + BASE64[((a & 3) << 4) | (b >> 4)] + (Number.isNaN(b) ? "=" : BASE64[((b & 15) << 2) | (c >> 6)]) + (Number.isNaN(c) ? "=" : BASE64[c & 63]);
  }
  return out;
}
function atob(text) {
  text = String(text).replace(/[\t\n\f\r ]/g, "").replace(/={1,2}$/, "");
  if (text.length % 4 === 1 || /[^A-Za-z0-9+/]/.test(text)) throw new DOMException("The string to be decoded is not correctly encoded.", "InvalidCharacterError");
  let out = "", bits = 0, size = 0;
  for (const letter of text) {
    bits = (bits << 6) | BASE64.indexOf(letter);
    size += 6;
    if (size >= 8) { size -= 8; out += String.fromCharCode((bits >> size) & 255); }
  }
  return out;
}

// ---- Stopping

class AbortSignal extends EventTarget {
  constructor() { super(); this.aborted = false; this.reason = undefined; this.onabort = null; }
  throwIfAborted() { if (this.aborted) throw this.reason; }
  _abort(reason) { if (this.aborted) return; this.aborted = true; this.reason = reason === undefined ? new DOMException("signal is aborted without reason", "AbortError") : reason; const event = trusted("Event", "abort"); this.onabort?.(event); dispatch(this, event); }
  static abort(reason) { const signal = new AbortSignal(); signal._abort(reason); return signal; }
  static timeout(wait) { const signal = new AbortSignal(); setTimer(() => signal._abort(new DOMException("signal timed out", "TimeoutError")), wait, false, NONE); return signal; }
  static any(signals) { const signal = new AbortSignal(); for (const one of signals) { if (one.aborted) { signal._abort(one.reason); break; } one.addEventListener("abort", () => signal._abort(one.reason), { once: true }); } return signal; }
}
class AbortController { constructor() { this.signal = new AbortSignal(); } abort(reason) { this.signal._abort(reason); } }

// ---- Files

class Blob {
  constructor(parts = [], options = {}) {
    this._bytes = joined([...parts].map((part) => part instanceof Blob ? part._bytes : typeof part === "object" && (part instanceof ArrayBuffer || ArrayBuffer.isView(part)) ? bytesOf(part) : encoder.encode(String(part))));
    this.type = String(options.type ?? "").toLowerCase();
  }
  get size() { return this._bytes.length; }
  slice(from = 0, to = this.size, type = "") { const part = new Blob([], { type }); part._bytes = this._bytes.slice(from, to); return part; }
  async text() { return decoder.decode(this._bytes); }
  async arrayBuffer() { return this._bytes.slice().buffer; }
  async bytes() { return this._bytes.slice(); }
  stream() { const bytes = this._bytes; return new (streaming().ReadableStream)({ start(controller) { if (bytes.length) controller.enqueue(bytes.slice()); controller.close(); } }); }
}
class File extends Blob {
  constructor(parts, name, options = {}) { super(parts, options); this.name = String(name); this.lastModified = options.lastModified ?? clock.now; this.webkitRelativePath = ""; }
}
const reading = once(() => {
  class FileReader extends EventTarget {
    constructor() { super(); this.readyState = 0; this.result = null; this.error = null; }
    _read(make) { this.readyState = 1; task(() => { this.readyState = 2; this.result = make(); for (const type of ["load", "loadend"]) { const event = trusted("ProgressEvent", type, {}); this["on" + type]?.(event); dispatch(this, event); } }); }
    readAsText(blob) { this._read(() => decoder.decode(blob._bytes)); }
    readAsArrayBuffer(blob) { this._read(() => blob._bytes.slice().buffer); }
    readAsDataURL(blob) { this._read(() => `data:${blob.type || "application/octet-stream"};base64,${btoa(Array.from(blob._bytes, (one) => String.fromCharCode(one)).join(""))}`); }
    readAsBinaryString(blob) { this._read(() => Array.from(blob._bytes, (one) => String.fromCharCode(one)).join("")); }
    abort() {}
  }
  return tagged({ FileReader });
});

class FormData {
  constructor(form, submitter) {
    this._entries = [];
    if (!form) return;
    for (const one of controls(form)) {
      if (isDisabled(one) || one.closest("datalist") || (one.localName === "button" || ["submit", "image", "button", "reset"].includes(one.type)) && one !== submitter) continue;
      const name = one.getAttribute("name");
      if (isFormed(one)) { if (one._given instanceof FormData) for (const [key, value] of one._given) this.append(key, value); else if (name && one._given != null) this.append(name, one._given); continue; }
      if (one.type === "image" && one.localName === "input") { const at = one._at ?? [0, 0]; for (const side of [0, 1]) this.append(`${name ? `${name}.` : ""}${"xy"[side]}`, String(at[side])); continue; }
      if (!name || ["fieldset", "output", "object"].includes(one.localName)) continue;
      if (one.localName === "select") { for (const option of chosen(one)) if (!option.disabled) this.append(name, option.value); continue; }
      if ((one.type === "checkbox" || one.type === "radio") && !one.checked) continue;
      if (one.type === "file") { const files = one._files?.length ? one._files : [new File([], "", { type: "application/octet-stream" })]; for (const file of files) this.append(name, file); continue; }
      this.append(name, one.localName === "textarea" ? one.value.replace(/\n/g, "\r\n") : one.value);
    }
    dispatch(form, trusted("FormDataEvent", "formdata", { bubbles: true, formData: this }));
  }
  _value(value, name) { return value instanceof Blob ? value instanceof File && name === undefined ? value : Object.assign(new File([value], name ?? value.name ?? "blob", { type: value.type })) : String(value); }
  append(name, value, file) { this._entries.push([String(name), this._value(value, file)]); }
  delete(name) { this._entries = this._entries.filter((entry) => entry[0] !== String(name)); }
  get(name) { return this._entries.find((entry) => entry[0] === String(name))?.[1] ?? null; }
  getAll(name) { return this._entries.filter((entry) => entry[0] === String(name)).map((entry) => entry[1]); }
  has(name) { return this._entries.some((entry) => entry[0] === String(name)); }
  set(name, value, file) { const at = this._entries.findIndex((entry) => entry[0] === String(name)); if (at < 0) { this.append(name, value, file); return; } this._entries[at] = [String(name), this._value(value, file)]; this._entries = this._entries.filter((entry, index) => index <= at || entry[0] !== String(name)); }
  forEach(run, self) { for (const [name, value] of this._entries) run.call(self, value, name, this); }
  *entries() { yield* this._entries.map((entry) => [...entry]); }
  *keys() { for (const entry of this._entries) yield entry[0]; }
  *values() { for (const entry of this._entries) yield entry[1]; }
  [Symbol.iterator]() { return this.entries(); }
}
function multipart(data) {
  const boundary = `----WebKitFormBoundary${random(16)}`, parts = [];
  const quoted = (text) => text.replace(/\r?\n/g, "%0D%0A").replace(/"/g, "%22");
  for (const [name, value] of data) {
    const head = `--${boundary}\r\nContent-Disposition: form-data; name="${quoted(name)}"`;
    if (typeof value === "string") parts.push(encoder.encode(`${head}\r\n\r\n${value}\r\n`));
    else parts.push(encoder.encode(`${head}; filename="${quoted(value.name)}"\r\nContent-Type: ${value.type || "application/octet-stream"}\r\n\r\n`), value._bytes, encoder.encode("\r\n"));
  }
  parts.push(encoder.encode(`--${boundary}--\r\n`));
  return { type: `multipart/form-data; boundary=${boundary}`, bytes: joined(parts) };
}
const random = (size) => Array.from({ length: size }, () => "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"[Math.floor(Math.random() * 62)]).join("");

// ---- Streams

const streaming = once(() => {
  class ReadableStream {
    constructor(source = {}, strategy = {}) {
      this._queue = [];
      this._waiting = [];
      this._state = "readable";
      this._source = source;
      this._room = strategy.highWaterMark ?? 1;
      this.locked = false;
      const stream = this;
      this._controller = {
        get desiredSize() { return stream._state === "readable" ? stream._room - stream._queue.length : stream._state === "closed" ? 0 : null; },
        enqueue(chunk) { if (stream._state !== "readable" || stream._closing) throw new TypeError("The stream is closed"); const reader = stream._waiting.shift(); reader ? reader.resolve({ done: false, value: chunk }) : stream._queue.push(chunk); },
        close() { stream._closing = true; if (!stream._queue.length) stream._end(); },
        error(reason) { if (stream._state !== "readable") return; stream._state = "errored"; stream._reason = reason; stream._queue = []; for (const reader of stream._waiting.splice(0)) reader.reject(reason); stream._closedReject?.(reason); },
      };
      this._started = Promise.resolve(source.start?.(this._controller)).then(() => this._pull(), (reason) => this._controller.error(reason));
    }
    _end() { this._state = "closed"; for (const reader of this._waiting.splice(0)) reader.resolve({ done: true, value: undefined }); this._closedResolve?.(); }
    async _pull() { if (this._pulling || !this._source.pull || this._state !== "readable" || this._closing || (this._controller.desiredSize <= 0 && !this._waiting.length)) return; this._pulling = true; try { await this._source.pull(this._controller); } catch (reason) { this._controller.error(reason); } this._pulling = false; if (this._waiting.length) this._pull(); }
    _read() {
      if (this._queue.length) { const value = this._queue.shift(); if (this._closing && !this._queue.length) this._end(); else this._started.then(() => this._pull()); return Promise.resolve({ done: false, value }); }
      if (this._state === "closed") return Promise.resolve({ done: true, value: undefined });
      if (this._state === "errored") return Promise.reject(this._reason);
      return new Promise((resolve, reject) => { this._waiting.push({ resolve, reject }); this._started.then(() => this._pull()); });
    }
    getReader() {
      if (this.locked) throw new TypeError("ReadableStream is locked");
      this.locked = true;
      const stream = this;
      const closed = this._state === "closed" ? Promise.resolve() : this._state === "errored" ? Promise.reject(this._reason) : new Promise((resolve, reject) => { this._closedResolve = resolve; this._closedReject = reject; });
      closed.catch(() => {});
      return { closed, read: () => stream._read(), releaseLock() { stream.locked = false; }, cancel: (reason) => stream._cancel(reason) };
    }
    async _cancel(reason) { if (this._state === "readable") { this._queue = []; this._end(); await this._source.cancel?.(reason); } }
    cancel(reason) { return this.locked ? Promise.reject(new TypeError("ReadableStream is locked")) : this._cancel(reason); }
    tee() {
      const reader = this.getReader(), out = [];
      const pull = async () => { const { value, done } = await reader.read(); for (const controller of out) done ? controller.close() : controller.enqueue(value); };
      return [0, 1].map(() => new ReadableStream({ start(controller) { out.push(controller); }, pull }));
    }
    async pipeTo(target, options = {}) { const reader = this.getReader(), writer = target.getWriter(); for (;;) { options.signal?.throwIfAborted(); const { value, done } = await reader.read(); if (done) break; await writer.write(value); } reader.releaseLock(); if (!options.preventClose) await writer.close(); }
    pipeThrough(pair, options) { this.pipeTo(pair.writable, options).catch(() => {}); return pair.readable; }
    async *[Symbol.asyncIterator]() { const reader = this.getReader(); try { for (;;) { const { value, done } = await reader.read(); if (done) return; yield value; } } finally { reader.releaseLock(); } }
    values() { return this[Symbol.asyncIterator](); }
    static from(items) { const all = items[Symbol.asyncIterator]?.() ?? items[Symbol.iterator](); return new ReadableStream({ async pull(controller) { const { value, done } = await all.next(); done ? controller.close() : controller.enqueue(value); } }); }
  }
  class WritableStream {
    constructor(sink = {}) { this._sink = sink; this.locked = false; this._controller = { error: (reason) => { this._reason = reason; this._failed = true; }, signal: new AbortSignal() }; this._last = Promise.resolve(sink.start?.(this._controller)); }
    getWriter() {
      if (this.locked) throw new TypeError("WritableStream is locked");
      this.locked = true;
      const stream = this;
      const next = (run) => { const done = stream._last.then(() => { if (stream._failed) throw stream._reason; return run(); }); stream._last = done.catch((reason) => stream._controller.error(reason)); return done; };
      return { ready: Promise.resolve(), closed: new Promise((resolve) => { stream._closed = resolve; }), desiredSize: 1, write: (chunk) => next(() => stream._sink.write?.(chunk, stream._controller)), close: () => next(() => stream._sink.close?.()).then(() => stream._closed?.()), abort: (reason) => next(() => stream._sink.abort?.(reason)), releaseLock() { stream.locked = false; } };
    }
    close() { return this.getWriter().close(); }
    abort(reason) { return Promise.resolve(this._sink.abort?.(reason)); }
  }
  class TransformStream {
    constructor(transformer = {}) {
      let out;
      this.readable = new ReadableStream({ start(controller) { out = controller; } }, { highWaterMark: Infinity });
      const controller = { enqueue: (chunk) => out.enqueue(chunk), error: (reason) => out.error(reason), terminate: () => out.close(), get desiredSize() { return 1; } };
      this.writable = new WritableStream({
        start: () => transformer.start?.(controller),
        write: (chunk) => transformer.transform ? transformer.transform(chunk, controller) : controller.enqueue(chunk),
        close: async () => { await transformer.flush?.(controller); out.close(); },
        abort: (reason) => out.error(reason),
      });
    }
  }
  class TextDecoderStream extends TransformStream { constructor(label, options) { const text = new TextDecoder(label, options); super({ transform(chunk, out) { const part = text.decode(chunk, { stream: true }); if (part) out.enqueue(part); }, flush(out) { const part = text.decode(); if (part) out.enqueue(part); } }); } }
  class TextEncoderStream extends TransformStream { constructor() { super({ transform(chunk, out) { out.enqueue(encoder.encode(chunk)); } }); } }
  return tagged({ ReadableStream, WritableStream, TransformStream, TextDecoderStream, TextEncoderStream });
});

// ---- Requests, each of which the test's app answers

class Headers {
  constructor(init) { this._all = new Map(); if (init instanceof Headers) init.forEach((value, name) => this.append(name, value)); else if (init?.[Symbol.iterator]) for (const [name, value] of init) this.append(name, value); else for (const [name, value] of Object.entries(init ?? {})) this.append(name, value); }
  append(name, value) { name = this._name(name); const old = this._all.get(name); value = String(value).trim(); this._all.set(name, old === undefined ? value : `${old}, ${value}`); }
  _name(name) { name = String(name); if (!/^[!#$%&'*+\-.^_`|~\w]+$/.test(name)) throw new TypeError(`Failed to execute on 'Headers': Invalid name`); return name.toLowerCase(); }
  set(name, value) { this._all.set(this._name(name), String(value).trim()); }
  get(name) { return this._all.get(this._name(name)) ?? null; }
  has(name) { return this._all.has(this._name(name)); }
  delete(name) { this._all.delete(this._name(name)); }
  getSetCookie() { return []; }
  forEach(run, self) { for (const [name, value] of this) run.call(self, value, name, this); }
  *entries() { yield* [...this._all].sort((a, b) => a[0] < b[0] ? -1 : 1); }
  *keys() { for (const [name] of this.entries()) yield name; }
  *values() { for (const [, value] of this.entries()) yield value; }
  [Symbol.iterator]() { return this.entries(); }
}

// Gives a body of any kind as its bytes, with the type a browser names for it.
function bodyOf(body) {
  if (body == null) return { bytes: null, type: null };
  if (typeof body === "string") return { bytes: encoder.encode(body), type: "text/plain;charset=UTF-8" };
  if (body instanceof URLSearchParams) return { bytes: encoder.encode(body.toString()), type: "application/x-www-form-urlencoded;charset=UTF-8" };
  if (body instanceof FormData) return multipart(body);
  if (body instanceof Blob) return { bytes: body._bytes, type: body.type || null };
  if (body instanceof ArrayBuffer || ArrayBuffer.isView(body)) return { bytes: bytesOf(body).slice(), type: null };
  if (body instanceof streaming().ReadableStream) return { stream: body, type: null };
  return { bytes: encoder.encode(String(body)), type: "text/plain;charset=UTF-8" };
}
const withBody = {
  get body() { if (this._stream === undefined) { const bytes = this._bytes; this._stream = bytes === null ? null : new (streaming().ReadableStream)({ start(controller) { if (bytes.length) controller.enqueue(bytes.slice()); controller.close(); } }); } return this._stream; },
  get bodyUsed() { return !!this._used; },
  async bytes() {
    if (this._used || this._stream?.locked) throw new TypeError("body stream already read");
    this._used = true;
    if (this._bytes === undefined || this._bytes === null && this._stream) { const parts = []; for await (const part of this._stream) parts.push(typeof part === "string" ? encoder.encode(part) : bytesOf(part)); return joined(parts); }
    return this._bytes ?? NO_BYTES;
  },
  async text() { return decoder.decode(await this.bytes()); },
  async json() { return JSON.parse(await this.text()); },
  async arrayBuffer() { const bytes = await this.bytes(); return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength); },
  async blob() { return new Blob([await this.bytes()], { type: this.headers.get("content-type") ?? "" }); },
  async formData() { const type = this.headers.get("content-type") ?? ""; if (type.startsWith("application/x-www-form-urlencoded")) { const data = new FormData(); for (const [name, value] of new URLSearchParams(await this.text())) data.append(name, value); return data; } return lack("Response.formData of multipart"); },
};
class Request {
  constructor(input, init = {}) {
    const from = input instanceof Request ? input : null;
    this.url = from ? from.url : new URL(String(input), document.baseURI).href;
    this.method = String(init.method ?? from?.method ?? "GET").toUpperCase();
    this.headers = new Headers(init.headers ?? from?.headers);
    this.signal = init.signal ?? from?.signal ?? new AbortSignal();
    for (const [name, value] of Object.entries({ mode: "cors", credentials: "same-origin", cache: "default", redirect: "follow", referrer: "about:client", referrerPolicy: "", integrity: "", keepalive: false })) this[name] = init[name] ?? from?.[name] ?? value;
    const { bytes, type, stream } = init.body !== undefined ? bodyOf(init.body) : { bytes: from?._bytes ?? null, type: null, stream: from?._stream };
    if ((bytes || stream) && /^(GET|HEAD)$/.test(this.method)) throw new TypeError("Request with GET/HEAD method cannot have body.");
    this._bytes = bytes ?? null;
    this._stream = stream;
    if (type && !this.headers.has("content-type")) this.headers.set("content-type", type);
  }
  clone() { return new Request(this); }
}
class Response {
  constructor(body = null, init = {}) {
    this.status = init.status ?? 200;
    this.statusText = init.statusText ?? "";
    this.headers = new Headers(init.headers);
    this.type = "default";
    this.url = "";
    this.redirected = false;
    const { bytes, type, stream } = bodyOf(body);
    this._bytes = stream ? undefined : bytes ?? null;
    this._stream = stream;
    if (type && !this.headers.has("content-type")) this.headers.set("content-type", type);
  }
  get ok() { return this.status >= 200 && this.status < 300; }
  clone() { if (this._used) throw new TypeError("Response body is already used"); const copy = new Response(null, this); copy._bytes = this._bytes; if (this._stream && this._bytes === undefined) [this._stream, copy._stream] = this._stream.tee(); return Object.assign(copy, { url: this.url, type: this.type, redirected: this.redirected }); }
  static json(value, init = {}) { return new Response(JSON.stringify(value), { ...init, headers: { "content-type": "application/json", ...init.headers } }); }
  static error() { const response = new Response(null, { status: 200 }); response.status = 0; response.type = "error"; return response; }
  static redirect(url, status = 302) { return new Response(null, { status, headers: { location: String(url) } }); }
}
mix(Request, withBody);
mix(Response, withBody);

// Sends one request, and moves the page's time to when its answer came.
function request(method, url, headers, bytes, kind) {
  if (url.startsWith("blob:")) { const blob = objects.get(url); return blob ? { status: 200, statusText: "OK", headers: [["content-type", blob.type]], bytes: blob._bytes, url, text: () => decoder.decode(blob._bytes) } : { failed: true }; }
  const answer = native.request(method, url, headers.flat(), bytes ? bytes.slice().buffer : null, kind);
  if (!answer) return { failed: true };
  const [status, statusText, flat, body, final, now] = answer;
  setNow(now);
  const pairs = [];
  for (let i = 0; i < flat.length; i += 2) pairs.push([flat[i], flat[i + 1]]);
  const all = new Uint8Array(body);
  return { status, statusText, headers: pairs, bytes: all, url: final, text: () => decoder.decode(all) };
}
function fetch(input, init) {
  return new Promise((resolve, reject) => {
    const asked = new Request(input, init), signal = asked.signal;
    if (signal.aborted) { reject(signal.reason); return; }
    let over = false;
    signal.addEventListener("abort", () => { over = true; reject(signal.reason); }, { once: true });
    const send = (bytes) => task(() => {
      if (over) return;
      const answer = request(asked.method, asked.url, [...asked.headers], bytes, "fetch");
      if (answer.failed) { reject(new TypeError("Failed to fetch")); return; }
      const response = new Response(null, { status: answer.status, statusText: answer.statusText, headers: answer.headers });
      response._bytes = [101, 204, 205, 304].includes(answer.status) || asked.method === "HEAD" ? null : answer.bytes;
      response._stream = undefined;
      Object.assign(response, { url: answer.url, type: "basic", redirected: answer.url !== asked.url.split("#")[0] });
      task(() => { if (!over) resolve(response); });
    });
    if (asked._stream && asked._bytes === null) asked.bytes().then(send, reject); else send(asked._bytes);
  });
}

const requesting = once(() => {
  class XMLHttpRequestEventTarget extends EventTarget {}
  class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {}
  class XMLHttpRequest extends XMLHttpRequestEventTarget {
    constructor() { super(); this.readyState = 0; this.status = 0; this.statusText = ""; this.responseType = ""; this.responseURL = ""; this.timeout = 0; this.withCredentials = false; this.upload = new XMLHttpRequestUpload(); this._headers = new Headers(); this._answer = null; }
    open(method, url, async = true) { this._method = String(method).toUpperCase(); this._url = new URL(String(url), document.baseURI).href; this._async = async !== false; this._headers = new Headers(); this._answer = null; this.status = 0; this._step(1); }
    setRequestHeader(name, value) { if (this.readyState !== 1) throw new DOMException("The object's state must be OPENED.", "InvalidStateError"); this._headers.append(name, value); }
    overrideMimeType() {}
    _step(state) { this.readyState = state; this._tell("readystatechange", "Event"); }
    _tell(type, kind = "ProgressEvent") { const size = this._answer?.bytes?.length ?? 0; dispatch(this, trusted(kind, type, { loaded: size, total: size, lengthComputable: size > 0 })); }
    send(body) {
      if (this.readyState !== 1) throw new DOMException("The object's state must be OPENED.", "InvalidStateError");
      const { bytes, type } = bodyOf(/^(GET|HEAD)$/.test(this._method) ? null : body);
      if (type && !this._headers.has("content-type")) this._headers.set("content-type", type);
      const sent = this._sent = {};
      const go = () => {
        if (this._sent !== sent) return;
        const answer = request(this._method, this._url, [...this._headers], bytes, "xhr");
        if (answer.failed) { this._fail("error"); return; }
        this._answer = answer;
        this.status = answer.status; this.statusText = answer.statusText; this.responseURL = answer.url;
        this._step(2); this._step(3); this._tell("progress"); this._step(4); this._tell("load"); this._tell("loadend");
      };
      if (!this._async) { go(); return; }
      this._tell("loadstart");
      if (bytes) for (const name of ["loadstart", "progress", "load", "loadend"]) dispatch(this.upload, trusted("ProgressEvent", name, { loaded: bytes.length, total: bytes.length, lengthComputable: true }));
      task(go);
    }
    _fail(type) { this._answer = null; this.status = 0; this._step(4); this._tell(type); this._tell("loadend"); }
    abort() { if (!this._sent) return; this._sent = null; if (this.readyState > 1 && this.readyState < 4 || this.readyState === 1) this._fail("abort"); this.readyState = 0; }
    getResponseHeader(name) { return this._answer ? new Headers(this._answer.headers).get(name) : null; }
    getAllResponseHeaders() { return this._answer ? [...new Headers(this._answer.headers)].map(([name, value]) => `${name}: ${value}\r\n`).join("") : ""; }
    get responseText() { return this._answer ? this._answer.text() : ""; }
    get responseXML() { return null; }
    get response() {
      if (this.responseType === "" || this.responseType === "text") return this.responseText;
      if (!this._answer || this.readyState !== 4) return null;
      if (this.responseType === "json") { try { return JSON.parse(this._answer.text()); } catch { return null; } }
      if (this.responseType === "arraybuffer") return this._answer.bytes.slice().buffer;
      if (this.responseType === "blob") return new Blob([this._answer.bytes], { type: this.getResponseHeader("content-type") ?? "" });
      return lack(`XMLHttpRequest.responseType of ${this.responseType}`);
    }
  }
  for (const [index, name] of ["UNSENT", "OPENED", "HEADERS_RECEIVED", "LOADING", "DONE"].entries()) { XMLHttpRequest[name] = index; XMLHttpRequest.prototype[name] = index; }
  handlers(XMLHttpRequestEventTarget, ["abort", "error", "load", "loadend", "loadstart", "progress", "timeout"]);
  handlers(XMLHttpRequest, ["readystatechange"]);
  return tagged({ XMLHttpRequestEventTarget, XMLHttpRequestUpload, XMLHttpRequest });
});

// The events an app's answer holds, each delivered in turn. The stream ends with the answer, and isn't asked for again.
const listening = once(() => {
  class EventSource extends EventTarget {
    constructor(url, options = {}) {
      super();
      this.url = new URL(String(url), document.baseURI).href;
      this.withCredentials = !!options.withCredentials;
      this.readyState = 0;
      task(() => {
        if (this.readyState === 2) return;
        const answer = request("GET", this.url, [["accept", "text/event-stream"]], null, "eventsource");
        if (answer.failed || answer.status !== 200) { this.readyState = 2; dispatch(this, trusted("Event", "error")); return; }
        this.readyState = 1;
        dispatch(this, trusted("Event", "open"));
        for (const block of answer.text().split(/\r?\n\r?\n/)) {
          let type = "message", id = "";
          const data = [];
          for (const line of block.split(/\r?\n/)) {
            const [, name, value] = /^([^:]*):? ?(.*)$/.exec(line);
            if (name === "data") data.push(value); else if (name === "event") type = value; else if (name === "id") id = value;
          }
          if (data.length) task(() => { if (this.readyState === 1) dispatch(this, trusted("MessageEvent", type, { data: data.join("\n"), origin: location.origin, lastEventId: id })); });
        }
      });
    }
    close() { this.readyState = 2; }
  }
  Object.assign(EventSource, { CONNECTING: 0, OPEN: 1, CLOSED: 2 });
  handlers(EventSource, ["open", "message", "error"]);
  return tagged({ EventSource });
});

// ---- Messages, copies and storage

class MessagePort extends EventTarget {
  constructor() { super(); this._waiting = []; this._started = false; }
  get _isPort() { return true; }
  postMessage(data, options) {
    const other = this._other;
    if (!other || this._closed) return;
    other._waiting.push([structuredClone(data), portsOf(Array.isArray(options) ? options : options?.transfer)]);
    if (other._started) other._next();
  }
  _next() { task(() => { const one = this._waiting.shift(); if (one && !this._closed) dispatch(this, trusted("MessageEvent", "message", { data: one[0], ports: one[1] })); }); }
  // What came before somebody listens waits for it.
  start() { if (this._started) return; this._started = true; for (const _ of this._waiting) this._next(); }
  close() { this._closed = true; }
}
handlers(MessagePort, ["message", "messageerror"]);
{
  const { get, set } = Object.getOwnPropertyDescriptor(MessagePort.prototype, "onmessage");
  Object.defineProperty(MessagePort.prototype, "onmessage", { get, set(value) { set.call(this, value); this.start(); }, enumerable: true, configurable: true });
}
class MessageChannel { constructor() { this.port1 = new MessagePort(); this.port2 = new MessagePort(); this.port1._other = this.port2; this.port2._other = this.port1; } }
const broadcasting = once(() => {
  class BroadcastChannel extends EventTarget {
    constructor(name) { super(); this.name = String(name); this._of = world; loop.channels.add(this); }
    postMessage(data) {
      const copy = structuredClone(data), origin = world.origin;
      for (const other of loop.channels) if (other !== this && other.name === this.name && other._of.origin === origin) loop.tasks.push({ world: other._of, order: loop.order += 1, run: () => other._hear(copy, origin) });
    }
    _hear(data, origin) { if (loop.channels.has(this)) dispatch(this, trusted("MessageEvent", "message", { data: structuredClone(data), origin })); }
    close() { loop.channels.delete(this); }
  }
  handlers(BroadcastChannel, ["message", "messageerror"]);
  return tagged({ BroadcastChannel });
});

function structuredClone(value, _options, seen = new Map()) {
  if (typeof value === "function" || typeof value === "symbol") throw new DOMException(`${String(value).slice(0, 60)} could not be cloned.`, "DataCloneError");
  if (typeof value !== "object" || value === null) return value;
  if (seen.has(value)) return seen.get(value);
  const keep = (copy) => { seen.set(value, copy); return copy; };
  // What another frame made has other classes, so a value is known by its kind.
  const kind = Object.prototype.toString.call(value).slice(8, -1);
  if (kind === "Date") return keep(new Date(value.getTime()));
  if (kind === "RegExp") return keep(new RegExp(value.source, value.flags));
  if (kind === "ArrayBuffer") { const copy = new Uint8Array(value.byteLength); copy.set(new Uint8Array(value)); return keep(copy.buffer); }
  if (ArrayBuffer.isView(value)) { const copy = structuredClone(value.buffer, null, seen); return keep(kind === "DataView" ? new DataView(copy, value.byteOffset, value.byteLength) : new globalThis[kind](copy, value.byteOffset, value.length)); }
  if (kind === "Map") { const copy = keep(new Map()); for (const [key, one] of value) copy.set(structuredClone(key, null, seen), structuredClone(one, null, seen)); return copy; }
  if (kind === "Set") { const copy = keep(new Set()); for (const one of value) copy.add(structuredClone(one, null, seen)); return copy; }
  if (kind === "Error" || value instanceof Error) { const copy = keep(Object.create(({ EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError }[value.name] ?? Error).prototype)); for (const key of ["message", "stack", "cause"]) if (Object.hasOwn(value, key)) Object.defineProperty(copy, key, { value: value[key], writable: true, configurable: true }); return copy; }
  if (value instanceof File) return keep(Object.assign(new File([], value.name, { type: value.type, lastModified: value.lastModified }), { _bytes: value._bytes }));
  if (value._bytes !== undefined && (kind === "Blob" || kind === "File")) return keep(value);
  if (value._isPort) return keep(value);
  if (value._i !== undefined || value instanceof EventTarget || value instanceof Event || kind === "WeakMap" || kind === "Promise" || kind === "Window") throw new DOMException(`${value.constructor.name} object could not be cloned.`, "DataCloneError");
  const copy = keep(Array.isArray(value) ? new Array(value.length) : {});
  for (const key of Object.keys(value)) copy[key] = structuredClone(value[key], null, seen);
  return copy;
}

class Storage {
  get length() { return native.storage(this._kind, "keys").length; }
  key(index) { return native.storage(this._kind, "keys")[index] ?? null; }
  getItem(key) { return native.storage(this._kind, "get", String(key)); }
  setItem(key, value) { const old = this.getItem(key); native.storage(this._kind, "set", String(key), String(value)); tellStored(this._kind, String(key), old, String(value)); }
  removeItem(key) { const old = this.getItem(key); native.storage(this._kind, "remove", String(key)); tellStored(this._kind, String(key), old, null); }
  clear() { const some = this.length > 0; native.storage(this._kind, "clear"); if (some) tellStored(this._kind, null, undefined, null); }
}
// A page may also write `localStorage.theme = "dark"`.
const storage = (kind) => new Proxy(Object.create(Storage.prototype, { _kind: { value: kind, configurable: true } }), {
  get: (target, key) => typeof key !== "string" || key in target ? Reflect.get(target, key, target) : target.getItem(key) ?? undefined,
  set: (target, key, value) => { target.setItem(key, value); return true; },
  has: (target, key) => key in target || target.getItem(key) !== null,
  deleteProperty: (target, key) => { target.removeItem(key); return true; },
  ownKeys: () => native.storage(kind, "keys"),
  getOwnPropertyDescriptor: (target, key) => { const value = typeof key === "string" ? target.getItem(key) : null; return value === null ? undefined : { value, writable: true, enumerable: true, configurable: true }; },
});

const crypto = {
  getRandomValues(into) { const bytes = bytesOf(into); for (let i = 0; i < bytes.length; i += 1) bytes[i] = Math.floor(Math.random() * 256); return into; },
  randomUUID() { const bytes = this.getRandomValues(new Uint8Array(16)); bytes[6] = bytes[6] & 15 | 64; bytes[8] = bytes[8] & 63 | 128; const hex = Array.from(bytes, (one) => one.toString(16).padStart(2, "0")).join(""); return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`; },
  subtle: new Proxy({}, { get: (_, name) => name === "digest" ? async (kind, data) => { const found = native.digest(typeof kind === "string" ? kind : kind.name, bytesOf(data).slice().buffer); return found ?? lack(`crypto.subtle.digest of ${kind}`); } : typeof name === "string" ? () => lack(`crypto.subtle.${name}`) : undefined }),
};

class PerformanceEntry { constructor(name, entryType, startTime, duration, detail = null) { Object.assign(this, { name, entryType, startTime, duration, detail }); } toJSON() { return { ...this }; } }
class PerformanceMark extends PerformanceEntry {}
class PerformanceMeasure extends PerformanceEntry {}
class Performance extends EventTarget {
  _entries = [];
  get timeOrigin() { return clock.origin; }
  get timing() { return new Proxy({}, { get: () => clock.origin }); }
  get navigation() { return { type: 0, redirectCount: 0 }; }
  get memory() { return { usedJSHeapSize: 0, totalJSHeapSize: 0, jsHeapSizeLimit: 0 }; }
  now() { return clock.now - clock.origin; }
  mark(name, options = {}) { const mark = new PerformanceMark(String(name), "mark", options.startTime ?? this.now(), 0, options.detail ?? null); this._entries.push(mark); return mark; }
  measure(name, start, end) { const at = (one, other) => typeof one === "number" ? one : typeof one === "string" ? this.getEntriesByName(one, "mark").at(-1)?.startTime ?? 0 : other; const o = typeof start === "object" && start ? start : { start, end }; const from = at(o.start, 0), to = o.duration !== undefined ? from + o.duration : at(o.end, this.now()); const one = new PerformanceMeasure(String(name), "measure", from, to - from, o.detail ?? null); this._entries.push(one); return one; }
  clearMarks(name) { this._entries = this._entries.filter((one) => one.entryType !== "mark" || (name !== undefined && one.name !== name)); }
  clearMeasures(name) { this._entries = this._entries.filter((one) => one.entryType !== "measure" || (name !== undefined && one.name !== name)); }
  clearResourceTimings() {}
  setResourceTimingBufferSize() {}
  getEntries() { return [...this._entries]; }
  getEntriesByType(type) { return this._entries.filter((one) => one.entryType === type); }
  getEntriesByName(name, type) { return this._entries.filter((one) => one.name === name && (type === undefined || one.entryType === type)); }
  toJSON() { return {}; }
}
class PerformanceObserver { static supportedEntryTypes = ["mark", "measure"]; observe() {} disconnect() {} takeRecords() { return []; } }

// What every browser has and the engine doesn't yet: using one names it, asking whether it is there finds it.
const missing = (name) => ({ [name]: class { constructor() { lack(name); } } })[name];
// The test's app answers requests and keeps no line open, so a socket fails as it does where nobody listens.
const socketing = once(() => {
  class WebSocket extends EventTarget {
    constructor(url) {
      super();
      this.url = String(url);
      this.readyState = 0;
      this.protocol = this.extensions = "";
      this.bufferedAmount = 0;
      this.binaryType = "blob";
      native.gap(`The page opens the WebSocket ${this.url}, which nothing answers in a test.`);
      task(() => this._end());
    }
    _end() {
      if (this.readyState === 3) return;
      this.readyState = 3;
      dispatch(this, trusted("Event", "error"));
      dispatch(this, trusted("CloseEvent", "close", { code: 1006 }));
    }
    send() { if (this.readyState === 0) throw new DOMException("Still in CONNECTING state.", "InvalidStateError"); }
    close() { task(() => this._end()); }
  }
  Object.assign(WebSocket, { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 });
  handlers(WebSocket, ["open", "message", "error", "close"]);
  return tagged({ WebSocket });
});

// Compiles on the page's own thread, so a module is there at the same moment in every run.
function steadyWebAssembly() {
  const wasm = globalThis.WebAssembly;
  if (!wasm) return;
  const compile = (source) => new wasm.Module(source);
  const received = async (source) => {
    const response = await source;
    if (!(response instanceof Response)) throw new TypeError("The source is no Response.");
    if (!response.ok) throw new TypeError("HTTP status code is not ok.");
    if (!/^application\/wasm\s*$/i.test(response.headers.get("content-type") ?? "")) throw new TypeError("Incorrect response MIME type. Expected 'application/wasm'.");
    return compile(await response.arrayBuffer());
  };
  const made = (module, imports) => ({ module, instance: new wasm.Instance(module, imports) });
  Object.assign(wasm, {
    async compile(source) { return compile(source); },
    async instantiate(source, imports) { return source instanceof wasm.Module ? new wasm.Instance(source, imports) : made(compile(source), imports); },
    async compileStreaming(source) { return received(source); },
    async instantiateStreaming(source, imports) { return made(await received(source), imports); },
  });
}
