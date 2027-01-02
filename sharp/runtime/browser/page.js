// What the browser does for a PHP# page: it makes nodes, changes them, and says what happened to them. The page's own
// code runs in WebAssembly, in `page.rs`, which decides everything.

// What a comment of a block's HTML stands for: text that is alone in its element, text beside other nodes, and the end
// of a place another block goes.
const ALONE = '\x010', BESIDE = '\x011', PLACE = '\x012'
const SENT = 2 ** 31
const FIRST_CHILD = 0, NEXT = 1, PARENT = 2, KEEP = 3
// The events that don't reach what is around their element.
const STAYS = /^(focus|blur|load|error|scroll|mouseenter|mouseleave|pointerenter|pointerleave|toggle|invalid)$/

// What the form holds, as JSON: each text by its field's name, a list for a name that ends in `[]`, and whether a
// checkbox with no value of its own is checked.
const fields = (form) => {
  const given = {}
  for (const [name, value] of new FormData(form)) {
    if (name.endsWith('[]')) (given[name.slice(0, -2)] ??= []).push(value)
    else if (typeof value === 'string') given[name] = value
  }
  for (const { type, name, checked, attributes } of form.elements) {
    if (type === 'checkbox' && name && !attributes.value) given[name] = `${checked}`
  }
  return JSON.stringify(given)
}

// What a block of an `<svg>` starts with, which is an element of SVG's only inside one.
const SVG = /^(?:[^<]|<!--.*?-->)*<(?:circle|clipPath|defs|ellipse|g|image|line|linearGradient|marker|mask|path|pattern|polygon|polyline|radialGradient|rect|stop|symbol|text|tspan|use)[\s>]/

