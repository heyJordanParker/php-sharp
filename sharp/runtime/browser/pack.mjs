// Reads the types of what an app's pages use of JavaScript, and packs it for the browser. `sharp` runs it with Bun in
// `vendor/.npm/`, where the packages are: `pack.mjs declare` writes a PHP# class for each use and says what is wrong
// with one, and `pack.mjs bundle` makes the page's files with Vite. It names no framework: a package says itself which
// one draws it, and the packages the app lists say how.

import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { dirname, join, relative, resolve } from 'node:path'

const here = process.cwd()
const [, , command, inputFile] = process.argv
const input = JSON.parse(readFileSync(inputFile, 'utf8'))
const require = createRequire(join(here, 'package.json'))
const read = (file) => JSON.parse(readFileSync(file, 'utf8'))
const manifest = (name) => {
  const file = join(here, 'node_modules', name, 'package.json')
  return existsSync(file) ? read(file) : undefined
}
const compared = (name) => name.replaceAll(/[-_]/g, '').replaceAll('/', '.').toLowerCase()
const errors = []
const wrong = (file, at, message, name) => errors.push({ file, at, message, name })

// Which packages draw a framework's components, and which are plugins of Vite.
const listed = Object.keys(read(join(here, 'package.json')).dependencies ?? {})
const frameworks = new Map()
const plugins = new Set()
const isPlugin = (name) => manifest(name)?.peerDependencies?.vite !== undefined
for (const name of listed) {
  const held = manifest(name)
  if (isPlugin(name)) plugins.add(name)
  if (!held?.exports?.['./client.js'] || !held.keywords?.includes('renderer')) continue
  const framework = Object.keys(held.peerDependencies ?? {}).find((peer) => !peer.startsWith('@types/'))
  const jsx = [`${framework}/jsx-runtime`, `${framework}/h/jsx-runtime`].find((module) => {
    try { require.resolve(module); return true } catch { return false }
  })
  frameworks.set(framework, { client: `${name}/client.js`, renderer: name, jsx })
  for (const dependency of Object.keys(held.dependencies ?? {})) if (isPlugin(dependency)) plugins.add(dependency)
}

// Whether the module itself takes something from the framework, where its package doesn't say so.
const imports = (module, framework) => {
  try {
    return new RegExp(`(from|import|require\\()\\s*['"]${framework}(/[^'"]*)?['"]`).test(readFileSync(Bun.resolveSync(module, here), 'utf8'))
  } catch { return false }
}

// The framework whose components the module holds.
const frameworkOf = ({ source, module, short: name }, file, at) => {
  if (source.startsWith('app/')) {
    const ending = source.split('.').at(-1)
    if (frameworks.has(ending)) return ending
    const written = readFileSync(join(input.project, source), 'utf8')
    const named = /@jsxImportSource\s+(\S+)/.exec(written)?.[1]
    if (named) return named
    const jsx = [...frameworks].filter(([, { jsx }]) => jsx).map(([framework]) => framework)
    const own = jsx.filter((framework) => new RegExp(`from ['"]${framework}(/[^'"]*)?['"]`).test(written))
    const found = own[0] ?? (/^[jt]sx$/.test(ending) ? jsx[0] : undefined)
    if (found) return found
    wrong(file, at, /^[jt]sx?$/.test(ending)
      ? `No package in sharp.toml draws \`${name}\`. Run \`sharp add npm:@astrojs/react-renderer\`.`
      : `No package in sharp.toml draws \`${name}\`. Run \`sharp add npm:@astrojs/${ending}-renderer\`.`)
    return
  }
  const held = manifest(source)
  const needs = { ...held?.peerDependencies, ...held?.dependencies }
  const found = [...frameworks.keys()].find((framework) => framework in needs) ?? [...frameworks.keys()].find((framework) => imports(module, framework))
  if (!found) {
    const need = Object.keys(held?.peerDependencies ?? {}).find((peer) => !peer.startsWith('@types/') && !peer.endsWith('-dom'))
    wrong(file, at, need
      ? `No package in sharp.toml draws \`${name}\`. Run \`sharp add npm:@astrojs/${need}-renderer\`.`
      : `\`${source}\` names no framework that draws \`${name}\`.`)
  }
  return found
}

const ENDINGS = /\.(tsx|jsx|svelte|vue|ts|js)$/
const same = (names, name) => names.find((one) => compared(one) === compared(name))

// What an import names: the module, and the export where it names one.
const resolved = (path) => {
  const wanted = compared(path)
  const fits = input.sources.filter(([name]) => wanted === name || wanted.startsWith(`${name}.`))
  const [name, source] = fits.sort(([one], [two]) => two.length - one.length)[0]
  const rest = path.split('.').slice(name.split('.').length)
  const own = source.startsWith('app/')
  if (own) return { source, module: join(input.project, source), own, name: rest[0], member: rest[1], short: path.split('.').at(-1) }
  // A part of a package, as `date-fns/locale`, is one of its exports.
  const exports = Object.keys(manifest(source)?.exports ?? {}).filter((one) => one.startsWith('./')).map((one) => one.slice(2))
  for (let count = rest.length; count > 0; count--) {
    const part = same(exports, rest.slice(0, count).join('/'))
    if (part) return { source, module: `${source}/${part}`, name: rest[count], member: rest[count + 1], short: path.split('.').at(-1) }
  }
  return { source, module: source, name: rest[0], member: rest[1], short: path.split('.').at(-1) }
}

