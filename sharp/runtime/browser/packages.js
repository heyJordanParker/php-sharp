// What a page uses of npm's packages. `sharp build` writes `app`, which says what there is: each component with the
// framework that draws it, and each package whose functions the pages call.

const NULL = 0, FALSE = 1, TRUE = 2, NUMBER = 3, TEXT = 4, LIST = 5, OBJECT = 6, HELD = 7, DAY = 8, MOMENT = 9, THROWN = 10
// What `reach` does with a value, as JsValue.sharp numbers them.
const GET = 0, CALL = 1, MAKE = 2, SET = 3, PACKAGE = 4, WHOLE = 5, AS_DAY = 6, KEEP = 7, GLOBAL = 8, SETTLE = 9,
  PART = 1 << 31, SETTLED = 10, FUNCTION = 11, TELL = 12, ARGUMENT = 13, ANSWER = 14, CHANGED = 15

export const packages = (app) => (page) => {
  const { nodes, text, view, hold, write } = page
  // The values the page holds, each at its number. 0 is none.
  const values = [undefined], free = []
  const settled = new Map()
  let calls = 0
  const keep = (value) => {
    const at = free.pop() ?? values.length
    values[at] = value
    return at
  }

  // Bytes of the page's memory as values.
  const reader = (at) => {
    const from = view(), numbers = new DataView(from.buffer)
    const count = () => { at += 4; return numbers.getUint32(at - 4, true) }
    const string = () => { const length = count(); at += length; return page.decode(at - length, length) }
    const value = () => {
      switch (from[at++]) {
        case FALSE: return false
        case TRUE: return true
        case NUMBER: at += 8; return numbers.getFloat64(at - 8, true)
        case TEXT: return string()
        case LIST: return Array.from({ length: count() }, value)
        case OBJECT: {
          const made = {}
          for (let left = count(); left > 0; left--) {
            const name = string()
            made[name] = value()
          }
          return made
        }
        case HELD: return values[count()]
        // A day is its midnight here, so it is the same day in every time zone.
        case DAY: { const [year, month, day] = string().split('-'); return new Date(+year, month - 1, +day) }
        case MOMENT: return new Date(string())
        default: return undefined
      }
    }
    return value
  }

  const two = (number) => `${number}`.padStart(2, '0')
  const day = (date) => `${`${date.getFullYear()}`.padStart(4, '0')}-${two(date.getMonth() + 1)}-${two(date.getDate())}`

  // A value as the bytes the page reads. `whole` writes what an object holds, and otherwise the object keeps its
  // number.
  const written = (value, whole) => {
    let bytes = new Uint8Array(64), at = 0
    const room = (more) => {
      if (at + more <= bytes.length) return
      const larger = new Uint8Array(Math.max(bytes.length * 2, at + more))
      larger.set(bytes)
      bytes = larger
    }
    const count = (number) => { room(4); new DataView(bytes.buffer).setUint32(at, number, true); at += 4 }
    const tag = (number) => { room(1); bytes[at++] = number }
    const string = (value) => { const held = write(value); count(held.length); room(held.length); bytes.set(held, at); at += held.length }
    const put = (value, deep) => {
      switch (typeof value) {
        case 'boolean': return tag(value ? TRUE : FALSE)
        case 'bigint': value = Number(value) // falls through
        case 'number': tag(NUMBER); room(8); new DataView(bytes.buffer).setFloat64(at, value, true); at += 8; return
        case 'string': tag(TEXT); return string(value)
        case 'undefined': return tag(NULL)
      }
      if (value === null) return tag(NULL)
      if (!deep || typeof value === 'function' || typeof value === 'symbol') { tag(HELD); return count(keep(value)) }
      if (value instanceof Date) { tag(TEXT); return string(whole === 'day' ? day(value) : value.toISOString()) }
      if (typeof value.toJSON === 'function') return put(value.toJSON(), deep)
      if (typeof value[Symbol.iterator] === 'function') {
        const list = [...value]
        tag(LIST)
        count(list.length)
        for (const one of list) put(one, deep)
        return
      }
      const names = Object.keys(value).filter((name) => typeof value[name] !== 'function')
      tag(OBJECT)
      count(names.length)
      for (const name of names) { string(name); put(value[name], deep) }
    }
    put(value, whole)
    return bytes.subarray(0, at)
  }

  const told = (error) => `${error?.message ?? error}`
  const thrown = (error) => { const text = write(told(error)), bytes = new Uint8Array(5 + text.length); bytes[0] = THROWN; new DataView(bytes.buffer).setUint32(1, text.length, true); bytes.set(text, 5); return bytes }

  // The call of a function of the page's that runs now: what it was given, and what it gives.
  let call = null
  let drawing = 0, later = false
  const redrawn = () => { later = false; page.exports().sharp_page_turn(); flush() }
  const called = (number, given) => {
    const before = call
    call = { given, gives: undefined, void: true }
    try {
      page.exports().sharp_page_call(number)
      if (call.gives?.drawn) return call.gives
      // A function that works a value out is called while its component draws, so what it changed shows after that.
      if (call.void && !drawing) redrawn()
      else if (!later) { later = true; queueMicrotask(redrawn) }
      return call.gives
    } finally {
      call = before
    }
  }
  const forgotten = new FinalizationRegistry((number) => page.exports().sharp_page_forget(number))

  const reached = (target, name, given, how) => {
    switch (how) {
      case GET: return target[name]
      case CALL: return name ? target[name](...given) : target(...given)
      case MAKE: return new target(...given)
      case SET: target[name] = given[0]; return
      case PACKAGE: {
        if (!(name in (app.modules ?? {}))) throw new Error(`The page's packages hold no ${name}.`)
        return app.modules[name]
      }
      case GLOBAL: return globalThis[name]
      case SETTLE: {
        const number = --calls
        const ends = (how) => (value) => { settled.set(number, [how, value]); page.exports().sharp_page_answered(number, 200, page.exports().sharp_page_room(0), 0); page.exports().sharp_page_turn(); flush() }
        Promise.resolve(target).then(ends('gave'), ends('threw'))
        return number
      }
      case SETTLED: {
        const [how, value] = settled.get(given[0])
        settled.delete(given[0])
        if (how === 'threw') throw value
        return value
      }
      case FUNCTION: {
        const number = given[0], made = (...given) => called(number, given)
        forgotten.register(made, number)
        return made
      }
      case TELL: try { return JSON.stringify(target) ?? typeof target } catch { return typeof target }
      case ARGUMENT: return call?.given[given[0]]
      case CHANGED: {
        const [value] = call.given, field = value?.target
        return field && typeof value === 'object' ? field.type === 'checkbox' ? field.checked : field.value : value
      }
      case ANSWER: call.gives = given[0]; call.void = false; return
      default: return given[0]
    }
  }

  // What the page draws where a function of its stands for an element, as a table's cell. The same call gives the same
  // one again, so what stands in it stays.
  const drawn = new Set()
  let turn = null
  const shown = (number, held, tag, given) => {
    if (!turn) { turn = {}; queueMicrotask(() => { turn = null }) }
    const same = held.get(given[0]) ?? []
    let box = same.find((one) => one.turn !== turn && one.given.length === given.length && one.given.every((value, at) => Object.is(value, given[at])))
    if (!box) {
      box = called(number, given)
      if (!box?.drawn) return box
      box.given = given
      box.held = held
      held.set(given[0], [...same, box])
      drawn.add(box)
    }
    box.turn = turn
    box.used = performance.now()
    const at = part(box)
    return ready.get(app.components[tag.name].by).jsx('sharp-part', { at }, `p${at}`)
  }
  // A component may show what it asked for a while later.
  const sweep = () => {
    for (const box of drawn) {
      if (parts.get(box.place)?.now?.isConnected || performance.now() - box.used < 1000) continue
      drawn.delete(box)
      parts.delete(box.place)
      const same = box.held.get(box.given[0]).filter((one) => one !== box)
      if (same.length) box.held.set(box.given[0], same)
      else box.held.delete(box.given[0])
      page.exports().sharp_page_forget((box.end | PART) >>> 0)
      nodes[box.end] = null
      ;(page.free[1] ??= []).push(box.end)
    }
  }

  // The components on the page. Each has an element, `<sharp-tag>`, and those that stand straight in another one of the
  // same framework are drawn by it, so they share what its package keeps between them.
  const changed = new Set(), loaded = new Map(), ready = new Map(), parts = new Map()
  let number = 0

  const load = (held, key, get) => {
    if (held.has(key)) return held.get(key)
    held.set(key, null)
    get().then((made) => { held.set(key, made); flush() }, (error) => { held.set(key, undefined); console.error(error) })
    return null
  }
  const component = (tag) => load(loaded, tag.name, app.components[tag.name].load)
  const framework = (tag) => load(ready, app.components[tag.name].by, app.frameworks[app.components[tag.name].by])

  // The element a component's content that is no component of its framework stands in.
  customElements.define('sharp-part', class extends HTMLElement {
    connectedCallback() {
      const from = parts.get(this.getAttribute('at'))
      if (!from || from.now === this) return
      this.style.display = 'contents'
      this.append(...(from.now ?? from.home).childNodes)
      from.now = this
    }
  })
  const part = (element) => {
    if (!element.place) {
      element.place = `${++number}`
      parts.set(element.place, { home: element, now: null })
    }
    return element.place
  }
  // Whether the element holds nothing but components and texts, so each is drawn as if it stood where the element does.
  const open = (element) => {
    let some = false
    for (const node of (parts.get(element.place)?.now ?? element).childNodes) {
      if (node.nodeType === 1) {
        if (!node.tag && !(node.localName === 'sharp-box' && open(node))) return false
        some = true
      } else if (node.nodeType === 3 && node.data.trim()) some = true
    }
    return some
  }

  // What stands in `box`, as the framework's own elements.
  const inside = (box, by, jsx, missing) => {
    const made = []
    for (const node of box.childNodes) {
      if (node.nodeType === 3) { if (node.data) made.push(node.data) }
      else if (node.tag && app.components[node.tag.name].by === by) made.push(element(node.tag, by, jsx, missing))
      else if (node.nodeType === 1 && node.localName === 'sharp-box' && !node.place && open(node)) made.push(...[inside(node, by, jsx, missing)].flat())
      else if (node.nodeType === 1) { const at = part(node.tag ? wrapped(node) : node); made.push(jsx('sharp-part', { at }, `p${at}`)) }
    }
    return made.length > 1 ? made : made[0]
  }
  // A component of another framework stands in an element of its own.
  const wrapped = (node) => {
    if (node.parentNode.localName === 'sharp-box' && node.parentNode.alone) return node.parentNode
    const box = document.createElement('sharp-box')
    box.alone = true
    node.replaceWith(box)
    box.append(node)
    return box
  }
  const element = (tag, by, jsx, missing) => {
    tag.inner = true
    const Component = component(tag)
    if (!Component) { missing.push(tag); return }
    const props = { ...tag.props }
    for (const name in tag.boxes) props[name] = inside(tag.boxes[name], by, jsx, missing)
    return jsx(Component, props, tag.key)
  }

  const draw = (tag) => {
    const made = framework(tag), Component = component(tag)
    if (!made || !Component) return false
    const by = app.components[tag.name].by, slots = {}
    let What = Component, props = tag.props
    if (made.jsx) {
      const missing = []
      const tree = element(tag, by, made.jsx, missing)
      tag.inner = false
      if (missing.length) return false
      What = Tree
      props = { tree }
    } else {
      for (const name in tag.boxes) {
        slots[name === 'children' ? 'default' : name] = `<sharp-part at="${part(tag.boxes[name])}"></sharp-part>`
      }
    }
    drawing++
    try {
      if (!tag.draw) {
        tag.element.setAttribute('ssr', '')
        tag.draw = made.draw(tag.element)
      }
      tag.draw(What, { ...props }, slots, { client: 'only' })
    } finally {
      drawing--
    }
    return true
  }
  const Tree = ({ tree }) => tree

  // The component that draws this one, or itself.
  const root = (tag) => {
    const by = app.components[tag.name].by
    for (let node = tag.element.parentNode; node; node = node.parentNode) {
      if (node.owner) return app.components[node.owner.name].by === by && ready.get(by)?.jsx ? root(node.owner) : tag
      if (node.localName !== 'sharp-box' || node.place) return tag
    }
    return tag
  }

  // The elements the page gives to a function of its own, each once it stands in the page.
  const attached = []
  const flush = () => {
    if (attached.length) {
      const given = attached.splice(0)
      queueMicrotask(() => { for (const [element, number] of given) called(number, [element]) })
    }
    for (let again = true; again && changed.size;) {
      again = false
      const roots = new Set()
      for (const tag of changed) if (tag.gone) changed.delete(tag)
      else if (framework(tag)) { changed.delete(tag); roots.add(root(tag)) }
      for (const tag of roots) if (!draw(tag)) changed.add(tag)
    }
    if (drawn.size) sweep()
  }
  const touch = (node) => {
    for (; node && node.nodeType === 1; node = node.parentNode) {
      if (node.owner) { changed.add(node.owner); return }
      if (node.localName !== 'sharp-box' && node.localName !== 'sharp-part') return
    }
  }

  return {
    flush,
    // Nodes came into or left the element.
    touch,
    gone(node) {
      const { tag } = node
      tag.gone = true
      changed.delete(tag)
      if (tag.draw) node.dispatchEvent(new CustomEvent('astro:unmount'))
      for (const name in tag.boxes) parts.delete(tag.boxes[name].place)
    },
    imports: {
      reach(target, name, nameLength, given, length, how) {
        let bytes
        try {
          const value = reached(values[target], text(name, nameLength), reader(given)(), how)
          bytes = how === WHOLE || how === AS_DAY
            ? written(values[target] ?? value, how === AS_DAY || nameLength ? 'day' : 'whole')
            : written(value)
        } catch (error) {
          bytes = thrown(error)
        }
        return hold(bytes)
      },
      release(number) {
        values[number] = undefined
        free.push(number)
      },
      tag(at, name, length) {
        const element = nodes[at], boxes = {}
        element.tag = { name: text(name, length), element, props: {}, boxes, key: `t${++number}` }
        for (const box of [...element.childNodes]) {
          box.remove()
          if (box.nodeType !== 1) continue
          box.owner = element.tag
          boxes[box.getAttribute('name')] = box
        }
        element.style.display = 'contents'
        changed.add(element.tag)
      },
      give(at, name, nameLength, value, length) {
        const { tag } = nodes[at]
        tag.props[text(name, nameLength)] = reader(value)()
        changed.add(tag)
      },
      hear(at, name, length, number) {
        const { tag } = nodes[at]
        if (!tag) { attached.push([nodes[at], number]); return }
        const held = new Map()
        tag.props[text(name, length)] = (...given) => tag.gone ? undefined : shown(number, held, tag, given)
        changed.add(tag)
      },
      part() {
        const box = document.createElement('sharp-box'), end = box.appendChild(document.createTextNode(''))
        box.drawn = true
        box.end = page.take(1)
        nodes[box.end] = end
        call.gives = box
        call.void = false
        return box.end
      },
    },
  }
}
