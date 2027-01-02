// What is selected, where the caret goes, and what typing does to a field or to an editable element.

const sizeOf = (node) => node instanceof CharacterData ? node.length : node.childNodes.length;
const indexOf = (node) => [...node.parentNode.childNodes].indexOf(node);
const WHOLE = /^(img|br|hr|input|button|select|textarea|video|audio|canvas|svg|iframe|object|embed|progress|meter)$/;

// ---- Ranges, which follow the tree as it changes

let followed = [];
const followRange = (range) => {
  if (followed.length > 200) { const held = followed.filter((one) => one.deref()); followed = held.length > 150 ? held.slice(-100) : held; }
  followed.push(new WeakRef(range));
  return range;
};
function eachEnd(change) {
  for (const one of followed) {
    const range = one.deref();
    if (!range) continue;
    const start = change(range.startContainer, range.startOffset), end = change(range.endContainer, range.endOffset);
    if (start) [range.startContainer, range.startOffset] = start;
    if (end) [range.endContainer, range.endOffset] = end;
  }
}
// The tree calls these before it changes.
function beforeInsert(parent, count, before) {
  let index = -1;
  eachEnd((node, offset) => {
    if (node !== parent) return null;
    if (index < 0) index = before ? indexOf(before) : parent.childNodes.length;
    return offset > index ? [node, offset + count] : null;
  });
}
function beforeRemove(parent, child) {
  let index = -1;
  const at = () => index < 0 ? index = indexOf(child) : index;
  eachEnd((node, offset) => node === child || node !== parent && child.firstChild && child.contains(node) ? [parent, at()] : node === parent && offset > at() ? [parent, offset - 1] : null);
}
const beforeText = (text, from, gone, added) => eachEnd((node, offset) => node !== text || offset <= from ? null : [node, offset <= from + gone ? from : offset + added - gone]);

class Range {
  constructor() { this.startContainer = this.endContainer = document; this.startOffset = this.endOffset = 0; followRange(this); }
  get collapsed() { return this.startContainer === this.endContainer && this.startOffset === this.endOffset; }
  get commonAncestorContainer() { let node = this.startContainer; while (node && !node.contains(this.endContainer)) node = node.parentNode; return node; }
  _check(node, offset) { if (node?._i === undefined) throw new TypeError("The place is in no Node"); if (offset < 0 || offset > sizeOf(node)) throw new DOMException(`The offset ${offset} is larger than the node's length (${sizeOf(node)}).`, "IndexSizeError"); }
  setStart(node, offset) { this._check(node, offset); this.startContainer = node; this.startOffset = offset; if (rootOf(node) !== rootOf(this.endContainer) || this._order(node, offset, this.endContainer, this.endOffset) > 0) { this.endContainer = node; this.endOffset = offset; } }
  setEnd(node, offset) { this._check(node, offset); this.endContainer = node; this.endOffset = offset; if (rootOf(node) !== rootOf(this.startContainer) || this._order(this.startContainer, this.startOffset, node, offset) > 0) { this.startContainer = node; this.startOffset = offset; } }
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
  isPointInRange(node, offset) { return rootOf(node) === rootOf(this.startContainer) && this.comparePoint(node, offset) === 0; }
  intersectsNode(node) { const parent = node.parentNode; if (!parent) return true; const index = indexOf(node); return this._order(parent, index, this.endContainer, this.endOffset) < 0 && this._order(parent, index + 1, this.startContainer, this.startOffset) > 0; }
  toString() { const out = []; const walk = (node) => { if (node instanceof Text) { if (this.intersectsNode(node)) out.push(node.data.slice(node === this.startContainer ? this.startOffset : 0, node === this.endContainer ? this.endOffset : undefined)); } else for (const child of node.childNodes) walk(child); }; walk(this.commonAncestorContainer); return out.join(""); }
  // Gives what lies inside, or a copy of it. An element that is only partly inside is copied for its part.
  _take(isCopy) {
    const fragment = document.createDocumentFragment(), { startContainer: a, startOffset: i, endContainer: b, endOffset: j } = this;
    if (this.collapsed) return fragment;
    const cut = (node, from, to) => { const copy = node.cloneNode(false); copy.data = node.data.slice(from, to); fragment.appendChild(copy); if (!isCopy) node._replace(from, to - from, ""); };
    if (a === b && a instanceof CharacterData) { cut(a, i, j); return fragment; }
    const common = this.commonAncestorContainer, childOf = (node) => { while (node.parentNode !== common) node = node.parentNode; return node; };
    const first = a.contains(b) ? null : childOf(a), last = b.contains(a) ? null : childOf(b);
    const whole = [...common.childNodes].slice(first ? indexOf(first) + 1 : i, last ? indexOf(last) : j);
    let holder = a, place = i;
    if (!a.contains(b)) { let node = a; while (!node.parentNode.contains(b)) node = node.parentNode; holder = node.parentNode; place = indexOf(node) + 1; }
    const part = (node, from, offset, to, end) => {
      if (node instanceof CharacterData) { cut(node, offset, end); return; }
      const copy = node.cloneNode(false), inner = new Range();
      [inner.startContainer, inner.startOffset, inner.endContainer, inner.endOffset] = [from, offset, to, end];
      fragment.appendChild(copy).appendChild(inner._take(isCopy));
    };
    if (first) part(first, a, i, first, sizeOf(first));
    for (const node of whole) fragment.appendChild(isCopy ? node.cloneNode(true) : node);
    if (last) part(last, last, 0, b, j);
    if (!isCopy) { this.setStart(holder, Math.min(place, sizeOf(holder))); this.collapse(true); }
    return fragment;
  }
  cloneContents() { return this._take(true); }
  extractContents() { return this._take(false); }
  deleteContents() { this._take(false); }
  insertNode(node) {
    const { startContainer: into, startOffset: offset, collapsed } = this;
    const before = into instanceof Text ? into.splitText(offset) : into.childNodes[offset] ?? null, holder = before?.parentNode ?? into;
    const last = node.nodeType === 11 ? node.lastChild : node;
    holder.insertBefore(node, before === node ? node.nextSibling : before);
    if (collapsed && last) this.setEnd(holder, indexOf(last) + 1);
  }
  surroundContents(node) { const inside = this.extractContents(); this.insertNode(node); node.replaceChildren(inside); this.selectNode(node); }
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
  _isBack = false;
  get rangeCount() { return this._range ? 1 : 0; }
  get anchorNode() { return this._ends()?.[0] ?? null; }
  get anchorOffset() { return this._ends()?.[1] ?? 0; }
  get focusNode() { return this._ends()?.[2] ?? null; }
  get focusOffset() { return this._ends()?.[3] ?? 0; }
  get isCollapsed() { return this._range?.collapsed ?? true; }
  get type() { return !this._range ? "None" : this._range.collapsed ? "Caret" : "Range"; }
  get direction() { return !this._range || this._range.collapsed ? "none" : this._isBack ? "backward" : "forward"; }
  // The place that stays and the one that moves.
  _ends() { const one = this._range; return !one ? null : this._isBack ? [one.endContainer, one.endOffset, one.startContainer, one.startOffset] : [one.startContainer, one.startOffset, one.endContainer, one.endOffset]; }
  _changed() { carried = coming = null; endsRow = false; if (this._told) return; this._told = true; task(() => { this._told = false; dispatch(document, trusted("Event", "selectionchange")); }); }
  _hold(range, isBack = false) { this._range = range; this._isBack = isBack; this._changed(); }
  getRangeAt(index) { if (index !== 0 || !this._range) throw new DOMException(`${index} is not a valid index.`, "IndexSizeError"); return this._range; }
  addRange(range) { if (!this._range && range.startContainer._isIn) this._hold(range); }
  removeRange() { this.removeAllRanges(); }
  removeAllRanges() { if (this._range) this._hold(null); }
  empty() { this.removeAllRanges(); }
  collapse(node, offset = 0) { if (!node) { this.removeAllRanges(); return; } this.setBaseAndExtent(node, offset, node, offset); }
  setPosition(node, offset) { this.collapse(node, offset); }
  collapseToStart() { const one = this._range; if (!one) throw new DOMException("There is no selection.", "InvalidStateError"); this.collapse(one.startContainer, one.startOffset); }
  collapseToEnd() { const one = this._range; if (!one) throw new DOMException("There is no selection.", "InvalidStateError"); this.collapse(one.endContainer, one.endOffset); }
  extend(node, offset = 0) { if (!this._range) throw new DOMException("This Selection object doesn't have any Ranges.", "InvalidStateError"); const [from, i] = this._ends(); this.setBaseAndExtent(from, i, node, offset); }
  setBaseAndExtent(from, i, to, j) {
    const range = new Range();
    range._check(from, i);
    range._check(to, j);
    if (!from._isIn) return;
    const isBack = range._order(from, i, to, j) > 0, [a, b] = isBack ? [[to, j], [from, i]] : [[from, i], [to, j]], old = this._range;
    if (old && old.startContainer === a[0] && old.startOffset === a[1] && old.endContainer === b[0] && old.endOffset === b[1] && this._isBack === isBack) return;
    [range.startContainer, range.startOffset] = a;
    [range.endContainer, range.endOffset] = b;
    this._hold(range, isBack);
  }
  selectAllChildren(node) { this.setBaseAndExtent(node, 0, node, sizeOf(node)); }
  containsNode(node, partly = false) { return !!this._range && (partly ? this._range.intersectsNode(node) : this._range.comparePoint(node.parentNode, indexOf(node)) === 0 && this._range.comparePoint(node.parentNode, indexOf(node) + 1) === 0); }
  deleteFromDocument() { this._range?.deleteContents(); }
  modify(alter, direction, by) {
    if (!this._range) return;
    const back = direction === "backward" || direction === "left";
    moveCaret(hostOf(this.anchorNode) ?? document.body, { character: "letter", word: "word", line: "row", lineboundary: "line", paragraph: "row", paragraphboundary: "line", documentboundary: "all", sentence: "line", sentenceboundary: "line" }[by] ?? "letter", back, alter === "extend");
  }
  // What a person would copy, so without what isn't drawn.
  toString() {
    const range = this._range, holder = range?.startContainer;
    if (!range || range.collapsed) return "";
    const whole = holder === range.endContainer && holder instanceof HTMLElement && range.startOffset === 0 && range.endOffset === holder.childNodes.length;
    return whole ? holder.innerText : range.toString().replace(/\s+/g, " ");
  }
}
const selection = new Selection();

