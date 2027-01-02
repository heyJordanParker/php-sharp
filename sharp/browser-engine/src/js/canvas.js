// Canvases. A context writes down what it is told to draw, and the browser draws it once somebody looks at the pixels.

// What few pages use is made when a page first asks for it, so the others open as fast without it.
const once = (make) => { let made; return () => made ??= make(); };

const titled = (made) => { for (const [name, one] of Object.entries(made)) if (/^[A-Z]/.test(name) && !Object.hasOwn(one.prototype, Symbol.toStringTag)) Object.defineProperty(one.prototype, Symbol.toStringTag, { value: name, configurable: true }); return made; };

const drawing = once(() => {
  const OPERATIONS = ["source-over", "source-in", "source-out", "source-atop", "destination-over", "destination-in", "destination-out", "destination-atop", "lighter", "copy", "xor", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn", "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity"];
  const STATE = 0, CLIP = 1, FILL = 2, STROKE = 3, TEXT = 4, IMAGE = 5, CLEAR = 6;
  const MOST = 400000;
  const newKey = () => loop.keys = (loop.keys ?? 0) + 1;
  const finite = (...numbers) => numbers.every((one) => Number.isFinite(Number(one)));
  const wrongValue = (message) => new DOMException(message, "IndexSizeError");

  // ---- Paths, kept as numbers: what each part is, and its points.

  const MOVE = 0, LINE = 1, QUAD = 2, CUBE = 3, CLOSE = 4, POINTS = [1, 1, 2, 3, 0];
  const through = ([a, b, c, d, e, f], x, y) => [a * x + c * y + e, b * x + d * y + f];
  const times = ([a, b, c, d, e, f], [g, h, i, j, k, l]) => [a * g + c * h, b * g + d * h, a * i + c * j, b * i + d * j, a * k + c * l + e, b * k + d * l + f];
  const PLAIN = [1, 0, 0, 1, 0, 0];
  function inverse([a, b, c, d, e, f]) { const by = a * d - b * c; return by ? [d / by, -b / by, -c / by, a / by, (c * f - d * e) / by, (b * e - a * f) / by] : null; }
  const isPlain = (place) => place.every((one, index) => one === PLAIN[index]);
  function moved(path, place) {
    if (isPlain(place)) return path;
    const out = [];
    for (let at = 0; at < path.length;) { const part = path[at]; out.push(part); at += 1; for (let count = POINTS[part]; count; count -= 1, at += 2) out.push(...through(place, path[at], path[at + 1])); }
    return out;
  }
  const rectangle = (x, y, width, height) => [MOVE, x, y, LINE, x + width, y, LINE, x + width, y + height, LINE, x, y + height, CLOSE];
  // Each quarter of an arc as one curve.
  function arc(x, y, across, down, turn, from, to, back) {
    const WHOLE = Math.PI * 2;
    let sweep = to - from;
    if (back ? sweep <= -WHOLE : sweep >= WHOLE) sweep = back ? -WHOLE : WHOLE;
    else { sweep %= WHOLE; if (back && sweep > 0) sweep -= WHOLE; else if (!back && sweep < 0) sweep += WHOLE; }
    const place = times([Math.cos(turn), Math.sin(turn), -Math.sin(turn), Math.cos(turn), x, y], [across, 0, 0, down, 0, 0]);
    const parts = Math.max(1, Math.ceil(Math.abs(sweep) / (Math.PI / 2) - 1e-9)), step = sweep / parts, reach = 4 / 3 * Math.tan(step / 4);
    const out = [LINE, ...through(place, Math.cos(from), Math.sin(from))];
    if (!sweep) return out;
    for (let index = 0; index < parts; index += 1) {
      const a = from + step * index, b = a + step;
      out.push(CUBE, ...through(place, Math.cos(a) - reach * Math.sin(a), Math.sin(a) + reach * Math.cos(a)), ...through(place, Math.cos(b) + reach * Math.sin(b), Math.sin(b) - reach * Math.cos(b)), ...through(place, Math.cos(b), Math.sin(b)));
    }
    return out;
  }
  const building = {
    // Where the path is, in the coordinates of the one who adds to it.
    _last() { const path = this._path, back = path.length ? inverse(this._to()) : null; return back && through(back, path[path.length - 2], path[path.length - 1]); },
    _add(part) {
      // A path that starts with anything but a move starts at the first point of that.
      if (!this._path.length && part[0] !== MOVE) part = part[0] === LINE ? [MOVE, ...part.slice(1)] : [MOVE, part[1], part[2], ...part];
      const placed = moved(part, this._to());
      if (placed[0] === MOVE) this._from = [placed[1], placed[2]];
      for (const one of placed) this._path.push(one);
    },
    moveTo(x, y) { if (finite(x, y)) this._add([MOVE, +x, +y]); },
    lineTo(x, y) { if (finite(x, y)) this._add([LINE, +x, +y]); },
    quadraticCurveTo(a, b, x, y) { if (finite(a, b, x, y)) this._add([QUAD, +a, +b, +x, +y]); },
    bezierCurveTo(a, b, c, d, x, y) { if (finite(a, b, c, d, x, y)) this._add([CUBE, +a, +b, +c, +d, +x, +y]); },
    closePath() { if (this._path.length) this._path.push(CLOSE, MOVE, ...this._from); },
    rect(x, y, width, height) { if (finite(x, y, width, height)) { this._add(rectangle(+x, +y, +width, +height)); this._add([MOVE, +x, +y]); } },
    arc(x, y, radius, from, to, back = false) { this._arc(x, y, radius, radius, 0, from, to, back); },
    ellipse(x, y, across, down, turn, from, to, back = false) { this._arc(x, y, across, down, turn, from, to, back); },
    _arc(x, y, across, down, turn, from, to, back) {
      if (!finite(x, y, across, down, turn, from, to)) return;
      if (across < 0 || down < 0) throw wrongValue(`The ${across === down ? "radius" : "major-axis radius"} provided (${Math.min(across, down)}) is negative.`);
      this._add(arc(+x, +y, +across, +down, +turn, +from, +to, !!back));
    },
    arcTo(x1, y1, x2, y2, radius) {
      if (!finite(x1, y1, x2, y2, radius)) return;
      if (radius < 0) throw wrongValue(`The radius provided (${radius}) is negative.`);
      const last = this._last();
      if (!last) return this.moveTo(x1, y1);
      const [x0, y0] = last, before = [x0 - x1, y0 - y1], after = [x2 - x1, y2 - y1], a = Math.hypot(...before), b = Math.hypot(...after), cross = before[0] * after[1] - before[1] * after[0];
      if (!a || !b || !radius || Math.abs(cross) < 1e-9 * a * b) return this.lineTo(x1, y1);
      const angle = Math.acos((before[0] * after[0] + before[1] * after[1]) / (a * b)), along = radius / Math.tan(angle / 2), out = radius / Math.sin(angle / 2);
      const from = [x1 + before[0] / a * along, y1 + before[1] / a * along], to = [x1 + after[0] / b * along, y1 + after[1] / b * along];
      const middle = [before[0] / a + after[0] / b, before[1] / a + after[1] / b], far = Math.hypot(...middle), center = [x1 + middle[0] / far * out, y1 + middle[1] / far * out];
      this._add(arc(...center, radius, radius, 0, Math.atan2(from[1] - center[1], from[0] - center[0]), Math.atan2(to[1] - center[1], to[0] - center[0]), cross > 0));
    },
    roundRect(x, y, width, height, radii = 0) {
      if (!finite(x, y, width, height)) return;
      const all = (typeof radii === "object" && radii !== null && Symbol.iterator in radii ? [...radii] : [radii]).map((one) => typeof one === "object" ? [one.x ?? 0, one.y ?? 0] : [+one, +one]);
      if (!all.length || all.length > 4) throw new RangeError(`${all.length} radii provided. Between one and four radii are necessary.`);
      if (all.some(([a, b]) => a < 0 || b < 0)) throw new RangeError("Radius value is negative.");
      let [a, b = a, c = a, d = b] = all;
      if (width < 0) { x += width; width = -width; [a, b, c, d] = [b, a, d, c]; }
      if (height < 0) { y += height; height = -height; [a, b, c, d] = [d, c, b, a]; }
      const by = Math.min(1, width / (a[0] + b[0]), width / (c[0] + d[0]), height / (b[1] + c[1]), height / (a[1] + d[1]));
      const corner = (one) => one.map((radius) => radius * by);
      [a, b, c, d] = [a, b, c, d].map(corner);
      const Q = Math.PI / 2, out = [MOVE, x + a[0], y];
      out.push(...arc(x + width - b[0], y + b[1], ...b, 0, -Q, 0), ...arc(x + width - c[0], y + height - c[1], ...c, 0, 0, Q), ...arc(x + d[0], y + height - d[1], ...d, 0, Q, Q * 2), ...arc(x + a[0], y + a[1], ...a, 0, Q * 2, Q * 3), CLOSE);
      this._add(out);
      this._add([MOVE, x, y]);
    },
  };
  class Path2D {
    constructor(from) { this._path = from instanceof Path2D ? [...from._path] : typeof from === "string" ? native.canvasPath(from) : []; const last = this._path.lastIndexOf(CLOSE); this._from = from?._from ?? this._path.slice(1, 3); if (last > 0 && last === this._path.length - 1) this._path.push(MOVE, ...this._from); }
    _to() { return PLAIN; }
    addPath(path, place) { this._path.push(...moved(path._path, place ? matrixOf(place) : PLAIN)); }
  }
  const matrixOf = (from) => { const made = from instanceof DOMMatrixReadOnly ? from : DOMMatrix.fromMatrix?.(from) ?? new DOMMatrix([from.a ?? from.m11 ?? 1, from.b ?? from.m12 ?? 0, from.c ?? from.m21 ?? 0, from.d ?? from.m22 ?? 1, from.e ?? from.m41 ?? 0, from.f ?? from.m42 ?? 0]); return [made.a, made.b, made.c, made.d, made.e, made.f]; };
  const mix = (type) => { for (const [name, one] of Object.entries(Object.getOwnPropertyDescriptors(building))) Object.defineProperty(type.prototype, name, { ...one, enumerable: name[0] !== "_" }); };
  mix(Path2D);

  // ---- Colors, gradients and patterns

  const colors = new Map();
  function colorOf(text) { if (!colors.has(text)) colors.set(text, native.color(text) ?? null); return colors.get(text); }
  function written([red, green, blue, alpha]) {
    const [r, g, b] = [red, green, blue].map((one) => Math.round(Math.min(Math.max(one, 0), 1) * 255));
    return alpha >= 1 ? "#" + [r, g, b].map((one) => one.toString(16).padStart(2, "0")).join("") : `rgba(${r}, ${g}, ${b}, ${Number(alpha.toFixed(Math.round(alpha * 255) / 255 === alpha ? 6 : 3))})`;
  }
  class CanvasGradient {
    _stops = [];
    addColorStop(at, color) {
      if (!finite(at)) throw new TypeError("Failed to execute 'addColorStop' on 'CanvasGradient': The provided double value is non-finite.");
      if (at < 0 || at > 1) throw wrongValue(`Failed to execute 'addColorStop' on 'CanvasGradient': The provided value (${at}) is outside the range (0.0, 1.0).`);
      const found = colorOf(String(color));
      if (!found) throw new DOMException(`Failed to execute 'addColorStop' on 'CanvasGradient': The value provided ('${color}') could not be parsed as a color.`, "SyntaxError");
      const after = this._stops.findIndex((one) => one[0] > at);
      this._stops.splice(after < 0 ? this._stops.length : after, 0, [+at, ...found]);
    }
    _brush() { return [1, ...this._shape, this._stops.length, ...this._stops.flat()]; }
  }
  class CanvasPattern {
    _place = PLAIN;
    setTransform(place) { this._place = place ? matrixOf(place) : PLAIN; }
    _brush() { return [2, this._key, this._repeat, ...this._place]; }
  }

  // ---- Pixels

  class ImageData {
    constructor(first, second, third, settings) {
      const isMade = typeof first !== "number" && ArrayBuffer.isView(first);
      const width = Math.trunc(isMade ? second : first), height = Math.trunc(isMade ? third ?? first.length / 4 / second : second);
      if (!width) throw wrongValue("Failed to construct 'ImageData': The source width is zero or not a number.");
      if (!height) throw wrongValue("Failed to construct 'ImageData': The source height is zero or not a number.");
      if (isMade && first.length % 4) throw new DOMException("Failed to construct 'ImageData': The input data length is not a multiple of 4.", "InvalidStateError");
      if (isMade && first.length !== width * height * 4) throw wrongValue(`Failed to construct 'ImageData': The input data length is not ${third === undefined ? "a multiple of (4 * width)" : "equal to (4 * width * height)"}.`);
      Object.defineProperties(this, { width: { value: width, enumerable: true }, height: { value: height, enumerable: true }, data: { value: isMade ? first : new Uint8ClampedArray(width * height * 4), enumerable: true }, colorSpace: { value: settings?.colorSpace ?? "srgb", enumerable: true } });
    }
  }
  class ImageBitmap {
    close() { if (this._key) native.canvasForget(this._key); this._key = this.width = this.height = 0; }
  }
  const bitmapOf = (key, width, height, isTainted) => Object.assign(Object.create(ImageBitmap.prototype), { _key: key, width, height, _tainted: isTainted });
  // The pixels of whatever can be drawn, as [key, width, height], or null while there are none. A canvas may change after, so its pixels are copied.
  function pixelsOf(source, keep) {
    if (source instanceof ImageBitmap) { if (!source._key) throw new DOMException("The image source is detached.", "InvalidStateError"); return [source._key, source.width, source.height, source._tainted]; }
    if (source instanceof interfaces.HTMLCanvasElement || source instanceof OffscreenCanvas) {
      if (!source.width || !source.height) throw new DOMException(`The image argument is a canvas element with a width or height of 0.`, "InvalidStateError");
      const key = newKey();
      bitmap(source).flush();
      native.canvasCopy(source._bitmap.key, key);
      keep(key);
      return [key, source.width, source.height, source._bitmap.isTainted];
    }
    if (source instanceof interfaces.HTMLImageElement) {
      const name = source.currentSrc || source.srcset;
      if (source._pixels?.[0] !== name) {
        if (!source.complete || !name) return null;
        const key = newKey(), size = native.canvasImage(source._i, key);
        if (!size) throw new DOMException("The HTMLImageElement provided is in the 'broken' state.", "InvalidStateError");
        const from = new URL(source.currentSrc, document.baseURI);
        source._pixels = [name, [key, ...size, /^https?:$/.test(from.protocol) && from.origin !== location.origin && !source.hasAttribute("crossorigin")]];
      }
      return source._pixels[1];
    }
    if (source instanceof interfaces.HTMLVideoElement) return null;
    throw new TypeError("The provided value is not of type '(CSSImageValue or HTMLCanvasElement or HTMLImageElement or HTMLVideoElement or ImageBitmap or OffscreenCanvas or SVGImageElement or VideoFrame)'.");
  }

  // The pixels of one canvas, and the calls that are still to be drawn on them.
  class Bitmap {
    constructor(canvas) { this.canvas = canvas; this.key = newKey(); this.calls = []; this.texts = []; this.places = new Map(); this.borrowed = []; this.start(); }
    start() { const { canvas } = this; this.width = canvas.width; this.height = canvas.height; this.calls = []; this.isTainted = false; this.forget(); native.canvasSize(this.key, this.width, this.height); this.isDrawn = false; canvas._context?._begin?.(); }
    // An attribute may have changed the size since.
    fit() { const { canvas } = this; if (canvas.width !== this.width || canvas.height !== this.height) this.start(); }
    text(one) { let place = this.places.get(one); if (place === undefined) { place = this.texts.length; this.places.set(one, place); this.texts.push(one); } return place; }
    forget() { for (const key of this.borrowed) native.canvasForget(key); this.borrowed = []; this.texts = []; this.places.clear(); }
    flush() {
      this.fit();
      if (!this.calls.length) return;
      native.canvasDraw(this.key, Float64Array.from(this.calls), this.texts);
      this.calls = [];
      this.isDrawn = true;
      this.forget();
      if (this.canvas._context) this.canvas._context._isTold = false;
    }
    read() { if (this.isTainted) throw new DOMException("Tainted canvases may not be exported.", "SecurityError"); this.flush(); }
  }
  const bitmap = (canvas) => canvas._bitmap ??= new Bitmap(canvas);

  // ---- The context

  const fresh = () => ({ place: PLAIN, clips: [], fill: "#000000", stroke: "#000000", alpha: 1, operation: 0, smooth: true, quality: "low", shadow: [0, 0, 0, 0], blur: 0, x: 0, y: 0, width: 1, cap: "butt", join: "miter", miter: 10, dashes: [], offset: 0, font: "10px sans-serif", em: 10, align: "start", baseline: "alphabetic", direction: "inherit", spacing: "0px", words: "0px", kerning: "auto", stretch: "normal", caps: "normal", rendering: "auto", filter: "none" });
  const fonts = new Map();
  // A font as it is written in a style, as the canvas gives it back, and as the browser takes it.
  function fontOf(text, em) {
    const name = em + text;
    if (!fonts.has(name)) {
      const style = native.styleSet("", "font", text, false), get = (name) => native.styleGet(style, name), size = get("font-size"), found = /^([\d.]+)(px|pt|pc|in|cm|mm|em|rem|%)$/.exec(size);
      const pixels = found ? found[1] * { px: 1, pt: 4 / 3, pc: 16, in: 96, cm: 96 / 2.54, mm: 96 / 25.4, em, rem: 16, "%": em / 100 }[found[2]] : { medium: 16, small: 13, large: 18 }[size];
      if (!pixels) fonts.set(name, null);
      else {
        const weight = { normal: 400, bold: 700, lighter: 100, bolder: 700 }[get("font-weight")] ?? Number(get("font-weight")), slant = get("font-style"), caps = get("font-variant-caps");
        const families = get("font-family").split(/,\s*(?=(?:[^"']*["'][^"']*["'])*[^"']*$)/).map((one) => /^[\w-]+$/.test(one) ? one : `"${one.replace(/^["']|["']$/g, "")}"`).join(", ");
        fonts.set(name, [[slant === "normal" ? "" : slant, caps === "small-caps" ? caps : "", weight === 400 ? "" : weight === 700 ? "bold" : weight, Number(pixels.toFixed(4)) + "px", families].filter(Boolean).join(" "), `${slant === "normal" ? "" : "italic"}|${weight}|${pixels}`, families, pixels]);
      }
    }
    return fonts.get(name);
  }
  class TextMetrics {}
  class CanvasRenderingContext2D {
    constructor(canvas, settings) { Object.defineProperty(this, "canvas", { value: canvas, enumerable: true }); this._settings = settings ?? {}; this._begin(); }
    _begin() { this._state = fresh(); this._kept = []; this._path = []; this._isTold = false; this._clips = null; }
    _to() { return this._state.place; }
    get _bitmap() { const own = bitmap(this.canvas); own.fit(); return own; }

    save() { this._kept.push({ ...this._state }); }
    restore() { const last = this._kept.pop(); if (last) { this._state = last; this._isTold = false; } }
    reset() { bitmap(this.canvas).start(); }
    isContextLost() { return false; }
    getContextAttributes() { return { alpha: true, colorSpace: "srgb", colorType: "unorm8", desynchronized: false, willReadFrequently: false, ...this._settings }; }

    _move(place) { this._state.place = place; this._isTold = false; }
    scale(x, y) { if (finite(x, y)) this._move(times(this._state.place, [+x, 0, 0, +y, 0, 0])); }
    rotate(angle) { if (finite(angle)) this._move(times(this._state.place, [Math.cos(angle), Math.sin(angle), -Math.sin(angle), Math.cos(angle), 0, 0])); }
    translate(x, y) { if (finite(x, y)) this._move(times(this._state.place, [1, 0, 0, 1, +x, +y])); }
    transform(a, b, c, d, e, f) { if (finite(a, b, c, d, e, f)) this._move(times(this._state.place, [+a, +b, +c, +d, +e, +f])); }
    setTransform(a, b, c, d, e, f) { if (a === undefined) this._move(PLAIN); else if (typeof a === "object") this._move(matrixOf(a ?? {})); else if (finite(a, b, c, d, e, f)) this._move([+a, +b, +c, +d, +e, +f]); }
    resetTransform() { this._move(PLAIN); }
    getTransform() { return new DOMMatrix(this._state.place); }

    // Writes down what changed since the last call, and then the call.
    _tell(...call) {
      const own = this._bitmap, state = this._state;
      if (!this._isTold) {
        if (this._clips !== state.clips || !own.calls.length) { if (state.clips.length || this._clips?.length) own.calls.push(CLIP, state.clips.length, ...state.clips.flat()); this._clips = state.clips; }
        own.calls.push(STATE, ...state.place, state.alpha, state.operation, state.smooth ? 1 : 0, ...state.shadow, state.blur, state.x, state.y);
        this._isTold = true;
      }
      for (const part of call) if (typeof part === "number") own.calls.push(part); else for (const one of part) own.calls.push(one);
      if (own.calls.length > MOST) { own.flush(); }
    }
    _brush(style) { if (typeof style === "string") return [0, ...colorOf(style)]; if (style._tainted) this._bitmap.isTainted = true; return style._brush(); }
    _pen() { const state = this._state; return [state.width, ["butt", "round", "square"].indexOf(state.cap), ["miter", "round", "bevel"].indexOf(state.join), state.miter, state.offset, state.dashes.length, ...state.dashes]; }
    // The path and the rule in the arguments of a call, which both may be left out.
    _given(path, rule) { const isPath = path instanceof Path2D; return [isPath ? moved(path._path, this._state.place) : this._path, (isPath ? rule : path) === "evenodd" ? 1 : 0]; }

    beginPath() { this._path = []; }
    fill(first, second) { const [path, rule] = this._given(first, second); if (path.length) this._tell(FILL, this._brush(this._state.fill), rule, path.length, path); }
    stroke(first) { const [path] = this._given(first); if (path.length) this._tell(STROKE, this._brush(this._state.stroke), this._pen(), path.length, path); }
    clip(first, second) { const [path, rule] = this._given(first, second); this._state.clips = [...this._state.clips, [rule, path.length, ...path]]; this._isTold = false; }
    isPointInPath(...given) { const path = given[0] instanceof Path2D ? given.shift() : null, [x, y, rule] = given; const [parts, kind] = path ? this._given(path, rule) : this._given(rule); return finite(x, y) && native.canvasHits(Float64Array.from([x, y, 0, kind, parts.length, ...parts])); }
    isPointInStroke(...given) { const path = given[0] instanceof Path2D ? given.shift() : undefined, [x, y] = given, [parts] = this._given(path); return finite(x, y) && native.canvasHits(Float64Array.from([x, y, 1, ...this._state.place, ...this._pen(), parts.length, ...parts])); }
    drawFocusIfNeeded() {}

    fillRect(x, y, width, height) { if (!finite(x, y, width, height) || !width || !height) return; const path = moved(rectangle(+x, +y, +width, +height), this._state.place); this._tell(FILL, this._brush(this._state.fill), 0, path.length, path); }
    strokeRect(x, y, width, height) { if (!finite(x, y, width, height)) return; const path = moved(rectangle(+x, +y, +width, +height), this._state.place); this._tell(STROKE, this._brush(this._state.stroke), this._pen(), path.length, path); }
    clearRect(x, y, width, height) {
      if (!finite(x, y, width, height)) return;
      const own = this._bitmap, state = this._state, path = moved(rectangle(+x, +y, +width, +height), state.place), [a, b, c, d] = state.place;
      const across = [path[1], path[4], path[7]], down = [path[2], path[5], path[8]];
      // Once all is cleared, what was drawn before doesn't count.
      if (!state.clips.length && !b && !c && a && d && Math.min(...across) <= 0 && Math.min(...down) <= 0 && Math.max(...across) >= own.width && Math.max(...down) >= own.height) {
        own.calls = [];
        own.forget();
        if (own.isDrawn) { native.canvasSize(own.key, own.width, own.height); own.isDrawn = false; }
        this._isTold = false;
        this._clips = null;
        return;
      }
      this._tell(CLEAR, path.length, path);
    }

    createLinearGradient(...shape) { return this._gradient(0, shape, 4); }
    createRadialGradient(...shape) { if (shape[2] < 0 || shape[5] < 0) throw wrongValue(`Failed to execute 'createRadialGradient' on 'CanvasRenderingContext2D': The ${shape[2] < 0 ? "r0" : "r1"} provided is less than 0.`); return this._gradient(1, shape, 6); }
    createConicGradient(angle, x, y) { return this._gradient(2, [x, y, angle], 3); }
    _gradient(kind, shape, count) { if (shape.length < count || !finite(...shape.slice(0, count))) throw new TypeError("The provided double value is non-finite."); return Object.assign(new CanvasGradient(), { _shape: [kind, ...shape.slice(0, count).map(Number), 0, 0, 0, 0].slice(0, 7) }); }
    createPattern(source, repeat) {
      const kind = { "": 3, repeat: 3, "repeat-x": 1, "repeat-y": 2, "no-repeat": 0 }[repeat ?? ""];
      if (kind === undefined) throw new DOMException(`Failed to execute 'createPattern' on 'CanvasRenderingContext2D': The provided type ('${repeat}') is not one of 'repeat', 'no-repeat', 'repeat-x', or 'repeat-y'.`, "SyntaxError");
      const pixels = pixelsOf(source, () => {});
      return pixels && Object.assign(new CanvasPattern(), { _key: pixels[0], _repeat: kind, _tainted: pixels[3] });
    }

    drawImage(source, ...given) {
      if (!finite(...given)) return;
      const own = this._bitmap, borrowed = [], pixels = pixelsOf(source, (key) => borrowed.push(key));
      if (!pixels) return;
      const [key, width, height, isTainted] = pixels;
      let [sx, sy, sw, sh, x, y, w, h] = given.length >= 8 ? given : [0, 0, width, height, given[0], given[1], given[2] ?? width, given[3] ?? height];
      if (!(given.length === 2 || given.length === 4 || given.length === 8)) throw new TypeError(`Failed to execute 'drawImage' on 'CanvasRenderingContext2D': Valid arities are: [3, 5, 9], but ${given.length + 1} arguments provided.`);
      own.borrowed.push(...borrowed);
      if (!sw || !sh || !w || !h) return;
      if (isTainted) own.isTainted = true;
      this._tell(IMAGE, key, sx, sy, sw, sh, x, y, w, h);
    }

    _size() { return fontOf(this._state.font, this._state.em)[3]; }
    // The browser places a text by the whole pixels of its font.
    _sizes(font, text) { const sizes = native.canvasText(font, text); sizes[5] = Math.round(sizes[5]); sizes[6] = Math.round(sizes[6]); return sizes; }
    _font() { const font = fontOf(this._state.font, this._state.em); return `${font[1]}|${parseFloat(this._state.spacing) || 0}|${font[2]}`; }
    // How far the line of a text stands from where it is told to be: to the left, and down.
    _shift([width, , , , , up, down, high, low]) {
      const { align, baseline, direction } = this._state, isBack = (direction === "inherit" ? this.canvas.isConnected && getComputedStyle(this.canvas).direction : direction) === "rtl";
      const side = align === "start" ? (isBack ? "right" : "left") : align === "end" ? (isBack ? "left" : "right") : align;
      const size = this._size() / (high + low || 1);
      return [side === "left" ? 0 : side === "center" ? width / 2 : width, { top: high * size, hanging: up * 0.8, middle: (high - low) * size / 2, alphabetic: 0, ideographic: -down, bottom: -low * size }[baseline]];
    }
    _write(text, x, y, most, pen) {
      if (!finite(x, y) || (most !== undefined && !(most > 0))) return;
      const own = this._bitmap, font = this._font(), words = String(text).replace(/[\t\n\f\r\v]/g, " "), sizes = this._sizes(font, words), [left, down] = this._shift(sizes);
      const isNarrow = most !== undefined && sizes[0] > most, by = isNarrow ? most / sizes[0] : 1;
      const brush = this._brush(pen ? this._state.stroke : this._state.fill);
      this._tell(TEXT, pen ? 1 : 0, brush, pen ? this._pen() : [], own.text(words), own.text(font), x - left * by, +y + down, isNarrow ? most : -1, sizes[0]);
    }
    fillText(text, x, y, most) { this._write(text, x, y, most, false); }
    strokeText(text, x, y, most) { this._write(text, x, y, most, true); }
    measureText(text) {
      const sizes = this._sizes(this._font(), String(text).replace(/[\t\n\f\r\v]/g, " ")), [width, left, right, up, down, above, below, high, low] = sizes, [back, shift] = this._shift(sizes), size = this._size() / (high + low || 1);
      const zero = (number) => number || 0;
      return Object.assign(new TextMetrics(), { width, actualBoundingBoxLeft: zero(back - left), actualBoundingBoxRight: zero(right - back), fontBoundingBoxAscent: above - shift, fontBoundingBoxDescent: below + shift, actualBoundingBoxAscent: zero(up - shift), actualBoundingBoxDescent: zero(down + shift), emHeightAscent: size * high - shift, emHeightDescent: size * low + shift, hangingBaseline: above * 0.8 - shift, alphabeticBaseline: zero(-shift), ideographicBaseline: -below - shift });
    }

    createImageData(width, height) { return typeof width === "object" ? new ImageData(width.width, width.height) : new ImageData(Math.abs(width), Math.abs(height)); }
    getImageData(x, y, width, height) {
      if (!finite(x, y, width, height)) throw new TypeError("Failed to execute 'getImageData' on 'CanvasRenderingContext2D': Value is not of type 'long'.");
      [x, y, width, height] = [x, y, width, height].map(Math.trunc);
      if (!width || !height) throw wrongValue(`Failed to execute 'getImageData' on 'CanvasRenderingContext2D': The source ${width ? "height" : "width"} is 0.`);
      if (width < 0) { x += width; width = -width; }
      if (height < 0) { y += height; height = -height; }
      const own = this._bitmap;
      if (own.isTainted) throw new DOMException("Failed to execute 'getImageData' on 'CanvasRenderingContext2D': The canvas has been tainted by cross-origin data.", "SecurityError");
      own.flush();
      return new ImageData(new Uint8ClampedArray(native.canvasRead(own.key, x, y, width, height)), width, height);
    }
    putImageData(image, x, y, fromX = 0, fromY = 0, width = image.width, height = image.height) {
      const own = this._bitmap, { data } = image;
      own.flush();
      if (width < 0) { fromX += width; width = -width; }
      if (height < 0) { fromY += height; height = -height; }
      native.canvasWrite(own.key, Math.trunc(x), Math.trunc(y), image.width, data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength), fromX, fromY, width, height);
      own.isDrawn = true;
    }

    get fillStyle() { const { fill } = this._state; return typeof fill === "string" ? written(colorOf(fill)) : fill; }
    set fillStyle(value) { this._style("fill", value); }
    get strokeStyle() { const { stroke } = this._state; return typeof stroke === "string" ? written(colorOf(stroke)) : stroke; }
    set strokeStyle(value) { this._style("stroke", value); }
    _style(kind, value) { if (value instanceof CanvasGradient || value instanceof CanvasPattern) this._state[kind] = value; else { const text = String(value).trim(); if (/^currentcolor$/i.test(text)) this._state[kind] = this.canvas.isConnected ? getComputedStyle(this.canvas).color : "#000000"; else if (colorOf(text)) this._state[kind] = text; } }
    get shadowColor() { return written(this._state.shadow); }
    set shadowColor(value) { const found = colorOf(String(value)); if (found) { this._state.shadow = found; this._isTold = false; } }
    get globalCompositeOperation() { return OPERATIONS[this._state.operation]; }
    set globalCompositeOperation(value) { const found = OPERATIONS.indexOf(String(value)); if (found >= 0) { this._state.operation = found; this._isTold = false; } }
    get font() { return fontOf(this._state.font, this._state.em)[0]; }
    set font(value) { const text = String(value), em = /\d(em|ex|ch|%)/.test(text) && this.canvas.isConnected ? parseFloat(getComputedStyle(this.canvas).fontSize) : 10; if (fontOf(text, em)) { this._state.font = text; this._state.em = em; } }
    get filter() { return this._state.filter; }
    set filter(value) { this._state.filter = String(value); if (this._state.filter !== "none") native.gap(`The page draws on a canvas with the filter "${value}", which its picture doesn't show.`); }
    getLineDash() { return [...this._state.dashes]; }
    setLineDash(dashes) { const all = [...dashes].map(Number); if (all.every((one) => Number.isFinite(one) && one >= 0)) this._state.dashes = all.length % 2 ? [...all, ...all] : all; }
  }
  mix(CanvasRenderingContext2D);
  const among = (...names) => (value) => names.includes(String(value)) ? String(value) : undefined;
  const number = (holds) => (value) => { const one = Number(value); return Number.isFinite(one) && holds(one) ? one : undefined; };
  const length = (value) => /^-?[\d.]+px$/.test(String(value)) ? String(value) : undefined;
  const settings = {
    globalAlpha: ["alpha", number((one) => one >= 0 && one <= 1)], lineWidth: ["width", number((one) => one > 0)], miterLimit: ["miter", number((one) => one > 0)], lineDashOffset: ["offset", number(() => true)],
    shadowBlur: ["blur", number((one) => one >= 0)], shadowOffsetX: ["x", number(() => true)], shadowOffsetY: ["y", number(() => true)], imageSmoothingEnabled: ["smooth", (value) => !!value], imageSmoothingQuality: ["quality", among("low", "medium", "high")],
    lineCap: ["cap", among("butt", "round", "square")], lineJoin: ["join", among("miter", "round", "bevel")], textAlign: ["align", among("start", "end", "left", "right", "center")], textBaseline: ["baseline", among("top", "hanging", "middle", "alphabetic", "ideographic", "bottom")],
    direction: ["direction", among("ltr", "rtl", "inherit")], letterSpacing: ["spacing", length], wordSpacing: ["words", length], fontKerning: ["kerning", among("auto", "normal", "none")], fontStretch: ["stretch", String], fontVariantCaps: ["caps", String], textRendering: ["rendering", String],
  };
  for (const [name, [key, read]] of Object.entries(settings)) Object.defineProperty(CanvasRenderingContext2D.prototype, name, { get() { return this._state[key]; }, set(value) { const found = read(value); if (found !== undefined) { this._state[key] = found; this._isTold = false; } }, enumerable: true, configurable: true });

  // ---- Canvases that no page shows

  function contextOf(canvas, kind, given, type) {
    const make = { "2d": () => new type(canvas, given), bitmaprenderer: () => Object.assign(new ImageBitmapRenderingContext(), { canvas }) }[kind];
    // A canvas keeps the first kind it is asked for.
    if (make) return canvas._context ? (canvas._kind === kind ? canvas._context : null) : (canvas._kind = kind, canvas._context = make());
    if (/^(experimental-)?webgl2?$|^webgpu$/.test(kind)) { native.gap(`The page asks a canvas for "${kind}", which this browser doesn't draw.`); return null; }
    throw new TypeError(`Failed to execute 'getContext' on 'HTMLCanvasElement': The provided value '${kind}' is not a valid enum value of type CanvasContextType.`);
  }
  class ImageBitmapRenderingContext {
    transferFromImageBitmap(from) { const own = bitmap(this.canvas); if (!from) return own.start(); native.canvasCopy(from._key, own.key); own.isDrawn = true; own.isTainted = from._tainted; from.close(); }
  }
  class OffscreenCanvasRenderingContext2D extends CanvasRenderingContext2D {}
  class OffscreenCanvas extends EventTarget {
    constructor(width, height) { super(); this._width = Math.trunc(width) || 0; this._height = Math.trunc(height) || 0; }
    get width() { return this._width; }
    set width(value) { this._width = Math.trunc(value) || 0; this._bitmap?.start(); }
    get height() { return this._height; }
    set height(value) { this._height = Math.trunc(value) || 0; this._bitmap?.start(); }
    getContext(kind, given) { return contextOf(this, String(kind), given, OffscreenCanvasRenderingContext2D); }
    async convertToBlob({ type = "image/png", quality } = {}) { return fileOf(this, type, quality); }
    transferToImageBitmap() { const own = bitmap(this), key = newKey(), { isTainted } = own; own.flush(); native.canvasCopy(own.key, key); own.start(); return bitmapOf(key, this.width, this.height, isTainted); }
  }
  handlers(OffscreenCanvas, ["contextlost", "contextrestored"]);
  function bytesOf(canvas, type, quality) {
    const own = bitmap(canvas), kind = String(type).toLowerCase() === "image/jpeg" ? "image/jpeg" : "image/png";
    own.read();
    return [native.canvasFile(own.key, kind, typeof quality === "number" && quality >= 0 && quality <= 1 ? quality : 0.92), kind];
  }
  function fileOf(canvas, type, quality) { const [bytes, kind] = bytesOf(canvas, type, quality); return new Blob([bytes], { type: kind }); }

  async function createImageBitmap(source, ...given) {
    const settings = typeof given.at(-1) === "object" ? given.pop() : {};
    let pixels;
    if (source instanceof Blob) { const key = newKey(), size = native.canvasDecode(await source.arrayBuffer(), key); if (!size) throw new DOMException("The source image could not be decoded.", "InvalidStateError"); pixels = [key, ...size, false]; }
    else if (source instanceof ImageData) { const key = newKey(), { data, width, height } = source; native.canvasSize(key, width, height); native.canvasWrite(key, 0, 0, width, data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength), 0, 0, width, height); pixels = [key, width, height, false]; }
    else pixels = pixelsOf(source, () => {});
    if (!pixels) throw new DOMException("The source has no pixels.", "InvalidStateError");
    const [key, width, height, isTainted] = pixels, [x = 0, y = 0, across = width, down = height] = given;
    const wide = settings.resizeWidth ?? (settings.resizeHeight ? Math.round(Math.abs(across) * settings.resizeHeight / Math.abs(down)) : Math.abs(across)), high = settings.resizeHeight ?? (settings.resizeWidth ? Math.round(Math.abs(down) * settings.resizeWidth / Math.abs(across)) : Math.abs(down));
    const isTurned = settings.imageOrientation === "flipY", made = newKey();
    if (!x && !y && wide === width && high === height && across > 0 && down > 0 && !isTurned) { native.canvasCopy(key, made); return bitmapOf(made, width, height, isTainted); }
    native.canvasSize(made, wide, high);
    native.canvasDraw(made, Float64Array.from([STATE, ...(isTurned ? [1, 0, 0, -1, 0, high] : PLAIN), 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, IMAGE, key, x, y, across, down, 0, 0, wide, high]), []);
    return bitmapOf(made, wide, high, isTainted);
  }
  const WebGLRenderingContext = class WebGLRenderingContext {}, WebGL2RenderingContext = class WebGL2RenderingContext {};
  return titled({ CanvasRenderingContext2D, OffscreenCanvasRenderingContext2D, ImageBitmapRenderingContext, CanvasGradient, CanvasPattern, TextMetrics, Path2D, ImageData, ImageBitmap, OffscreenCanvas, WebGLRenderingContext, WebGL2RenderingContext, createImageBitmap, contextOf, bitmap, bytesOf, fileOf });
});

define("HTMLCanvasElement", {
  get width() { const value = parseInt(this.getAttribute("width"), 10); return value >= 0 ? value : 300; },
  set width(value) { this.setAttribute("width", Math.trunc(value) || 0); this._bitmap?.start(); },
  get height() { const value = parseInt(this.getAttribute("height"), 10); return value >= 0 ? value : 150; },
  set height(value) { this.setAttribute("height", Math.trunc(value) || 0); this._bitmap?.start(); },
  getContext(kind, given) { const { contextOf, CanvasRenderingContext2D } = drawing(); return contextOf(this, String(kind), given, CanvasRenderingContext2D); },
  toDataURL(type = "image/png", quality) { if (!this.width || !this.height) return "data:,"; const [bytes, kind] = drawing().bytesOf(this, type, quality); return `data:${kind};base64,${native.base64(bytes)}`; },
  toBlob(done, type = "image/png", quality) { const made = this.width && this.height ? drawing().fileOf(this, type, quality) : null; task(() => done(made)); },
});
// Gives the browser's painter what each canvas of the page holds.
function showCanvases() {
  for (const canvas of document.querySelectorAll("canvas")) if (canvas._bitmap || canvas._context) { const own = drawing().bitmap(canvas); own.flush(); native.canvasShow(canvas._i, own.key); }
}