export async function start(source, root = document, more = {}) {
  let page, memory, bytes, fixed
  const nodes = [], free = [], plans = new Map(), known = new Map(), heard = new Set(), answers = new Map()
  const reader = new TextDecoder(), writer = new TextEncoder()
  const batch = document.createDocumentFragment()
  let now, held, timer

  const view = () => bytes.length ? bytes : (bytes = new Uint8Array(memory.buffer))
  const decode = (at, length) => {
    const from = view(), end = at + length
    // Most texts are short and of plain letters, which is faster without the decoder.
    if (length < 40) {
      let text = '', all = 0, next = at
      for (; next + 8 <= end; next += 8) {
        const a = from[next], b = from[next + 1], c = from[next + 2], d = from[next + 3]
        const e = from[next + 4], f = from[next + 5], g = from[next + 6], h = from[next + 7]
        all |= a | b | c | d | e | f | g | h
        text += String.fromCharCode(a, b, c, d, e, f, g, h)
      }
      for (; next < end; next++) { all |= from[next]; text += String.fromCharCode(from[next]) }
      if (all < 128) return text
    }
    return reader.decode(from.subarray(at, end))
  }
  // A text the page's code holds from the start is read once.
  const text = (at, length) => {
    if (at >= fixed) return decode(at, length)
    const found = known.get(at)
    if (found !== undefined && found.length === length) return found
    const made = decode(at, length)
    known.set(at, made)
    return made
  }

  // How a block is made of its HTML: the nodes to copy, and the steps from the first one to each node the page changes.
  const plan = (at, length) => {
    const html = text(at, length)
    let top
    if (/^\s*<(!doctype|html)/i.test(html)) {
      top = new DOMParser().parseFromString(html, 'text/html')
      top = { childNodes: [top.documentElement], firstChild: top.documentElement, document: true }
    } else {
      const template = document.createElement('template'), svg = SVG.test(html)
      template.innerHTML = svg ? `<svg>${html}</svg>` : html
      top = template.content
      if (svg) top.replaceChildren(...top.firstChild.childNodes)
    }
    const steps = []
    const visit = (node) => {
      let found = false
      // The text of a `title` or a `textarea` holds its mark as it is written.
      const mark = node.nodeType === 8 ? node.data : node.nodeType === 3 ? /^<!--(\x01.)-->$/.exec(node.data)?.[1] : ''
      if (mark?.[0] === '\x01') {
        const made = document.createTextNode(mark === PLACE ? '' : ' ')
        made.kind = mark
        node.replaceWith(made)
        steps.push(KEEP)
        return true
      }
      if (node.nodeType === 1 && node.hasAttribute('\x01')) {
        node.removeAttribute('\x01')
        node.kept = found = true
        steps.push(KEEP)
      }
      const before = steps.length
      steps.push(FIRST_CHILD)
      if (inside(node)) {
        steps.push(PARENT)
        node.changes = found = true
      } else {
        steps.length = before
      }
      return found
    }
    const inside = (parent) => {
      const start = steps.length
      let end = start
      for (const child of [...parent.childNodes]) {
        if (visit(child)) end = steps.length
        steps.push(NEXT)
      }
      steps.length = end
      return end > start
    }
    inside(top)
    // What goes back up from the last node leads nowhere.
    while (steps.length && steps.at(-1) !== KEEP) steps.pop()
    if (!top.document) {
      if (top.firstChild?.kind === PLACE) top.prepend(document.createTextNode(''))
      if (top.firstChild !== null && steps.length && top.firstChild.data === '' && !top.firstChild.kind) steps.unshift(NEXT)
      document.adoptNode(top)
    }
    const one = top.childNodes.length === 1
    const made = { top, steps, copied: one ? top.firstChild : top, one }
    plans.set(at, made)
    return made
  }

  const take = (count) => {
    const list = free[count]
    if (list?.length) return list.pop()
    const at = nodes.length
    for (let left = count; left > 0; left--) nodes.push(null)
    return at
  }

  // Takes the nodes the server sent for the block, from `node` on, or nothing where they are of another block.
  const claim = ({ top }, node, at) => {
    if (node.nodeType === 10) node = node.nextSibling
    const first = node
    let last = node
    at += 2
    const match = (parent, children, node) => {
      for (const wanted of children) {
        if (wanted.kind === ALONE) {
          if (node?.nodeType !== 3) parent.prepend(node = document.createTextNode(''))
          nodes[at++] = node
        } else if (wanted.kind === BESIDE) {
          if (node?.nodeType !== 8) return false
          // The comment says how long the text is, since a text after it in the HTML is one with it.
          const length = +node.data
          let found = node.nextSibling
          if (length === 0) node.after(found = document.createTextNode(''))
          else if (found.length > length) found.splitText(length)
          nodes[at++] = found
          node = found
        } else if (wanted.kind === PLACE) {
          if (node?.data !== '[') return false
          const start = node.nextSibling
          let depth = 1
          for (node = start; ; node = node.nextSibling) {
            if (!node) return false
            if (node.nodeType === 8) depth += node.data === '[' ? 1 : node.data === ']' ? -1 : 0
            if (!depth) break
          }
          if (start !== node) node.sent = start
          nodes[at++] = node
        } else if (wanted.nodeType === 3 && wanted.data === '') {
          continue
        } else {
          // What an extension of the browser's put among them is no node of the page's.
          while (node?.nodeType === 1 && node.nodeName !== wanted.nodeName) node = node.nextSibling
          if (node?.nodeName !== wanted.nodeName) return false
          if (wanted.kept) nodes[at++] = node
          if (wanted.changes && match(node, wanted.childNodes, node.firstChild) === false) return false
        }
        last = node
        node = node.nextSibling
      }
    }
    return match(node.parentNode, top.childNodes, node) === false ? null : [first, last]
  }

  const run = (number, event, node) => {
    const before = now
    now = { event, node }
    page.sharp_page_event(number)
    now = before
    extra?.flush()
  }

  const from = (first, last, each) => {
    for (let node = first; ; ) {
      const next = node.nextSibling
      each(node)
      if (node === last) return
      node = next
    }
  }

  const sharp = {
    now: () => performance.now(),
    log: (at, length, kind) => console[kind ? 'error' : 'log'](decode(at, length)),
    open(at, length, count, before) {
      const made = plans.get(at) ?? plan(at, length)
      const place = take(count)
      let end = nodes[before]
      if (end?.sent) {
        const sent = claim(made, end.sent, place)
        if (sent) {
          nodes[place] = sent[0]
          nodes[place + 1] = sent[1]
          const next = sent[1].nextSibling
          end.sent = next === end ? null : next
          return (place | SENT) >>> 0
        }
        console.warn('The server sent another page than its code draws, so it is drawn again.')
        if (!end.nodeType) {
          // The whole document: what the server alone wrote in its head goes into the new one.
          const head = document.querySelectorAll('head link, head script')
          queueMicrotask(() => document.head.append(...head))
          const { sent } = end
          nodes[before] = end = document.appendChild(document.createComment(''))
          end.sent = sent
        }
        from(end.sent, end.previousSibling, (node) => { if (node.nodeType !== 10) node.remove() })
        end.sent = null
      }
      let node = made.copied.cloneNode(true)
      nodes[place] = made.one ? node : node.firstChild
      nodes[place + 1] = made.one ? node : node.lastChild
      let next = place + 2
      if (!made.one) node = node.firstChild
      const steps = made.steps
      for (let step = 0; step < steps.length; step++) {
        switch (steps[step]) {
          case FIRST_CHILD: node = node.firstChild; break
          case NEXT: node = node.nextSibling; break
          case PARENT: node = node.parentNode; break
          default: nodes[next++] = node
        }
      }
      return place
    },
    text(node, at, length) { nodes[node].data = text(at, length); extra?.touch(nodes[node].parentNode) },
    number(node, value) { nodes[node].data = value; extra?.touch(nodes[node].parentNode) },
    attribute(node, name, nameLength, at, length) {
      const element = nodes[node], called = text(name, nameLength), value = text(at, length)
      if (called === 'class' && typeof element.className === 'string') element.className = value
      else if (called === 'value' && 'value' in element) {
        // A number may be written in several ways, and the one the visitor types stays.
        const same = element.value === value || element.type === 'number' && element.value !== '' && +element.value === +value
        if (!same) element.value = value
        // The options may be drawn after it.
        if (element.options && element.value !== value) queueMicrotask(() => { element.value = value })
      }
      else element.setAttribute(called, value)
    },
    flag(node, name, length, on) {
      const element = nodes[node], called = text(name, length)
      if (called === 'checked' || called === 'selected' || called === 'muted') element[called] = !!on
      else element.toggleAttribute(called, !!on)
    },
    listen(node, at, length, number) {
      const name = text(at, length), key = '@' + name, element = nodes[node]
      if (STAYS.test(name)) {
        element.addEventListener(name, (event) => run(element[key], event, element))
      } else if (!heard.has(name)) {
        heard.add(name)
        root.addEventListener(name, (event) => {
          for (let found = event.target; found && !event.cancelBubble; found = found.parentNode) {
            const number = found[key]
            if (number === undefined || found.disabled) continue
            if (name === 'submit') event.preventDefault()
            run(number, event, found)
          }
        })
      }
      element[key] = number
    },
    gather(block) {
      const first = nodes[block], last = nodes[block + 1]
      if (first === last) batch.appendChild(first)
      else from(first, last, (node) => batch.appendChild(node))
    },
    place(before) {
      const end = nodes[before]
      end.parentNode.insertBefore(batch, end)
      extra?.touch(end.parentNode)
    },
    remove(block, count, out) {
      if (extra) {
        if (out) extra.touch(nodes[block].parentNode)
        for (let at = block + 2; at < block + count; at++) if (nodes[at]?.tag) extra.gone(nodes[at])
      }
      if (out) {
        const first = nodes[block], last = nodes[block + 1]
        if (first === last) first.remove()
        else from(first, last, (node) => node.remove())
      }
      for (let at = block + count - 1; at >= block; at--) nodes[at] = null
      ;(free[count] ??= []).push(block)
    },
    clear(first, end) {
      const start = nodes[first], last = nodes[end], parent = last.parentNode
      extra?.touch(parent)
      if (parent.firstChild === start && parent.lastChild === last) {
        parent.textContent = ''
        parent.appendChild(last)
      } else {
        from(start, last.previousSibling, (node) => node.remove())
      }
    },
    wake(milliseconds) {
      clearTimeout(timer)
      timer = setTimeout(() => { page.sharp_page_turn(); extra?.flush() }, milliseconds)
    },
    send(number, at, length, given, givenLength) {
      const answered = (status, text) => {
        const written = writer.encode(text), room = page.sharp_page_room(written.length)
        view().set(written, room)
        page.sharp_page_answered(number, status, room, written.length)
      }
      const address = decode(at, length), body = decode(given, givenLength), sent = answers.get(address + ' ' + body)
      if (sent !== undefined) return answered(200, sent)
      const turn = (status, text) => { answered(status, text); page.sharp_page_turn(); extra?.flush() }
      fetch(address, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body,
      }).then(async (answer) => turn(answer.status, await answer.text()), () => turn(0, ''))
    },
    event(at, length) {
      const name = text(at, length)
      const value = name === '@form' ? fields(now.node) : now?.node[name] ?? now?.event[name] ?? ''
      held = writer.encode(value)
      return held.length
    },
    // The browser says at a field what is wrong with it, and lets the form be sent again once it changed.
    go(at, length, replace) { more.go?.(decode(at, length), !!replace) },
    refuse(at, length) {
      const form = now.node
      for (const [name, problem] of Object.entries(JSON.parse(decode(at, length)))) {
        const named = form.elements[name] ?? form.elements[0], field = named.length && !named.form ? named[0] : named
        field.setCustomValidity(problem)
        field.addEventListener('input', () => field.setCustomValidity(''), { once: true })
      }
      form.reportValidity()
    },
    read: (into) => view().set(held, into),
    digits(value, precision) {
      held = writer.encode(value.toExponential(precision ? precision - 1 : undefined).replace('+', ''))
      return held.length
    },
    float: (at, length) => Number(decode(at, length)),
    regex(at, length, text, textLength, every) {
      try {
        const { match, names } = pattern(decode(at, length)), subject = decode(text, textLength)
        const plain = subject.length === textLength, answer = [names.length]
        const place = (at) => plain ? at : writer.encode(subject.slice(0, at)).length
        for (const name of names) answer.push(...name === undefined ? [-1] : [name.length, ...writer.encode(name)])
        match.lastIndex = 0
        for (let one; one = match.exec(subject);) {
          for (const ends of one.indices) answer.push(...ends ? ends.map(place) : [-1, -1])
          if (!every) break
          if (one[0] === '') match.lastIndex += subject.codePointAt(match.lastIndex) > 0xFFFF ? 2 : 1
        }
        held = new Uint8Array(Int32Array.from(answer).buffer)
      } catch (error) {
        console.error(error)
        held = new Uint8Array(0)
      }
      return held.length
    },
  }
  const extra = more.packages?.({
    nodes, text, decode, view, take, free,
    write: (value) => writer.encode(value),
    hold: (bytes) => (held = bytes).length,
    exports: () => page,
  })
  Object.assign(sharp, extra?.imports)

  // The modules only some pages run, each of which takes what it calls from those before it.
  const shared = {}, compiled = new Map(), joined = new Set()
  const prepare = (given) => {
    const files = given?.dataset.parts?.split(' ').filter((file) => file && !joined.has(file)) ?? []
    return Promise.all(files.map(async (file) => {
      if (!compiled.has(file)) compiled.set(file, WebAssembly.compileStreaming(fetch(file)))
      return [file, await compiled.get(file)]
    }))
  }
  const join = async (given) => {
    for (const [file, module] of await prepare(given)) {
      if (joined.has(file)) continue
      joined.add(file)
      Object.assign(shared, new WebAssembly.Instance(module, { sharp, m: shared }).exports)
    }
  }
  const first = root === document ? document.getElementById('sharp-page') : null
  if (first) prepare(first)

  const made = await (source instanceof WebAssembly.Module
    ? WebAssembly.instantiate(source, { sharp }).then((instance) => ({ instance }))
    : WebAssembly.instantiateStreaming(fetch(source), { sharp }))
  page = made.instance.exports
  memory = page.memory
  bytes = new Uint8Array(memory.buffer)
  fixed = page.__heap_base.value
  Object.assign(shared, page)
  await join(first)
  const begin = () => {
    const given = document.getElementById('sharp-page')
    // The page's block goes before this node, and is the whole document where the server sent one.
    const end = root === document
      ? { sent: document.firstChild, parentNode: document }
      : root.appendChild(document.createTextNode(''))
    if (root !== document && end.previousSibling) end.sent = root.firstChild
    nodes[0] = end
    const number = more.page ?? given?.dataset.page
    if (number === undefined) return
    now = { event: { given: given?.textContent }, node: {} }
    // What the server drew the page with answers what the first drawing asks.
    const lines = document.getElementById('sharp-answers')?.textContent.split('\n') ?? []
    for (let at = 0; at + 1 < lines.length; at += 2) answers.set('/_remote/' + lines[at], lines[at + 1])
    // What a visitor typed before the program came is an event the page hears now.
    const typed = [...root.querySelectorAll('input, textarea, select')].flatMap((field) => {
      const { type, checked, value } = field
      const ticks = type === 'checkbox' || type === 'radio'
      const changed = ticks ? checked !== field.defaultChecked
        : field.options ? field.selectedIndex > 0 && !field.options[field.selectedIndex].defaultSelected
        : value !== field.defaultValue
      return changed && type !== 'hidden' ? [() => {
        if (ticks) field.checked = checked
        else field.value = value
        for (const name of ['input', 'change']) field.dispatchEvent(new Event(name, { bubbles: true }))
      }] : []
    })
    shared[`page.${number}`]()
    answers.clear()
    now = undefined
    extra?.flush()
    for (const tell of typed) tell()
  }
  begin()
  return { ...page, begin, prepare, join }
}