// ---- The places of a caret

const JOINS = /^[\p{M}\u200d\ufe0f]/u, LETTER = /[\p{L}\p{N}_]/u;
function nextLetter(text, at) {
  at += text.codePointAt(at) > 0xffff ? 2 : 1;
  while (at < text.length && (JOINS.test(text.slice(at, at + 2)) || text[at - 1] === "\u200d")) at += text.codePointAt(at) > 0xffff ? 2 : 1;
  return Math.min(at, text.length);
}
function lastLetter(text, at) {
  do { at -= 1; if (at > 0 && /[\udc00-\udfff]/.test(text[at])) at -= 1; } while (at > 0 && (JOINS.test(text.slice(at, at + 2)) || text[at - 1] === "\u200d"));
  return Math.max(at, 0);
}
const hostOf = (node) => { let element = isElement(node) ? node : node?.parentElement, host = null; for (; element?.isContentEditable; element = element.parentElement) host = element; return host; };
const isOne = (node) => isElement(node) && (WHOLE.test(node.localName) || node.getAttribute("contenteditable") === "false");

// What a place is to the eye: two places with one key look the same, and one without a key is none for a caret.
function keyOfPlace(node, offset) {
  if (node instanceof Text) { const found = native.caret(node._i, offset, false); return found && found[0] + ":" + found[1]; }
  const next = node.childNodes[offset], last = node.childNodes[offset - 1];
  const found = isOne(next) ? native.caret(next._i, 0, false) : isOne(last) && last.localName !== "br" ? native.caret(last._i, 1, false) : null;
  return found && found[0] + ":" + found[1];
}
function neighbour(node, offset, back, host) {
  if (node instanceof Text && (back ? offset > 0 : offset < node.length)) return [node, back ? lastLetter(node.data, offset) : nextLetter(node.data, offset)];
  const child = node instanceof CharacterData ? null : node.childNodes[back ? offset - 1 : offset];
  if (!child) return node === host ? null : [node.parentNode, indexOf(node) + (back ? 0 : 1)];
  if (isOne(child) || child.nodeType === 8) return [node, offset + (back ? -1 : 1)];
  return [child, back ? sizeOf(child) : 0];
}
function stepLetter(place, back, host) {
  const from = keyOfPlace(...place);
  for (let next = neighbour(...place, back, host); next; next = neighbour(...next, back, host)) { const key = keyOfPlace(...next); if (key && key !== from) return next; }
  return null;
}
const between = (one, other) => one[0] === other[0] && one[0] instanceof Text ? one[0].data[Math.min(one[1], other[1])] : blockOf(one[0], null) === blockOf(other[0], null) ? " " : "\n";
function stepWord(place, back, host) {
  let isInWord = false;
  for (let next = stepLetter(place, back, host); next; place = next, next = stepLetter(next, back, host)) {
    const letter = between(place, next);
    if (LETTER.test(letter)) isInWord = true;
    else if (isInWord) break;
    else if (back && letter === "\n") return next;
  }
  return place;
}
function caretBox(node, offset, atEnd = false) {
  const child = node instanceof Text ? null : node.childNodes[offset], last = node instanceof Text ? null : node.childNodes[offset - 1];
  const found = node instanceof Text ? native.caret(node._i, offset, false, atEnd) : isOne(child) ? native.caret(child._i, 0, false) : isOne(last) ? native.caret(last._i, 1, false) : null;
  if (found) return { x: found[2], y: found[3], height: found[5] };
  const { x, y, height } = (isElement(node) ? node : node.parentElement).getBoundingClientRect();
  return { x, y, height: Math.min(height, 20) };
}
function placeAt(x, y, within) {
  const found = native.placeAt(x, y, within._i, false);
  if (!found) return null;
  const node = at(found[0]);
  return isOne(node) ? [node.parentNode, indexOf(node)] : [node, found[1], !!found[2]];
}
// How far from the left a caret wants to be while it goes up and down.
let carried = null;
// Whether the caret ends its row, and doesn't start the next one, which is the same place in the text.
let endsRow = false;
function row(box, back, find, boxOf) {
  const x = carried ?? box.x, height = box.height || 16;
  for (let i = 0, y = back ? box.y - 1 : box.y + height + 1; i < 60; i += 1, y += back ? -4 : 4) {
    const place = find(x, y), there = place === null ? null : boxOf(place);
    if (there && (back ? there.y + there.height <= box.y + height / 2 : there.y >= box.y + height / 2)) return [place, x];
  }
  return [null, x];
}
function placeOfLine(node, offset, isStart) { const found = native.lineEnd(node._i, offset, !isStart, false, endsRow); return found && [at(found[0]), found[1], !isStart]; }
function moveCaret(host, by, back, extends_) {
  const range = selection._range;
  if (!range) return;
  const [from, i, node, offset] = selection._ends(), here = [node, offset];
  if (!extends_ && !range.collapsed && by === "letter") { back ? selection.collapseToStart() : selection.collapseToEnd(); return; }
  let wanted = null, to;
  if (by === "letter") to = stepLetter(here, back, host);
  else if (by === "word") to = stepWord(here, back, host);
  else if (by === "row") [to, wanted] = row(caretBox(...here, endsRow), back, (x, y) => placeAt(x, y, host), (place) => caretBox(...place));
  else if (by === "all") to = placeOfEnd(host, back);
  else to = node instanceof Text ? placeOfLine(node, offset, back) : null;
  to ??= by === "row" && node instanceof Text ? placeOfLine(node, offset, back) : null;
  to ??= here;
  if (extends_ && range.collapsed && !dispatch(node, trusted("Event", "selectstart", { bubbles: true, cancelable: true }))) return;
  const [into, where_, atEnd = false] = to;
  extends_ ? selection.setBaseAndExtent(from, i, into, where_) : selection.setBaseAndExtent(into, where_, into, where_);
  carried = wanted;
  endsRow = atEnd;
  const scrolls = isElement(to[0]) ? to[0] : to[0].parentElement;
  if (host !== document.body) { native.scrollIntoView(scrolls._i, "nearest", "nearest"); scrolled(); }
}
function placeOfEnd(host, isStart) {
  let place = isStart ? [host, 0] : [host, sizeOf(host)];
  while (place && !keyOfPlace(...place)) place = neighbour(...place, !isStart, host);
  return place;
}