const tags = (input.tags ?? []).map((tag) => ({ ...tag, from: resolved(tag.import) }))
for (const tag of tags) tag.framework = frameworkOf(tag.from, tag.file, tag.at)
const called = (input.called ?? []).map((one) => ({ ...one, from: resolved(one.import) }))
// The export a tag's component is, once the module's are known.
const keyOf = ({ from, exported }) => `${from.own ? from.source : from.module}#${exported}`

const identifier = (name) => {
  const made = name.split(/[^A-Za-z0-9]+/).filter(Boolean).map((part, at) => at ? part[0].toUpperCase() + part.slice(1) : part).join('')
  return `${/^[A-Za-z]/.test(made) ? made[0].toLowerCase() + made.slice(1) : `x${made}`}Given`
}
const closest = (name, names) => {
  const distance = (one, two) => {
    let row = Array.from({ length: two.length + 1 }, (_, at) => at)
    for (let i = 1; i <= one.length; i++) {
      const next = [i]
      for (let j = 1; j <= two.length; j++) next[j] = Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + (one[i - 1] === two[j - 1] ? 0 : 1))
      row = next
    }
    return row[two.length]
  }
  const best = names.map((one) => [distance(name.toLowerCase(), one.toLowerCase()), one]).sort(([one], [two]) => one - two)[0]
  return best && best[0] <= Math.max(2, name.length / 3) ? ` Did you mean \`${best[1]}\`?` : ''
}
// The name of a type parameter, by its place.
const letters = (at) => `T${at > 25 ? String.fromCharCode(64 + Math.floor(at / 26)) : ''}${String.fromCharCode(65 + at % 26)}`
const or = (names) => names.length > 1 ? `${names.slice(0, -1).join(', ')} or ${names.at(-1)}` : names[0]