// A pattern as PHP# writes it, delimiters and modifiers among it, as JavaScript's.
const patterns = new Map()
const pattern = (written) => {
  const held = patterns.get(written)
  if (held) return held
  const closing = { '(': ')', '[': ']', '{': '}', '<': '>' }[written[0]] ?? written[0], end = written.lastIndexOf(closing)
  const modifiers = written.slice(end + 1), names = [undefined]
  let source = '', inside = false
  for (let at = 1; at < end; at++) {
    const letter = written[at]
    if (letter === '\\') {
      const next = written[++at]
      source += { A: '(?<![^])', z: '(?![^])', Z: '(?=\\n?(?![^]))', h: inside ? ' \\t' : '[ \\t]', R: '(?:\\r\\n|\\n|\\r)' }[next]
        // JavaScript lets a backslash stand only before what it gives a meaning.
        ?? (next === 'x' && written[at + 1] === '{' ? '\\u' : undefined)
        ?? (/[\w^$\\.*+?()[\]{}|/]/.test(next) || inside && next === '-' ? letter + next : next)
    } else if (inside) {
      const named = letter === '[' && /^\[:(\w+):\]/.exec(written.slice(at))
      if (named) {
        source += { alpha: 'A-Za-z', digit: '0-9', alnum: 'A-Za-z0-9', upper: 'A-Z', lower: 'a-z', space: '\\s', xdigit: '0-9A-Fa-f', word: '\\w', punct: '!-\\/:-@\\[-`{-~' }[named[1]] ?? ''
        at += named[0].length - 1
      } else {
        source += letter === '[' ? '\\[' : letter
        inside = letter !== ']'
      }
    } else if (letter === '[') {
      inside = true
      source += letter
      if (written[at + 1] === '^') source += written[++at]
      if (written[at + 1] === ']') { source += '\\]'; at++ }
    } else if (letter === '(') {
      const name = /^\(\?P?<([A-Za-z_]\w*)>/.exec(written.slice(at))
      if (name) { names.push(name[1]); source += `(?<${name[1]}>`; at += name[0].length - 1 }
      else if (written.startsWith('(?>', at)) { source += '(?:'; at += 2 }
      else { if (written[at + 1] !== '?') names.push(undefined); source += letter }
    } else if (letter === '+' && /[*+?}]/.test(written[at - 1]) && written[at - 2] !== '\\') {
      // It never gives back what it took, which changes how fast it is and seldom what it finds.
    } else if (modifiers.includes('x') && /\s/.test(letter)) {
    } else if (modifiers.includes('x') && letter === '#') {
      while (at < end && written[at] !== '\n') at++
    } else {
      source += letter
    }
  }
  const flags = ['i', 'm', 's'].filter((one) => modifiers.includes(one)).join('')
  const made = { match: new RegExp(source, `dgu${flags}`), names }
  patterns.set(written, made)
  return made
}

