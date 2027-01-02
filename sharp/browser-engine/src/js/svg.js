// ---- SVG elements, whose classes are made when a page first has one

// Each tag with its class, what that is a kind of, and the lengths it has, with the length an absent attribute stands for.
const SHAPES = {
  svg: ["SVGSVGElement", "SVGGraphicsElement", "x y width=100% height=100%"], g: ["SVGGElement", "SVGGraphicsElement"], defs: ["SVGDefsElement", "SVGGraphicsElement"], a: ["SVGAElement", "SVGGraphicsElement"],
  use: ["SVGUseElement", "SVGGraphicsElement", "x y width height"], image: ["SVGImageElement", "SVGGraphicsElement", "x y width height"], foreignObject: ["SVGForeignObjectElement", "SVGGraphicsElement", "x y width height"],
  switch: ["SVGSwitchElement", "SVGGraphicsElement"], symbol: ["SVGSymbolElement", "SVGGraphicsElement"], path: ["SVGPathElement", "SVGGeometryElement"], rect: ["SVGRectElement", "SVGGeometryElement", "x y width height rx ry"],
  circle: ["SVGCircleElement", "SVGGeometryElement", "cx cy r"], ellipse: ["SVGEllipseElement", "SVGGeometryElement", "cx cy rx ry"], line: ["SVGLineElement", "SVGGeometryElement", "x1 y1 x2 y2"],
  polygon: ["SVGPolygonElement", "SVGGeometryElement"], polyline: ["SVGPolylineElement", "SVGGeometryElement"], text: ["SVGTextElement", "SVGTextPositioningElement"], tspan: ["SVGTSpanElement", "SVGTextPositioningElement"],
  textPath: ["SVGTextPathElement", "SVGTextContentElement"], title: ["SVGTitleElement", "SVGElement"], desc: ["SVGDescElement", "SVGElement"], style: ["SVGStyleElement", "SVGElement"], script: ["SVGScriptElement", "SVGElement"],
  stop: ["SVGStopElement", "SVGElement"], linearGradient: ["SVGLinearGradientElement", "SVGGradientElement", "x1=0% y1=0% x2=100% y2=0%"], radialGradient: ["SVGRadialGradientElement", "SVGGradientElement", "cx=50% cy=50% r=50% fx=50% fy=50%"],
  clipPath: ["SVGClipPathElement", "SVGElement"], mask: ["SVGMaskElement", "SVGElement", "x=-10% y=-10% width=120% height=120%"], filter: ["SVGFilterElement", "SVGElement", "x=-10% y=-10% width=120% height=120%"],
  pattern: ["SVGPatternElement", "SVGElement", "x y width height"], marker: ["SVGMarkerElement", "SVGElement", "refX refY markerWidth=3 markerHeight=3"],
};
const UNITS = ["", "", "%", "em", "ex", "px", "cm", "mm", "in", "pt", "pc"];
const ALIGNED = ["none", "xMinYMin", "xMidYMin", "xMaxYMin", "xMinYMid", "xMidYMid", "xMaxYMid", "xMinYMax", "xMidYMax", "xMaxYMax"];

