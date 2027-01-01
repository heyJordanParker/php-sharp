// What a person does to the page: the pointer, the keyboard and the fields. src/act.rs found the element and where it lies.

const pointer = { x: 0, y: 0, over: null, down: null, last: null, count: 0, buttons: 0 };
const pressed = { Control: false, Shift: false, Alt: false, Meta: false };
const keysHeld = () => ({ ctrlKey: pressed.Control, shiftKey: pressed.Shift, altKey: pressed.Alt, metaKey: pressed.Meta });
const where = (more) => ({ clientX: pointer.x, clientY: pointer.y, screenX: pointer.x, screenY: pointer.y, view: window, composed: true, buttons: pointer.buttons, ...keysHeld(), ...more });
const pointerMembers = { pointerId: 1, pointerType: "mouse", isPrimary: true };
function both(target, name, { count = 0, ...more } = {}, cancelable = true) {
  const allowed = dispatch(target, trusted("PointerEvent", "pointer" + name, where({ bubbles: true, cancelable, ...pointerMembers, pressure: pointer.buttons ? 0.5 : 0, ...more })));
  const { button = 0, ...rest } = more;
  return { allowed, mouse: () => dispatch(target, trusted("MouseEvent", "mouse" + name, where({ bubbles: true, cancelable, button: Math.max(button, 0), detail: count, ...rest }))) };
}
const ancestors = (node) => { const path = []; for (; node; node = above(node)) if (isElement(node)) path.push(node); return path; };