// The same in a field, where a place is a count of letters.
function wordIn(text, at, back) {
  const next = () => back ? text[at - 1] : text[at];
  while (next() !== undefined && !LETTER.test(next())) at += back ? -1 : 1;
  while (next() !== undefined && LETTER.test(next())) at += back ? -1 : 1;
  return at;
}
function selectIn(field, from, to) {
  const start = Math.min(from, to), end = Math.max(from, to);
  if (field.selectionStart === start && field.selectionEnd === end) return;
  field.setSelectionRange(start, end, to < from ? "backward" : "forward");
  carried = null;
  endsRow = false;
  task(() => { dispatch(field, trusted("Event", "selectionchange", { bubbles: true })); });
  if (start !== end) task(() => dispatch(field, trusted("Event", "select", { bubbles: true })));
}
function moveIn(field, by, back, extends_) {
  const text = field.value, start = field.selectionStart, end = field.selectionEnd, isBack = field._direction === "backward";
  const anchor = isBack ? end : start, focused = isBack ? start : end, isRow = by === "row" && field.localName === "textarea";
  let to = back ? 0 : text.length, wanted = null, atEnd = false;
  if (by === "letter") to = !extends_ && start !== end ? (back ? start : end) : back ? focused && lastLetter(text, focused) : focused < text.length ? nextLetter(text, focused) : focused;
  else if (by === "word") to = wordIn(text, focused, back);
  else if (isRow) {
    const boxOf = ([place, atEnd]) => { const found = native.caret(field._i, place, true, atEnd); return found && { x: found[2], y: found[3], height: found[5] }; }, box = boxOf([focused, endsRow]);
    if (box) { const found = row(box, back, (x, y) => { const found = native.placeAt(x, y, field._i, true); return found && [found[1], !!found[2]]; }, boxOf); [to, atEnd] = found[0] ?? [to, false]; wanted = found[1]; }
  } else if (by === "line" && field.localName === "textarea") { to = native.lineEnd(field._i, focused, !back, true, endsRow) ?? to; atEnd = !back; }
  selectIn(field, extends_ ? anchor : to, to);
  carried = wanted;
  endsRow = atEnd;
}

// ---- Selecting with the pointer

let dragged = null;
const startsNone = (target) => target.closest("button,select,a[href],input,label,summary,option") && !hostOf(target);
function press(target, x, y, count, extends_) {
  dragged = null;
  const field = isText(target) ? target : null;
  if (field) {
    const size = field.value.length, found = native.placeAt(x, y, field._i, true), place = found?.[1] ?? size, text = field.value;
    if (count === 1) selectIn(field, extends_ ? field.selectionStart : place, place);
    else if (count === 2) selectIn(field, ...wordAt(text, place, found?.[2]));
    else selectIn(field, text.lastIndexOf("\n", place - 1) + 1, (text.indexOf("\n", place) + 1 || size + 1) - 1);
    dragged = { field, from: field.selectionStart };
    return;
  }
  if (startsNone(target) || getComputedStyleOf(target, "user-select") === "none") return;
  const near = placeAt(x, y, target), place = near?.slice(0, 2), held = selection._range;
  // A click on what is selected takes the selection away once the button comes up.
  if (place && count === 1 && held && !held.collapsed && !hostOf(target) && held.isPointInRange(...place)) { dragged = { isHeld: true }; return; }
  if (!place || !dispatch(place[0], trusted("Event", "selectstart", { bubbles: true, cancelable: true }))) return;
  const host = hostOf(target) ?? document.body, [node, offset] = place;
  if (count === 2 && node instanceof Text) { const [from, to] = wordAt(node.data, offset, near[2]); selection.setBaseAndExtent(node, from, node, to); }
  else if (count === 3) { const block = blockOf(node, host) ?? host; selection.setBaseAndExtent(...placeOfEnd(block, true) ?? [block, 0], ...placeOfEnd(block, false) ?? [block, sizeOf(block)]); }
  else if (extends_ && selection._range) selection.extend(...place);
  else selection.setBaseAndExtent(...place, ...place);
  dragged = { host, from: selection._ends() };
}
// The word, or the one letter between words, that a place is at, which is after its letter or before it.
function wordAt(text, place, isAfter) {
  const letter = isAfter && place > 0 ? place - 1 : place;
  if (!LETTER.test(text[letter] ?? " ")) return [letter, Math.min(letter + 1, text.length)];
  let from = letter, to = letter;
  while (from > 0 && LETTER.test(text[from - 1])) from -= 1;
  while (to < text.length && LETTER.test(text[to])) to += 1;
  return [from, to];
}
function dragTo(target, x, y) {
  if (!dragged || dragged.isHeld) return;
  if (dragged.field) { selectIn(dragged.field, dragged.from, native.placeAt(x, y, dragged.field._i, true)?.[1] ?? dragged.from); return; }
  const place = placeAt(x, y, hostOf(dragged.from[0]) ?? (target.contains(dragged.from[0]) || !isElement(target) ? document.body : target));
  if (place && selection._range) selection.setBaseAndExtent(dragged.from[0], dragged.from[1], place[0], place[1]);
}

// ---- Changing an editable element