class SVGGraphicsElement extends SVGElement {}
const animated = (type, baseVal) => ({ __proto__: type.prototype, baseVal, animVal: baseVal });
const drawn = once(() => {
  const numbers = (text) => (text?.match(/[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/gi) ?? []).map(Number);
  // What the nearest `svg` shows, which shares are of.
  const room = (element) => {
    const svg = element.ownerSVGElement;
    if (!svg) return [window.innerWidth, window.innerHeight];
    const box = numbers(svg.getAttribute("viewBox"));
    return box.length === 4 ? [box[2], box[3]] : [svg.clientWidth, svg.clientHeight];
  };
  const size = (element, name, unit) => {
    if (unit < 2 || unit === 5) return 1;
    if (unit === 2) { const [width, height] = room(element); return (/^(x|cx|fx|rx|width|markerWidth|refX|x[12])$/.test(name) ? width : /^(y|cy|fy|ry|height|markerHeight|refY|y[12])$/.test(name) ? height : Math.sqrt((width * width + height * height) / 2)) / 100; }
    if (unit < 5) return (parseFloat(getComputedStyleOf(element).fontSize) || 16) / (unit === 4 ? 2 : 1);
    return [96 / 2.54, 96 / 25.4, 96, 96 / 72, 16][unit - 6];
  };
  const getComputedStyleOf = (element) => styleOf(COMPUTED, element, null);
  class SVGLength {
    get _parts() { const [, number, unit] = /^\s*([-+.\de]*?)(%|[a-z]*)\s*$/i.exec(this._element ? this._element.getAttribute(this._name) ?? this._absent : this._text) ?? []; const at = UNITS.lastIndexOf((unit ?? "").toLowerCase()); return [Number(number) || 0, at < 0 ? 0 : at]; }
    _write(text) { if (this._element) this._element.setAttribute(this._name, text); else this._text = text; }
    get unitType() { return this._parts[1]; }
    get value() { const [number, unit] = this._parts; return number * size(this._element ?? document.documentElement, this._name, unit); }
    set value(value) { const [, unit] = this._parts; this._write(`${Number((value / size(this._element ?? document.documentElement, this._name, unit)).toPrecision(6))}${UNITS[unit]}`); }
    get valueInSpecifiedUnits() { return this._parts[0]; }
    set valueInSpecifiedUnits(value) { this._write(`${Number(value)}${UNITS[this._parts[1]]}`); }
    get valueAsString() { const [number, unit] = this._parts; return `${number}${UNITS[unit]}`; }
    set valueAsString(text) { this._write(String(text)); }
    newValueSpecifiedUnits(unit, value) { this._write(`${Number(value)}${UNITS[unit]}`); }
    convertToSpecifiedUnits(unit) { const value = this.value; this._write(`${Number((value / size(this._element ?? document.documentElement, this._name, unit)).toPrecision(6))}${UNITS[unit]}`); }
  }
  Object.assign(SVGLength, Object.fromEntries(["UNKNOWN", "NUMBER", "PERCENTAGE", "EMS", "EXS", "PX", "CM", "MM", "IN", "PT", "PC"].map((name, at) => [`SVG_LENGTHTYPE_${name}`, at])));
  class SVGTransform {
    constructor(type = 1, matrix = new (geometry().DOMMatrix)(), angle = 0) { Object.assign(this, { type, matrix, angle }); }
    setMatrix(matrix) { Object.assign(this, { type: 1, matrix, angle: 0 }); this._list?._write(); }
    setTranslate(x, y) { Object.assign(this, { type: 2, matrix: new (geometry().DOMMatrix)([1, 0, 0, 1, x, y]), angle: 0 }); this._list?._write(); }
    setScale(x, y) { Object.assign(this, { type: 3, matrix: new (geometry().DOMMatrix)([x, 0, 0, y, 0, 0]), angle: 0 }); this._list?._write(); }
    setRotate(angle, x, y) { Object.assign(this, { type: 4, matrix: turned(angle, x, y), angle, _about: [x, y] }); this._list?._write(); }
    _text() {
      const { a, b, c, d, e, f } = this.matrix;
      if (this.type === 2) return `translate(${e} ${f})`;
      if (this.type === 3) return `scale(${a} ${d})`;
      if (this.type === 4) return `rotate(${[this.angle, ...this._about?.some(Boolean) ? this._about : []].join(" ")})`;
      if (this.type > 4) return `skew${this.type === 5 ? "X" : "Y"}(${this.angle})`;
      return `matrix(${[a, b, c, d, e, f].join(" ")})`;
    }
  }
  Object.assign(SVGTransform, Object.fromEntries(["UNKNOWN", "MATRIX", "TRANSLATE", "SCALE", "ROTATE", "SKEWX", "SKEWY"].map((name, at) => [`SVG_TRANSFORM_${name}`, at])));
  const turned = (angle, x = 0, y = 0) => { const by = angle * Math.PI / 180, cos = Math.cos(by), sin = Math.sin(by); return new (geometry().DOMMatrix)([cos, sin, -sin, cos, x - cos * x + sin * y, y - sin * x - cos * y]); };
  const transforms = (text) => [...(text ?? "").matchAll(/(\w+)\s*\(([^)]*)\)/g)].map(([, kind, given]) => {
    const [one = 0, two, three] = numbers(given), made = new SVGTransform();
    if (kind === "translate") made.setTranslate(one, two ?? 0);
    else if (kind === "scale") made.setScale(one, two ?? one);
    else if (kind === "rotate") made.setRotate(one, two ?? 0, three ?? 0);
    else if (kind === "matrix") made.setMatrix(new (geometry().DOMMatrix)(numbers(given)));
    else { const lean = Math.tan(one * Math.PI / 180); made.setMatrix(new (geometry().DOMMatrix)(kind === "skewX" ? [1, 0, lean, 1, 0, 0] : [1, lean, 0, 1, 0, 0])); made.type = kind === "skewX" ? 5 : 6; made.angle = one; }
    return made;
  });
  // A list that an attribute holds. What is changed in it is written back.
  class SVGList {
    constructor(element, name, read, write) {
      Object.defineProperties(this, { _element: { value: element }, _name: { value: name }, _read: { value: read }, _told: { value: write }, _text: { value: null, writable: true }, _all: { value: [], writable: true } });
      return new Proxy(this, { get: (target, key) => typeof key === "string" && /^\d+$/.test(key) ? target._items[key] : Reflect.get(target, key, target), has: (target, key) => typeof key === "string" && /^\d+$/.test(key) ? key in target._items : key in target });
    }
    get _items() {
      const text = this._element.getAttribute(this._name);
      if (text !== this._text) { this._text = text; this._all = this._read(text); for (const one of this._all) Object.defineProperty(one, "_list", { value: this, configurable: true }); }
      return this._all;
    }
    _write() { this._text = this._all.map(this._told).join(" "); this._element.setAttribute(this._name, this._text); }
    _with(one) { Object.defineProperty(one, "_list", { value: this, configurable: true }); return one; }
    get numberOfItems() { return this._items.length; }
    get length() { return this._items.length; }
    getItem(at) { const one = this._items[at]; if (!one) throw new DOMException(`The index provided (${at}) is greater than or equal to the maximum bound (${this._items.length}).`, "IndexSizeError"); return one; }
    clear() { this._items.length = 0; this._write(); }
    initialize(one) { this._items.splice(0, Infinity, this._with(one)); this._write(); return one; }
    appendItem(one) { this._items.push(this._with(one)); this._write(); return one; }
    insertItemBefore(one, at) { this._items.splice(at, 0, this._with(one)); this._write(); return one; }
    replaceItem(one, at) { this.getItem(at); this._all[at] = this._with(one); this._write(); return one; }
    removeItem(at) { const one = this.getItem(at); this._all.splice(at, 1); this._write(); return one; }
    [Symbol.iterator]() { return this._items[Symbol.iterator](); }
  }
  class SVGTransformList extends SVGList {
    consolidate() { const all = this._items; if (!all.length) return null; const one = new SVGTransform(1, all.map((each) => each.matrix).reduce((whole, next) => whole.multiply(next))); return this.initialize(one); }
    createSVGTransformFromMatrix(matrix) { return new SVGTransform(1, new (geometry().DOMMatrix)([matrix.a, matrix.b, matrix.c, matrix.d, matrix.e, matrix.f])); }
  }
  class SVGPointList extends SVGList {}
  class SVGPoint extends geometry().DOMPoint {}
  Object.defineProperty(SVGPoint.prototype, Symbol.toStringTag, { value: "SVGPoint", configurable: true });
  const points = (text) => { const all = numbers(text), made = []; for (let i = 0; i + 1 < all.length; i += 2) made.push(new SVGPoint(all[i], all[i + 1])); return made; };
  class SVGAnimatedLength {} class SVGAnimatedRect {} class SVGAnimatedTransformList {} class SVGAnimatedPreserveAspectRatio {} class SVGPreserveAspectRatio {} class SVGAnimatedNumber {} class SVGAnimatedEnumeration {}
  return tagged({ SVGLength, SVGTransform, SVGTransformList, SVGPointList, SVGPoint, SVGAnimatedLength, SVGAnimatedRect, SVGAnimatedTransformList, SVGAnimatedPreserveAspectRatio, SVGPreserveAspectRatio, SVGAnimatedNumber, SVGAnimatedEnumeration, numbers, transforms, points });
});