// A frame's page under the pointer, and where its corner is. What a person does there is done in that page.
const under = (x, y) => { const target = at(native.hit(x, y)[0] ?? -1), inner = target && inFrame(target); return inner ? { inner, box: native.frameBox(target._i) } : null; };
let entered = null;
const input = {
  move(x, y) {
    const frame = captured ? null : under(x, y);
    if (entered && entered !== frame?.inner && !entered.gone) entered.page.input.exit();
    entered = frame?.inner ?? null;
    const from = pointer.over?.isConnected ? pointer.over : null;
    const by = { movementX: x - pointer.x, movementY: y - pointer.y };
    pointer.x = x;
    pointer.y = y;
    native.hover(x, y);
    const to = captured ?? at(native.hit(x, y)[0] ?? -1) ?? document.documentElement;
    if (from !== to) {
      const old = ancestors(from), now = ancestors(to);
      if (from) both(from, "out", { relatedTarget: to }).mouse();
      for (const one of old) if (!now.includes(one)) { dispatch(one, trusted("PointerEvent", "pointerleave", where({ relatedTarget: to, ...pointerMembers }))); dispatch(one, trusted("MouseEvent", "mouseleave", where({ relatedTarget: to }))); }
      both(to, "over", { relatedTarget: from }).mouse();
      for (const one of now.reverse()) if (!old.includes(one)) { dispatch(one, trusted("PointerEvent", "pointerenter", where({ relatedTarget: from, ...pointerMembers }))); dispatch(one, trusted("MouseEvent", "mouseenter", where({ relatedTarget: from }))); }
      pointer.over = to;
    }
    if (frame) { frame.inner.page.input.move(x - frame.box[0], y - frame.box[1]); return; }
    both(to, "move", { button: -1, ...by }).mouse();
    checkpoint();
  },
  // The pointer went to another page.
  exit() {
    const from = pointer.over?.isConnected ? pointer.over : null;
    pointer.over = null;
    if (entered && !entered.gone) entered.page.input.exit();
    entered = null;
    native.hover(-1, -1);
    if (!from) return;
    both(from, "out").mouse();
    for (const one of ancestors(from)) { dispatch(one, trusted("PointerEvent", "pointerleave", where(pointerMembers))); dispatch(one, trusted("MouseEvent", "mouseleave", where())); }
    checkpoint();
  },
  down(button, count) {
    if (entered && !captured) { focusOn(pointer.over, false); entered.page.input.down(button, count); return; }
    const target = captured ?? at(native.hit(pointer.x, pointer.y)[0] ?? -1) ?? document.documentElement;
    pointer.buttons |= button === 0 ? 1 : button === 2 ? 2 : 4;
    pointer.down = target;
    byKeyboard = false;
    native.active(target._i);
    const { allowed, mouse } = both(target, "down", { button, count });
    checkpoint();
    if (allowed ? mouse() : true) {
      const open = [...shown].reverse().filter((one) => one.popover === "auto" && !one.contains(target) && !one._invoker?.contains(target));
      const aim = ancestors(target).find((one) => native.focusable(one._i, false));
      focusOn(aim ?? null, false);
      if (aim && isText(aim)) aim._start = aim._end = aim.value.length;
      for (const one of open) hidePopover(one);
    }
    checkpoint();
  },
  up(button, count) {
    if (entered && !captured) { entered.page.input.up(button, count); return; }
    const target = captured ?? at(native.hit(pointer.x, pointer.y)[0] ?? -1) ?? document.documentElement;
    pointer.buttons &= ~(button === 0 ? 1 : button === 2 ? 2 : 4);
    both(target, "up", { button, count }).mouse();
    native.active(-1);
    captured = null;
    checkpoint();
    const first = pointer.down;
    pointer.down = null;
    if (!first) return;
    // A click goes to the element that holds both where the button went down and where it came up.
    const over = ancestors(target), common = first.isConnected ? ancestors(first).find((one) => over.includes(one)) : null;
    if (!common || (isDisabled(common) && isControl(common))) return;
    dispatch(common, trusted("PointerEvent", button === 0 ? "click" : button === 2 ? "contextmenu" : "auxclick", where({ bubbles: true, cancelable: true, button, detail: count, ...pointerMembers })));
    checkpoint();
    if (button === 0 && count === 2) { dispatch(common, trusted("MouseEvent", "dblclick", where({ bubbles: true, cancelable: true, detail: 2 }))); checkpoint(); }
  },
  wheel(dx, dy) {
    if (entered) { entered.page.input.wheel(dx, dy); return; }
    const target = at(native.hit(pointer.x, pointer.y)[0] ?? -1) ?? document.documentElement;
    if (!dispatch(target, trusted("WheelEvent", "wheel", where({ bubbles: true, cancelable: true, deltaX: dx, deltaY: dy })))) return;
    native.scrollBy(target._i, dx, dy);
    scrolled();
  },
  // Puts a text in a field at once, as a person's paste over what it held.
  fill(id, text) {
    const element = at(id);
    byKeyboard = false;
    focusOn(element);
    if (element.isContentEditable && !isText(element)) { selection.selectAllChildren(element); type(element, text, "insertText"); return; }
    if (element.localName === "input" && !["text", "search", "url", "tel", "email", "password", "number"].includes(element.type)) {
      const old = element.value;
      setValue(element, sanitized(element, text));
      element._typed = true;
      if (element.value === old) return;
      dispatch(element, trusted("Event", "input", { bubbles: true, composed: true }));
      dispatch(element, trusted("Event", "change", { bubbles: true }));
      return;
    }
    element._start = 0;
    element._end = element.value.length;
    type(element, text, text === "" ? "deleteContentBackward" : "insertText");
  },
  type(text) { const inner = inFrame(focus); if (inner) { inner.page.input.type(text); return; } for (const letter of text) { if (letter === "\n" || letter === "\r") this.key("Enter"); else this.key(letter); } },
  key(name) {
    const parts = name.length > 1 && name.includes("+") ? name.split(/\+(?=.)/) : [name], last = parts.pop();
    for (const one of parts) this.keyDown(one === "ControlOrMeta" ? "Control" : one);
    this.keyDown(last);
    this.keyUp(last);
    for (const one of parts.reverse()) this.keyUp(one === "ControlOrMeta" ? "Control" : one);
  },
  keyDown(name) {
    const inner = inFrame(focus);
    if (inner) { inner.page.input.keyDown(name); return; }
    const key = keyOf(name), target = focus ?? document.body ?? document.documentElement;
    if (name in pressed) pressed[name] = true;
    const go = dispatch(target, trusted("KeyboardEvent", "keydown", { ...key, ...keysHeld(), bubbles: true, cancelable: true, composed: true, view: window }));
    checkpoint();
    if (go) keyDefault(focus ?? target, key);
    checkpoint();
  },
  keyUp(name) {
    const inner = inFrame(focus);
    if (inner) { inner.page.input.keyUp(name); return; }
    const key = keyOf(name), target = focus ?? document.body ?? document.documentElement;
    if (name in pressed) pressed[name] = false;
    const go = dispatch(target, trusted("KeyboardEvent", "keyup", { ...key, ...keysHeld(), bubbles: true, cancelable: true, composed: true, view: window }));
    if (go && key.key === " " && (target.localName === "button" || target.localName === "summary" || ["checkbox", "radio", "submit", "button", "reset"].includes(target.type))) clickOn(target, true);
    checkpoint();
  },
  select(id, wanted) {
    const element = at(id), options = [...element.options], found = [];
    for (const one of wanted) { const option = options.find((each) => each.value === one) ?? options.find((each) => each.label === one); if (!option) return `no option "${one}". It has ${options.map((each) => `"${each.label}"`).join(", ")}`; if (option.disabled) return `the option "${one}" is disabled`; found.push(option); }
    focusOn(element);
    const before = chosen(element);
    choose(element, element.multiple ? found : found.slice(-1));
    element._typed = true;
    const now = chosen(element);
    if (now.length === before.length && now.every((one, index) => one === before[index])) return null;
    dispatch(element, trusted("Event", "input", { bubbles: true, composed: true }));
    dispatch(element, trusted("Event", "change", { bubbles: true }));
    return null;
  },
  files(id, names, types, contents) {
    const element = at(id);
    element._files = names.map((name, index) => new File([contents[index]], name, { type: types[index] }));
    element._typed = true;
    changes += 1;
    dispatch(element, trusted("Event", "input", { bubbles: true, composed: true }));
    dispatch(element, trusted("Event", "change", { bubbles: true }));
  },
  drag(from, to, x, y, toX, toY) {
    const source = at(from), target = at(to), data = new window.DataTransfer();
    this.move(x, y);
    if (!source.closest("[draggable=true],a[href],img")) { this.down(0, 1); this.move((x + toX) / 2, (y + toY) / 2); this.move(toX, toY); this.up(0, 1); return; }
    const item = source.closest("[draggable=true],a[href],img");
    this.down(0, 1);
    const tell = (node, type, cancelable = true) => dispatch(node, trusted("DragEvent", type, where({ bubbles: true, cancelable, dataTransfer: data })));
    if (!tell(item, "dragstart")) { this.up(0, 1); return; }
    tell(item, "drag");
    pointer.x = toX;
    pointer.y = toY;
    tell(target, "dragenter");
    const allowed = !tell(target, "dragover");
    if (allowed) tell(target, "drop"); else tell(target, "dragleave", false);
    tell(item, "dragend", false);
    pointer.buttons = 0;
    pointer.down = null;
    checkpoint();
  },
  focus(id) { byKeyboard = false; focusOn(at(id)); checkpoint(); },
  blur(id) { if (focus === at(id)) focusOn(null); checkpoint(); },
  value(id) { const element = at(id); return element.value === undefined ? null : String(element.value); },
  values(id) { return chosen(at(id)).map((one) => one.value); },
  checked(id) { const element = at(id); return element.checked ?? element.getAttribute("aria-checked") === "true"; },
  disabled(id) { const element = at(id); return (isControl(element) || element.localName === "option") && (element.disabled || isDisabled(element)) || !!element.closest("[aria-disabled=true]"); },
  editable(id) { const element = at(id); return (isText(element) || element.localName === "input" || element.isContentEditable) && !element.readOnly; },
  resized() { dispatch(window, trusted("Event", "resize")); watchMedia(); checkpoint(); },
  run(id, code) { const run = (0, eval)(`(${code})`); return run(at(id)); },
};