const getComputedStyleOf = (element, name) => native.computed(element._i, name, null);
const isInline = (element) => /^(inline|contents)/.test(getComputedStyleOf(element, "display"));
const CELL = /^(td|th|caption)$/;
// The paragraph that a place is in, when it is in one of its own.
function blockOf(node, host) { for (let one = isElement(node) ? node : node.parentElement; one && one !== host; one = one.parentElement) if (!isInline(one)) return CELL.test(one.localName) ? null : one; return null; }
// The element that holds the paragraphs around a place.
function holderOf(node, host) { for (let one = isElement(node) ? node : node.parentElement; one && one !== host; one = one.parentElement) if (CELL.test(one.localName)) return one; return host; }
const isEmpty = (node) => node instanceof CharacterData ? !node.data || !(node instanceof Text) : !isOne(node) && [...node.childNodes].every(isEmpty);
const filler = (block) => { const inner = [...block.querySelectorAll("br")]; return inner.length === 1 && !block.textContent && !block.querySelector("img,input,hr,video,canvas,svg,[contenteditable=false]") ? inner[0] : null; };
// A paragraph with nothing in it keeps its height by a line break.
function fillUp(block) {
  if (block.querySelector("br,img,input,hr,video,canvas,svg,[contenteditable=false]") || block.textContent) return;
  let deep = block;
  while (deep.firstChild && isElement(deep.firstChild)) deep = deep.firstChild;
  for (const text of [...deep.childNodes]) remove(text);
  insert(deep, document.createElement("br"), null);
}
const caretTo = (node, offset) => selection.setBaseAndExtent(node, offset, node, offset);
const startOf = (block) => { let node = block; while (node.firstChild && !isOne(node.firstChild)) node = node.firstChild; return [node, 0]; };

// Takes out what a range holds, and makes one paragraph of the two that its ends were in.
function erase(range, host) {
  const { startContainer: node, startOffset: offset } = range, first = blockOf(node, host), last = blockOf(range.endContainer, host);
  const inside = range.collapsed ? null : textsOf(range.commonAncestorContainer).find((one) => range.intersectsNode(one) && !(one === node && offset === one.length)), styles = inside && Object.keys(FORMATS).map((name) => FORMATS[name].is(inside.parentElement));
  range.deleteContents();
  let place = [node, offset];
  if (first !== last && (!last || last._isIn) && !first?.contains(last) && !last?.contains(first)) {
    const gone = last && filler(last);
    if (gone) remove(gone);
    if (first && filler(first) && last && !isEmpty(last)) { remove(first); place = startOf(last); }
    else {
      const old = first && filler(first);
      if (old) remove(old);
      let rest = [];
      if (last) rest = [...last.childNodes];
      else for (let one = first.nextSibling; one && (!isElement(one) || isInline(one)); one = one.nextSibling) rest.push(one);
      const before = first ? null : last;
      for (const one of rest) insert(first ?? last.parentNode, one, before);
      for (let empty = last; empty && empty !== host && !empty.firstChild;) { const holder = empty.parentElement; remove(empty); empty = holder; }
    }
  } else if (first && last && first !== last && last._isIn && first.contains(last) && isEmpty(last)) remove(last);
  let [at_, index] = place;
  while (at_ !== host && at_ !== first && isEmpty(at_)) { const holder = at_.parentNode; index = indexOf(at_); remove(at_); at_ = holder; }
  const block = blockOf(at_, host);
  if (block ?? (host.firstChild || at_ !== host ? null : host)) fillUp(block ?? host);
  else if (isEmpty(host)) fillUp(host);
  caretTo(at_, Math.min(index, sizeOf(at_)));
  if (first === last) { intoText(); spaces(host); } else joinTexts(host);
  // What is typed next looks as what was there.
  const holder = selection._range.startContainer, element = isElement(holder) ? holder : holder.parentElement;
  styles?.forEach((isOn, which) => { const name = Object.keys(FORMATS)[which]; if (isOn !== FORMATS[name].is(element)) (coming ??= new Map()).set(name, isOn); });
}
// Moves the caret from beside a text into it.
function intoText() {
  const { startContainer: node, startOffset: offset } = selection._range;
  if (node instanceof Text) return;
  const before = node.childNodes[offset - 1], after = node.childNodes[offset];
  if (before instanceof Text) caretTo(before, before.length); else if (after instanceof Text) caretTo(after, 0);
}
// Makes one text of those that meet at the caret, and keeps the spaces there in sight.
function joinTexts(host) {
  intoText();
  let { startContainer: node, startOffset: offset } = selection._range;
  if (!(node instanceof Text)) return;
  const before = node.previousSibling;
  if (before instanceof Text) { offset += before.length; const text = node.data; remove(node); before.appendData(text); node = before; }
  while (node.nextSibling instanceof Text) { const next = node.nextSibling; node.appendData(next.data); remove(next); }
  caretTo(node, offset);
  spaces(host);
}

// A space at the end of a line, or beside another one, shows only when it doesn't break.
function spaces(host, since = 0) {
  const range = selection._range, text = range?.startContainer;
  if (!(text instanceof Text) || !/^(normal|nowrap)$/.test(getComputedStyleOf(text.parentElement, "white-space"))) return;
  const caret = range.startOffset;
  if (since) respace(text, caret - since, host);
  respace(text, caret, host);
  if (selection._range.startOffset !== caret) caretTo(text, caret);
  const next = caret === text.length && /[ \u00a0]/.test(text.data.at(-1)) && neighbourText(text, false, host);
  if (next && next.data[0] === " ") next._replace(0, 1, "\u00a0");
}
function respace(text, offset, host) {
  const data = text.data;
  let from = offset, to = offset;
  while (from > 0 && /[ \u00a0]/.test(data[from - 1])) from -= 1;
  while (to < data.length && /[ \u00a0]/.test(data[to])) to += 1;
  if (from === to) return;
  const isEdge = (back) => { const next = neighbourText(text, back, host); return !next || (back ? /[ \n]/.test(next.data.at(-1)) : next.data[0] === "\n"); };
  const isLast = to === data.length && isEdge(false);
  let isBeforeSpace = false, made = "";
  for (let i = to - 1; i >= from; i -= 1) { const hard = isLast || isBeforeSpace || i === 0 && isEdge(true); made = (hard ? "\u00a0" : " ") + made; isBeforeSpace = !hard; }
  if (made !== data.slice(from, to)) { text._replace(from, to - from, made); }
}
// The text that goes on in the same paragraph.
function neighbourText(text, back, host) {
  for (let node = text; node && node !== host; node = node.parentNode) {
    for (let next = back ? node.previousSibling : node.nextSibling; next; next = back ? next.previousSibling : next.nextSibling) {
      if (isElement(next) && (isOne(next) || !isInline(next))) return null;
      const found = next instanceof Text ? next.data && next : [...within(next, "*")].length || next.firstChild ? textIn(next, back) : null;
      if (found) return found;
    }
    if (isElement(node.parentNode) && !isInline(node.parentNode)) return null;
  }
  return null;
}
const textsOf = (node) => { const found = []; const walk = (one) => { if (one instanceof Text) { if (one.data) found.push(one); } else for (const child of one.childNodes) walk(child); }; walk(node); return found; };
const textIn = (node, atEnd) => textsOf(node).at(atEnd ? -1 : 0);