const declare = async () => {
  const ts = (await import('typescript')).default
  const work = join(here, '.sharp')
  mkdirSync(work, { recursive: true })
  const files = new Map()
  const module = (from) => JSON.stringify(from.own ? from.module.replace(/\.(tsx?|jsx?)$/, '') : from.module)
  // One file asks for every module, so each export is known, and one a framework writes the tags.
  const modules = [...new Map([...tags, ...called].map(({ from }) => [from.module, from])).values()]
  files.set('modules.ts', modules.map((from, at) => `export * as m${at} from ${module(from)};`).join('\n'))

  // What a module that names one value as the whole of itself exports, which an import takes as its default.
  files.set('defaults.ts', modules.map((from, at) => `import d${at} from ${module(from)};\nexport const v${at} = d${at};`).join('\n'))

  const options = {
    allowArbitraryExtensions: true, allowJs: true, jsx: ts.JsxEmit.ReactJSX, lib: ['lib.esnext.d.ts', 'lib.dom.d.ts', 'lib.dom.iterable.d.ts'],
    module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.Bundler, noEmit: true, resolveJsonModule: true, allowImportingTsExtensions: true,
    skipLibCheck: true, strict: true, target: ts.ScriptTarget.ESNext, types: [], baseUrl: input.project,
    paths: { '@/*': ['./app/*'] },
  }
  const made = (asked) => {
    const host = ts.createCompilerHost(options)
    const own = (path) => asked.get(relative(work, path))
    for (const which of ['getSourceFile', 'readFile', 'fileExists']) {
      const plain = host[which].bind(host)
      host[which] = (path, ...more) => {
        const text = own(path)
        if (text === undefined) return plain(path, ...more)
        return which === 'fileExists' ? true : which === 'readFile' ? text : ts.createSourceFile(path, text, ts.ScriptTarget.ESNext, true, ts.ScriptKind.TSX)
      }
    }
    return host
  }
  const roots = (asked) => [...asked.keys()].map((name) => join(work, name))
  const first = ts.createProgram(roots(files), options, made(files))
  const known = first.getTypeChecker()
  const exportsOf = new Map(), symbolOf = new Map()
  // The components an export holds, as `Tabs` holds `Tabs.Root`.
  const membersOf = (from, name) => {
    const found = known.getExportsOfModule(symbolOf.get(from.module)).find((one) => one.name === name)
    const whole = found.flags & ts.SymbolFlags.Alias ? known.getAliasedSymbol(found) : found
    return (whole.flags & ts.SymbolFlags.Module ? known.getExportsOfModule(whole) : known.getPropertiesOfType(known.getTypeOfSymbolAtLocation(whole, asking))).map((one) => one.name)
  }
  const asking = first.getSourceFile(join(work, 'modules.ts'))
  for (const [at, from] of modules.entries()) {
    const statement = asking.statements[at]
    const symbol = known.getSymbolAtLocation(statement.moduleSpecifier)
    exportsOf.set(from.module, symbol ? known.getExportsOfModule(symbol).map((one) => one.name) : undefined)
    symbolOf.set(from.module, symbol)
  }
  // A module TypeScript can't read, as a `.svelte` file, gives its component as its default.
  const exportOf = ({ from, file, at }) => {
    const exports = exportsOf.get(from.module)
    if (!exports?.length) return [from.name ?? 'default', from.member].filter(Boolean).join('.')
    const named = from.name ?? (same(exports, from.short) ?? 'default')
    const wanted = exports.includes(named) ? named : same(exports, named)
    if (wanted && !from.member) return wanted
    if (wanted) {
      const members = membersOf(from, wanted), member = members.includes(from.member) ? from.member : same(members, from.member)
      if (member) return `${wanted}.${member}`
      wrong(file, at, `\`${wanted}\` of \`${from.source}\` has no \`${from.member}\`.${closest(from.member, members)}`)
      return
    }
    wrong(file, at, `\`${from.own ? from.source : from.module}\` has no \`${from.name ?? from.short}\`.${closest(from.name ?? from.short, exports)}`)
  }
  for (const tag of tags) tag.exported = exportOf(tag)

  const sound = tags.filter((tag) => tag.exported && tag.framework)
  const byFramework = Map.groupBy(sound, (tag) => tag.framework)
  const asked = new Map(files)
  for (const [framework, own] of byFramework) {
    const { jsx } = frameworks.get(framework)
    if (!jsx) continue
    const text = [`/** @jsxImportSource ${framework} */`, 'declare const given: any;']
    own.forEach((tag, at) => {
      const [name, member] = tag.exported.split('.')
      text.push(`import { ${name} as C${at} } from ${module(tag.from)};`)
      const C = member ? `C${at}.${member}` : `C${at}`
      const written = tag.given.filter(([name]) => name !== 'children').map(([name, kind, value]) =>
        kind === 'text' ? `${name}=${JSON.stringify(value).includes('\\') ? '{given}' : JSON.stringify(value)}` : kind === 'flag' ? name : `${name}={given}`)
      const children = tag.given.some(([name]) => name === 'children')
      text.push(`export const t${at} = <${C} ${written.join(' ')}${children ? `>{given}</${C}>` : ' />'};`)
    })
    asked.set(`${framework.replaceAll('/', '_')}.tsx`, text.join('\n'))
  }
  const program = ts.createProgram(roots(asked), options, made(asked), first)
  const checker = program.getTypeChecker()

  const flat = (type) => type.isUnion() ? type.types.flatMap(flat) : type.flags & ts.TypeFlags.TypeParameter ? flat(checker.getBaseConstraintOfType(type) ?? checker.getUnknownType()) : [type]
  const empty = ts.TypeFlags.Undefined | ts.TypeFlags.Null | ts.TypeFlags.Void
  // A function with members of its own, as `dayjs` has `extend`, is an object that can be called.
  const hasMembers = (type) => checker.getPropertiesOfType(type).some((one) => !(one.flags & ts.SymbolFlags.Prototype) && !(one.flags & ts.SymbolFlags.Optional))
  const isDate = (type) => type.symbol?.name === 'Date' && !!type.getProperty('getTimezoneOffset')
  // What the members of a type are, each in the word this file has for it.
  const kinds = (type) => {
    const all = flat(type), some = all.filter((one) => !(one.flags & empty))
    const names = new Set(some.map((one) =>
      one.flags & ts.TypeFlags.StringLike ? 'string'
        : one.flags & ts.TypeFlags.NumberLike ? 'number'
          : one.flags & ts.TypeFlags.BooleanLike ? 'bool'
            : isDate(one) ? 'date'
              : one.getCallSignatures().length && !hasMembers(one) ? 'function' : 'other'))
    return { empty: some.length < all.length || some.length === 0, none: some.length === 0, names, some }
  }
  const optional = (type, may) => !may ? type : type.includes('|') ? `(${type})?` : `${type}?`
  const SCALARS = { string: 'string', number: 'int|float', bool: 'bool' }
  const scalar = (found) => found.names.size && [...found.names].every((name) => SCALARS[name])
    ? [...new Set(found.some.flatMap((one) => one.flags & ts.TypeFlags.StringLike ? ['string'] : one.flags & ts.TypeFlags.NumberLike ? ['int', 'float'] : ['bool']))].join('|')
    : undefined

  const outputs = {}
  const write = (path, name, lines) => {
    const parts = path.split('.')
    const namespace = parts.slice(0, -1).join('.')
    const imports = ['Sharp.Text.Component', 'Sharp.Text.Html', 'Sharp.Text.View', 'Sharp.Web.Drawing', 'Sharp.Web.JsValue', 'Sharp.Web.Packages']
      .filter((one) => lines.some((line) => new RegExp(`\\b${one.split('.').at(-1)}\\b`).test(line)))
    outputs[`${[...parts.slice(0, -1), name].join('/')}.sharp`] =
      `${namespace ? `namespace ${namespace};\n\n` : ''}${imports.map((one) => `import ${one};\n`).join('')}\n${lines.join('\n')}\n`
  }

  // A function a tag or a call gives: its type, and the function that JavaScript runs in its place.
  const functionOf = (type, local, count, waits, fresh) => {
    const signature = type && flat(type).flatMap((one) => [...one.getCallSignatures()])[0]
    const parameters = signature?.getParameters() ?? []
    const taken = [], read = []
    for (let at = 0; at < count; at++) {
      const held = parameters[at] ? kinds(checker.getTypeOfSymbol(parameters[at])) : undefined
      const may = !held || held.empty || !!(parameters[at]?.valueDeclaration?.questionToken)
      const one = held?.names.size === 1 && held.names.has('string') ? 'string' : held?.names.size === 1 && held.names.has('bool') ? 'bool' : fresh()
      const nothing = held && may
      taken.push(optional(one, nothing))
      read.push(`Packages.${nothing ? 'optional' : 'argument'}<${one}>(${at})`)
    }
    const gives = signature ? kinds(checker.getReturnTypeOfSignature(signature)) : undefined
    // An element of the framework's is what a view of the app draws.
    const element = signature && flat(checker.getReturnTypeOfSignature(signature)).some((one) => one.getProperty('props') && one.getProperty('type') && one.getProperty('key'))
    if (element) {
      const held = read.map((one, at) => `const taken${at} = ${one}; `).join('')
      return {
        type: `Function<Component(${taken.join(', ')})>`,
        run: `() => { ${held}const part = Packages.part(); Packages.draw(part, () => { Drawing.open(part, "<!--\\u{1}2-->", 1, 2); Packages.kept(part, ${local}(${read.map((_, at) => `taken${at}`).join(', ')})).render().drawAt(part, 0, 0); }); }`,
      }
    }
    const nothing = !gives || gives.none || gives.names.has('other') && gives.some.some((one) => one.flags & ts.TypeFlags.Any)
      || flat(checker.getReturnTypeOfSignature(signature)).some((one) => one.flags & (ts.TypeFlags.Void | ts.TypeFlags.Any))
    const answer = nothing ? 'void' : optional(scalar(gives) ?? fresh(), gives.empty)
    const call = `${local}(${read.join(', ')})`
    if (waits) return { type: `Function<Async<void>(${taken.join(', ')})>`, run: `async () => { await ${call}; }` }
    return { type: `Function<${answer}(${taken.join(', ')})>`, run: nothing ? `() => { ${call}; }` : `() => { Packages.answer(${call}); }` }
  }

  const written = new Set()
  for (const [framework, own] of byFramework) {
    const source = program.getSourceFile(join(work, `${framework.replaceAll('/', '_')}.tsx`))
    const wrongs = source ? program.getSemanticDiagnostics(source) : []
    own.forEach((tag, at) => {
      const { short } = tag.from
      let props = () => undefined, names
      if (source) {
        const statement = source.statements.find((one) => one.declarationList?.declarations[0].name.text === `t${at}`)
        const element = statement.declarationList.declarations[0].initializer
        const opening = element.openingElement ?? element
        const attributes = opening.attributes
        const whole = checker.getContextualType(attributes)
        const members = whole ? (whole.isUnion() ? whole.types : [whole]) : []
        // TypeScript reads no types from a framework's own kind of file, as `.vue`, so it may take any name.
        const any = !whole || !exportsOf.get(tag.from.module)?.length || members.some((one) => one.flags & ts.TypeFlags.Any)
        names = [...new Set(members.flatMap((one) => checker.getPropertiesOfType(one).map(({ name }) => name)))]
        props = (name) => {
          const property = attributes.properties.find((one) => one.name?.getText() === name)
          if (name !== 'children' && !any && !names.includes(name) && !members.some((one) => checker.getIndexTypeOfType(one, ts.IndexKind.String)) && !name.startsWith('data-')) {
            wrong(tag.file, tag.at, `\`${short}\` has no \`${name}\`.${closest(name, names)}`, name)
            return
          }
          const value = property?.initializer?.expression
          const found = value && checker.getContextualType(value)
          if (found) return found
          const types = members.map((one) => checker.getPropertyOfType(one, name)).filter(Boolean).map((one) => checker.getTypeOfSymbolAtLocation(one, source))
          return types.find((one) => !kinds(one).none) ?? types[0]
        }
        // A text the component doesn't take, and a name it needs.
        for (const { start, length, code, messageText } of wrongs) {
          if (start < statement.getStart() || start >= statement.end) continue
          const property = attributes.properties.find((one) => one.getStart() <= start && start < one.end)
          const name = property?.name?.getText()
          const text = tag.given.find(([one, kind]) => one === name && (kind === 'text' || kind === 'flag'))
          if (text) {
            const fits = [...new Set(members.map((one) => checker.getPropertyOfType(one, name)).filter(Boolean).flatMap((one) => flat(checker.getTypeOfSymbolAtLocation(one, source))))]
            const texts = fits.filter((one) => one.isStringLiteral()).map((one) => `"${one.value}"`)
            if (fits.length) wrong(tag.file, tag.at, `\`${name}\` of \`${short}\` takes ${texts.length && !fits.some((one) => one.flags & ts.TypeFlags.String) ? or([...new Set(texts)]) : `a \`${or([...kinds(checker.getUnionType?.(fits) ?? fits[0]).names])}\``}.`, name)
          } else if (!property && [2741, 2739, 2740, 2322, 2769].includes(code)) {
            const told = ts.flattenDiagnosticMessageText(messageText, '\n')
            const missing = /Property '([^']+)' is missing/.exec(told)?.[1]
            if (missing) wrong(tag.file, tag.at, `\`${short}\` needs \`${missing}\`.`)
          }
        }
      }
      if (written.has(`${tag.import}/${tag.class}`)) { for (const [name] of tag.given) props(name); return }
      written.add(`${tag.import}/${tag.class}`)

      let count = 0
      const types = []
      const fresh = () => { types.push(letters(count)); return letters(count++) }
      const taken = [], lines = [], boxes = []
      let cells = tag.given.length + 1
      tag.given.forEach(([name, kind, value], index) => {
        const cell = index + 1, local = identifier(name), type = props(name)
        if (kind === 'html') {
          boxes.push(name)
          taken.push(`Html ${local}`)
          lines.push(`        ${local}.drawAt(block, ${cell}, ${boxes.length});`)
          return
        }
        const found = type && kinds(type)
        if (kind === 'bound') {
          const own = `on${name[0].toUpperCase()}${name.slice(1)}Change`
          const change = !names?.length || names.includes(own) ? own : ['onChange', 'onInput'].find((one) => names.includes(one)) ?? own
          const one = scalar(found ?? { names: new Set() }) === 'bool' ? 'bool' : fresh()
          taken.push(`${one} ${local}`, `Function<void(${one})> ${local}Set`)
          lines.push(`        Packages.give(block, ${cell}, 0, "${name}", ${local});`,
            `        Packages.hear(block, ${cells++}, 0, "${change}", () => { ${local}Set(Packages.changed<${one}>()); });`)
          return
        }
        if (kind === 'function' || kind === 'waits') {
          const made = functionOf(type, local, value, kind === 'waits', fresh)
          taken.push(`${made.type} ${local}`)
          lines.push(`        Packages.hear(block, ${cell}, 0, "${name}", ${made.run});`)
          return
        }
        if (kind === 'value' && found?.names.size === 1 && found.names.has('function')) {
          const full = Math.max(...flat(type).flatMap((one) => one.getCallSignatures().map((one) => one.getParameters().length)))
          const made = functionOf(type, local, full, false, fresh)
          taken.push(`${made.type} ${local}`)
          lines.push(`        Packages.hear(block, ${cell}, 0, "${name}", ${made.run});`)
          return
        }
        const one = kind === 'text' ? 'string' : kind === 'flag' ? 'bool' : found && scalar(found)
        taken.push(`${one ? optional(one, kind === 'value' && found.empty) : fresh()} ${local}`)
        lines.push(`        Packages.give(block, ${cell}, 0, "${name}", ${local});`)
      })
      const html = `<sharp-tag \\u{1}>${boxes.map((name) => `<sharp-box hidden name='${name}'><!--\\u{1}2--></sharp-box>`).join('')}</sharp-tag>`
      write(tag.import, tag.class, [
        '[View]', `public static class ${tag.class}`, '{',
        `    public static void draw${types.length ? `<${types.join(', ')}>` : ''}(int block${taken.map((one) => `, ${one}`).join('')})`, '    {',
        `        Drawing.open(block, "${html}", ${boxes.length + 1}, ${cells});`,
        `        Packages.tag(block, 0, 0, "${keyOf(tag)}");`,
        ...lines, '    }', '}',
      ])
    })
  }

  // The functions the app's code calls.
  const asks = new Map(), exportsUsed = new Map()
  for (const one of called) {
    const held = asks.get(one.import) ?? { from: one.from, members: new Map() }
    for (const [name, at, given] of one.members) {
      const before = held.members.get(name)
      if (!before) held.members.set(name, { at, file: one.file, given })
      else if (given) before.given = before.given ? [Math.min(before.given[0], given[0]), Math.max(before.given[1], given[1])] : given
    }
    asks.set(one.import, held)
  }
  const place = program.getSourceFile(join(work, 'modules.ts'))
  // The signatures of a function, or of a class, that take each call of the app's, the one that asks for the least first.
  const signaturesOf = (type, calls) => {
    const needs = (signature) => signature.minArgumentCount ?? 0
    const most = (signature) => signature.getParameters().some((one) => one.valueDeclaration?.dotDotDotToken) ? Infinity : signature.getParameters().length
    const plain = type?.getCallSignatures() ?? [], all = plain.length ? plain : type?.getConstructSignatures() ?? []
    const fit = calls ? all.filter((one) => needs(one) <= calls[0] && most(one) >= calls[1]) : all
    return (fit.length ? fit : all).toSorted((one, two) => needs(one) - needs(two))
  }
  for (const [path, { from, members }] of asks) {
    const statement = place.statements[modules.findIndex((one) => one.module === from.module)]
    const holder = checker.getSymbolAtLocation(statement.moduleSpecifier), whole = `JsValue.package("${from.module}")`
    const symbols = new Map((holder ? checker.getExportsOfModule(holder) : []).map((one) => [one.name, one]))
    if (holder?.exports?.has('export=') && !symbols.has('default')) {
      const defaults = program.getSourceFile(join(work, 'defaults.ts'))
      const made = `v${modules.findIndex((one) => one.module === from.module)}`
      symbols.set('default', checker.getSymbolAtLocation(defaults.statements.find((one) => one.declarationList?.declarations[0].name.text === made).declarationList.declarations[0].name))
    }
    const lines = []
    const exported = exportsUsed.get(from.module) ?? new Set()
    exportsUsed.set(from.module, exported)
    // An import that names an export has that export's members. One of a package has the package's exports, and then the
    // members of its default export.
    const typeOf = (name) => symbols.has(name) ? checker.getTypeOfSymbolAtLocation(symbols.get(name), place) : undefined
    const own = from.name && (symbols.has(from.name) ? from.name : same([...symbols.keys()], from.name))
    if (from.name && !own && symbols.size) {
      const { file, at } = [...members.values()][0]
      wrong(file, at, `\`${from.module}\` has no \`${from.name}\`.${closest(from.name, [...symbols.keys()])}`)
      continue
    }
    for (const [member, { at, file, given: calls }] of members) {
      let symbol = own ? undefined : symbols.get(member), reach = whole, base = own
      if (!symbol) {
        base ??= symbols.has('default') && checker.getPropertyOfType(typeOf('default'), member) ? 'default' : undefined
        symbol = base && checker.getPropertyOfType(typeOf(base), member)
        if (base) reach = `${whole}.get("${base}")`
      }
      if (!symbol && symbols.size) {
        const names = own ? checker.getPropertiesOfType(typeOf(own)).map((one) => one.name) : [...symbols.keys()]
        wrong(file, at, `\`${own ? from.short : from.module}\` has no \`${member}\`.${closest(member, names)}`)
        continue
      }
      exported.add(base ?? member)
      const type = symbol && checker.getTypeOfSymbolAtLocation(symbol, place)
      const fitting = signaturesOf(type, calls)
      // What the app never calls is a value, unless it is a function and no more, which the app may pass on.
      const signature = calls || type && !hasMembers(type) && type.getCallSignatures().length ? fitting[0] : undefined
      const constructs = signature && !type.getCallSignatures().length
      const invoked = (given) => constructs ? `${reach}.get("${member}").make(${given})` : `${reach}.call("${member}", ${given})`
      if (!signature && calls) {
        // No type says what it takes, so it takes what the app gives it.
        const types = Array.from({ length: calls[1] }, (_, at) => letters(at))
        const taken = types.map((type, at) => at < calls[0] ? `${type} given${at + 1}` : `JsValue? given${at + 1} = null`)
        lines.push(`    public static JsValue ${member}${calls[0] ? `<${types.slice(0, calls[0]).join(', ')}>` : ''}(${taken.join(', ')}) => ${invoked(`[${types.map((_, at) => `given${at + 1}`).join(', ')}]`)};`)
        continue
      }
      if (!signature) { lines.push(`    public static JsValue ${member} => ${reach}.get("${member}");`); continue }
      let count = 0, date
      const types = []
      const fresh = () => { types.push(letters(count)); return letters(count++) }
      const dated = () => date ??= (types.push('TDate'), 'TDate')
      const taken = [], given = [], before = []
      for (const [index, parameter] of signature.getParameters().entries()) {
        // What no call of the app's gives stays out, since many a package tells `null` from nothing.
        if (calls && index >= calls[1]) break
        const declaration = parameter.valueDeclaration, local = identifier(parameter.name)
        // Each of the signatures that take the call may ask for another type here.
        const asked = fitting.map((one) => one.getParameters()[index]).filter(Boolean).map((one) => kinds(checker.getTypeOfSymbolAtLocation(one, place)))
        const found = { empty: asked.some((one) => one.empty), none: asked.every((one) => one.none), names: new Set(asked.flatMap((one) => [...one.names])), some: asked.flatMap((one) => one.some) }
        if (declaration?.dotDotDotToken) { taken.push(`List<${fresh()}> ${local}`); given.push(null, local); continue }
        // What each call of the app's gives is asked for, whatever the package can do without.
        const always = index < (calls?.[0] ?? 0)
        const may = !always && (found.empty || !!declaration?.questionToken || !!declaration?.initializer)
        if (found.names.size === 1 && found.names.has('function') && !may) {
          const type = checker.getTypeOfSymbolAtLocation(parameter, place)
          const made = functionOf(type, local, flat(type).flatMap((one) => [...one.getCallSignatures()])[0].getParameters().length, false, fresh)
          taken.push(`${made.type} ${local}`)
          given.push(`JsValue.function(${made.run})`)
          continue
        }
        if (may && !scalar(found) && !found.names.has('date')) {
          taken.push(`JsValue?${''} ${local} = null`)
          given.push(local)
          continue
        }
        const one = found.names.has('date') ? dated() : scalar(found) ?? fresh()
        taken.push(`${optional(one, may || found.empty && !!scalar(found))} ${local}${may ? ' = null' : ''}`)
        given.push(local)
      }
      const rest = given.indexOf(null)
      const list = rest < 0 ? calls?.[0] === given.length ? `[${given.join(', ')}]` : `Packages.shown([${given.join(', ')}], ${calls?.[0] ?? 0})` : `Packages.spread([${given.slice(0, rest).join(', ')}], ${given[rest + 1]})`
      const settled = (type) => type.symbol?.name === 'Promise' ? checker.getTypeArguments(type)[0] : undefined
      const returns = fitting.map((one) => checker.getReturnTypeOfSignature(one)), promised = returns.every(settled)
      const answers = returns.map((one) => kinds(promised ? settled(one) : one))
      const gives = { empty: answers.some((one) => one.empty), none: answers.every((one) => one.none), names: new Set(answers.flatMap((one) => [...one.names])) }
      const call = `${invoked(list)}${promised ? '.settled()' : ''}`
      const answered = promised ? `(await ${call})` : call
      const head = (gives) => `    public static ${promised ? 'async ' : ''}${gives} ${member}${types.length ? `<${types.join(', ')}>` : ''}(${taken.join(', ')})`
      if (gives.none) { lines.push(`${head('void')}\n    {\n        ${promised ? 'await ' : ''}${call};\n    }`); continue }
      const only = gives.names.size === 1 ? [...gives.names][0] : undefined
      const one = only === 'number' ? 'float' : only === 'string' || only === 'bool' ? only : only === 'date' ? dated() : 'JsValue'
      lines.push(one === 'JsValue' ? `${head('JsValue')} => ${answered};`
        : gives.empty ? `${head(`${one}?`)}\n    {\n        const answer = ${answered};\n\n        return answer.isNull ? null : answer.to<${one}>();\n    }`
          : `${head(one)} => ${answered}.to<${one}>();`)
    }
    const name = path.split('.').at(-1)
    write(path, name, [`public static class ${name}`, '{', lines.join('\n\n'), '}'])
  }

  return {
    read: input.read,
    files: outputs,
    errors,
    components: Object.fromEntries(sound.map((tag) => [keyOf(tag), {
      module: tag.from.module, exported: tag.exported, by: tag.framework,
      views: [...new Set(sound.filter((one) => keyOf(one) === keyOf(tag)).map(({ file }) => file))].sort(),
    }])),
    modules: Object.fromEntries([...exportsUsed].map(([module, names]) => [module, [...names]])),
  }
}

