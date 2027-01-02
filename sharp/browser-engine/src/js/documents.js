// Documents that no person sees, such as one a script parses text into.

class InertDocument extends DocumentFragment {
  get nodeType() { return 9; }
  get nodeName() { return "#document"; }
  get ownerDocument() { return null; }
  get contentType() { return this._kind ?? "text/html"; }
  get documentElement() { return this.firstElementChild; }
  get doctype() { return this._type ?? null; }
  get compatMode() { return this._type ? "CSS1Compat" : "BackCompat"; }
  get characterSet() { return "UTF-8"; }
  get charset() { return "UTF-8"; }
  get readyState() { return "complete"; }
  get visibilityState() { return "hidden"; }
  get hidden() { return true; }
  get URL() { return document.URL; }
  get documentURI() { return document.URL; }
  get baseURI() { return document.baseURI; }
  get cookie() { return ""; }
  set cookie(_) {}
  get referrer() { return ""; }
  get head() { return this.querySelector("head"); }
  get body() { return this.querySelector("body"); }
  get title() { return (this.querySelector("title")?.textContent ?? "").replace(/[\t\n\f\r ]+/g, " ").trim(); }
  set title(text) { const old = this.querySelector("title"); if (old) old.textContent = text; else if (this.head) { const made = this.createElement("title"); made.textContent = text; this.head.appendChild(made); } }
  get activeElement() { return this.body; }
  get defaultView() { return null; }
  get location() { return null; }
  get styleSheets() { return fixed([], StyleSheetList); }
  get implementation() { return implementation(); }
  get forms() { return this._list("form"); }
  get images() { return this._list("img"); }
  get links() { return this._list("a[href],area[href]"); }
  get scripts() { return this._list("script"); }
  get all() { return this._list("*"); }
  _list(selector) { return live(() => all(native.query(this._i, selector, true))); }
  _own(node) { node._owner = this; return node; }
  createElement(name) { return this._own(this._kind && this._kind !== "application/xhtml+xml" ? elementIn(null, String(name)) : at(native.element(0, String(name).toLowerCase()))); }
  createElementNS(space, name) { const made = elementIn(space, String(name)); if (this._kind) made._isXml = true; return this._own(made); }
  createTextNode(text) { return this._own(document.createTextNode(text)); }
  createCDATASection(text) { return this._own(rawText(text)); }
  createComment(text) { return this._own(document.createComment(text)); }
  createDocumentFragment() { return this._own(document.createDocumentFragment()); }
  createProcessingInstruction(name, text) { return this._own(document.createComment(`?${name} ${text}`)); }
  createAttribute(name) { return new Attr(null, this._kind ? String(name) : String(name).toLowerCase(), ""); }
  createAttributeNS(_space, name) { return new Attr(null, String(name), ""); }
  createEvent(kind) { return document.createEvent(kind); }
  createRange() { return new Range(); }
  createTreeWalker(...given) { return document.createTreeWalker(...given); }
  createNodeIterator(...given) { return document.createNodeIterator(...given); }
  evaluate(...given) { return document.evaluate(...given); }
  getElementsByName(name) { return this._list(`[name="${CSS.escape(String(name))}"]`); }
  importNode(node, deep) { const copy = node.cloneNode(deep); return this._own(copy); }
  adoptNode(node) { remove(node); return this._own(node); }
  write(...parts) { native.setDocument(this._i, parts.join("")); changes += 1; }
  open() { this.replaceChildren(); return this; }
  close() {}
  hasFocus() { return false; }
  getSelection() { return null; }
  get [Symbol.toStringTag]() { return this._kind ? "XMLDocument" : "HTMLDocument"; }
}
mix(InertDocument, globalNamed, byName);
class CDATASection extends Text {
  get nodeType() { return 4; }
  get nodeName() { return "#cdata-section"; }
}
const rawText = (text) => Object.setPrototypeOf(document.createTextNode(text), CDATASection.prototype);
class DocumentType {
  constructor(name, publicId = "", systemId = "") { for (const [key, value] of Object.entries({ name, publicId, systemId, nodeType: 10, nodeName: name, nodeValue: null, textContent: null, ownerDocument: document, parentNode: null })) Object.defineProperty(this, key, { value, enumerable: true }); }
}
function inert(html) {
  const made = document.createDocumentFragment();
  Object.setPrototypeOf(made, InertDocument.prototype);
  native.still(made._i, true);
  if (html === null) return made;
  const type = /^\s*(?:<!--[\s\S]*?-->\s*)*<!doctype\s+([^\s>]+)/i.exec(html);
  if (type) made._type = new DocumentType(type[1].toLowerCase());
  native.setDocument(made._i, html);
  changes += 1;
  for (const script of made.querySelectorAll("script")) started.add(script);
  return made;
}
// The document that what stands in templates belongs to.
const shelf = once(() => inert(null));
const implementation = () => ({
  createHTMLDocument: (title) => inert(`<!doctype html><html><head>${title === undefined ? "" : "<title></title>"}</head><body></body></html>`.replace("<title>", () => "<title>" + escaped(String(title ?? "")))),
  createDocument: (space, name, type) => { const made = inert(null); made._kind = space === HTML ? "application/xhtml+xml" : space === SVG ? "image/svg+xml" : "application/xml"; if (type) made._type = type; if (name) made.appendChild(made.createElementNS(space, name)); return made; },
  createDocumentType: (name, publicId, systemId) => new DocumentType(name, publicId, systemId), hasFeature: () => true,
});