// The styles that were switched on or off where nothing is selected, for what is typed next.
let coming = null;
function put(text, host) {
  const range = selection._range;
  if (!range.collapsed) erase(range, host);
  let { startContainer: node, startOffset: offset } = selection._range;
  if (!(node instanceof Text)) {
    const before = node.childNodes[offset - 1], after = node.childNodes[offset];
    if (before instanceof Text) { node = before; offset = before.length; }
    else if (after instanceof Text) { node = after; offset = 0; }
    else {
      const made = document.createTextNode("");
      insert(node, made, after ?? null);
      if (after?.localName === "br" && !after.nextSibling && !before) remove(after);
      node = made;
      offset = 0;
    }
  }
  if (coming && coming.size) {
    if (offset < node.length) node.splitText(offset);
    const made = document.createTextNode(text);
    insert(node.parentNode, made, node.nextSibling);
    for (const [name, isOn] of coming) isOn ? wrap([made], FORMATS[name].tags[0]) : lift(made, FORMATS[name], host);
    if (!node.data) remove(node);
    coming = null;
    caretTo(made, text.length);
  } else {
    node._replace(offset, 0, text);
    caretTo(node, offset + text.length);
  }
  spaces(host, text.length);
}
function lineBreak(host) {
  if (!selection._range.collapsed) erase(selection._range, host);
  if (host.getAttribute("contenteditable") === "plaintext-only") { put("\n", host); return; }
  const range = selection._range.cloneRange(), line = document.createElement("br");
  range.insertNode(line);
  for (const side of [line.previousSibling, line.nextSibling]) if (side instanceof Text && !side.data) remove(side);
  const block = blockOf(line, host) ?? holderOf(line, host);
  let isLast = true;
  for (let node = line; node !== block; node = node.parentNode) if (node.nextSibling) { isLast = false; break; }
  if (isLast) insert(line.parentNode, document.createElement("br"), null);
  line.nextSibling instanceof Text ? caretTo(line.nextSibling, 0) : caretTo(line.parentNode, indexOf(line) + 1);
}
function paragraph(host) {
  if (!selection._range.collapsed) erase(selection._range, host);
  const { startContainer: node, startOffset: offset } = selection._range, holder = holderOf(node, host);
  let block = blockOf(node, host);
  if (block && !holder.contains(block)) block = null;
  if (block?.localName === "li" && (isEmpty(block) || filler(block))) {
    const list = block.parentElement, made = document.createElement("div"), rest = [...list.childNodes].slice(indexOf(block) + 1);
    insert(list.parentNode, made, list.nextSibling);
    if (rest.some(isElement)) { const more = list.cloneNode(false); insert(list.parentNode, more, made.nextSibling); for (const one of rest) insert(more, one, null); }
    remove(block);
    if (!list.firstElementChild) remove(list);
    fillUp(made);
    caretTo(made, 0);
    return;
  }
  const range = new Range();
  [range.startContainer, range.startOffset] = [node, offset];
  let made;
  if (block) {
    range.setEnd(block, sizeOf(block));
    const rest = range.extractContents(), isAtEnd = isEmpty(rest) || rest.childNodes.length === 1 && rest.firstChild.localName === "br";
    made = isAtEnd && /^h[1-6]$/.test(block.localName) ? document.createElement("div") : block.cloneNode(false);
    made.removeAttribute("id");
    if (!(isAtEnd && made.localName !== block.localName)) made.appendChild(rest);
    insert(block.parentNode, made, block.nextSibling);
    for (const text of [...block.childNodes]) if (text instanceof Text && !text.data) remove(text);
    fillUp(block);
  } else {
    // Text that stands in no paragraph goes on in one.
    let after = node === holder ? holder.childNodes[offset] ?? null : node;
    while (after && after.parentNode !== holder) after = after.parentNode;
    let end = after;
    while (end && (!isElement(end) || isInline(end))) end = end.nextSibling;
    range.setEnd(holder, end ? indexOf(end) : sizeOf(holder));
    made = document.createElement("div");
    const rest = range.extractContents();
    if (!isEmpty(rest)) made.appendChild(rest);
    insert(holder, made, end);
    if (!made.previousSibling) { const first = document.createElement("div"); insert(holder, first, made); fillUp(first); }
  }
  for (const text of [...made.childNodes]) if (text instanceof Text && !text.data && made.childNodes.length > 1) remove(text);
  fillUp(made);
  const end = made.previousSibling && textIn(made.previousSibling, true);
  if (end) { caretTo(end, end.length); spaces(host); }
  caretTo(...startOf(made));
  spaces(host);
}
function putLines(text, host) {
  const isPlain = /^pre/.test(getComputedStyleOf(host, "white-space"));
  text.replace(/\r\n?/g, "\n").split(isPlain ? /$^/ : "\n").forEach((line, index) => { if (index) host.getAttribute("contenteditable") === "plaintext-only" ? lineBreak(host) : paragraph(host); if (line) put(line, host); });
}
function putHtml(html, host) {
  if (!selection._range.collapsed) erase(selection._range, host);
  const range = selection._range.cloneRange(), fragment = range.createContextualFragment(html), last = fragment.lastChild, block = blockOf(range.startContainer, host);
  if (!last) return;
  const old = block ? filler(block) : filler(host), isBlocks = [...fragment.childNodes].some((one) => isElement(one) && /^(p|div|ul|ol|li|h[1-6]|table|blockquote|pre|hr|section|article)$/.test(one.localName));
  if (isBlocks && block) { paragraph(host); const after = blockOf(selection._range.startContainer, host); insert(after.parentNode, fragment, after); if (filler(after) || isEmpty(after)) remove(after); if (filler(block) || isEmpty(block)) remove(block); }
  else { range.insertNode(fragment); if (old?._isIn) remove(old); }
  const text = last instanceof Text ? last : textIn(last, true);
  text ? caretTo(text, text.length) : caretTo(last.parentNode, indexOf(last) + 1);
  if (text) joinTexts(host);
  const { startContainer: node, startOffset: offset } = range;
  if (node instanceof Text && node._isIn && /^(normal|nowrap)$/.test(getComputedStyleOf(node.parentElement, "white-space"))) respace(node, Math.min(offset, node.length), host);
}

// ---- Styles of a selection

