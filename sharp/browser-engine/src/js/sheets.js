// ---- Style sheets and their rules as scripts see them. The engine holds them, and finds a rule by the way to it: its place
// in the sheet, then its place in each rule around it.

const sheeting = once(() => {
  const RULES = {
    CSSGroupingRule: "CSSRule", CSSConditionRule: "CSSGroupingRule", CSSMediaRule: "CSSConditionRule", CSSSupportsRule: "CSSConditionRule", CSSContainerRule: "CSSConditionRule",
    CSSLayerBlockRule: "CSSGroupingRule", CSSScopeRule: "CSSGroupingRule", CSSStartingStyleRule: "CSSGroupingRule", CSSPageRule: "CSSGroupingRule", CSSStyleRule: "CSSRule", CSSKeyframesRule: "CSSRule",
    CSSKeyframeRule: "CSSRule", CSSFontFaceRule: "CSSRule", CSSImportRule: "CSSRule", CSSNamespaceRule: "CSSRule", CSSLayerStatementRule: "CSSRule", CSSPropertyRule: "CSSRule", CSSCounterStyleRule: "CSSRule",
    CSSFontFeatureValuesRule: "CSSRule", CSSFontPaletteValuesRule: "CSSRule", CSSMarginRule: "CSSRule", CSSNestedDeclarations: "CSSRule", CSSPositionTryRule: "CSSRule", CSSViewTransitionRule: "CSSRule",
  };
  const has = (list, key) => typeof key === "string" && /^\d+$/.test(key) && key < list.length;
  // The rules of a sheet or of a rule around others, as they are now.
  class CSSRuleList {
    constructor(owner) {
      Object.defineProperties(this, { _owner: { value: owner, configurable: true }, _rules: { value: [], configurable: true } });
      return new Proxy(this, {
        get: (list, key) => has(list, key) ? list._at(Number(key)) : typeof key === "string" && /^\d+$/.test(key) ? undefined : Reflect.get(list, key, list),
        has: (list, key) => has(list, key) || key in list,
        ownKeys: (list) => [...Array(list.length).keys()].map(String),
        getOwnPropertyDescriptor: (list, key) => has(list, key) ? { value: list._at(Number(key)), configurable: true, enumerable: true, writable: false } : undefined,
      });
    }
    get length() { const way = this._owner._way; return way === null ? 0 : native.ruleCount(this._owner._sheet._element._i, way); }
    item(index) { return has(this, String(index)) ? this._at(Number(index)) : null; }
    _at(index) {
      return this._rules[index] ??= (() => {
        const owner = this._owner, told = native.rule(owner._sheet._element._i, owner._way === "" ? String(index) : `${owner._way},${index}`);
        const rule = Object.create((types[told[2]] ?? CSSRule).prototype);
        Object.defineProperties(rule, { _sheet: { value: owner._sheet, writable: true }, _parent: { value: this, writable: true }, _last: { value: null, writable: true }, _list: { value: null, writable: true }, _style: { value: null, writable: true } });
        return rule;
      })();
    }
    _insert(text, index) {
      const wrong = native.insertRule(this._owner._sheet._element._i, String(text), index, this._owner._way);
      if (wrong) throw new DOMException(wrong === "IndexSizeError" ? `Failed to execute 'insertRule': The index provided (${index}) is larger than the maximum index (${this.length}).` : `Failed to parse the rule '${text}'.`, wrong);
      this._rules.splice(index, 0, undefined);
      changes += 1;
      return index;
    }
    _delete(index) {
      const rule = this._rules[index];
      if (rule) rule._last = rule._told;
      const wrong = native.deleteRule(this._owner._sheet._element._i, index, this._owner._way);
      if (wrong) { if (rule) rule._last = null; throw new DOMException(`The index provided (${index}) is larger than the maximum index (${this.length - 1}).`, wrong); }
      if (rule) rule._parent = null;
      this._rules.splice(index, 1);
      changes += 1;
    }
  }
  Object.defineProperty(CSSRuleList.prototype, Symbol.iterator, { value: Array.prototype.values, writable: true, configurable: true });
  class CSSRule {
    // The places on the way to it, or null once it was taken out.
    get _way() {
      const list = this._parent;
      if (!list || list._owner._way === null) return null;
      const at = list._rules.indexOf(this);
      return list._owner._way === "" ? String(at) : `${list._owner._way},${at}`;
    }
    get _told() { const way = this._way; return way === null ? this._last : native.rule(this._sheet._element._i, way); }
    _member(name) { const told = this._told, at = told.indexOf(name, 3); return at < 0 ? "" : told[at + 1]; }
    get type() { const type = this._told[0]; return type > 15 ? 0 : type; }
    get cssText() { return this._told[1]; }
    set cssText(text) {}
    get parentStyleSheet() { return this._parent ? this._sheet : null; }
    get parentRule() { const owner = this._parent?._owner; return owner instanceof CSSRule ? owner : null; }
  }
  const types = { CSSRule };
  for (const [name, above] of Object.entries(RULES)) types[name] = { [name]: class extends types[above] {} }[name];
  ["UNKNOWN", "STYLE", "CHARSET", "IMPORT", "MEDIA", "FONT_FACE", "PAGE", "KEYFRAMES", "KEYFRAME", "MARGIN", "NAMESPACE", "COUNTER_STYLE", "SUPPORTS"].forEach((name, value) => { if (name !== "UNKNOWN") for (const target of [CSSRule, CSSRule.prototype]) Object.defineProperty(target, `${name}_RULE`, { value, enumerable: true }); });
  const members = (name, described) => Object.defineProperties(types[name].prototype, Object.getOwnPropertyDescriptors(described));
  const group = {
    get cssRules() { return this._list ??= new CSSRuleList(this); },
    insertRule(text, index = 0) { return this.cssRules._insert(text, index); },
    deleteRule(index) { this.cssRules._delete(index); },
  };
  const styled = { get style() { return this._style ??= styleOf(RULED, this); }, set style(text) { this.style.cssText = text; } };
  const told = (...names) => Object.fromEntries(names.map((name) => [name, { get() { return this._member(name); }, enumerable: true, configurable: true }]));
  const tells = (name, ...names) => Object.defineProperties(types[name].prototype, told(...names));
  members("CSSGroupingRule", group);
  members("CSSStyleRule", group);
  members("CSSStyleRule", { get selectorText() { return this._member("selectorText"); }, set selectorText(text) { const way = this._way; if (way !== null) { native.ruleSelector(this._sheet._element._i, way, String(text)); changes += 1; } } });
  for (const name of ["CSSStyleRule", "CSSKeyframeRule", "CSSFontFaceRule", "CSSPageRule", "CSSMarginRule", "CSSNestedDeclarations", "CSSPositionTryRule"]) members(name, styled);
  tells("CSSPageRule", "selectorText"); tells("CSSConditionRule", "conditionText"); tells("CSSKeyframeRule", "keyText"); tells("CSSLayerBlockRule", "name"); tells("CSSCounterStyleRule", "name"); tells("CSSMarginRule", "name"); tells("CSSPositionTryRule", "name");
  tells("CSSImportRule", "href"); tells("CSSNamespaceRule", "namespaceURI", "prefix"); tells("CSSFontPaletteValuesRule", "name", "fontFamily", "basePalette", "overrideColors"); tells("CSSFontFeatureValuesRule", "fontFamily");
  tells("CSSPropertyRule", "name", "syntax");
  members("CSSPropertyRule", { get inherits() { return this._member("inherits") === "true"; }, get initialValue() { return this._member("initialValue") || null; } });
  members("CSSLayerStatementRule", { get nameList() { return this._member("nameList").split(", ").filter(Boolean); } });
  members("CSSContainerRule", { get containerName() { return ""; }, get containerQuery() { return this.conditionText; } });
  members("CSSMediaRule", { get media() { return new MediaList(() => this.conditionText); } });
  members("CSSImportRule", { get media() { return new MediaList(() => this._member("media")); } });
  members("CSSKeyframesRule", {
    get name() { return this._member("name"); },
    get cssRules() { return this._list ??= new CSSRuleList(this); },
    get length() { return this.cssRules.length; },
    appendRule(text) { this.cssRules._insert(text, this.cssRules.length); },
    _find(key) { const same = (text) => text.replace(/\bfrom\b/g, "0%").replace(/\bto\b/g, "100%").replace(/\s+/g, ""); return [...this.cssRules].findLastIndex((rule) => same(rule.keyText) === same(String(key))); },
    findRule(key) { const at = this._find(key); return at < 0 ? null : this.cssRules[at]; },
    deleteRule(key) { const at = this._find(key); if (at >= 0) this.cssRules._delete(at); },
  });

  class MediaList {
    constructor(read, write) { Object.defineProperties(this, { _read: { value: read }, _write: { value: write } }); return new Proxy(this, { get: (list, key) => typeof key === "string" && /^\d+$/.test(key) ? list._all[key] : Reflect.get(list, key, list) }); }
    get _all() { return this._read().split(",").map((one) => one.trim()).filter(Boolean); }
    get mediaText() { return this._all.join(", "); }
    set mediaText(text) { this._write?.(String(text)); }
    get length() { return this._all.length; }
    item(index) { return this._all[index] ?? null; }
    appendMedium(medium) { if (!this._all.includes(medium)) this._write?.([...this._all, medium].join(", ")); }
    deleteMedium(medium) { const all = this._all; if (!all.includes(medium)) throw new DOMException(`Failed to delete '${medium}'.`, "NotFoundError"); this._write?.(all.filter((one) => one !== medium).join(", ")); }
    toString() { return this.mediaText; }
  }
  Object.defineProperty(MediaList.prototype, Symbol.iterator, { value() { return this._all.values(); }, writable: true, configurable: true });

  class StyleSheet {
    get type() { return "text/css"; }
    get ownerNode() { return this._made ? null : this._element ?? null; }
    get parentStyleSheet() { return null; }
    get href() { return this._element?.localName === "link" ? this._element.href : null; }
    get title() { return this._element?.getAttribute("title") || null; }
    get disabled() { return !!this._off; }
    set disabled(value) { this._off = !!value; if (this._element) native.sheetOff(this._element._i, !!value); }
    get media() { return this._media ??= new MediaList(() => this._element?.getAttribute("media") ?? "", (text) => this._element?.setAttribute("media", text)); }
    set media(text) { this.media.mediaText = text; }
  }
  class CSSStyleSheet extends StyleSheet {
    // Its text stands in a `<style>` of no document, which the engine reads.
    constructor(options = {}) {
      super();
      Object.defineProperties(this, Object.fromEntries(["_made", "_element", "_off", "_media", "_list"].map((name) => [name, { value: undefined, writable: true }])));
      this._made = true;
      this._element = document.createElement("style");
      native.makeSheet(this._element._i);
      if (options.media) this._element.setAttribute("media", typeof options.media === "string" ? options.media : options.media.mediaText);
      if (options.disabled) this.disabled = true;
    }
    get _sheet() { return this; }
    get _way() { return this._element ? "" : null; }
    get ownerRule() { return null; }
    get cssRules() { return this._list ??= new CSSRuleList(this); }
    get rules() { return this.cssRules; }
    insertRule(text, index = 0) { return this.cssRules._insert(text, index); }
    deleteRule(index) { this.cssRules._delete(index); }
    addRule(selector, text, index) { this.insertRule(`${selector} {${text}}`, index ?? this.cssRules.length); return -1; }
    removeRule(index = 0) { this.deleteRule(index); }
    replaceSync(text) {
      if (!this._made) throw new DOMException("Can't call replaceSync on non-constructed CSSStyleSheets.", "NotAllowedError");
      this._element.textContent = String(text);
      native.makeSheet(this._element._i);
      this._list?._rules.splice(0);
    }
    replace(text) { try { this.replaceSync(text); return Promise.resolve(this); } catch (error) { return Promise.reject(error); } }
  }
  const all = { ...types, CSSRuleList, StyleSheet, CSSStyleSheet, MediaList };
  tagged(all);
  return all;
});
// What a rule writes, as its `style`.
const RULED = {
  text: ({ _of: rule }) => { const way = rule._way; return way === null ? "" : native.ruleStyle(rule._sheet._element._i, way); },
  put: ({ _of: rule }, text) => { const way = rule._way; if (way !== null) { native.ruleStyleSet(rule._sheet._element._i, way, text); changes += 1; } },
  names: ({ _of: rule }) => { const way = rule._way; return way === null ? [] : native.ruleStyleNames(rule._sheet._element._i, way); },
  get: ({ _of: rule }, name) => { const way = rule._way; return way === null ? "" : native.ruleStyleGet(rule._sheet._element._i, way, name); },
};
// The sheet of a `<style>` or a `<link>`, which is another one once its text changed.
function sheetOf(element) {
  if (!native.hasSheet(element._i)) return null;
  const mark = native.sheetMark(element._i);
  if (!element._sheet || element._sheetMark !== mark) { const sheet = element._sheet = Object.create(sheeting().CSSStyleSheet.prototype); Object.defineProperties(sheet, Object.fromEntries(["_made", "_element", "_off", "_media", "_list"].map((name) => [name, { value: undefined, writable: true }]))); sheet._element = element; element._sheetMark = mark; }
  return element._sheet;
}
