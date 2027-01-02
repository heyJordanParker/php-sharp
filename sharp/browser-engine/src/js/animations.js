// ---- Animations that scripts run, as Web Animations says, and those of the styles as scripts see them. The engine moves
// the styles' own. It computes the keyframes of a script's too, and is told how far each one is.

// Those that have an effect now or will have one.
const playing = new Set();
let animationsMade = 0;
// Those of the styles that a script asked for and that still run.
const known = new Map();
const animating = once(() => {
  const timelineTime = () => clock.now - clock.origin;
  const invalidState = (text) => new DOMException(text, "InvalidStateError");

  class AnimationTimeline { get currentTime() { return timelineTime(); } }
  class DocumentTimeline extends AnimationTimeline {}
  const timeline = new DocumentTimeline();

  const TIMING = { delay: 0, direction: "normal", duration: "auto", easing: "linear", endDelay: 0, fill: "auto", iterationStart: 0, iterations: 1 };
  const DIRECTIONS = ["normal", "reverse", "alternate", "alternate-reverse"], FILLS = ["none", "forwards", "backwards", "both", "auto"];
  const COMPOSITES = ["replace", "add", "accumulate"];
  const easingText = (easing) => {
    const text = String(easing).trim();
    if (text === "linear") return text;
    if (native.ease(text, 0, false) === null) throw new TypeError(`'${easing}' is not a valid value for easing`);
    return native.styleGet(`animation-timing-function: ${text}`, "animation-timing-function") || text;
  };
  function withTiming(timing, options) {
    const given = typeof options === "number" ? { duration: options } : options ?? {};
    const made = { ...timing };
    const number = (name, low) => {
      if (given[name] === undefined) return;
      const value = Number(given[name]);
      if (Number.isNaN(value) || value < low) throw new TypeError(`${name} must be non-negative.`);
      made[name] = value;
    };
    for (const name of ["delay", "endDelay"]) number(name, -Infinity);
    for (const name of ["iterationStart", "iterations"]) number(name, 0);
    if (given.duration === "auto") made.duration = "auto"; else number("duration", 0);
    for (const [name, all] of [["direction", DIRECTIONS], ["fill", FILLS]]) {
      if (given[name] === undefined) continue;
      if (!all.includes(String(given[name]))) throw new TypeError(`The provided value '${given[name]}' is not a valid enum value.`);
      made[name] = String(given[name]);
    }
    if (given.easing !== undefined) made.easing = easingText(given.easing);
    return made;
  }

  // The keyframes as a list, from either form a script gives them in.
  function readFrames(given) {
    if (given === null || given === undefined) return [];
    if (typeof given !== "object") throw new TypeError("Keyframes must be an object or null.");
    const special = new Set(["offset", "easing", "composite"]);
    const property = (name) => name.startsWith("--") ? name : name === "cssFloat" ? "float" : name === "cssOffset" ? "offset" : kebab(name);
    const composite = (value) => {
      if (value === undefined || value === "auto") return "auto";
      if (!COMPOSITES.includes(value)) throw new TypeError(`The provided value '${value}' is not a valid enum value.`);
      return value;
    };
    const frames = [];
    if (typeof given[Symbol.iterator] === "function") {
      for (const one of given) {
        const frame = { offset: one?.offset ?? null, easing: easingText(one?.easing ?? "linear"), composite: composite(one?.composite), values: new Map() };
        if (frame.offset !== null) frame.offset = Number(frame.offset);
        for (const name of Object.keys(one ?? {})) if (!special.has(name) && one[name] !== undefined) frame.values.set(property(name), String(one[name]));
        frames.push(frame);
      }
    } else {
      const list = (value) => Array.isArray(value) ? value : [value];
      const at = new Map();
      for (const name of Object.keys(given)) {
        if (special.has(name) || given[name] === undefined) continue;
        const values = list(given[name]);
        values.forEach((value, index) => {
          const offset = values.length === 1 ? 1 : index / (values.length - 1);
          if (!at.has(offset)) at.set(offset, { offset: null, easing: "linear", composite: "auto", values: new Map(), computed: offset });
          at.get(offset).values.set(property(name), String(value));
        });
      }
      frames.push(...[...at.values()].sort((one, other) => one.computed - other.computed));
      const offsets = given.offset === undefined ? [] : list(given.offset), easings = list(given.easing ?? "linear").map(easingText), composites = list(given.composite ?? "auto").map(composite);
      frames.forEach((frame, index) => {
        if (index < offsets.length && offsets[index] !== null) frame.offset = Number(offsets[index]);
        if (easings.length) frame.easing = easings[index % easings.length];
        if (composites.length) frame.composite = composites[index % composites.length];
      });
    }
    let last = 0;
    for (const { offset } of frames) {
      if (offset === null) continue;
      if (!(offset >= last && offset <= 1)) throw new TypeError("Offsets must be null or in the range [0,1] and not decrease.");
      last = offset;
    }
    // Those without a place stand evenly between those with one.
    frames.forEach((frame) => { frame.computed = frame.offset; });
    if (frames.length) { frames.at(-1).computed ??= 1; if (frames.length > 1) frames[0].computed ??= 0; }
    for (let index = 1; index < frames.length; index += 1) {
      if (frames[index].computed !== null) continue;
      let next = index;
      while (frames[next].computed === null) next += 1;
      const from = frames[index - 1].computed;
      frames[index].computed = from + (frames[next].computed - from) / (next - index + 1);
    }
    return frames;
  }

  class AnimationEffect {
    constructor() { this._timing = TIMING; this._animation = null; }
    getTiming() { return { ...this._timing }; }
    updateTiming(options) { this._timing = withTiming(this._timing, options); this._animation?._changed(); }
    get _length() { const { duration, iterations } = this._timing; return duration === "auto" || !duration || !iterations ? 0 : duration * iterations; }
    get _end() { const { delay, endDelay } = this._timing; return Math.max(0, delay + this._length + endDelay); }
    // Where it is at its animation's time: before, in or after its span, and how far through its keyframes.
    _place() {
      const local = this._animation?.currentTime ?? null, rate = this._animation?._rate ?? 1;
      const { delay, direction, easing, fill, iterationStart, iterations } = this._timing;
      const duration = this._timing.duration === "auto" ? 0 : this._timing.duration, length = this._length, end = this._end;
      if (local === null) return { local, phase: "idle", progress: null, iteration: null };
      const begins = Math.max(Math.min(delay, end), 0), stops = Math.max(Math.min(delay + length, end), 0);
      const phase = local < begins || rate < 0 && local === begins ? "before" : local > stops || rate >= 0 && local === stops ? "after" : "active";
      const fills = phase === "active" || fill === "both" || fill === (phase === "before" ? "backwards" : "forwards");
      if (!fills) return { local, phase, progress: null, iteration: null };
      const active = phase === "before" ? Math.max(local - delay, 0) : phase === "active" ? local - delay : Math.max(Math.min(local - delay, length), 0);
      const overall = (duration === 0 ? phase === "before" ? 0 : iterations : active / duration) + iterationStart;
      let simple = overall === Infinity ? iterationStart % 1 : overall % 1;
      if (simple === 0 && phase !== "before" && active === length && iterations !== 0) simple = 1;
      const iteration = phase === "after" && iterations === Infinity ? Infinity : simple === 1 ? Math.floor(overall) - 1 : Math.floor(overall);
      const turn = direction === "alternate-reverse" ? iteration + 1 : iteration;
      const isForward = direction === "normal" || direction !== "reverse" && (turn === Infinity || turn % 2 === 0);
      const directed = isForward ? simple : 1 - simple;
      const progress = easing === "linear" ? directed : native.ease(easing, directed, phase === (isForward ? "before" : "after"));
      return { local, phase, progress, iteration };
    }
    getComputedTiming() {
      const { local, progress, iteration } = this._place(), timing = this.getTiming();
      if (timing.duration === "auto") timing.duration = 0;
      if (timing.fill === "auto") timing.fill = "none";
      return { ...timing, activeDuration: this._length, currentIteration: iteration, endTime: this._end, localTime: local, progress };
    }
  }
  class KeyframeEffect extends AnimationEffect {
    constructor(target, keyframes, options) {
      super();
      if (target instanceof KeyframeEffect) {
        for (const name of ["_target", "_pseudo", "_frames", "_timing", "_composite"]) this[name] = target[name];
        return;
      }
      this._target = target ?? null;
      this._pseudo = options?.pseudoElement ?? null;
      this._composite = options?.composite ?? "replace";
      if (!COMPOSITES.includes(this._composite)) throw new TypeError(`The provided value '${this._composite}' is not a valid enum value.`);
      this._timing = withTiming(TIMING, options);
      this._frames = readFrames(keyframes);
    }
    get target() { return this._target; }
    set target(target) { this._apply(null, true); this._target = target ?? null; this._animation?._changed(); }
    get pseudoElement() { return this._pseudo; }
    set pseudoElement(pseudo) { this._apply(null, true); this._pseudo = pseudo ?? null; this._animation?._changed(); }
    get composite() { return this._composite; }
    set composite(composite) { this._apply(null, true); this._composite = composite; this._animation?._changed(); }
    get iterationComposite() { return "replace"; }
    setKeyframes(keyframes) { const frames = readFrames(keyframes); this._apply(null, true); this._frames = frames; this._css = undefined; this._animation?._changed(); }
    getKeyframes() {
      return this._frames.map(({ offset, easing, composite, values, computed }) => {
        const frame = { offset, easing, composite };
        for (const [name, value] of values) {
          const text = name.startsWith("--") ? value : native.styleGet(`${name}: ${value}`, name);
          if (text) frame[name.startsWith("--") ? name : name === "float" ? "cssFloat" : name === "offset" ? "cssOffset" : name.replace(/-([a-z])/g, (_, letter) => letter.toUpperCase())] = text;
        }
        frame.computedOffset = computed;
        return frame;
      });
    }
    get _names() { return new Set(this._frames.flatMap(({ values }) => [...values.keys()])); }
    // The keyframes as a style writes them. Two at one place stand as near to each other as the engine tells them apart.
    get _text() {
      if (this._css !== undefined) return this._css;
      let text = "", last = -1;
      for (const { easing, composite, values, computed } of this._frames) {
        let place = computed <= last ? last + 1e-6 : computed;
        if (place > 1) place = 1;
        last = place;
        text += `${place * 100}% { animation-timing-function: ${easing}; ${composite === "auto" ? "" : `animation-composition: ${composite}; `}`;
        for (const [name, value] of values) text += `${name}: ${value}; `;
        text += "} ";
      }
      return this._css = text;
    }
    _apply(progress, byScript) {
      if (!this._target || !this._frames.length || progress === (this._shown ?? null)) return;
      this._number ??= animationsMade += 1;
      native.effect(this._target._i, this._pseudo, this._number, this._text, this._composite, progress, byScript);
      this._shown = progress;
    }
  }

  class Animation extends EventTarget {
    constructor(effect = null, given = timeline) {
      super();
      this.id = "";
      this._timeline = given; this._start = this._hold = this._before = this._waits = this._nextRate = null; this._rate = 1; this._state = "active"; this._made = animationsMade += 1;
      this._ready = Promise.resolve(this);
      this._promise();
      this.effect = effect;
    }
    _promise() {
      this._isDone = false;
      this._finished = new Promise((resolve, reject) => { this._resolve = resolve; this._reject = reject; });
      this._finished.catch(() => {});
    }
    get effect() { return this._effect; }
    set effect(effect) {
      this._effect?._apply?.(null, true);
      if (this._effect) this._effect._animation = null;
      if (effect?._animation) effect._animation.effect = null;
      this._effect = effect ?? null;
      if (effect) { effect._animation = this; if (effect instanceof KeyframeEffect) effect._number = this._made; }
      this._changed();
    }
    get timeline() { return this._timeline; }
    set timeline(given) { this._timeline = given; this._changed(); }
    get finished() { return this._finished; }
    get ready() { return this._ready; }
    get pending() { return this._waits !== null; }
    get replaceState() { return this._state; }
    get _end() { return this._effect?._end ?? 0; }
    get _now() { return this._timeline ? timelineTime() : null; }
    get currentTime() {
      if (this._hold !== null) return this._hold;
      return this._start === null || !this._timeline ? null : (this._now - this._start) * this._rate;
    }
    set currentTime(time) {
      if (time === null || time === undefined) { if (this.currentTime !== null) throw new TypeError("currentTime may not be changed from resolved to unresolved"); return; }
      this._seek(Number(time));
      if (this._waits === "pause") { this._hold = Number(time); this._takeRate(); this._start = null; this._settled(); }
      this._update(true, false);
      this._shown();
    }
    _seek(time) {
      if (this._hold !== null || this._start === null || !this._timeline || this._rate === 0) this._hold = time; else this._start = this._now - time / this._rate;
      if (!this._timeline) this._start = null;
      this._before = null;
    }
    get startTime() { return this._start; }
    set startTime(time) {
      const start = time === null || time === undefined ? null : Number(time), before = this.currentTime;
      this._takeRate();
      this._start = start;
      if (start === null) this._hold = before; else if (this._rate !== 0) this._hold = null;
      if (this._waits) this._settled();
      this._update(true, false);
      this._shown();
    }
    get playbackRate() { return this._rate; }
    set playbackRate(rate) { const time = this.currentTime; this._nextRate = null; this._rate = Number(rate); if (time !== null) this.currentTime = time; }
    get _speed() { return this._nextRate ?? this._rate; }
    _takeRate() { if (this._nextRate !== null) { this._rate = this._nextRate; this._nextRate = null; } }
    get playState() {
      const time = this.currentTime;
      if (time === null && !this._waits) return "idle";
      if (this._waits === "pause" || this._start === null && this._waits !== "play") return "paused";
      return time !== null && (this._speed > 0 && time >= this._end || this._speed < 0 && time <= 0) ? "finished" : "running";
    }
    play() { this._play(true); }
    _play(rewinds) {
      const wasPausing = this._waits === "pause", time = this.currentTime, end = this._end, rate = this._speed;
      let to = null;
      if (rewinds && rate >= 0 && (time === null || time < 0 || time >= end)) to = 0;
      else if (rewinds && rate < 0 && (time === null || time <= 0 || time > end)) { if (end === Infinity) throw invalidState("Cannot play reversed Animation with infinite target effect end."); to = end; }
      else if (rate === 0 && time === null) to = 0;
      if (to !== null) this._hold = to;
      if (this._hold === null && !wasPausing && this._nextRate === null) return;
      if (this._hold !== null) this._start = null;
      this._await("play");
    }
    pause() {
      if (this.playState === "paused") return;
      if (this.currentTime === null) { if (this._rate < 0 && this._end === Infinity) throw invalidState("Cannot play reversed Animation with infinite target effect end."); this._hold = this._rate >= 0 ? 0 : this._end; }
      this._await("pause");
    }
    _await(what) {
      if (!this._waits) this._ready = new Promise((resolve, reject) => { this._isReady = resolve; this._isLost = reject; });
      this._ready.catch(() => {});
      this._waits = what;
      this._update(false, false);
      this._shown();
      native.touch();
    }
    _settled() { this._waits = null; this._isReady(this); }
    // Starts or pauses what waits for the next frame.
    _begin() {
      const now = this._now;
      if (this._waits === "pause") {
        if (this._start !== null && this._hold === null) this._hold = (now - this._start) * this._rate;
        this._takeRate();
        this._start = null;
      } else if (this._hold !== null) {
        this._takeRate();
        this._start = this._rate === 0 ? now : now - this._hold / this._rate;
        if (this._rate !== 0) this._hold = null;
      } else if (this._start !== null && this._nextRate !== null) {
        const time = (now - this._start) * this._rate;
        this._takeRate();
        if (this._rate === 0) { this._hold = time; this._start = now; } else this._start = now - time / this._rate;
      }
      this._settled();
      this._update(false, false);
    }
    finish() {
      const rate = this._speed, end = this._end;
      if (rate === 0 || rate > 0 && end === Infinity) throw invalidState("Cannot finish Animation with an infinite target effect end.");
      this._takeRate();
      const to = rate > 0 ? end : 0;
      this._seek(to);
      if (this._start === null && this._timeline) this._start = this._now - to / rate;
      if (this._waits && this._start !== null) { this._hold = null; this._settled(); }
      this._update(true, true);
      this._shown();
    }
    cancel() {
      if (this.playState !== "idle") {
        if (this._waits) { this._waits = null; this._isLost(new DOMException("The user aborted a request.", "AbortError")); this._ready = Promise.resolve(this); }
        this._reject(new DOMException("The user aborted a request.", "AbortError"));
        this._promise();
        this._tell("cancel", null);
      }
      this._hold = this._start = this._before = this._nextRate = null;
      this._shown();
    }
    reverse() {
      const rate = this._nextRate;
      this._nextRate = -this._speed;
      try { this._play(true); } catch (error) { this._nextRate = rate; throw error; }
    }
    updatePlaybackRate(given) {
      const rate = Number(given), state = this.playState, time = this.currentTime;
      this._nextRate = rate;
      if (this._waits) return;
      if (state === "idle" || state === "paused") this._takeRate();
      else if (state === "finished") { this._start = rate === 0 ? this._now : this._now - time / rate; this._takeRate(); this._update(false, false); this._shown(); }
      else this._play(false);
    }
    persist() { if (this._state !== "persisted") { this._state = "persisted"; this._shown(); } }
    commitStyles() {
      const effect = this._effect, target = effect?._target;
      if (!target?.style || effect._pseudo) throw new DOMException("Animation's target is not an element that can have a style attribute", "NoModificationAllowedError");
      if (!target._isIn) throw invalidState("Target element is not rendered.");
      const style = getComputedStyle(target);
      for (const [name, value] of [...effect._names].map((name) => [name, style.getPropertyValue(name)])) if (value) target.style.setProperty(name, value);
    }
    _tell(type, time) {
      const event = trusted("AnimationPlaybackEvent", type, { currentTime: time, timelineTime: timelineTime() });
      task(() => dispatch(this, event));
    }
    _update(wasMoved, isNow) {
      const time = wasMoved ? this.currentTime : this._start !== null && this._timeline ? (this._now - this._start) * this._rate : this.currentTime;
      const end = this._end;
      if (time !== null && this._start !== null && !this._waits) {
        if (this._rate > 0 && time >= end) this._hold = wasMoved ? time : this._before === null ? end : Math.max(this._before, end);
        else if (this._rate < 0 && time <= 0) this._hold = wasMoved ? time : this._before === null ? 0 : Math.min(this._before, 0);
        else if (this._rate !== 0) { if (wasMoved && this._hold !== null) this._start = this._now - this._hold / this._rate; this._hold = null; }
      }
      this._before = this.currentTime;
      const isDone = this.playState === "finished" && !this._waits;
      if (!isDone) { if (this._isDone) this._promise(); return; }
      if (this._isDone || this._ends && !isNow) return;
      const ends = () => {
        this._ends = false;
        if (this._isDone || this.playState !== "finished") return;
        this._isDone = true;
        this._resolve(this);
        this._tell("finish", this.currentTime);
      };
      if (isNow) ends(); else { this._ends = true; native.microtask(ends); }
    }
    get _isRelevant() {
      const { phase, progress } = this._effect?._place() ?? { progress: null };
      return this._state !== "removed" && (progress !== null || this.playState !== "finished" && phase === (this._rate < 0 ? "after" : "before") || this._waits !== null);
    }
    // Something a script did, and then what it shows.
    _changed() { this._update(false, false); this._shown(); }
    _shown(isTime = false) {
      if (!this._effect) { playing.delete(this); return; }
      const isRelevant = this._isRelevant;
      isRelevant ? playing.add(this) : playing.delete(this);
      this._effect._apply?.(isRelevant ? this._effect._place().progress : null, !isTime);
    }
    // When it starts or ends, with nothing to do before.
    get _turn() {
      if (this._start === null || this._hold !== null || !this._rate) return 0;
      const timing = this._effect._timing, time = this.currentTime, { delay } = timing;
      const next = this._rate > 0 ? time < delay ? delay : this._end : time > this._end ? this._end : 0;
      return Number.isFinite(next) ? clock.origin + this._start + next / this._rate : 0;
    }
  }
  handlers(Animation, ["finish", "cancel", "remove"]);

  // A transition or an animation of the styles. The engine runs it, so it says what it is doing when it is asked.
  class StyleAnimation extends Animation {
    _take([node, pseudo, name, , starts, delay, duration, iterations, fill, direction, isPaused, from, to, easing]) {
      if (!this._effect) {
        const effect = new KeyframeEffect(at(node), from || to ? [{ offset: 0, [name]: from }, { offset: 1, [name]: to }] : [], { delay, duration, iterations, fill, direction, easing: easing || "linear", pseudoElement: pseudo || undefined });
        effect._apply = () => {};
        this._effect = effect;
        effect._animation = this;
        this._name = name;
      }
      this._start = isPaused ? null : starts - delay;
      if (isPaused) this._hold ??= timelineTime() - starts + delay; else this._hold = null;
    }
    _shown() {}
    _await(what) { return lack(`${this.constructor.name}.${what}`); }
    _seek() { return lack(`${this.constructor.name}.currentTime`); }
    _stop(isCancel) { const { _target, _pseudo } = this._effect; native.endAnimation(_target._i, _pseudo ?? "", this._name, this instanceof CSSTransition, isCancel); known.delete(this._key); }
    finish() { if (this._end === Infinity) throw invalidState("Cannot finish Animation with an infinite target effect end."); this._stop(false); this._over(); }
    cancel() { if (!known.has(this._key)) return; this._stop(true); this._lost(); if (this instanceof CSSTransition) { const { _target, _pseudo } = this._effect; dispatch(_target, trusted("TransitionEvent", "transitioncancel", { propertyName: this._name, pseudoElement: _pseudo ?? "", bubbles: true })); } }
    _over() { this._start = timelineTime() - this._end; this._hold = this._end; this._isDone = true; this._resolve(this); this._tell("finish", this._end); }
    _lost() { this._start = this._hold = null; this._reject(new DOMException("The user aborted a request.", "AbortError")); this._promise(); this._tell("cancel", null); }
  }
  class CSSTransition extends StyleAnimation { get transitionProperty() { return this._name; } }
  class CSSAnimation extends StyleAnimation { get animationName() { return this._name; } }
  function styleAnimations() {
    const found = new Set(), all = [];
    for (const one of native.animations()) {
      const key = `${one[0]} ${one[1]} ${one[3]} ${one[2]} ${one[3] ? one[4] : ""}`;
      let animation = known.get(key);
      if (!animation) { animation = new (one[3] ? CSSTransition : CSSAnimation)(); animation._key = key; known.set(key, animation); }
      animation._take(one);
      found.add(key);
      all.push(animation);
    }
    for (const [key, animation] of [...known]) {
      if (found.has(key)) continue;
      known.delete(key);
      animation._start !== null && timelineTime() >= animation._start + animation._end ? animation._over() : animation._lost();
    }
    return all;
  }

  function animationsOf(target, options) {
    const own = [...playing].filter((one) => one._effect._target?._isIn && one._isRelevant).sort((one, other) => one._made - other._made);
    const all = [...styleAnimations(), ...own];
    return target ? all.filter(({ _effect: { _target, _pseudo } }) => _target === target && !_pseudo || options?.subtree && target.contains(_target)) : all;
  }

  // Moves the scripts' animations to the page's time, and starts those that waited for a frame.
  function turnAll() {
    if (known.size) styleAnimations();
    const filling = new Map();
    const all = [...playing].sort((one, other) => one._made - other._made);
    for (const one of all) {
      if (one._waits) one._begin(); else one._update(false, false);
      one._shown(true);
    }
    for (const one of all.reverse()) {
      const { _target, _pseudo, _names } = one._effect;
      if (!_target || one.playState !== "finished" || one._state !== "active") continue;
      // One that only fills is over when later ones that fill cover all that it changes.
      const key = `${_target._i} ${_pseudo ?? ""}`, covered = filling.get(key) ?? new Set();
      if ([..._names].every((name) => covered.has(name))) { one._state = "removed"; one._shown(true); native.microtask(() => one._tell("remove", one.currentTime)); }
      for (const name of _names) covered.add(name);
      filling.set(key, covered);
    }
  }
  function start(element, keyframes, options) {
    const animation = new Animation(new KeyframeEffect(element, keyframes, options));
    if (typeof options === "object" && options?.id !== undefined) animation.id = String(options.id);
    animation.play();
    return animation;
  }
  return { ...tagged({ Animation, AnimationEffect, KeyframeEffect, AnimationTimeline, DocumentTimeline, CSSAnimation, CSSTransition }), timeline, turnAll, start, animationsOf };
});
function turnAnimations() { if (playing.size || known.size) animating().turnAll(); }
const animate = (element, keyframes, options) => animating().start(element, keyframes, options);
// When the first of them turns, or 0.
function nextAnimation() {
  let first = 0;
  for (const one of playing) { const at = one._turn; if (at && (!first || at < first)) first = at; }
  return first;
}