const FORMATS = {
  bold: { tags: ["b", "strong"], kind: "formatBold", is: (element) => parseInt(getComputedStyleOf(element, "font-weight"), 10) >= 600 },
  italic: { tags: ["i", "em"], kind: "formatItalic", is: (element) => getComputedStyleOf(element, "font-style") !== "normal" },
  underline: { tags: ["u"], kind: "formatUnderline", is: (element) => isLined(element, "underline") },
  strikeThrough: { tags: ["strike", "s", "del"], kind: "formatStrikeThrough", is: (element) => isLined(element, "line-through") },
  subscript: { tags: ["sub"], kind: "formatSubscript", is: (element) => getComputedStyleOf(element, "vertical-align") === "sub" },
  superscript: { tags: ["sup"], kind: "formatSuperscript", is: (element) => getComputedStyleOf(element, "vertical-align") === "super" },
};
const isLined = (element, line) => { for (let one = element; one; one = one.parentElement) if (getComputedStyleOf(one, "text-decoration-line").includes(line)) return true; return false; };
// The texts that are selected, cut where the selection starts and ends.
function picked() {
  const range = selection._range, { startContainer: a, endContainer: b } = range;
  let { startOffset: i, endOffset: j } = range;
  if (b instanceof Text && j < b.length && j > 0) b.splitText(j);
  const first = a instanceof Text && i > 0 && i < a.length ? a.splitText(i) : null;
  if (first) { range.startContainer = first; range.startOffset = 0; if (b === a) { range.endContainer = first; range.endOffset = j - i; } }
  return textsOf(range.commonAncestorContainer).filter((one) => range.intersectsNode(one) && !(one === range.startContainer && range.startOffset === one.length) && !(one === range.endContainer && range.endOffset === 0));
}
function wrap(texts, tag, attributes = {}) {
  for (const text of texts) {
    const before = text.previousSibling, isSame = isElement(before) && before.localName === tag && Object.entries(attributes).every(([name, value]) => before.getAttribute(name) === value) && texts.includes(textIn(before, true));
    if (isSame) { insert(before, text, null); continue; }
    const made = document.createElement(tag);
    for (const [name, value] of Object.entries(attributes)) made.setAttribute(name, value);
    insert(text.parentNode, made, text);
    insert(made, text, null);
  }
}
// Takes a text out of the elements with these tags, which go on before and after it.
function lift(text, { tags }, host) {
  for (let holder = text.parentElement; holder && holder !== host; holder = holder.parentElement) {
    if (!tags.includes(holder.localName)) continue;
    let node = text;
    while (node.parentElement !== holder) node = parted(node);
    parted(node);
    const own = node.parentElement;
    while (own.firstChild) insert(own.parentNode, own.firstChild, own);
    holder = own.parentElement;
    remove(own);
    lift(text, { tags }, host);
    return;
  }
}
// Gives a node a parent of its own, like the one that it was in.
function parted(node) {
  const holder = node.parentElement;
  if (node.previousSibling) { const before = holder.cloneNode(false); insert(holder.parentNode, before, holder); while (holder.firstChild !== node) insert(before, holder.firstChild, null); }
  if (node.nextSibling) { const after = holder.cloneNode(false); insert(holder.parentNode, after, holder.nextSibling); while (node.nextSibling) insert(after, node.nextSibling, null); }
  return holder;
}
const stylesAt = (name) => { const { startContainer: node } = selection._range; return FORMATS[name].is(isElement(node) ? node : node.parentElement); };
function restyle(change) {
  const texts = picked();
  if (!texts.length) return;
  change(texts);
  selection.setBaseAndExtent(texts[0], 0, texts.at(-1), texts.at(-1).length);
}
function toggleStyle(name, host) {
  if (selection._range.collapsed) { (coming ??= new Map()).set(name, !(coming.get(name) ?? stylesAt(name))); return; }
  restyle((texts) => { const isOn = texts.every((one) => FORMATS[name].is(one.parentElement)); if (isOn) for (const one of texts) lift(one, FORMATS[name], host); else wrap(texts.filter((one) => !FORMATS[name].is(one.parentElement)), FORMATS[name].tags[0]); });
}
// The paragraphs that are selected, of which a text in none is made one.
function blocks(host) {
  const range = selection._range, found = new Set(), nodes = range.collapsed ? [range.startContainer] : textsOf(range.commonAncestorContainer).filter((one) => range.intersectsNode(one));
  for (const node of nodes) {
    let block = blockOf(node, host);
    if (!block) {
      const holder = holderOf(node, host);
      let one = node === holder ? holder.firstChild : node;
      while (one && one.parentNode !== holder) one = one.parentNode;
      block = document.createElement("div");
      while (one?.previousSibling && (!isElement(one.previousSibling) || isInline(one.previousSibling))) one = one.previousSibling;
      insert(holder, block, one);
      while (one && (!isElement(one) || isInline(one))) { const next = one.nextSibling; insert(block, one, null); one = next; }
      fillUp(block);
    }
    found.add(block);
  }
  return [...found];
}
// Moves what is in an element to another, and keeps the selection on it.
function renamed(element, tag) {
  const [from, i, to, j] = selection._ends(), made = document.createElement(tag);
  insert(element.parentNode, made, element);
  while (element.firstChild) insert(made, element.firstChild, null);
  remove(element);
  selection.setBaseAndExtent(from === element ? made : from, i, to === element ? made : to, j);
  return made;
}
function list(tag, host) {
  const items = blocks(host), other = tag === "ul" ? "ol" : "ul", kept = selection._ends();
  if (items.every((one) => one.localName === "li" && one.parentElement.localName === tag)) {
    for (const item of items) { const holder = parted(item), made = document.createElement("div"); insert(holder.parentNode, made, holder); while (item.firstChild) insert(made, item.firstChild, null); remove(holder); }
  } else {
    let made = null;
    for (const item of items) {
      if (item.localName === "li" && item.parentElement.localName === other) { const old = item.parentElement; made = document.createElement(tag); insert(old.parentNode, made, old); while (old.firstChild) insert(made, old.firstChild, null); remove(old); continue; }
      if (item.localName === "li") continue;
      if (!made?._isIn || made.nextElementSibling !== item) { made = document.createElement(tag); insert(item.parentNode, made, item); }
      const line = document.createElement("li");
      insert(made, line, null);
      while (item.firstChild) insert(line, item.firstChild, null);
      remove(item);
    }
  }
  if (kept[0]._isIn && kept[2]._isIn) selection.setBaseAndExtent(...kept);
}

// ---- What was done, to take it back

const steps = [], undone = [];
// What is typed without moving the caret is one step.
const TYPED = /^(insertText|insertLineBreak|insertParagraph|delete(Content|Word)(Backward|Forward))$/;
const keep = { childList: true, subtree: true, characterData: true, characterDataOldValue: true };
function watched(host, run) {
  const watch = new MutationObserver(() => {}), before = selection._ends();
  watch.observe(host, keep);
  run();
  const records = watch.takeRecords();
  watch.disconnect();
  return { host, records, before, after: selection._ends() };
}
function takeBack({ records, before }) {
  for (const one of [...records].reverse()) {
    if (one.type === "characterData") { one.target.data = one.oldValue; continue; }
    for (const node of one.addedNodes) if (node.parentNode === one.target) remove(node);
    for (const node of one.removedNodes) insert(one.target, node, one.nextSibling?.parentNode === one.target ? one.nextSibling : one.previousSibling?.parentNode === one.target ? one.previousSibling.nextSibling : null);
  }
  if (before?.[0]._isIn && before[2]._isIn) selection.setBaseAndExtent(before[0], Math.min(before[1], sizeOf(before[0])), before[2], Math.min(before[3], sizeOf(before[2])));
}
const tell = (element, type, kind, data, ranges = [], more = {}) => dispatch(element, Object.assign(trusted("InputEvent", type, { data, inputType: kind, bubbles: true, cancelable: type === "beforeinput", composed: true, view: window, ...more }), { _ranges: ranges }));
function change(host, kind, data, run, isTold = true) {
  const last = steps.at(-1), step = watched(host, run);
  undone.length = 0;
  if (TYPED.test(kind) && TYPED.test(last?.kind) && last.host === host && last.after?.[2] === step.before?.[2] && last.after?.[3] === step.before?.[3] && last.after?.[0] === step.before?.[0]) { last.records.push(...step.records); last.after = step.after; last.kind = kind; }
  else if (step.records.length) steps.push({ ...step, kind });
  if (steps.length > 100) steps.shift();
  if (isTold) tell(host, "input", kind, data);
}
function goBack(element, isRedo, isCommand = false) {
  const kind = isRedo ? "historyRedo" : "historyUndo";
  if (isText(element)) {
    const from = isRedo ? element._undone : element._steps, to = isRedo ? element._steps : element._undone, one = from?.pop();
    if (!one) return;
    if (!isCommand && !tell(element, "beforeinput", kind, null)) { from.push(one); return; }
    to.push(isRedo ? one.was : { value: element.value, start: one.at, end: one.at, direction: "forward", was: one });
    setValue(element, one.value);
    element._start = one.start;
    element._end = one.end;
    element._direction = one.direction;
    element._edited = element._typed = true;
    tell(element, "input", kind, null);
    return;
  }
  const host = hostOf(element), from = isRedo ? undone : steps, to = isRedo ? steps : undone, one = from.at(-1);
  if (!host || one?.host !== host || !isCommand && !tell(host, "beforeinput", kind, null, [selection._range].filter(Boolean))) return;
  from.pop();
  to.push({ ...watched(host, () => takeBack(one)), kind });
  tell(host, "input", kind, null);
}