const text = JSON.stringify
// The modules the packer writes for Vite, by their names.
const ids = new Map()
const virtual = (name, code) => { ids.set(`\0sharp:${name}`, code); return `sharp:${name}` }

// What Vite writes of the entry, a module the packer wrote. Its style sheet is named after `style`.
const packed = async (entry, style, used = []) => {
  const { build } = await import('vite')
  const added = []
  for (const name of plugins) {
    const held = await import(name)
    const framework = [...frameworks.keys()].find((one) => one in held)
    // A package that only helps plugins asks for Vite too.
    const plugin = held.default ?? held[framework]
    if (typeof plugin === 'function') added.push(plugin())
  }
  const renderers = [...frameworks.values()].map(({ renderer }) => `/node_modules/${renderer}/`)
  // The modules a renderer asks its host for what an app sets of it, which is nothing here.
  const SETTINGS = 'virtual:astro:'
  const sharp = {
    name: 'sharp',
    enforce: 'pre',
    resolveId(id, from) {
      if (id.startsWith('sharp:') || id.startsWith(SETTINGS)) return `\0${id}`
      // The app's own files and the page's code take their packages from where `sharp` keeps them.
      if (from && !from.includes('/node_modules/') && /^(@[\w.-]+\/)?[\w.-]+(\/|$)/.test(id)) return this.resolve(id, join(here, 'package.json'), { skipSelf: true })
    },
    load: (id) => id.startsWith(`\0${SETTINGS}`) ? 'export default undefined' : ids.get(id),
    // A component draws in the event that changed it. A transition would put it off, and a field would lose what was typed.
    transform(code, id) {
      if (renderers.some((one) => id.includes(one)) && code.includes('startTransition')) return { code: code.replaceAll(/\bstartTransition\(/g, '((run) => run())('), map: null }
    },
  }
  return build({
    configFile: false,
    root: input.project,
    logLevel: 'warn',
    publicDir: false,
    plugins: [sharp, added],
    resolve: { alias: { '@': join(input.project, 'app') }, dedupe: used },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      target: 'esnext', outDir: input.out, emptyOutDir: false, modulePreload: { polyfill: false }, assetsInlineLimit: 0, reportCompressedSize: false, cssCodeSplit: false,
      rolldownOptions: {
        input: { app: entry },
        output: { entryFileNames: '[name]-[hash].js', chunkFileNames: 'part-[hash].js', assetFileNames: ({ names }) => names?.[0]?.endsWith('.css') ? `${style}-[hash].css` : '[name]-[hash][extname]' },
      },
    },
  })
}