const hrefs = { href: { get() { const element = this; return { __proto__: SVGAnimatedString.prototype, get baseVal() { return element.getAttribute("href") ?? element.getAttribute("xlink:href") ?? ""; }, set baseVal(value) { element.setAttribute("href", value); }, get animVal() { return this.baseVal; } }; }, enumerable: true, configurable: true } };
const boxed = {
  viewBox: { get() { const [x = 0, y = 0, width = 0, height = 0] = drawn().numbers(this.getAttribute("viewBox")); return animated(drawn().SVGAnimatedRect, new DOMRect(x, y, width, height)); }, enumerable: true, configurable: true },
  preserveAspectRatio: { get() { const [align = "xMidYMid", how = "meet"] = (this.getAttribute("preserveAspectRatio") ?? "").split(/\s+/).filter(Boolean); return animated(drawn().SVGAnimatedPreserveAspectRatio, { __proto__: drawn().SVGPreserveAspectRatio.prototype, align: ALIGNED.indexOf(align) + 1, meetOrSlice: how === "slice" ? 2 : 1 }); }, enumerable: true, configurable: true },
};
const svgTypes = { SVGElement, SVGGraphicsElement };
const SVG_MEMBERS = {
  SVGSVGElement: () => ({
    createSVGPoint() { return new (drawn().SVGPoint)(); }, createSVGMatrix() { return new (geometry().DOMMatrix)(); }, createSVGRect() { return new DOMRect(); }, createSVGNumber() { return { value: 0 }; },
    createSVGLength() { return Object.assign(Object.create(drawn().SVGLength.prototype), { _text: "0", _name: "x" }); }, createSVGTransform() { return new (drawn().SVGTransform)(); },
    createSVGTransformFromMatrix(matrix) { return drawn().SVGTransformList.prototype.createSVGTransformFromMatrix(matrix); },
    getElementById(id) { return this.querySelector(`#${CSS.escape(id)}`); }, get currentScale() { return 1; }, suspendRedraw() { return 0; }, unsuspendRedraw() {}, pauseAnimations() {}, unpauseAnimations() {}, animationsPaused() { return false; }, getCurrentTime() { return 0; }, setCurrentTime() {},
  }),
  SVGGeometryElement: () => ({ isPointInFill() { return false; }, isPointInStroke() { return false; }, get pathLength() { return animated(drawn().SVGAnimatedNumber, Number(this.getAttribute("pathLength")) || 0); } }),
};
for (const [names, all] of [["SVGSVGElement SVGSymbolElement SVGMarkerElement SVGPatternElement", boxed], ["SVGAElement SVGUseElement SVGImageElement SVGGradientElement SVGPatternElement SVGTextPathElement SVGScriptElement", hrefs], ["SVGImageElement", { preserveAspectRatio: boxed.preserveAspectRatio }]]) for (const name of names.split(" ")) { const before = SVG_MEMBERS[name]; SVG_MEMBERS[name] = () => Object.defineProperties(before?.() ?? {}, all); }
for (const name of ["SVGPolygonElement", "SVGPolylineElement"]) SVG_MEMBERS[name] = () => ({ get points() { const { SVGPointList, points } = drawn(); return this._points ??= new SVGPointList(this, "points", points, (one) => `${one.x},${one.y}`); }, get animatedPoints() { return this.points; } });
Object.defineProperty(SVGGraphicsElement.prototype, "transform", { get() { const { SVGTransformList, SVGAnimatedTransformList, transforms } = drawn(); return this._transform ??= animated(SVGAnimatedTransformList, new SVGTransformList(this, "transform", transforms, (one) => one._text())); }, enumerable: true, configurable: true });