// ---- What a key, a paste or a command does

// Changes the text a field or an editable element holds at the person's place in it. A command of a script isn't told before.
function type(element, text, kind, { isCommand = false, html = null } = {}) {
  if (isText(element)) { typeIn(element, text, kind, isCommand); return; }
  const host = hostOf(element);
  if (!host) return;
  if (!selection._range || !host.contains(selection._range.startContainer)) caretTo(...placeOfEnd(host, false) ?? [host, sizeOf(host)]);
  const range = selection._range.cloneRange(), isDelete = kind.startsWith("delete");
  if (isDelete && range.collapsed) {
    const back = kind.endsWith("Backward"), here = [range.startContainer, range.startOffset], there = kind.includes("Word") ? stepWord(here, back, host) : stepLetter(here, back, host);
    if (there && kind !== "deleteByCut") back ? range.setStart(...there) : range.setEnd(...there);
  }
  const data = kind === "insertText" ? text : null, told = range.cloneRange(), last = blockOf(range.endContainer, host);
  // The start of a paragraph is told as the paragraph's, when what goes reaches over from another one.
  if (isDelete && last && last !== blockOf(range.startContainer, host) && range.endOffset === 0 && textIn(last, false) === range.endContainer) [told.endContainer, told.endOffset] = [last, 0];
  const holder = range.startContainer, aim = /^(insertFromPaste|deleteByCut)$/.test(kind) ? isElement(holder) ? holder : holder.parentElement : host;
  if (!isCommand && !tell(aim, "beforeinput", kind, data, [told])) return;
  if (!host._isIn || !selection._range || isDelete && range.collapsed) return;
  change(host, kind, data, () => {
    if (isDelete) erase(range, host);
    else if (kind === "insertParagraph") paragraph(host);
    else if (kind === "insertLineBreak") lineBreak(host);
    else if (html !== null) putHtml(html, host);
    else if (text) putLines(text, host);
    else erase(range, host);
  });
}
function typeIn(element, text, kind, isCommand) {
  if (element.readOnly) return;
  let start = element.selectionStart, end = element.selectionEnd;
  const value = element.value;
  if (kind.startsWith("delete") && start === end) {
    const back = kind.endsWith("Backward"), to = kind.includes("Word") ? wordIn(value, start, back) : back ? start && lastLetter(value, start) : start < value.length ? nextLetter(value, start) : start;
    if (to === start) return;
    start = Math.min(start, to);
    end = Math.max(end, to);
  }
  const data = kind === "insertLineBreak" ? null : text || null;
  if (!isCommand && !tell(element, "beforeinput", kind, data)) return;
  let put = element.localName === "textarea" ? text : text.replace(/[\r\n]+/g, "");
  if (element.maxLength >= 0) put = put.slice(0, Math.max(0, element.maxLength - (value.length - (end - start))));
  const next = value.slice(0, start) + put + value.slice(end), before = { value, start: element.selectionStart, end: element.selectionEnd, direction: element._direction, kind, at: start + put.length };
  if (element.type === "number") {
    if (!/^[-+\d.eE]*$/.test(put)) return;
    const shown = element._shown !== undefined && element._shown.value === value ? element._shown.text.slice(0, start) + put + element._shown.text.slice(end) : next;
    const fine = shown === "" || Number.isFinite(Number(shown));
    element._bad = !fine;
    element._shown = { text: shown, value: fine ? shown : "" };
    setValue(element, fine ? shown : "");
  } else setValue(element, next);
  const last = element._steps?.at(-1);
  if (TYPED.test(kind) && TYPED.test(last?.kind) && last.at === element.selectionStart && element.selectionStart === element.selectionEnd) last.at = before.at;
  else (element._steps ??= []).push(before);
  element._undone = [];
  element._start = element._end = start + put.length;
  element._direction = "forward";
  element._edited = element._typed = true;
  tell(element, "input", kind, data);
}

const HEADING = /^<?(h[1-6]|p|div|pre|blockquote|address)>?$/i;
const commands = {
  insertText: (host, value) => type(host, value, "insertText", { isCommand: true }),
  insertHTML: (host, value) => type(host, "", "", { isCommand: true, html: value }),
  insertParagraph: (host) => type(host, "", "insertParagraph", { isCommand: true }),
  insertLineBreak: (host) => type(host, "\n", "insertLineBreak", { isCommand: true }),
  delete: (host) => type(host, "", "deleteContentBackward", { isCommand: true }),
  forwardDelete: (host) => type(host, "", "deleteContentForward", { isCommand: true }),
  insertImage: (host, value) => commands.insertHTML(host, `<img src="${String(value).replace(/"/g, "&quot;")}">`),
  insertHorizontalRule: (host) => commands.insertHTML(host, "<hr>"),
  undo: (host) => goBack(host, false, true),
  redo: (host) => goBack(host, true, true),
  formatBlock: (host, value) => { const tag = HEADING.exec(value)?.[1].toLowerCase(); if (!tag) return false; change(host, "", null, () => { for (const one of blocks(host)) renamed(one, tag); }); },
  insertUnorderedList: (host) => change(host, "insertUnorderedList", null, () => list("ul", host)),
  insertOrderedList: (host) => change(host, "insertOrderedList", null, () => list("ol", host)),
  createLink: (host, value) => { if (!value || selection.isCollapsed) return false; change(host, "insertLink", String(value), () => restyle((texts) => { for (const one of texts) lift(one, { tags: ["a"] }, host); wrap(texts, "a", { href: String(value) }); })); },
  unlink: (host) => change(host, "", null, () => restyle((texts) => { for (const one of texts) lift(one, { tags: ["a"] }, host); })),
  removeFormat: (host) => change(host, "formatRemove", null, () => restyle((texts) => { for (const one of texts) lift(one, { tags: [...Object.values(FORMATS).flatMap(({ tags }) => tags), "font", "span", "mark", "code"] }, host); })),
  foreColor: (host, value) => change(host, "", null, () => restyle((texts) => wrap(texts, "font", { color: String(value) }))),
  fontName: (host, value) => change(host, "", null, () => restyle((texts) => wrap(texts, "font", { face: String(value) }))),
  fontSize: (host, value) => change(host, "", null, () => restyle((texts) => wrap(texts, "font", { size: String(value) }))),
  backColor: (host, value) => change(host, "", null, () => restyle((texts) => wrap(texts, "span", { style: `background-color: ${value};` }))),
};
commands.hiliteColor = commands.backColor;
for (const [name, side] of Object.entries({ justifyLeft: "left", justifyCenter: "center", justifyRight: "right", justifyFull: "justify" })) commands[name] = (host) => change(host, "format" + name[0].toUpperCase() + name.slice(1), null, () => { for (const one of blocks(host)) one.style.textAlign = side; });
for (const name of Object.keys(FORMATS)) commands[name] = (host) => selection.isCollapsed ? toggleStyle(name, host) : change(host, FORMATS[name].kind, null, () => toggleStyle(name, host));