// Makes the children of `parent` those of `next`, and keeps each one that is there already, such as a style sheet.
const take = (parent, next) => {
  let at = parent.firstChild
  for (const node of [...next.childNodes]) {
    let same = at
    while (same && !same.isEqualNode(node)) same = same.nextSibling
    if (same) {
      while (at !== same) {
        const gone = at
        at = at.nextSibling
        gone.remove()
      }
      at = at.nextSibling
    } else {
      parent.insertBefore(node, at)
    }
  }
  while (at) {
    const gone = at
    at = at.nextSibling
    gone.remove()
  }
}

// Shows another page of the app in the place of this one.
const show = (next) => {
  const root = document.documentElement
  for (const node of [...document.childNodes]) if (node.nodeType === 8) node.remove()
  let before = true
  for (const node of [...next.childNodes]) {
    if (node === next.documentElement) before = false
    else if (node.nodeType === 8) document.insertBefore(node, before ? document.firstChild : null)
  }
  for (const { name } of [...root.attributes]) if (!next.documentElement.hasAttribute(name)) root.removeAttribute(name)
  for (const { name, value } of next.documentElement.attributes) root.setAttribute(name, value)
  take(document.head, next.head)
  document.body.replaceWith(next.body)
}

// Starts the page the server sent. A link to another page of the app opens it in this document, and the app's own
// state stays.
export async function open(more) {
  const files = (page) => page.querySelector('script[data-program]')
  const { program } = files(document).dataset, page = () => document.getElementById('sharp-page')
  let app
  const started = () => app ??= start(program, document, more)
  // What a visitor presses before the program came is pressed once it is there, and no form is sent before.
  const pressed = []
  const early = (event) => {
    const { target, type, submitter } = event, button = target.closest?.('button, input[type=submit]')
    if (type === 'submit' || button) event.preventDefault()
    else if (target.closest?.('a, input, label, select, textarea, summary')) return
    pressed.push([target, () => type === 'submit' ? target.requestSubmit(submitter) : target.dispatchEvent(new event.constructor(type, event))])
  }
  const signs = ['click', 'submit']
  if (page()) for (const sign of signs) addEventListener(sign, early, true)
  const seen = new Map()
  const load = (url) => {
    let found = seen.get(url)
    if (!found) {
      seen.set(url, found = fetch(url, { headers: { accept: 'text/html' } }).then(async (answer) => {
        if (!/^text\/html/.test(answer.headers.get('content-type'))) return {}
        const next = new DOMParser().parseFromString(await answer.text(), 'text/html')
        // What the page runs is on its way before the page is asked to show.
        app?.then(({ prepare }) => prepare(next.getElementById('sharp-page')))
        for (const { href } of next.querySelectorAll('link[rel=modulepreload]')) import(/* @vite-ignore */ href)
        return { url: answer.url, next }
      }))
      // What a pointer on a link asked for is what its click shows, and no later one.
      setTimeout(() => seen.delete(url), 5000)
    }
    return found
  }
  let turn = 0
  const visit = async (url, push, top) => {
    const mine = ++turn
    const answer = await load(url.href.split('#')[0]).catch(() => ({}))
    if (mine !== turn) return
    const { next } = answer
    // A page of another build runs another program.
    if (!next || files(next)?.dataset.program !== program) return location.assign(url)
    seen.clear()
    await (await app)?.join(next.getElementById('sharp-page'))
    if (mine !== turn) return
    if (push) {
      if (push !== 'replace') history.replaceState({ top: scrollY }, '')
      history[push === 'replace' ? 'replaceState' : 'pushState']({ top: 0 }, '', answer.url + url.hash)
    }
    show(next)
    if (page()) await (app ? app.then(({ begin }) => begin()) : started())
    const target = url.hash && document.getElementById(decodeURIComponent(url.hash.slice(1)))
    if (target) target.scrollIntoView()
    else scrollTo(0, top)
    dispatchEvent(new Event('sharp:navigated'))
  }
  more = {
    ...more,
    go(to, replace) {
      const url = new URL(to, location)
      if (url.origin === location.origin) visit(url, replace ? 'replace' : true, 0)
      else location[replace ? 'replace' : 'assign'](url)
    },
  }
  // The link an event is on, when a click of it would open a page of this app here.
  const link = (event) => {
    const found = event.target.closest?.('a[href]')
    if (!found || found.target || found.hasAttribute('download') || found.origin !== location.origin) return
    if (found.pathname === location.pathname && found.search === location.search && found.hash) return
    return found
  }
  addEventListener('click', (event) => {
    if (event.defaultPrevented || event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return
    const found = link(event)
    if (!found) return
    event.preventDefault()
    visit(new URL(found.href), true, 0)
  })
  for (const sign of ['pointerover', 'focusin']) {
    addEventListener(sign, (event) => { const found = link(event); if (found) load(found.href.split('#')[0]) })
  }
  history.scrollRestoration = 'manual'
  let here = location.pathname + location.search
  addEventListener('sharp:navigated', () => { here = location.pathname + location.search })
  addEventListener('popstate', (event) => {
    if (location.pathname + location.search !== here) visit(new URL(location), false, event.state?.top ?? 0)
  })
  // A page with no code of its own gets the program once it has nothing else to do, so the next page has it.
  if (page()) {
    try {
      await started()
    } finally {
      for (const sign of signs) removeEventListener(sign, early, true)
      for (const [on, press] of pressed) if (on.isConnected) press()
    }
  } else (globalThis.requestIdleCallback ?? setTimeout)(started)
}