// ---- XML

const SPACES = { xml: "http://www.w3.org/XML/1998/namespace", xmlns: "http://www.w3.org/2000/xmlns/" };
function elementIn(space, name) {
  const [prefix, local] = name.includes(":") ? name.split(":") : [null, name];
  const made = at(native.element(space === HTML ? 0 : space === SVG ? 1 : space === MATHML ? 2 : 3, local));
  if (prefix !== null) made._prefix = prefix;
  if (space && ![HTML, SVG, MATHML].includes(space)) made._space = space;
  return made;
}
// Gives a copy the names and spaces that only scripts know.
function sameNames(from, to) {
  if (from._space) to._space = from._space;
  if (from._prefix) to._prefix = from._prefix;
  if (from._isXml) to._isXml = true;
  from.childNodes.forEach((one, at) => { if (isElement(one)) sameNames(one, to.childNodes[at]); });
}
const escaped = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

// Reads XML into a document, or says where it breaks.
function readXml(text, made) {
  const NAME = "[\\p{L}_:][\\p{L}\\p{N}_:.·-]*", named = { lt: "<", gt: ">", amp: "&", quot: '"', apos: "'" };
  const START = new RegExp(`<(${NAME})((?:\\s+${NAME}\\s*=\\s*(?:"[^"<]*"|'[^'<]*'))*)\\s*(/?)>`, "uy"), END = new RegExp(`</(${NAME})\\s*>`, "uy"), ATTRIBUTE = new RegExp(`(${NAME})\\s*=\\s*(?:"([^"]*)"|'([^']*)')`, "gu");
  const broken = (why, place) => { const before = text.slice(0, place).split("\n"); return Object.assign(new Error(why), { line: before.length, column: before.at(-1).length + 1 }); };
  const plain = (part, place) => part.replace(/&(?:#x([\da-f]+)|#(\d+)|([\w.-]+));|&/gi, (all, hex, number, name) => { if (hex || number) return String.fromCodePoint(hex ? parseInt(hex, 16) : Number(number)); if (!name || !Object.hasOwn(named, name)) throw broken(name ? `Entity '${name}' not defined` : "xmlParseEntityRef: no name", place); return named[name]; });
  let at = 0, into = made;
  const open = [{ spaces: { ...SPACES } }];
  const skip = (from, to) => { const end = text.indexOf(to, at + from); if (end < 0) throw broken("Extra content at the end of the document", at); const inside = text.slice(at + from, end); at = end + to.length; return inside; };
  text = text.replace(/^\ufeff/, "").replace(/\r\n?/g, "\n");
  while (at < text.length) {
    if (text[at] !== "<") {
      const end = text.indexOf("<", at), part = text.slice(at, end < 0 ? text.length : end);
      if (open.length > 1) into.appendChild(document.createTextNode(plain(part, at)));
      else if (part.trim()) throw broken(made.documentElement ? "Extra content at the end of the document" : "Start tag expected, '<' not found", at);
      at += part.length;
    } else if (text.startsWith("<!--", at)) into.appendChild(document.createComment(skip(4, "-->")));
    else if (text.startsWith("<![CDATA[", at)) { const part = skip(9, "]]>"); if (open.length < 2) throw broken("StartTag: invalid element name", at); into.appendChild(rawText(part)); }
    else if (text.startsWith("<?", at)) { const isHead = /^<\?xml\s/.test(text.slice(at, at + 6)); if (isHead && at) throw broken("XML or text declaration not at start of entity", at); const inside = skip(2, "?>"); if (isHead) made._head = `<?${inside.trim()}?>`; }
    else if (text.startsWith("<!DOCTYPE", at)) { const whole = /<!DOCTYPE\s+([^\s>[]+)(?:\s+(?:PUBLIC\s+["']([^"']*)["']\s*|SYSTEM\s+)(?:["']([^"']*)["'])?)?\s*(?:\[[\s\S]*?\]\s*)?>/y; whole.lastIndex = at; const found = whole.exec(text); if (!found) throw broken("DOCTYPE improperly terminated", at); made._type = new DocumentType(found[1], found[2], found[3]); at = whole.lastIndex; }
    else if (text[at + 1] === "/") {
      END.lastIndex = at;
      const found = END.exec(text), last = open.at(-1);
      if (!found || open.length < 2) throw broken("Extra content at the end of the document", at);
      if (found[1] !== last.name) throw broken(`Opening and ending tag mismatch: ${last.name} line ${last.line} and ${found[1]}`, END.lastIndex);
      open.pop();
      into = open.at(-1).node ?? made;
      at = END.lastIndex;
    } else {
      START.lastIndex = at;
      const found = START.exec(text);
      if (!found) throw broken(/^<[\p{L}_:]/u.test(text.slice(at, at + 2)) ? "error parsing attribute name" : "StartTag: invalid element name", at);
      if (open.length === 1 && made.documentElement) throw broken("Extra content at the end of the document", at);
      const given = [...found[2].matchAll(ATTRIBUTE)].map(([, name, double, single]) => [name, plain((double ?? single).replace(/[\t\n]/g, " "), at)]);
      if (new Set(given.map(([name]) => name)).size < given.length) throw broken(`Attribute ${given.find(([name], index) => given.findIndex((one) => one[0] === name) < index)[0]} redefined`, at);
      const spaces = { ...open.at(-1).spaces };
      for (const [name, value] of given) if (name === "xmlns") spaces[""] = value; else if (name.startsWith("xmlns:")) spaces[name.slice(6)] = value;
      const prefix = found[1].includes(":") ? found[1].split(":")[0] : "";
      const node = made.createElementNS(spaces[prefix] || null, found[1]);
      for (const [name, value] of given) native.setAttribute(node._i, name, value);
      into.appendChild(node);
      at = START.lastIndex;
      if (prefix && spaces[prefix] === undefined) throw broken(`Namespace prefix ${prefix} on ${found[1].split(":")[1]} is not defined`, at);
      if (!found[3]) { open.push({ node, name: found[1], spaces, line: text.slice(0, at).split("\n").length }); into = node; }
    }
  }
  if (open.length > 1) throw broken(`Premature end of data in tag ${open.at(-1).name} line ${open.at(-1).line}`, text.length);
  if (!made.documentElement) throw broken("Document is empty", text.length);
  return made;
}
class DOMParser {
  parseFromString(text, type) {
    if (type === "text/html") return inert(String(text));
    if (!["text/xml", "application/xml", "application/xhtml+xml", "image/svg+xml"].includes(type)) throw new TypeError(`Failed to execute 'parseFromString' on 'DOMParser': The provided value '${type}' is not a valid enum value of type SupportedType.`);
    const made = inert(null);
    made._kind = type;
    try { readXml(String(text), made); } catch (error) {
      if (!error.line) throw error;
      const say = made.createElementNS(HTML, "parsererror"), root = made.documentElement;
      say.setAttribute("style", "display: block; white-space: pre; border: 2px solid #c77; padding: 0 1em 0 1em; margin: 1em; background-color: #fdd; color: black");
      for (const [name, part] of [["h3", "This page contains the following errors:"], ["div", `error on line ${error.line} at column ${error.column}: ${error.message}\n`], ["h3", "Below is a rendering of the page up to the first error."]]) say.appendChild(made.createElementNS(HTML, name)).textContent = part;
      if (root) root.insertBefore(say, root.firstChild);
      else made.appendChild(made.createElementNS(HTML, "html")).appendChild(made.createElementNS(HTML, "body")).appendChild(say);
    }
    return made;
  }
}
const VOID = new Set(["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"]);
class XMLSerializer {
  serializeToString(node) { return this._write(node, null, {}); }
  // `around` is the space that a name without a prefix has here, and `known` are the prefixes.
  _write(node, around, known) {
    const inside = (space, known) => [...node.childNodes].map((child) => this._write(child, space, known)).join("");
    switch (node.nodeType) {
      case 1: {
        const space = node.namespaceURI, name = space === HTML ? node.localName : node.tagName, given = [...node.attributes].map((one) => ` ${one.name}="${escaped(one.value).replace(/"/g, "&quot;").replace(/\n/g, "&#10;").replace(/\t/g, "&#9;")}"`).join("");
        const said = node.prefix ? `xmlns:${node.prefix}` : "xmlns", isKnown = node.prefix ? known[node.prefix] === space : space === around, start = `<${name}${!isKnown && !node.hasAttribute(said) && (space || around) ? ` ${said}="${space ?? ""}"` : ""}${given}`;
        known = { ...known };
        for (const { name, value } of node.attributes) if (name.startsWith("xmlns:")) known[name.slice(6)] = value;
        if (node.prefix) known[node.prefix] = space;
        if (node.firstChild) return `${start}>${inside(node.prefix ? around : space, known)}</${name}>`;
        return space === HTML ? VOID.has(name) ? `${start} />` : `${start}></${name}>` : `${start}/>`;
      }
      case 3: return escaped(node.data);
      case 4: return `<![CDATA[${node.data}]]>`;
      case 8: return `<!--${node.data}-->`;
      case 10: return `<!DOCTYPE ${node.name}${node.publicId ? ` PUBLIC "${node.publicId}"` : ""}${node.systemId ? `${node.publicId ? "" : " SYSTEM"} "${node.systemId}"` : ""}>`;
      case 2: return escaped(node.value);
      default: return (node._head ?? "") + (node.doctype ? this._write(node.doctype, null, {}) : "") + inside(null, {});
    }
  }
}