const editedNow = () => focus && isText(focus) ? focus : hostOf(selection.anchorNode);
function execCommand(name, value) {
  name = Object.keys(commands).find((one) => one.toLowerCase() === String(name).toLowerCase()) ?? String(name).toLowerCase();
  if (name === "copy" || name === "cut") return copy(focus ?? document.body, name);
  if (name === "selectall") { const host = editedNow(); host && isText(host) ? host.select() : selection.selectAllChildren(host ?? document.body); return true; }
  if (name === "stylewithcss" || name === "defaultparagraphseparator") return true;
  const element = editedNow();
  if (!element || !(name in commands)) return false;
  if (isText(element) && !/^(insertText|delete|forwardDelete|undo|redo)$/.test(name)) return false;
  return commands[name](element, value === undefined ? "" : String(value)) !== false;
}
function commandState(name) {
  name = String(name).toLowerCase();
  const found = Object.keys(FORMATS).find((one) => one.toLowerCase() === name), host = hostOf(selection.anchorNode);
  if (!host) return false;
  if (found) return selection.isCollapsed ? coming?.get(found) ?? stylesAt(found) : textsOf(selection._range.commonAncestorContainer).filter((one) => selection._range.intersectsNode(one)).every((one) => FORMATS[found].is(one.parentElement));
  const around = ancestors(isElement(selection.anchorNode) ? selection.anchorNode : selection.anchorNode.parentElement);
  if (name === "insertunorderedlist" || name === "insertorderedlist") return around.find((one) => /^(ul|ol)$/.test(one.localName))?.localName === (name === "insertorderedlist" ? "ol" : "ul");
  const side = { justifyleft: /^(left|start)$/, justifycenter: /center/, justifyright: /^(right|end)$/, justifyfull: /^justify$/ }[name];
  return !!side && side.test(getComputedStyleOf(around[0], "text-align"));
}
function commandValue(name) {
  name = String(name).toLowerCase();
  const node = selection.anchorNode, host = hostOf(node);
  if (!host) return "";
  const element = isElement(node) ? node : node.parentElement;
  if (name === "formatblock") return ancestors(element).find((one) => HEADING.test(one.localName) && one !== host && host.contains(one))?.localName ?? "";
  const style = { forecolor: "color", backcolor: "background-color", hilitecolor: "background-color", fontname: "font-family" }[name];
  return style ? getComputedStyleOf(element, style) : commandState(name) ? "true" : "false";
}

// Who hears of the clipboard: the field, or the element that the selection starts in.
const clipped = (element) => { const node = selection._range?.startContainer; return isText(element) || !node?._isIn || !element.contains(node) ? element : isElement(node) ? node : node.parentElement; };
// What was copied last, as the page gave it beside its plain text.
let copied = { text: "", html: "" };
function copy(element, kind) {
  const isField = isText(element), range = selection._range, aim = clipped(element);
  const text = isField ? element.value.slice(element.selectionStart, element.selectionEnd) : selection.toString();
  const data = new window.DataTransfer(), go = dispatch(aim, trusted("ClipboardEvent", kind, { clipboardData: data, bubbles: true, cancelable: true, composed: true }));
  if (!go) { const own = data.getData("text/plain"); if (own) { native.clipboard(own); copied = { text: own, html: data.getData("text/html") }; } return true; }
  if (!text) return true;
  let html = "";
  if (!isField) { const holder = document.createElement("div"); holder.appendChild(range.cloneContents()); html = holder.innerHTML; }
  native.clipboard(text);
  copied = { text, html };
  if (kind === "cut" && (isField || hostOf(element))) type(element, "", "deleteByCut");
  return true;
}
function paste(element, isPlain) {
  const held = native.clipboard() ?? "", html = copied.text === held && !isPlain ? copied.html : "", data = new window.DataTransfer();
  data.setData("text/plain", held);
  if (html) data.setData("text/html", html);
  const go = dispatch(clipped(element), trusted("ClipboardEvent", "paste", { clipboardData: data, bubbles: true, cancelable: true, composed: true }));
  if (go && held && (isText(element) || hostOf(element))) type(element, held, "insertFromPaste", { html: html && hostOf(element)?.getAttribute("contenteditable") !== "plaintext-only" && !isText(element) ? html : null });
}

// What a key does to text, when it does something to it.
function keyInText(element, key) {
  const field = isText(element), rich = !field && hostOf(element), isWord = pressed.Control || pressed.Alt, isPicked = field ? element.selectionStart !== element.selectionEnd : !selection.isCollapsed;
  if (!field && !rich) return false;
  const move = (by, back) => { field ? moveIn(element, by, back, pressed.Shift) : moveCaret(rich, by, back, pressed.Shift); return true; };
  if (rich && !selection._range) { const place = placeOfEnd(rich, true) ?? [rich, 0]; caretTo(...place); }
  switch (key) {
    case "ArrowLeft": case "ArrowRight": return move(isWord ? "word" : "letter", key === "ArrowLeft");
    case "ArrowUp": case "ArrowDown": if (field && element.type === "number") return false; return move("row", key === "ArrowUp");
    case "Home": case "End": return move(pressed.Control ? "all" : "line", key === "Home");
    case "PageUp": case "PageDown": if (field && element.localName !== "textarea") return false; for (let i = 0; i < 10; i += 1) move("row", key === "PageUp"); return true;
    case "Backspace": case "Delete": type(element, "", `delete${isWord && !isPicked ? "Word" : "Content"}${key === "Backspace" ? "Backward" : "Forward"}`); return true;
  }
  return false;
}
function selectAll(host) {
  const from = placeOfEnd(host, true) ?? [host, 0], to = placeOfEnd(host, false) ?? [host, sizeOf(host)];
  if (dispatch(from[0], trusted("Event", "selectstart", { bubbles: true, cancelable: true }))) selection.setBaseAndExtent(from[0], from[1], to[0], to[1]);
}
const SHORTCUTS = { b: "bold", i: "italic", u: "underline" };
function shortcut(element, key) {
  const field = isText(element), rich = !field && hostOf(element), letter = key.toLowerCase();
  if (letter === "a") { if (field) element.select(); else selectAll(rich || document.body); }
  else if (letter === "c" || letter === "x") copy(element, letter === "c" ? "copy" : "cut");
  else if (letter === "v") paste(element, pressed.Shift);
  else if (letter === "z" || letter === "y") { if (field || rich) goBack(element, letter === "y" || pressed.Shift); }
  else if (rich && SHORTCUTS[letter] && rich.getAttribute("contenteditable") !== "plaintext-only") { const name = SHORTCUTS[letter]; if (selection._range && tell(rich, "beforeinput", FORMATS[name].kind, null, [selection._range])) commands[name](rich); }
  else return false;
  return true;
}