const CODES = { Enter: 13, Tab: 9, Escape: 27, Backspace: 8, Delete: 46, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Home: 36, End: 35, PageUp: 33, PageDown: 34, Shift: 16, Control: 17, Alt: 18, Meta: 91, Insert: 45, " ": 32 };
function keyOf(name) {
  if (name === "Space") name = " ";
  if (name.length === 1 && pressed.Shift) name = name.toUpperCase();
  const letter = /^[a-z]$/i.test(name), digit = /^\d$/.test(name);
  const code = letter ? "Key" + name.toUpperCase() : digit ? "Digit" + name : name === " " ? "Space" : name.length > 1 ? (/^(Shift|Control|Alt|Meta)$/.test(name) ? name + "Left" : name) : "";
  const keyCode = letter ? name.toUpperCase().charCodeAt(0) : digit ? name.charCodeAt(0) : CODES[name] ?? (/^F\d+$/.test(name) ? 111 + Number(name.slice(1)) : name.length === 1 ? name.toUpperCase().charCodeAt(0) : 0);
  return { key: name, code, keyCode };
}

// What a key does when no listener refused it.
function keyDefault(element, { key, code }) {
  const text = isText(element), rich = !text && element.isContentEditable;
  const shortcut = pressed.Control || pressed.Meta;
  if (shortcut) {
    const letter = key.toLowerCase();
    if (letter === "a") { if (text) element.select(); else selection.selectAllChildren(rich ? element : document.body); }
    else if (letter === "c" || letter === "x") { const picked = text ? element.value.slice(element.selectionStart, element.selectionEnd) : selection.toString(); if (clipboardEvent(element, letter === "c" ? "copy" : "cut", picked) && picked) { native.clipboard(picked); if (letter === "x" && (text || rich)) type(element, "", "deleteByCut"); } }
    else if (letter === "v") { const held = native.clipboard(); if (clipboardEvent(element, "paste", held) && held && (text || rich)) type(element, held, "insertFromPaste"); }
    return;
  }
  if (key === "Tab") { byKeyboard = true; focusOn(nextInTurn(element, pressed.Shift)); if (focus && isText(focus)) { focus._start = 0; focus._end = focus.value.length; } return; }
  if (key === "Escape") { const popover = shown.findLast((one) => one.popover === "auto"); if (popover) hidePopover(popover); else modals.at(-1)?.requestClose(); return; }
  if (key.length === 1 || key === "Enter") {
    const letter = key === "Enter" ? 13 : key.charCodeAt(0);
    if (!dispatch(element, trusted("KeyboardEvent", "keypress", { key, code, keyCode: letter, charCode: letter, ...keysHeld(), bubbles: true, cancelable: true, composed: true, view: window }))) return;
  }
  if (key === "Enter") {
    if (element.localName === "textarea" || rich) { type(element, "\n", "insertLineBreak"); return; }
    if (/^(a|button|summary)$/.test(element.localName) || ["submit", "button", "reset", "image"].includes(element.type) && element.localName === "input") { clickOn(element, true); return; }
    if (element.localName === "input") {
      committed(element);
      const form = element.form;
      if (!form) return;
      const button = controls(form).find((one) => (one.localName === "button" || one.localName === "input") && ["submit", "image"].includes(one.type));
      if (button) { if (!isDisabled(button)) clickOn(button, true); return; }
      if (controls(form).filter((one) => one.localName === "input" && isText(one)).length === 1) send(form, null, form.noValidate);
    }
    return;
  }
  if (text || rich) {
    if (key === "Backspace" || key === "Delete") {
      if (text && element.selectionStart === element.selectionEnd) { const at = element.selectionStart; if (key === "Backspace" ? at === 0 : at === element.value.length) return; const step = key === "Backspace" ? -1 : 1; element._start = Math.min(at, at + step); element._end = Math.max(at, at + step); }
      type(element, "", key === "Backspace" ? "deleteContentBackward" : "deleteContentForward");
      return;
    }
    if (text && ["ArrowLeft", "ArrowRight", "Home", "End"].includes(key)) { const size = element.value.length; const to = key === "Home" ? 0 : key === "End" ? size : key === "ArrowLeft" ? Math.max(0, element.selectionStart === element.selectionEnd ? element.selectionStart - 1 : element.selectionStart) : Math.min(size, element.selectionStart === element.selectionEnd ? element.selectionEnd + 1 : element.selectionEnd); if (pressed.Shift) key === "ArrowLeft" || key === "Home" ? element._start = to : element._end = to; else element._start = element._end = to; return; }
    if (element.type === "number" && (key === "ArrowUp" || key === "ArrowDown")) { step(element, key === "ArrowUp" ? 1 : -1); changedByHand(element); return; }
    if (key.length === 1) type(element, key, "insertText");
    return;
  }
  if (element.type === "radio" && /^Arrow/.test(key)) { const all = group(element).filter((one) => !isDisabled(one)), next = all[(all.indexOf(element) + (key === "ArrowDown" || key === "ArrowRight" ? 1 : -1) + all.length) % all.length]; if (next !== element) { focusOn(next); clickOn(next, true); } return; }
  if (element.localName === "select" && /^Arrow(Up|Down)$/.test(key)) { const options = [...element.options].filter((one) => !one.disabled), now = options.indexOf(chosen(element)[0]), next = options[now + (key === "ArrowDown" ? 1 : -1)]; if (next) { choose(element, [next]); changedByHand(element); } return; }
  if (element.type === "range" && /^(Arrow|Home|End)/.test(key)) { if (key === "Home" || key === "End") element.value = key === "Home" ? element.min || "0" : element.max || "100"; else step(element, key === "ArrowUp" || key === "ArrowRight" ? 1 : -1); changedByHand(element); return; }
  const by = { ArrowDown: 40, ArrowUp: -40, PageDown: window.innerHeight * 0.9, PageUp: -window.innerHeight * 0.9, " ": window.innerHeight * 0.9 }[key];
  if (by && !["checkbox", "submit", "button", "reset"].includes(element.type) && element.localName !== "button" && element.localName !== "summary") { native.scrollBy(element._i, 0, pressed.Shift && key === " " ? -by : by); scrolled(); }
  else if (key === "Home" || key === "End") scrollTo(null, window.scrollX, key === "Home" ? 0 : 1e7);
}
function changedByHand(element) {
  element._typed = true;
  dispatch(element, trusted("Event", "input", { bubbles: true, composed: true }));
  dispatch(element, trusted("Event", "change", { bubbles: true }));
}
function clipboardEvent(element, type, text) {
  const data = new window.DataTransfer();
  if (type === "paste") data.setData("text/plain", text);
  const go = dispatch(element, trusted("ClipboardEvent", type, { clipboardData: data, bubbles: true, cancelable: true, composed: true }));
  if (!go && type !== "paste" && data.getData("text/plain")) native.clipboard(data.getData("text/plain"));
  return go;
}

