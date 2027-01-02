// XPath 1.0, which htmx and older scripts find elements with.

const pathing = once(() => {
  const wrongPath = (text) => new DOMException(`The string '${text}' is not a valid XPath expression.`, "SyntaxError");
  const AXES = ["ancestor", "ancestor-or-self", "attribute", "child", "descendant", "descendant-or-self", "following", "following-sibling", "namespace", "parent", "preceding", "preceding-sibling", "self"];
  const TOKEN = /\s*(?:(\d+(?:\.\d*)?|\.\d+)|("[^"]*"|'[^']*')|(::|\/\/|\.\.|!=|<=|>=|[()[\].@,/|+\-=<>*$])|([\p{L}_][\p{L}\p{N}_.-]*(?::(?!:)(?:\*|[\p{L}_][\p{L}\p{N}_.-]*))?))/uy;

  // ---- From text to a tree of functions, each from a place to a value

  function parse(text) {
    const tokens = [];
    TOKEN.lastIndex = 0;
    while (TOKEN.lastIndex < text.trimEnd().length) {
      const found = TOKEN.exec(text);
      if (!found) throw wrongPath(text);
      const [, number, string, sign, name] = found, last = tokens.at(-1);
      // After a value, a star multiplies and these words join.
      const isJoin = last && !["::", "@", "(", "[", ",", "/", "//", "|", "+", "-", "=", "!=", "<", "<=", ">", ">=", "*join", "$"].includes(last.sign) && last.kind !== "join";
      if (number !== undefined) tokens.push({ kind: "number", value: Number(number) });
      else if (string !== undefined) tokens.push({ kind: "string", value: string.slice(1, -1) });
      else if (sign !== undefined) tokens.push(sign === "*" && isJoin ? { kind: "join", sign: "*join" } : { kind: "sign", sign });
      else tokens.push(isJoin && ["and", "or", "mod", "div"].includes(name) ? { kind: "join", sign: name } : { kind: "name", name });
    }
    let at = 0;
    const peek = (sign) => tokens[at]?.sign === sign, take = (sign) => peek(sign) && !!(at += 1);
    const need = (sign) => { if (!take(sign)) throw wrongPath(text); };
    const joined = (next, makes) => () => { let left = next(); for (;;) { const sign = tokens[at]?.sign, make = Object.hasOwn(makes, sign) ? makes[sign] : null; if (!make) return left; at += 1; const one = left, other = next(); left = (place) => make(one, other, place); } };
    const whole = (place) => or(place);
    const unary = () => { let sign = 1, isSigned = false; while (take("-")) { sign = -sign; isSigned = true; } const one = union(); return isSigned ? (place) => sign * numberOf(one(place)) : one; };
    const union = joined(() => path(), { "|": (a, b, place) => [...new Set([...nodesOf(a(place)), ...nodesOf(b(place))])] });
    const product = joined(unary, { "*join": (a, b, place) => numberOf(a(place)) * numberOf(b(place)), div: (a, b, place) => numberOf(a(place)) / numberOf(b(place)), mod: (a, b, place) => numberOf(a(place)) % numberOf(b(place)) });
    const sum = joined(product, { "+": (a, b, place) => numberOf(a(place)) + numberOf(b(place)), "-": (a, b, place) => numberOf(a(place)) - numberOf(b(place)) });
    const relation = joined(sum, { "<": (a, b, place) => compared(a(place), b(place), (x, y) => x < y), "<=": (a, b, place) => compared(a(place), b(place), (x, y) => x <= y), ">": (a, b, place) => compared(a(place), b(place), (x, y) => x > y), ">=": (a, b, place) => compared(a(place), b(place), (x, y) => x >= y) });
    const equality = joined(relation, { "=": (a, b, place) => compared(a(place), b(place), (x, y) => x === y, true), "!=": (a, b, place) => compared(a(place), b(place), (x, y) => x !== y, true) });
    const and = joined(equality, { and: (a, b, place) => truth(a(place)) && truth(b(place)) });
    const or = joined(and, { or: (a, b, place) => truth(a(place)) || truth(b(place)) });
    const predicates = () => { const all = []; while (take("[")) { const from = at, one = whole(); one.counts = counting(tokens.slice(from, at)); all.push(one); need("]"); } return all; };
    function path() {
      const token = tokens[at];
      if (!token) throw wrongPath(text);
      const isCall = token.kind === "name" && tokens[at + 1]?.sign === "(" && !["comment", "text", "node", "processing-instruction"].includes(token.name);
      if (token.kind === "number" || token.kind === "string" || peek("(") || isCall || peek("$")) {
        let start;
        if (token.kind === "number" || token.kind === "string") { at += 1; start = () => token.value; }
        else if (take("(")) { start = whole(); need(")"); }
        else if (isCall) start = call();
        else throw wrongPath(text);
        const only = predicates();
        if (only.length) { const from = start; start = (place) => only.reduce(kept, inOrder([...nodesOf(from(place))])); }
        return peek("/") || peek("//") ? steps(start) : start;
      }
      if (peek("/") || peek("//")) { const root = ({ node }) => [rootOf(node)]; if (peek("/") && !isStep(at + 1)) { at += 1; return root; } return steps(root); }
      return steps(null);
    }
    const isStep = (place) => { const token = tokens[place]; return !!token && (token.kind === "name" || ["@", ".", "..", "*"].includes(token.sign)); };
    function steps(from) {
      const all = [];
      if (!from) all.push(step());
      for (;;) { if (take("//")) all.push({ axis: "descendant-or-self", test: () => true, only: [] }, step()); else if (take("/")) all.push(step()); else break; }
      // `//x` is every x below, unless a predicate counts them in their parent.
      for (let index = all.length - 2; index >= 0; index -= 1) if (all[index].axis === "descendant-or-self" && !all[index].only.length && all[index + 1].axis === "child" && !all[index + 1].only.some((one) => one.counts)) all.splice(index, 2, { ...all[index + 1], axis: "descendant" });
      return (place) => all.reduce((nodes, { axis, test, only }) => {
        const found = new Set();
        for (const node of nodes) for (const one of only.reduce(kept, [...along(axis, node)].filter((one) => test(one, axis)))) found.add(one);
        return [...found];
      }, from ? nodesOf(from(place)) : [place.node]);
    }
    function step() {
      if (take(".")) return { axis: "self", test: () => true, only: [] };
      if (take("..")) return { axis: "parent", test: () => true, only: [] };
      let axis = "child";
      if (take("@")) axis = "attribute";
      else if (tokens[at + 1]?.sign === "::") { axis = tokens[at].name; if (!AXES.includes(axis)) throw wrongPath(text); at += 2; }
      const token = tokens[at];
      at += 1;
      let test;
      const main = (node) => axis === "attribute" ? node instanceof Attr : isElement(node);
      if (token?.sign === "*") test = main;
      else if (token?.kind !== "name") throw wrongPath(text);
      else if (take("(")) {
        const kind = { text: 3, comment: 8, "processing-instruction": 7, node: 0 }[token.name];
        if (kind === undefined) throw wrongPath(text);
        if (tokens[at]?.kind === "string") at += 1;
        need(")");
        test = kind ? (node) => node.nodeType === kind : () => true;
      } else {
        const [prefix, name] = token.name.includes(":") ? token.name.split(":") : [null, token.name];
        test = (node, axis) => { if (!main(node)) return false; const space = prefix === null ? null : spaceOf(prefix, text); if (space !== null && node.namespaceURI !== space) return false; return name === "*" || (space !== null || !node.namespaceURI ? node.localName === name || axis === "attribute" && node.localName === name.toLowerCase() : node.namespaceURI === HTML && node.localName === name.toLowerCase()); };
      }
      return { axis, test, only: predicates() };
    }
    function call() {
      const { name } = tokens[at], given = [];
      at += 1;
      need("(");
      if (!take(")")) { do given.push(whole()); while (take(",")); need(")"); }
      const run = Object.hasOwn(FUNCTIONS, name) ? FUNCTIONS[name] : null;
      if (!run) throw wrongPath(text);
      return (place) => run(place, ...given.map((one) => one(place)));
    }
    const made = whole();
    if (at < tokens.length) throw wrongPath(text);
    return made;
  }
  // Whether a predicate asks for a place among the nodes: by `position()` or `last()`, or as a number.
  function counting(tokens) {
    if (tokens.some(({ name }, at) => (name === "position" || name === "last") && tokens[at + 1]?.sign === "(")) return true;
    let depth = 0;
    const top = tokens.filter(({ sign }) => { if (sign === ")" || sign === "]") depth -= 1; const isTop = !depth; if (sign === "(" || sign === "[") depth += 1; return isTop; });
    if (top.some(({ sign }) => ["=", "!=", "<", "<=", ">", ">=", "and", "or"].includes(sign))) return false;
    return top[0].kind === "number" || top.some(({ sign }) => ["+", "-", "*join", "div", "mod"].includes(sign)) || top.length === 3 && ["count", "sum", "number", "string-length", "floor", "ceiling", "round"].includes(top[0].name);
  }
  const HTML = "http://www.w3.org/1999/xhtml";
  let resolver = null;
  function spaceOf(prefix, text) { const found = typeof resolver === "function" ? resolver(prefix) : resolver?.lookupNamespaceURI?.(prefix); if (!found) throw new DOMException(`The string '${text}' contains unresolvable namespaces.`, "NamespaceError"); return found; }

  // ---- Nodes, and what they are worth

  const rootOf = (node) => { let at = node instanceof Attr ? node.ownerElement ?? node : node; while (at.parentNode) at = at.parentNode; return at; };
  function* below(node) { for (const child of node.childNodes ?? []) { yield child; yield* below(child); } }
  function* belowBack(node) { for (const child of [...node.childNodes].reverse()) { yield* belowBack(child); yield child; } }
  const above = (node) => node instanceof Attr ? node.ownerElement : node.parentNode;
  function* along(axis, node) {
    switch (axis) {
      case "self": yield node; break;
      case "child": if (!(node instanceof Attr)) yield* node.childNodes; break;
      case "parent": { const parent = above(node); if (parent) yield parent; break; }
      case "attribute": if (isElement(node)) yield* node.attributes; break;
      case "descendant-or-self": yield node; yield* below(node instanceof Attr ? {} : node); break;
      case "descendant": yield* below(node instanceof Attr ? {} : node); break;
      case "ancestor-or-self": yield node; yield* along("ancestor", node); break;
      case "ancestor": for (let up = above(node); up; up = above(up)) yield up; break;
      case "following-sibling": for (let next = node.nextSibling; next; next = next.nextSibling) yield next; break;
      case "preceding-sibling": for (let next = node.previousSibling; next; next = next.previousSibling) yield next; break;
      case "following": for (let at = node; at; at = above(at)) for (let next = at.nextSibling; next; next = next.nextSibling) { yield next; yield* below(next); } break;
      case "preceding": for (let at = node; at; at = above(at)) for (let next = at.previousSibling; next; next = next.previousSibling) { yield* belowBack(next); yield next; } break;
    }
  }
  const kept = (nodes, only) => nodes.filter((node, index) => { const found = only({ node, at: index + 1, size: nodes.length }); return typeof found === "number" ? found === index + 1 : truth(found); });
  function inOrder(nodes) {
    return nodes.sort((a, b) => { const one = a instanceof Attr ? a.ownerElement : a, other = b instanceof Attr ? b.ownerElement : b; if (one === other) return a === one ? -1 : b === other ? 1 : 0; return one.compareDocumentPosition(other) & 4 ? -1 : 1; });
  }
  const textOf = (node) => node instanceof Attr ? node.value : node.nodeType === 9 ? node.documentElement?.textContent ?? "" : node.textContent ?? "";
  const nodesOf = (value) => { if (!Array.isArray(value)) throw new TypeError("The expression does not give nodes."); return value; };
  const stringOf = (value) => Array.isArray(value) ? value.length ? textOf(inOrder([...value])[0]) : "" : Object.is(value, -0) ? "0" : String(value);
  const numberOf = (value) => { if (typeof value === "number") return value; if (typeof value === "boolean") return Number(value); const text = stringOf(value).trim(); return /^-?(\d+(\.\d*)?|\.\d+)$/.test(text) ? Number(text) : NaN; };
  const truth = (value) => Array.isArray(value) ? value.length > 0 : typeof value === "number" ? !!value : Boolean(value);
  // Two sets of nodes compare when any two of their nodes do.
  function compared(a, b, test, isEqual) {
    if (typeof a === "boolean" || typeof b === "boolean") return isEqual ? test(truth(a), truth(b)) : test(Number(truth(a)), Number(truth(b)));
    if (Array.isArray(a) && Array.isArray(b)) return a.some((one) => b.some((other) => isEqual ? test(textOf(one), textOf(other)) : test(numberOf([one]), numberOf([other]))));
    if (Array.isArray(a)) return a.some((one) => compared(textOf(one), b, test, isEqual));
    if (Array.isArray(b)) return b.some((one) => compared(a, textOf(one), test, isEqual));
    return isEqual && typeof a === "string" && typeof b === "string" ? test(a, b) : test(numberOf(a), numberOf(b));
  }
  const first = (place, nodes) => nodes === undefined ? place.node : nodesOf(nodes)[0];
  const given = (place, value) => value === undefined ? textOf(place.node) : stringOf(value);
  const FUNCTIONS = {
    last: ({ size }) => size, position: ({ at }) => at, count: (_, nodes) => nodesOf(nodes).length,
    id: ({ node }, value) => { const names = (Array.isArray(value) ? value.map(textOf).join(" ") : stringOf(value)).split(/\s+/); return inOrder([...new Set(names.map((name) => rootOf(node).getElementById?.(name)).filter(Boolean))]); },
    name: (place, nodes) => { const node = first(place, nodes); return node instanceof Attr ? node.name : isElement(node) ? node.namespaceURI === HTML ? node.localName : node.tagName : ""; },
    "local-name": (place, nodes) => { const node = first(place, nodes); return node instanceof Attr || isElement(node) ? node.localName : ""; },
    "namespace-uri": (place, nodes) => first(place, nodes)?.namespaceURI ?? "",
    string: (place, value) => given(place, value), concat: (_, ...all) => all.map(stringOf).join(""), contains: (_, a, b) => stringOf(a).includes(stringOf(b)), "starts-with": (_, a, b) => stringOf(a).startsWith(stringOf(b)),
    "substring-before": (_, a, b) => { const text = stringOf(a), at = text.indexOf(stringOf(b)); return at < 0 ? "" : text.slice(0, at); }, "substring-after": (_, a, b) => { const text = stringOf(a), at = text.indexOf(stringOf(b)); return at < 0 ? "" : text.slice(at + stringOf(b).length); },
    substring: (_, text, from, count) => { const start = rounded(numberOf(from)), end = count === undefined ? Infinity : start + rounded(numberOf(count)); return [...stringOf(text)].filter((_, index) => index + 1 >= start && index + 1 < end).join(""); },
    "string-length": (place, value) => [...given(place, value)].length, "normalize-space": (place, value) => given(place, value).replace(/[ \t\r\n]+/g, " ").replace(/^ | $/g, ""),
    translate: (_, text, from, to) => { const letters = [...stringOf(from)], others = [...stringOf(to)]; return [...stringOf(text)].map((one) => { const at = letters.indexOf(one); return at < 0 ? one : others[at] ?? ""; }).join(""); },
    boolean: (_, value) => truth(value), not: (_, value) => !truth(value), true: () => true, false: () => false, lang: ({ node }, value) => { const wanted = stringOf(value).toLowerCase(), found = (isElement(node) ? node : node.parentElement)?.closest("[xml\\:lang]")?.getAttribute("xml:lang")?.toLowerCase(); return found === wanted || !!found?.startsWith(wanted + "-"); },
    number: (place, value) => numberOf(value === undefined ? textOf(place.node) : value), sum: (_, nodes) => nodesOf(nodes).reduce((all, one) => all + numberOf(textOf(one)), 0), floor: (_, value) => Math.floor(numberOf(value)), ceiling: (_, value) => Math.ceil(numberOf(value)), round: (_, value) => rounded(numberOf(value)),
  };
  const rounded = (value) => Math.floor(value + 0.5);

  // ---- What scripts use

  const KINDS = { ANY_TYPE: 0, NUMBER_TYPE: 1, STRING_TYPE: 2, BOOLEAN_TYPE: 3, UNORDERED_NODE_ITERATOR_TYPE: 4, ORDERED_NODE_ITERATOR_TYPE: 5, UNORDERED_NODE_SNAPSHOT_TYPE: 6, ORDERED_NODE_SNAPSHOT_TYPE: 7, ANY_UNORDERED_NODE_TYPE: 8, FIRST_ORDERED_NODE_TYPE: 9 };
  class XPathResult {
    constructor(value, kind) {
      const type = kind || (typeof value === "number" ? 1 : typeof value === "string" ? 2 : typeof value === "boolean" ? 3 : 4);
      if (type > 3 && !Array.isArray(value)) throw new TypeError("The result is not a node set, and therefore cannot be converted to the desired type.");
      if ([5, 7, 9].includes(type)) inOrder(value);
      Object.defineProperties(this, { resultType: { value: type, enumerable: true }, _value: { value }, _at: { value: 0, writable: true }, _changes: { value: changes } });
    }
    _as(types, read) { if (!types.includes(this.resultType)) throw new TypeError("The result type is not the one asked for."); return read(this._value); }
    get numberValue() { return this._as([1], numberOf); }
    get stringValue() { return this._as([2], stringOf); }
    get booleanValue() { return this._as([3], truth); }
    get singleNodeValue() { return this._as([8, 9], (nodes) => nodes[0] ?? null); }
    get snapshotLength() { return this._as([6, 7], (nodes) => nodes.length); }
    get invalidIteratorState() { return [4, 5].includes(this.resultType) && this._changes !== changes; }
    iterateNext() { return this._as([4, 5], (nodes) => { if (this.invalidIteratorState) throw new DOMException("The document has mutated since the result was returned.", "InvalidStateError"); return nodes[this._at++] ?? null; }); }
    snapshotItem(at) { return this._as([6, 7], (nodes) => nodes[at] ?? null); }
  }
  for (const [name, value] of Object.entries(KINDS)) for (const holder of [XPathResult, XPathResult.prototype]) Object.defineProperty(holder, name, { value, enumerable: true });
  const made = new Map();
  class XPathExpression {
    evaluate(node, kind = 0) { resolver = this._resolver; try { return new XPathResult(this._run({ node, at: 1, size: 1 }), kind); } finally { resolver = null; } }
  }
  class XPathEvaluator {
    createExpression(text, resolver = null) { text = String(text); if (!made.has(text)) made.set(text, parse(text)); const expression = new XPathExpression(); Object.defineProperties(expression, { _run: { value: made.get(text) }, _resolver: { value: resolver } }); return expression; }
    createNSResolver(node) { return node; }
    evaluate(text, node, resolver = null, kind = 0) { return this.createExpression(text, resolver).evaluate(node, kind); }
  }
  return titled({ XPathEvaluator, XPathExpression, XPathResult });
});