const SVG_ABOVE = { SVGGeometryElement: "SVGGraphicsElement", SVGTextContentElement: "SVGGraphicsElement", SVGTextPositioningElement: "SVGTextContentElement", SVGGradientElement: "SVGElement" };
function svgType(name, above = SVG_ABOVE[name], lengths = "") {
  if (svgTypes[name]) return svgTypes[name];
  const made = svgTypes[name] = { [name]: class extends svgType(above) {} }[name];
  Object.defineProperties(made.prototype, Object.getOwnPropertyDescriptors(SVG_MEMBERS[name]?.() ?? {}));
  for (const one of lengths.split(" ").filter(Boolean)) {
    const [property, absent = "0"] = one.split("=");
    Object.defineProperty(made.prototype, property, { get() { return (this._lengths ??= {})[property] ??= animated(drawn().SVGAnimatedLength, Object.assign(Object.create(drawn().SVGLength.prototype), { _element: this, _name: property, _absent: absent })); }, enumerable: true, configurable: true });
  }
  Object.defineProperty(made.prototype, Symbol.toStringTag, { value: name, configurable: true });
  return made;
}
const svgClass = (tag) => svgClasses[tag] ??= Object.hasOwn(SHAPES, tag) ? svgType(...SHAPES[tag]) : SVGElement;
// The pages that draw have these two, with their signs.
svgClass("svg");
svgClass("path");
const SVG_NAMES = [...Object.values(SHAPES).map(([name]) => name), ...Object.keys(SVG_ABOVE)];
const SVG_VALUES = ["SVGLength", "SVGTransform", "SVGTransformList", "SVGPointList", "SVGPoint", "SVGAnimatedLength", "SVGAnimatedRect", "SVGAnimatedTransformList", "SVGAnimatedPreserveAspectRatio", "SVGPreserveAspectRatio", "SVGAnimatedNumber", "SVGAnimatedEnumeration"];
const svgNamed = (name) => { for (const tag of Object.keys(SHAPES)) if (SHAPES[tag][0] === name) return { [name]: svgClass(tag) }; return { [name]: svgType(name) }; };