// The app's own style sheet, and the files it shows. It is packed apart, since it may hold the classes that any file of
// the project names, and an edit of a page changes nothing else here.
const style = async () => {
  const built = await packed(virtual('style', `import ${text(join(input.project, input.style))}`), 'app')
  return { files: built.output.filter(({ type }) => type === 'asset').map(({ fileName }) => fileName) }
}

// The page's script with what the app uses of JavaScript, from what `declare` found.
const bundle = async () => {
  const { components = {}, modules = {} } = input.found
  const used = [...new Set(Object.values(components).map(({ by }) => by))]
  // The components the same views show are one file, so a page loads few of them.
  const groups = new Map()
  const lazy = Object.entries(components).map(([key, { module, exported, by, views }], at) => {
    const shown = views.join()
    const group = groups.get(shown) ?? { name: `shown-${groups.size}`, views, by: new Set(), lines: [] }
    groups.set(shown, group)
    group.by.add(by)
    const [name, member] = exported.split('.')
    group.lines.push(member
      ? `import { ${name} as i${at} } from ${text(module)}; export const c${at} = i${at}.${member};`
      : `export { ${name} as c${at} } from ${text(module)};`)
    return `  ${text(key)}: { by: ${text(by)}, load: () => import(${text(`sharp:${group.name}`)}).then((made) => made.c${at}) },`
  })
  for (const { name, lines } of groups.values()) virtual(name, lines.join('\n'))
  const byOf = (name) => `by-${name.replaceAll('/', '_')}`
  const draws = used.map((name) => {
    const { client, jsx } = frameworks.get(name)
    const code = `import draw from ${text(client)};\n${jsx ? `import * as made from ${text(jsx)};\n` : ''}export default { draw, jsx: ${jsx ? 'made.jsx' : 'undefined'} };`
    return `  ${text(name)}: () => import(${text(virtual(byOf(name), code))}).then((made) => made.default),`
  })
  const imports = Object.entries(modules).map(([module, members], at) =>
    `import { ${members.map((name) => `${name} as m${at}_${name}`).join(', ')} } from ${text(module)};`)
  const held = Object.entries(modules).map(([module, members], at) => `  ${text(module)}: { ${members.map((name) => `${name}: m${at}_${name}`).join(', ')} },`)
  const any = lazy.length || held.length || input.reaches
  const app = virtual('app', `import { open } from ${text(join(input.runtime, 'page.js'))};
${any ? `import { packages } from ${text(join(input.runtime, 'packages.js'))};\n` : ''}${imports.join('\n')}
open(${any ? `{ packages: packages({
  components: {\n${lazy.join('\n')}\n  },
  frameworks: {\n${draws.join('\n')}\n  },
  modules: {\n${held.join('\n')}\n  },
}) }` : ''})`)

  const built = await packed(app, 'parts', used)
  // What each page shows is known before its program runs, so the page names the files of it.
  const chunks = new Map(built.output.filter(({ type }) => type === 'chunk').map((chunk) => [chunk.fileName, chunk]))
  const made = (name) => [...chunks.values()].find(({ facadeModuleId }) => facadeModuleId === `\0sharp:${name}`)
  const entry = made('app')
  const loads = Object.entries(input.pages ?? {}).map(([page, views]) => {
    const files = new Set(), held = new Set([entry?.fileName])
    const add = (file) => {
      if (!chunks.has(file) || held.has(file)) return
      held.add(file)
      files.add(file)
      chunks.get(file).imports.forEach(add)
    }
    entry?.imports.forEach(add)
    for (const group of groups.values()) {
      if (!group.views.some((view) => views.includes(view))) continue
      for (const name of [group.name, ...[...group.by].map(byOf)]) add(made(name)?.fileName)
    }
    return [page, [...files]]
  })
  return { read: input.read, files: built.output.map(({ fileName }) => fileName), loads: Object.fromEntries(loads) }
}

try {
  const answer = await ({ bundle, declare, style })[command]()
  mkdirSync(dirname(resolve(input.answer)), { recursive: true })
  writeFileSync(input.answer, JSON.stringify(answer))
} catch (error) {
  // What is wrong, without where in the packer it was found.
  const told = `${error?.message ?? error}`.split('\n').filter((line) => !/^\s+at /.test(line)).join('\n')
  console.error(told.replaceAll(`${input.project}/`, '').trim())
  process.exit(1)
}
