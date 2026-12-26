// bun gen.mjs: writes js/reflect.js, each property the standards mark [Reflect], from @webref/idl and @webref/elements
import idl from '@webref/idl'
import elements from '@webref/elements'
import { writeFileSync } from 'fs'
const files = await idl.parseAll(), interfaces = {}, parents = {}, mixins = {}, includes = []
const reflected = m => {
  const marked = m.extAttrs?.find(a => /^Reflect/.test(a.name))
  if (m.type !== 'attribute' || !marked) return null
  const url = m.extAttrs.some(a => a.name === 'ReflectURL')
  const name = marked.name === 'Reflect' && marked.rhs ? marked.rhs.value.replace(/"/g, '') : m.name.toLowerCase()
  const t = m.idlType, base = typeof t.idlType === 'string' ? t.idlType : null
  const kind = url ? 'url' : base === 'boolean' ? 'boolean' : /long|short|double/.test(base ?? '') ? 'number'
    : /String|CSSOMString/.test(base ?? '') ? (t.nullable ? 'nullable' : 'string') : null
  return kind && [m.name, name, kind]
}
for (const tree of Object.values(files)) for (const d of tree) {
  if (d.type === 'includes') includes.push(d)
  if (d.type !== 'interface' && d.type !== 'interface mixin') continue
  const into = d.type === 'interface' ? interfaces : mixins
  const found = d.members.map(reflected).filter(Boolean)
  into[d.name] = [...(into[d.name] ?? []), ...found]
  if (d.inheritance) parents[d.name] = d.inheritance
}
for (const d of includes) interfaces[d.target] = [...(interfaces[d.target] ?? []), ...(mixins[d.includes] ?? [])]
const tags = {}
for (const spec of Object.values(await elements.listAll()))
  for (const e of spec.elements) if (e.interface?.startsWith('HTML')) tags[e.name] ??= e.interface
const wanted = Object.keys(interfaces).filter(n => n === 'Element' || /^HTML\w*Element$/.test(n))
const out = { tags, parents: Object.fromEntries(wanted.map(n => [n, parents[n] ?? null])),
  reflect: Object.fromEntries(wanted.map(n => [n, interfaces[n]])) }
writeFileSync(new URL('js/reflect.js', import.meta.url), 'export default ' + JSON.stringify(out) + '\n')
console.log(wanted.length, 'interfaces,', wanted.reduce((n, w) => n + interfaces[w].length, 0), 'reflected properties')
