// ---- Custom elements that are controls of a form, and what an element tells of itself through its internals

// What is a control in a form, with the custom elements that say they are.
let controlNames = "button,input,select,textarea,fieldset,output,object", hasFormed = false;
const isFormed = (element) => element._custom?.isFormed === true;
const formOf = (element) => { const id = element.getAttribute("form"); return id ? element.getRootNode().getElementById?.(id) ?? null : element.closest("form"); };
const NO_CHECK = { willValidate: false, validationMessage: "", checkValidity: () => true, reportValidity: () => true };
// Who says whether a control holds what it should.
const checkOf = (element) => isFormed(element) ? element._internals ?? NO_CHECK : element;
// Tells a custom control which form it is in and whether it is off, when that changed.
function placed(element) {
  if (!isFormed(element)) return;
  const form = element._isIn || element.parentNode ? formOf(element) : null;
  if ((element._form ?? null) !== form) { element._form = form; react(element, "formAssociatedCallback", form); }
  const isOff = isDisabled(element);
  if (!!element._isOff !== isOff) { element._isOff = isOff; native.state(element._i, "disabled", isOff); native.state(element._i, "enabled", !isOff); react(element, "formDisabledCallback", isOff); }
}
function placeAll(root) { for (const element of customs(root)) placed(element); }

const inside = once(() => {
  class CustomStateSet extends Set {
    constructor(element) { super(); Object.defineProperty(this, "_element", { value: element }); }
    _tell() { native.customStates(this._element._i, [...this].join(" ")); changes += 1; }
    add(state) { super.add(String(state)); this._tell(); return this; }
    delete(state) { const had = super.delete(String(state)); this._tell(); return had; }
    clear() { super.clear(); this._tell(); }
  }
  class ElementInternals {
    get shadowRoot() { return this._element._shadow ?? null; }
    get states() { return this._states; }
    _own() { if (!registry.get(this._element.localName)?.isFormed) throw new DOMException("The target element is not a form-associated custom element.", "NotSupportedError"); return this._element; }
    get form() { return formOf(this._own()); }
    get labels() { const element = this._own(); return fixed([...element.getRootNode().querySelectorAll?.("label") ?? []].filter((label) => label.control === element)); }
    get willValidate() { const element = this._own(); return !isDisabled(element) && !element.hasAttribute("readonly") && !element.closest("datalist"); }
    get validity() { this._own(); return Object.assign(new ValidityState(), { _wrong: this._wrong }); }
    get validationMessage() { this._own(); return this.willValidate && !this.validity.valid ? this._message : ""; }
    setFormValue(value) { this._own()._given = value ?? null; }
    setValidity(flags = {}, message, anchor) {
      this._own();
      const isWrong = Object.values(flags).some(Boolean);
      if (isWrong && !message) throw new TypeError("Failed to execute 'setValidity' on 'ElementInternals': The second argument should not be empty if one or more flags in the first argument are true.");
      for (const name in this._wrong) this._wrong[name] = !!flags[name];
      this._message = isWrong ? String(message) : "";
      this._anchor = anchor;
      changes += 1;
      native.touch();
    }
    checkValidity() { const element = this._own(); if (!this.willValidate || this.validity.valid) return true; dispatch(element, trusted("Event", "invalid", { cancelable: true })); return false; }
    reportValidity() { const isValid = this.checkValidity(); if (!isValid) { focusOn(this._element); native.note(`the browser says "${this._message}" at ${nameOf(this._element)}`); } return isValid; }
  }
  // What an element is to who can't see it, unless its attributes say something else.
  for (const name of ["role", ...Object.keys(Object.getOwnPropertyDescriptors(Element.prototype)).filter((name) => name.startsWith("aria"))]) {
    const attribute = name === "role" ? name : `aria-${name.slice(4).toLowerCase()}`;
    Object.defineProperty(ElementInternals.prototype, name, { get() { return this._told.get(name) ?? null; }, set(value) { value == null ? this._told.delete(name) : this._told.set(name, String(value)); native.tell(this._element._i, attribute, value == null ? null : String(value)); }, enumerable: true, configurable: true });
  }
  const make = (element) => Object.defineProperties(Object.create(ElementInternals.prototype), {
    _element: { value: element }, _states: { value: new CustomStateSet(element) }, _told: { value: new Map() }, _message: { value: "", writable: true }, _anchor: { value: null, writable: true },
    _wrong: { value: Object.fromEntries(["valueMissing", "typeMismatch", "patternMismatch", "tooLong", "tooShort", "rangeUnderflow", "rangeOverflow", "stepMismatch", "badInput", "customError"].map((name) => [name, false])) },
  });
  return { ...tagged({ ElementInternals, CustomStateSet }), make };
});