// Changes the text a field or an editable element holds at the person's place in it.
function type(element, text, kind) {
  const field = isText(element);
  if (field && element.readOnly) return;
  if (!dispatch(element, trusted("InputEvent", "beforeinput", { data: kind === "insertLineBreak" ? null : text || null, inputType: kind, bubbles: true, cancelable: true, composed: true, view: window }))) return;
  if (field) {
    const value = element.value, start = element.selectionStart, end = element.selectionEnd;
    let put = element.localName === "textarea" ? text : text.replace(/[\r\n]+/g, "");
    if (element.maxLength >= 0) put = put.slice(0, Math.max(0, element.maxLength - (value.length - (end - start))));
    const next = value.slice(0, start) + put + value.slice(end);
    if (element.type === "number") {
      if (!/^[-+\d.eE]*$/.test(put)) return;
      const shown = element._shown !== undefined && element._shown.value === value ? element._shown.text.slice(0, start) + put + element._shown.text.slice(end) : next;
      const fine = shown === "" || Number.isFinite(Number(shown));
      element._bad = !fine;
      element._shown = { text: shown, value: fine ? shown : "" };
      setValue(element, fine ? shown : "");
      element._start = element._end = start + put.length;
    } else {
      setValue(element, next);
      element._start = element._end = start + put.length;
    }
    element._edited = element._typed = true;
  } else {
    const range = selection._range && element.contains(selection._range.startContainer) ? selection._range : (selection.selectAllChildren(element), selection._range.collapse(false), selection._range);
    if (range.collapsed && kind === "deleteContentBackward") { const node = range.startContainer; if (node instanceof Text && range.startOffset > 0) range.setStart(node, range.startOffset - 1); else return; }
    range.deleteContents();
    if (kind === "insertLineBreak") { const line = document.createElement("br"); range.insertNode(line); range.setStartAfter(line); range.collapse(true); }
    else if (text) {
      let node = range.startContainer, offset = range.startOffset;
      if (!(node instanceof Text)) { const made = document.createTextNode(""); node.insertBefore(made, node.childNodes[offset] ?? null); node = made; offset = 0; }
      node.insertData(offset, text);
      range.setStart(node, offset + text.length);
      range.setEnd(node, offset + text.length);
    }
  }
  dispatch(element, trusted("InputEvent", "input", { data: kind === "insertLineBreak" ? null : text || null, inputType: kind, bubbles: true, composed: true, view: window }));
}
function execCommand(name, value) {
  const element = focus;
  if (name === "copy") { const picked = element && isText(element) ? element.value.slice(element.selectionStart, element.selectionEnd) : selection.toString(); if (clipboardEvent(element ?? document.body, "copy", picked) && picked) native.clipboard(picked); return true; }
  if (name === "insertText" && element && (isText(element) || element.isContentEditable)) { type(element, String(value), "insertText"); return true; }
  if (name === "delete" && element) { type(element, "", "deleteContentBackward"); return true; }
  return false;
}
function nextInTurn(element, back) {
  const scope = modals.at(-1) ?? document;
  const able = pierced(scope, FOCUSABLE).filter((one) => one.tabIndex >= 0 && native.focusable(one._i, true) && !(one.type === "radio" && !one.checked && group(one).some((other) => other.checked)));
  const order = [...able.filter((one) => one.tabIndex > 0).sort((a, b) => a.tabIndex - b.tabIndex), ...able.filter((one) => one.tabIndex === 0)];
  if (!order.length) return null;
  const at = order.indexOf(element);
  // After the last one the focus leaves the page.
  if (at >= 0) return order[at + (back ? -1 : 1)] ?? null;
  const places = shadowed ? pierced(scope, "*") : null, here = places?.indexOf(element);
  const after = order.findIndex((one) => places ? places.indexOf(one) > here : element.compareDocumentPosition(one) & 4);
  return back ? order[(after <= 0 ? order.length : after) - 1] : order[Math.max(after, 0)];
}
Object.assign(page, { input });
native.reject = page.reject;
native.wrong = (message, name) => { throw new DOMException(message, name); };
globalThis.__page = page;
