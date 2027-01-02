// IndexedDB. What a transaction wrote is kept as text for the pages that come after, so it outlives this one as a browser's does.

const indexing = once(() => {
  const open = loop.databases ??= new Map();
  const stored = (what, key, value) => native.records(what, key, value);
  const failed = (message, name) => new DOMException(message, name);

  // ---- Values as text

  // Each object is a part of a list, so one that is there twice, or holds itself, comes back so.
  function written(value) {
    const seen = new Map(), parts = [];
    const put = (one) => {
      if (one === undefined) return ["u"];
      if (typeof one === "bigint") return ["i", String(one)];
      if (typeof one === "number" && (!Number.isFinite(one) || Object.is(one, -0))) return ["n", Object.is(one, -0) ? "-0" : String(one)];
      if (typeof one !== "object" || one === null) return one;
      if (!seen.has(one)) { const at = parts.length; seen.set(one, at); parts.push(null); parts[at] = part(one); }
      return ["o", seen.get(one)];
    };
    const named = (one) => Object.keys(one).map((key) => [key, put(one[key])]);
    const part = (one) => {
      const kind = Object.prototype.toString.call(one).slice(8, -1);
      if (kind === "Array") return ["Array", one.length, named(one)];
      if (kind === "Date") return [kind, put(one.getTime())];
      if (kind === "RegExp") return [kind, one.source, one.flags];
      if (kind === "Map") return [kind, [...one].map(([key, value]) => [put(key), put(value)])];
      if (kind === "Set") return [kind, [...one].map(put)];
      if (kind === "ArrayBuffer") return [kind, native.base64(one)];
      if (ArrayBuffer.isView(one)) return ["View", kind, put(one.buffer), one.byteOffset, kind === "DataView" ? one.byteLength : one.length];
      if (one._bytes !== undefined) return ["File", native.base64(one._bytes.slice().buffer), one.type, one.name, one.lastModified];
      if (kind === "Error") return [kind, one.name, one.message];
      if (kind === "ImageData") return [kind, put(one.data), one.width, one.height];
      return ["Object", named(one)];
    };
    const whole = put(value);
    return JSON.stringify([whole, parts]);
  }
  function read(text) {
    const [whole, parts] = JSON.parse(text), made = [];
    const take = (one) => {
      if (!Array.isArray(one)) return one;
      const [kind, value] = one;
      return kind === "u" ? undefined : kind === "i" ? BigInt(value) : kind === "n" ? Number(value) : made[value] ?? make(value);
    };
    const fill = (one, all) => { for (const [key, value] of all) Object.defineProperty(one, key, { value: take(value), writable: true, enumerable: true, configurable: true }); return one; };
    const bytes = (base) => Uint8Array.from(atob(base), (letter) => letter.charCodeAt(0));
    const make = (at) => {
      const [kind, a, b, c, d] = parts[at], keep = (one) => made[at] = one;
      if (kind === "Array") return fill(keep(new Array(a)), b);
      if (kind === "Date") return keep(new Date(take(a)));
      if (kind === "RegExp") return keep(new RegExp(a, b));
      if (kind === "Map") { const map = keep(new Map()); for (const [key, value] of a) map.set(take(key), take(value)); return map; }
      if (kind === "Set") { const set = keep(new Set()); for (const value of a) set.add(take(value)); return set; }
      if (kind === "ArrayBuffer") return keep(bytes(a).buffer);
      if (kind === "View") return keep(new globalThis[a](take(b), c, d));
      if (kind === "File") return keep(c === undefined || c === null ? new Blob([bytes(a)], { type: b }) : new File([bytes(a)], c, { type: b, lastModified: d }));
      if (kind === "Error") return keep(Object.assign(new ({ EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError }[a] ?? Error)(b)));
      if (kind === "ImageData") return keep(new (drawing().ImageData)(take(a), b, c));
      return fill(keep({}), a);
    };
    return take(whole);
  }

  // ---- Keys

  const kindOf = (key) => typeof key === "number" ? 1 : typeof key === "string" ? 3 : Array.isArray(key) ? 5 : key instanceof Date || Object.prototype.toString.call(key) === "[object Date]" ? 2 : 4;
  // The key a value stands for, or undefined for what can't be one.
  function keyOf(value, above = []) {
    if (typeof value === "number") return Number.isNaN(value) ? undefined : value;
    if (typeof value === "string") return value;
    if (typeof value !== "object" || value === null) return undefined;
    const kind = Object.prototype.toString.call(value);
    if (kind === "[object Date]") return Number.isNaN(value.getTime()) ? undefined : new Date(value.getTime());
    if (kind === "[object ArrayBuffer]") return value.slice(0);
    if (ArrayBuffer.isView(value)) return value.buffer.slice(value.byteOffset, value.byteOffset + value.byteLength);
    if (!Array.isArray(value) || above.includes(value)) return undefined;
    const all = [];
    for (let at = 0; at < value.length; at += 1) { const one = keyOf(value[at], [...above, value]); if (one === undefined) return undefined; all.push(one); }
    return all;
  }
  function valid(value) { const key = keyOf(value); if (key === undefined) throw failed("The parameter is not a valid key.", "DataError"); return key; }
  function compare(a, b) {
    const one = kindOf(a), other = kindOf(b);
    if (one !== other) return one > other ? 1 : -1;
    if (one === 2) return Math.sign(a.getTime() - b.getTime());
    if (one < 4) return a > b ? 1 : a < b ? -1 : 0;
    if (one === 4) { a = new Uint8Array(a); b = new Uint8Array(b); }
    for (let at = 0; at < Math.min(a.length, b.length); at += 1) { const found = one === 4 ? Math.sign(a[at] - b[at]) : compare(a[at], b[at]); if (found) return found; }
    return Math.sign(a.length - b.length);
  }
  const isPath = (path) => typeof path === "string" && (path === "" || path.split(".").every((one) => /^[\p{ID_Start}$_][\p{ID_Continue}$\u200c\u200d]*$/u.test(one)));
  function along(value, path) {
    if (Array.isArray(path)) { const all = path.map((one) => along(value, one)); return all.includes(undefined) ? undefined : all; }
    if (path === "") return value;
    for (const name of path.split(".")) {
      if (value === undefined || value === null) return undefined;
      if (typeof value === "string" ? name !== "length" : !Object.hasOwn(value, name) && !(value._bytes && ["size", "type", "name", "lastModified"].includes(name))) return undefined;
      value = value[name];
    }
    return value;
  }

  class IDBKeyRange {
    constructor(lower, upper, lowerOpen, upperOpen) { for (const [name, value] of Object.entries({ lower, upper, lowerOpen, upperOpen })) Object.defineProperty(this, name, { value, enumerable: true }); }
    includes(value) { const key = valid(value); return this._from(key) && this._until(key); }
    _from(key) { if (this.lower === undefined) return true; const at = compare(key, this.lower); return at > 0 || at === 0 && !this.lowerOpen; }
    _until(key) { if (this.upper === undefined) return true; const at = compare(key, this.upper); return at < 0 || at === 0 && !this.upperOpen; }
    static only(value) { const key = valid(value); return new IDBKeyRange(key, key, false, false); }
    static lowerBound(value, isOpen = false) { return new IDBKeyRange(valid(value), undefined, !!isOpen, true); }
    static upperBound(value, isOpen = false) { return new IDBKeyRange(undefined, valid(value), true, !!isOpen); }
    static bound(from, to, isLowerOpen = false, isUpperOpen = false) {
      const lower = valid(from), upper = valid(to), at = compare(lower, upper);
      if (at > 0 || at === 0 && (isLowerOpen || isUpperOpen)) throw failed("The lower key is greater than the upper key.", "DataError");
      return new IDBKeyRange(lower, upper, !!isLowerOpen, !!isUpperOpen);
    }
  }
  const ALL = new IDBKeyRange(undefined, undefined, true, true);
  const rangeOf = (query, isNeeded) => { if (query instanceof IDBKeyRange) return query; if (query === undefined || query === null) { if (isNeeded) throw failed("No key or key range specified.", "DataError"); return ALL; } return IDBKeyRange.only(query); };

  // ---- What a database holds. Entries are in the order of their keys: a store's as [key, text], an index's as [key, the store's key].

  function placeOf(entries, holds) { let low = 0, high = entries.length; while (low < high) { const middle = low + high >> 1; if (holds(entries[middle])) low = middle + 1; else high = middle; } return low; }
  const before = (key) => (entry) => compare(entry[0], key) < 0;
  const beforeBoth = (key, primary) => (entry) => { const at = compare(entry[0], key); return at < 0 || at === 0 && compare(entry[1], primary) < 0; };
  const within = (entries, range) => entries.slice(placeOf(entries, (entry) => !range._from(entry[0])), placeOf(entries, (entry) => range._until(entry[0])));
  function keysOf(index, value) {
    let found;
    try { found = along(value, index.path); } catch { return []; }
    if (index.isMany && Array.isArray(found) && !Array.isArray(index.path)) { const all = []; for (const one of found) { const key = keyOf(one); if (key !== undefined && !all.some((other) => !compare(other, key))) all.push(key); } return all; }
    const key = keyOf(found);
    return key === undefined ? [] : [key];
  }
  const indexOfAll = (store, index) => { index.entries = []; for (const [key, text] of store.entries) for (const one of keysOf(index, read(text))) index.entries.push([one, key]); index.entries.sort((a, b) => compare(a[0], b[0]) || compare(a[1], b[1])); };

  const nameOf = (...parts) => JSON.stringify(parts);
  // Runs something in the page that it belongs to.
  const later = (owner, run) => loop.tasks.push({ world: owner, order: loop.order += 1, run });
  const originOf = () => world.origin ?? location.origin;
  function load(name) {
    const id = `${originOf()} ${name}`;
    if (open.has(id)) return open.get(id);
    const raw = { id, name, version: 0, stores: new Map(), connections: new Set(), transactions: [], waiting: [] }, kept = stored("get", nameOf(name));
    if (kept) {
      const { version, stores } = JSON.parse(kept);
      raw.version = version;
      for (const one of stores) raw.stores.set(one.name, { ...one, entries: [], indexes: new Map(one.indexes.map((index) => [index.name, { ...index, entries: [] }])) });
      for (const key of stored("keys")) { const [from, store, place] = JSON.parse(key); if (from === name && store !== undefined) raw.stores.get(store)?.entries.push([read(place), stored("get", key)]); }
      for (const store of raw.stores.values()) { store.entries.sort((a, b) => compare(a[0], b[0])); for (const index of store.indexes.values()) indexOfAll(store, index); }
    }
    open.set(id, raw);
    return raw;
  }
  const shapeOf = (raw) => JSON.stringify({ version: raw.version, stores: [...raw.stores.values()].map(({ name, path, isAuto, next, indexes }) => ({ name, path, isAuto, next, indexes: [...indexes.values()].map(({ name, path, isUnique, isMany }) => ({ name, path, isUnique, isMany })) })) });
  function forget(name) { for (const key of stored("keys")) if (JSON.parse(key)[0] === name) stored("remove", key); }

  // ---- Requests and transactions

  class IDBRequest extends EventTarget {
    constructor(source, transaction) { super(); this._source = source; this._above = this._transaction = transaction; this._state = "pending"; }
    get result() { if (this._state === "pending") throw failed("The request has not finished.", "InvalidStateError"); return this._result; }
    get error() { if (this._state === "pending") throw failed("The request has not finished.", "InvalidStateError"); return this._error ?? null; }
    get source() { return this._source ?? null; }
    get transaction() { return this._transaction ?? null; }
    get readyState() { return this._state; }
    _end(result, error) { this._state = "done"; this._result = result; this._error = error; }
  }
  handlers(IDBRequest, ["success", "error"]);
  class IDBOpenDBRequest extends IDBRequest {}
  handlers(IDBOpenDBRequest, ["blocked", "upgradeneeded"]);
  class IDBVersionChangeEvent extends events.Event {
    constructor(type, { oldVersion = 0, newVersion = null, ...rest } = {}) { super(type, rest); Object.defineProperties(this, { oldVersion: { value: oldVersion, enumerable: true }, newVersion: { value: newVersion, enumerable: true } }); }
  }
  const changed = (type, oldVersion, newVersion) => { const event = new IDBVersionChangeEvent(type, { oldVersion, newVersion }); event._trusted = true; return event; };
  class DOMStringList {
    constructor(all) { all.forEach((one, at) => { this[at] = one; }); Object.defineProperty(this, "length", { value: all.length }); }
    item(at) { return this[at] ?? null; }
    contains(one) { return [...this].includes(String(one)); }
    *[Symbol.iterator]() { for (let at = 0; at < this.length; at += 1) yield this[at]; }
  }
  const names = (all) => new DOMStringList([...all].sort());

  class IDBTransaction extends EventTarget {
    constructor(database, scope, mode, durability = "default") {
      super();
      Object.assign(this, { _database: database, _above: database, _raw: database._raw, _scope: scope, _mode: mode, _durability: durability, _requests: [], _undo: [], _dirty: new Set(), _stores: new Map(), _isActive: true, _isDone: false, _error: null });
      this._raw.transactions.push(this);
      task(() => this._step());
    }
    get db() { return this._database; }
    get mode() { return this._mode; }
    get durability() { return this._durability; }
    get error() { return this._error; }
    get objectStoreNames() { return names(this._mode === "versionchange" ? this._raw.stores.keys() : this._scope); }
    objectStore(name) {
      if (this._isDone) throw failed("The transaction has finished.", "InvalidStateError");
      name = String(name);
      const store = (this._mode === "versionchange" || this._scope.includes(name)) && this._raw.stores.get(name);
      if (!store) throw failed("The specified object store was not found.", "NotFoundError");
      if (!this._stores.has(store)) this._stores.set(store, new IDBObjectStore(this, store));
      return this._stores.get(store);
    }
    commit() { this._need(); this._isActive = false; this._isCommitted = true; }
    abort() { if (this._isDone) throw failed("The transaction has finished.", "InvalidStateError"); this._abort(null); }
    _need() { if (this._isDone || this._isCommitted) throw failed("The transaction has finished.", "TransactionInactiveError"); if (!this._isActive) throw failed("The transaction is not active.", "TransactionInactiveError"); }
    _change() { this._need(); if (this._mode === "readonly") throw failed("The transaction is read-only.", "ReadOnlyError"); }
    _ask(source, run, request = new IDBRequest(source, this)) { request._state = "pending"; this._requests.push([request, run]); return request; }
    // One that writes waits for those before it that use the same stores, and so do those after it.
    _canStart() { for (const one of this._raw.transactions) { if (one === this) return true; if ((one._mode !== "readonly" || this._mode !== "readonly") && one._scope.some((name) => this._scope.includes(name))) return false; } return true; }
    _step() {
      if (this._isDone) return;
      this._isActive = false;
      if (!this._canStart()) { this._isWaiting = true; return; }
      const next = this._requests.shift();
      if (!next) return this._finish();
      const [request, run] = next;
      let error = null;
      try { request._end(run(), null); } catch (thrown) { error = thrown instanceof DOMException ? thrown : failed(String(thrown), "UnknownError"); request._end(undefined, error); }
      this._isActive = true;
      const isLeft = dispatch(request, error ? trusted("Event", "error", { bubbles: true, cancelable: true }) : trusted("Event", "success"));
      if (error && isLeft && !this._isDone) return this._abort(error);
      task(() => this._step());
    }
    _finish() {
      if (this._dirty.size || this._mode === "versionchange") this._keep();
      this._isDone = true;
      dispatch(this, trusted("Event", "complete"));
      this._leave();
    }
    _keep() {
      const { _raw: raw } = this;
      for (const [store, all] of this._changes()) for (const [name, key] of all) { const at = placeOf(store.entries, before(key)), entry = store.entries[at]; if (raw.stores.get(store.name) === store && entry && !compare(entry[0], key)) stored("set", name, entry[1]); else stored("remove", name); }
      stored("set", nameOf(raw.name), shapeOf(raw));
    }
    _changes() { const all = new Map(); for (const [store, key] of this._dirty) { if (!all.has(store)) all.set(store, new Map()); all.get(store).set(nameOf(this._raw.name, store.name, written(key)), key); } return all; }
    _abort(error) {
      this._isDone = true;
      this._isActive = false;
      this._error = error;
      this._isUndone = true;
      for (const undo of this._undo.reverse()) undo();
      const left = this._requests.splice(0);
      task(() => {
        for (const [request] of left) { request._end(undefined, failed("The transaction was aborted, so the request cannot be fulfilled.", "AbortError")); dispatch(request, trusted("Event", "error", { bubbles: true, cancelable: true })); }
        dispatch(this, trusted("Event", "abort", { bubbles: true }));
        this._leave();
      });
    }
    _leave() {
      const all = this._raw.transactions;
      all.splice(all.indexOf(this), 1);
      for (const one of all) if (one._isWaiting && one._canStart()) { one._isWaiting = false; later(one._database._world, () => one._step()); }
      this._after?.();
      settle(this._raw);
    }
  }
  handlers(IDBTransaction, ["complete", "abort", "error"]);

  // ---- Stores, indexes and cursors

  // Both read in the same way, a store by its own keys and an index by others.
  const reading = {
    _read(run) { this._check(); this.transaction._need(); return this.transaction._ask(this, run); },
    get(query) { const range = rangeOf(query, true); return this._read(() => { const [entry] = within(this._raw.entries, range); return entry && this._value(entry); }); },
    getKey(query) { const range = rangeOf(query, true); return this._read(() => { const [entry] = within(this._raw.entries, range); return entry && structuredClone(this._primary(entry)); }); },
    getAll(query, count) { return this._many(query, count, (entry) => this._value(entry)); },
    getAllKeys(query, count) { return this._many(query, count, (entry) => structuredClone(this._primary(entry))); },
    getAllRecords(options = {}) { return this._many(options, undefined, (entry) => Object.assign(Object.create(IDBRecord.prototype), { key: structuredClone(entry[0]), primaryKey: structuredClone(this._primary(entry)), value: this._value(entry) })); },
    _many(query, count, give) {
      let direction = "next";
      if (typeof query === "object" && query !== null && !(query instanceof IDBKeyRange) && Object.getPrototypeOf(query) === Object.prototype) ({ query, count, direction = "next" } = query);
      const range = rangeOf(query, false);
      return this._read(() => { let found = within(this._raw.entries, range); if (direction.endsWith("unique")) found = found.filter((entry, at) => !at || compare(found[at - 1][0], entry[0])); if (direction.startsWith("prev")) found.reverse(); return (count ? found.slice(0, count) : found).map(give); });
    },
    count(query) { const range = rangeOf(query, false); return this._read(() => within(this._raw.entries, range).length); },
    openCursor(query, direction = "next") { return this._cursor(query, direction, IDBCursorWithValue); },
    openKeyCursor(query, direction = "next") { return this._cursor(query, direction, IDBCursor); },
    _cursor(query, direction, type) {
      if (!["next", "nextunique", "prev", "prevunique"].includes(direction)) throw new TypeError(`The provided value '${direction}' is not a valid enum value of type IDBCursorDirection.`);
      const range = rangeOf(query, false), cursor = Object.assign(Object.create(type.prototype), { _source: this, _direction: direction, _range: range, _at: null });
      const request = this._read(() => cursor._go(null, null, 1));
      cursor._request = request;
      return request;
    },
  };
  const mixed = (type) => { for (const [name, one] of Object.entries(Object.getOwnPropertyDescriptors(reading))) Object.defineProperty(type.prototype, name, { ...one, enumerable: name[0] !== "_" }); };
  class IDBObjectStore {
    constructor(transaction, raw) { Object.defineProperties(this, { transaction: { value: transaction, enumerable: true }, _raw: { value: raw }, _indexes: { value: new Map() } }); }
    _check() { if (this._isGone) throw failed("The object store has been deleted.", "InvalidStateError"); }
    _primary(entry) { return entry[0]; }
    _value(entry) { return read(entry[1]); }
    get name() { return this._raw.name; }
    set name(name) { this._upgrade(); const { stores } = this.transaction._raw, old = this._raw.name; name = String(name); if (name === old) return; if (stores.has(name)) throw failed(`An object store with the specified name already exists.`, "ConstraintError"); const all = [...stores.values()]; for (const [key] of this._raw.entries) stored("remove", nameOf(this.transaction._raw.name, old, written(key))); stores.clear(); this._raw.name = name; for (const one of all) stores.set(one.name, one); for (const [key] of this._raw.entries) this.transaction._dirty.add([this._raw, key]); }
    get keyPath() { return this._raw.path; }
    get autoIncrement() { return this._raw.isAuto; }
    get indexNames() { return names(this._raw.indexes.keys()); }
    _upgrade() { if (this.transaction._mode !== "versionchange") throw failed("The database is not running a version change transaction.", "InvalidStateError"); this._check(); this.transaction._need(); }
    add(value, key) { return this._write(value, key, true); }
    put(value, key) { return this._write(value, key, false); }
    _write(value, given, isNew, keep) {
      this._check();
      this.transaction._change();
      const { _raw: store, transaction } = this;
      if (store.path !== null && given !== undefined) throw failed("The object store uses in-line keys and the key parameter was provided.", "DataError");
      if (store.path === null && !store.isAuto && given === undefined) throw failed("The object store uses out-of-line keys and has no key generator and the key parameter was not provided.", "DataError");
      let key = given === undefined ? undefined : valid(given);
      const copy = structuredClone(value);
      if (store.path !== null) {
        const found = along(copy, store.path);
        if (found !== undefined) { key = keyOf(found); if (key === undefined) throw failed("Evaluating the object store's key path yielded a value that is not a valid key.", "DataError"); }
        else if (!store.isAuto) throw failed("Evaluating the object store's key path did not yield a value.", "DataError");
        else { let at = copy; for (const name of store.path.split(".").slice(0, -1)) { if (typeof at === "object" && at !== null) at = Object.hasOwn(at, name) ? at[name] : {}; } if (typeof at !== "object" || at === null) throw failed("A generated key could not be inserted into the value.", "DataError"); }
      }
      return transaction._ask(keep ?? this, () => {
        if (store.isAuto) {
          const old = store.next;
          if (key === undefined) {
            if (old > 2 ** 53) throw failed("Maximum key generator value reached.", "ConstraintError");
            key = old;
            if (store.path !== null) { const path = store.path.split("."); let at = copy; for (const name of path.slice(0, -1)) at = at[name] ??= {}; at[path.at(-1)] = key; }
            store.next = old + 1;
          } else if (typeof key === "number" && key >= old) store.next = Math.min(Math.floor(key) + 1, 2 ** 53 + 2);
          transaction._undo.push(() => { store.next = old; });
        }
        const at = placeOf(store.entries, before(key)), old = store.entries[at], isThere = old && !compare(old[0], key);
        if (isNew && isThere) throw failed("Key already exists in the object store.", "ConstraintError");
        for (const index of store.indexes.values()) if (index.isUnique) for (const one of keysOf(index, copy)) { const other = index.entries[placeOf(index.entries, before(one))]; if (other && !compare(other[0], one) && compare(other[1], key)) throw failed(`Unable to add key to index '${index.name}': at least one key does not satisfy the uniqueness requirements.`, "ConstraintError"); }
        if (isThere) erase(transaction, store, key);
        insertEntry(transaction, store, key, written(copy), copy);
        return structuredClone(key);
      });
    }
    delete(query) { this._check(); this.transaction._change(); const range = rangeOf(query, true); return this.transaction._ask(this, () => { for (const [key] of within(this._raw.entries, range)) erase(this.transaction, this._raw, key); }); }
    clear() { this._check(); this.transaction._change(); return this.transaction._ask(this, () => { for (const [key] of [...this._raw.entries]) erase(this.transaction, this._raw, key); }); }
    createIndex(name, path, { unique = false, multiEntry = false } = {}) {
      this._upgrade();
      name = String(name);
      const { _raw: store, transaction } = this;
      if (store.indexes.has(name)) throw failed("An index with the specified name already exists.", "ConstraintError");
      path = Array.isArray(path) ? path.map(String) : String(path);
      if (!(Array.isArray(path) ? path.length && path.every(isPath) : isPath(path))) throw failed("The keyPath argument contains an invalid key path.", "SyntaxError");
      if (Array.isArray(path) && multiEntry) throw failed("The keyPath argument was an array and the multiEntry option is true.", "InvalidAccessError");
      const index = { name, path, isUnique: !!unique, isMany: !!multiEntry, entries: [] };
      store.indexes.set(name, index);
      transaction._undo.push(() => store.indexes.delete(name));
      indexOfAll(store, index);
      if (unique && index.entries.some((entry, at) => at && !compare(index.entries[at - 1][0], entry[0]))) task(() => { if (!transaction._isDone) transaction._abort(failed(`Unable to add key to index '${name}': at least one key does not satisfy the uniqueness requirements.`, "ConstraintError")); });
      return this.index(name);
    }
    deleteIndex(name) { this._upgrade(); const { indexes } = this._raw, index = indexes.get(String(name)); if (!index) throw failed("The specified index was not found.", "NotFoundError"); indexes.delete(index.name); this.transaction._undo.push(() => indexes.set(index.name, index)); }
    index(name) {
      if (this._isGone || this.transaction._isDone) throw failed(this._isGone ? "The object store has been deleted." : "The transaction has finished.", "InvalidStateError");
      const index = this._raw.indexes.get(String(name));
      if (!index) throw failed("The specified index was not found.", "NotFoundError");
      if (!this._indexes.has(index)) this._indexes.set(index, new IDBIndex(this, index));
      return this._indexes.get(index);
    }
  }
  mixed(IDBObjectStore);
  function erase(transaction, store, key) {
    const at = placeOf(store.entries, before(key)), entry = store.entries[at];
    if (!entry || compare(entry[0], key)) return;
    store.entries.splice(at, 1);
    const gone = [];
    for (const index of store.indexes.values()) { const kept = index.entries.filter((one) => compare(one[1], key)); gone.push([index, index.entries]); index.entries = kept; }
    transaction._dirty.add([store, key]);
    transaction._undo.push(() => { store.entries.splice(placeOf(store.entries, before(key)), 0, entry); for (const [index, entries] of gone) index.entries = entries; });
  }
  function insertEntry(transaction, store, key, text, value) {
    store.entries.splice(placeOf(store.entries, before(key)), 0, [key, text]);
    const all = [];
    for (const index of store.indexes.values()) for (const one of keysOf(index, value)) { const entry = [one, key]; index.entries.splice(placeOf(index.entries, beforeBoth(one, key)), 0, entry); all.push([index, entry]); }
    transaction._dirty.add([store, key]);
    transaction._undo.push(() => { store.entries.splice(placeOf(store.entries, before(key)), 1); for (const [index, entry] of all) { const at = index.entries.indexOf(entry); if (at >= 0) index.entries.splice(at, 1); } });
  }
  class IDBIndex {
    constructor(store, raw) { Object.defineProperties(this, { objectStore: { value: store, enumerable: true }, _raw: { value: raw } }); }
    get transaction() { return this.objectStore.transaction; }
    _check() { this.objectStore._check(); if (!this.objectStore._raw.indexes.has(this._raw.name)) throw failed("The index has been deleted.", "InvalidStateError"); }
    _primary(entry) { return entry[1]; }
    _value(entry) { const { entries } = this.objectStore._raw; return read(entries[placeOf(entries, before(entry[1]))][1]); }
    get name() { return this._raw.name; }
    get keyPath() { return this._raw.path; }
    get unique() { return this._raw.isUnique; }
    get multiEntry() { return this._raw.isMany; }
  }
  mixed(IDBIndex);
  class IDBRecord {}
  class IDBCursor {
    get source() { return this._source; }
    get direction() { return this._direction; }
    get request() { return this._request; }
    get key() { return this._key; }
    get primaryKey() { return this._place; }
    // Goes on to the next entry that lies after the one before, at or after the key and the store's key that are asked for.
    _go(key, primary, count) {
      const isBack = this._direction.startsWith("prev"), isOnce = this._direction.endsWith("unique"), sign = isBack ? -1 : 1, { _source: source } = this;
      let all = within(source._raw.entries, this._range);
      if (isBack) all.reverse();
      if (isOnce) { const kept = []; for (const entry of isBack ? all.reverse() : all) if (!kept.length || compare(kept.at(-1)[0], entry[0])) kept.push(entry); all = isBack ? kept.reverse() : kept; }
      const after = (entry) => {
        if (this._at) { const at = compare(entry[0], this._at[0]) * sign; if (at < 0 || at === 0 && (isOnce || compare(source._primary(entry), source._primary(this._at)) * sign <= 0)) return false; }
        if (key === null) return true;
        const at = compare(entry[0], key) * sign;
        return at > 0 || at === 0 && (primary === null || compare(source._primary(entry), primary) * sign >= 0);
      };
      const found = all.filter(after)[count - 1];
      this._isReady = !!found;
      if (!found) { this._key = this._place = this._shown = undefined; return null; }
      this._at = found;
      this._key = structuredClone(found[0]);
      this._place = structuredClone(source._primary(found));
      if (this instanceof IDBCursorWithValue) this._shown = source._value(found);
      return this;
    }
    _next(key, primary, count) {
      const { transaction } = this._source;
      transaction._need();
      this._source._check();
      if (!this._isReady) throw failed("The cursor is being iterated or has iterated past its end.", "InvalidStateError");
      this._isReady = false;
      transaction._ask(this._source, () => this._go(key, primary, count), this._request);
    }
    advance(count) { if (!(count > 0)) throw new TypeError("A count argument with value 0 (zero) was supplied, must be greater than 0."); this._next(null, null, Math.trunc(count)); }
    continue(key) { if (key !== undefined) { key = valid(key); const at = compare(key, this._key) * (this._direction.startsWith("prev") ? -1 : 1); if (at <= 0) throw failed(`The parameter is ${this._direction.startsWith("prev") ? "greater than or equal to" : "less than or equal to"} this cursor's position.`, "DataError"); } this._next(key ?? null, null, 1); }
    continuePrimaryKey(key, primary) { if (!(this._source instanceof IDBIndex) || this._direction.endsWith("unique")) throw failed("The cursor's source is not an index or its direction skips entries.", "InvalidAccessError"); this._next(valid(key), valid(primary), 1); }
    get _store() { return this._source.objectStore ?? this._source; }
    update(value) {
      this._source.transaction._change();
      if (!this._isReady || !(this instanceof IDBCursorWithValue)) throw failed("The cursor is being iterated or has iterated past its end.", "InvalidStateError");
      const store = this._store, { path } = store._raw;
      if (path !== null) { const key = keyOf(along(structuredClone(value), path)); if (key === undefined || compare(key, this._place)) throw failed("The effective object store of this cursor uses in-line keys and evaluating the key path of the value parameter results in a different value than the cursor's effective key.", "DataError"); return store._write(value, undefined, false, this); }
      return store._write(value, this._place, false, this);
    }
    delete() { this._source.transaction._change(); if (!this._isReady || !(this instanceof IDBCursorWithValue)) throw failed("The cursor is being iterated or has iterated past its end.", "InvalidStateError"); const place = this._place, store = this._store; return this._source.transaction._ask(this, () => erase(store.transaction, store._raw, place)); }
  }
  class IDBCursorWithValue extends IDBCursor { get value() { return this._shown; } }

  // ---- Databases

  class IDBDatabase extends EventTarget {
    constructor(raw) { super(); Object.defineProperty(this, "_raw", { value: raw }); this._world = world; raw.connections.add(this); }
    get name() { return this._raw.name; }
    get version() { return this._version ?? this._raw.version; }
    get objectStoreNames() { return names(this._raw.stores.keys()); }
    transaction(scope, mode = "readonly", options = {}) {
      if (this._isClosed) throw failed("The database connection is closing.", "InvalidStateError");
      if (this._raw.transactions.some((one) => one._mode === "versionchange")) throw failed("A version change transaction is running.", "InvalidStateError");
      const all = [...new Set(typeof scope === "string" ? [scope] : [...scope].map(String))];
      if (all.some((name) => !this._raw.stores.has(name))) throw failed("One of the specified object stores was not found.", "NotFoundError");
      if (!all.length) throw failed("The storeNames parameter was empty.", "InvalidAccessError");
      if (mode !== "readonly" && mode !== "readwrite") throw new TypeError(`The mode provided ('${mode}') is not one of 'readonly' or 'readwrite'.`);
      return new IDBTransaction(this, all, mode, options.durability);
    }
    close() { this._isClosed = true; settle(this._raw); }
    _upgrade() { const now = this._raw.transactions.find((one) => one._mode === "versionchange" && one._database === this); if (!now) throw failed("The database is not running a version change transaction.", "InvalidStateError"); now._need(); return now; }
    createObjectStore(name, { keyPath = null, autoIncrement = false } = {}) {
      const transaction = this._upgrade(), { stores } = this._raw;
      name = String(name);
      const path = keyPath === null || keyPath === undefined ? null : Array.isArray(keyPath) ? keyPath.map(String) : String(keyPath);
      if (path !== null && !(Array.isArray(path) ? path.length && path.every(isPath) : isPath(path))) throw failed("The keyPath option is not a valid key path.", "SyntaxError");
      if (stores.has(name)) throw failed("An object store with the specified name already exists.", "ConstraintError");
      if (autoIncrement && (path === "" || Array.isArray(path))) throw failed("The autoIncrement option was set but the keyPath option was empty or an array.", "InvalidAccessError");
      stores.set(name, { name, path, isAuto: !!autoIncrement, next: 1, entries: [], indexes: new Map() });
      transaction._undo.push(() => stores.delete(name));
      return transaction.objectStore(name);
    }
    deleteObjectStore(name) {
      const transaction = this._upgrade(), { stores } = this._raw, store = stores.get(String(name));
      if (!store) throw failed("The specified object store was not found.", "NotFoundError");
      for (const [key] of store.entries) transaction._dirty.add([store, key]);
      const shown = transaction._stores.get(store);
      if (shown) shown._isGone = true;
      stores.delete(store.name);
      transaction._undo.push(() => stores.set(store.name, store));
    }
  }
  handlers(IDBDatabase, ["abort", "close", "error", "versionchange"]);

  // Goes on with what waits for a database: to be opened, changed or deleted, one after the other.
  function settle(raw) {
    for (const one of raw.connections) if (isGone(one._world) || one._isClosed && !raw.transactions.some((other) => other._database === one)) raw.connections.delete(one);
    if (raw.isBusy) return raw.look?.();
    raw.waiting = raw.waiting.filter((one) => !isGone(one.world));
    const next = raw.waiting.shift();
    if (!next) return;
    raw.isBusy = true;
    later(next.world, () => next.run(() => { raw.isBusy = false; settle(raw); }));
  }
  const isGone = (one) => one.gone || one.leaving;
  // Asks the other connections to close, and goes on when they are.
  function alone(raw, request, version, run) {
    const rest = () => [...raw.connections].filter((one) => !one._isClosed);
    for (const one of rest()) later(one._world, () => { if (!one._isClosed) dispatch(one, changed("versionchange", raw.version, version)); });
    task(() => {
      if (rest().length) dispatch(request, changed("blocked", raw.version, version));
      raw.look = () => { if (!raw.connections.size) { raw.look = null; run(); } };
      settle(raw);
    });
  }
  function succeed(request, result) { request._end(result, null); dispatch(request, trusted("Event", "success")); }
  function fail(request, error) { request._end(undefined, error); dispatch(request, trusted("Event", "error", { bubbles: true, cancelable: true })); }
  class IDBFactory {
    open(name, version) {
      if (version !== undefined) { version = Math.trunc(Number(version)); if (!(version >= 1)) throw new TypeError("The version provided must not be 0."); }
      if (originOf() === "null") throw failed("access to the Indexed Database API is denied in this context.", "SecurityError");
      const request = new IDBOpenDBRequest(null, null), raw = load(String(name));
      raw.waiting.push({ world, run: (over) => {
        const wanted = version ?? (raw.version || 1);
        if (wanted < raw.version) { fail(request, failed(`The requested version (${wanted}) is less than the existing version (${raw.version}).`, "VersionError")); return over(); }
        if (wanted === raw.version) { const made = new IDBDatabase(raw); succeed(request, made); return over(); }
        alone(raw, request, wanted, () => {
          const old = raw.version, database = new IDBDatabase(raw), transaction = new IDBTransaction(database, [...raw.stores.keys()], "versionchange");
          raw.version = wanted;
          transaction._undo.push(() => { raw.version = old; database._version = old; });
          request._end(database, null);
          request._transaction = request._above = transaction;
          transaction._after = () => {
            request._transaction = request._above = null;
            if (transaction._isUndone) { database._isClosed = true; raw.connections.delete(database); fail(request, failed("Version change transaction was aborted in upgradeneeded event handler.", "AbortError")); }
            else if (database._isClosed) fail(request, failed("The connection was closed.", "AbortError"));
            else succeed(request, database);
            over();
          };
          // The handlers place their requests before the transaction takes its first step.
          dispatch(request, changed("upgradeneeded", old, wanted));
        });
      } });
      task(() => settle(raw));
      return request;
    }
    deleteDatabase(name) {
      const request = new IDBOpenDBRequest(null, null), raw = load(String(name));
      raw.waiting.push({ world, run: (over) => alone(raw, request, null, () => { const old = raw.version; raw.version = 0; raw.stores.clear(); forget(raw.name); request._end(undefined, null); dispatch(request, changed("success", old, null)); over(); }) });
      task(() => settle(raw));
      return request;
    }
    async databases() { const all = []; for (const key of stored("keys")) { const [name, store] = JSON.parse(key); if (store === undefined) all.push({ name, version: JSON.parse(stored("get", key)).version }); } return all; }
    cmp(a, b) { return compare(valid(a), valid(b)); }
  }
  return titled({ DOMStringList, IDBFactory, IDBDatabase, IDBTransaction, IDBObjectStore, IDBIndex, IDBCursor, IDBCursorWithValue, IDBKeyRange, IDBRequest, IDBOpenDBRequest, IDBVersionChangeEvent, IDBRecord, indexedDB: new IDBFactory() });
});
