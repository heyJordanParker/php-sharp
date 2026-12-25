import { build } from 'esbuild'; import { parse } from 'acorn'; import * as scope from 'eslint-scope'; import { readFileSync } from 'fs'; import walk from 'estraverse'
const dom = new Set([...readFileSync('node_modules/typescript/lib/lib.dom.d.ts','utf8').matchAll(/^declare (?:var|function|let|const) (\w+)/gm)].map(m=>m[1]))
for (const g of Object.getOwnPropertyNames(globalThis)) dom.delete(g)
for (const g of ['name','event','status','self','top','parent','length','origin','closed','external','print','open','close','stop','focus','blur','find']) dom.delete(g)
for (const n of process.argv.slice(2)) {
  const opt = p => ({ stdin:{contents:`import * as x from ${JSON.stringify(n)}; globalThis.zz=x`, resolveDir:process.cwd()}, bundle:true, write:false, platform:p, format:'esm', logLevel:'silent', conditions: p=='browser'?['browser','svelte']:['node'], loader:{'.css':'empty','.node':'empty'} })
  let page='yes'; try { await build(opt('browser')) } catch(e){ page='no: '+(e.errors?.[0]?.text??'').slice(0,60) }
  let server, refs=[], typed=new Set()
  try { const t=(await build(opt('node'))).outputFiles[0].text
    const ast=parse(t,{ecmaVersion:'latest',sourceType:'module',ranges:true})
    const par=new Map(); walk.traverse(ast,{fallback:'iteration',enter(x,p){par.set(x,p)}})
    const g=scope.analyze(ast,{ecmaVersion:2022,sourceType:'module',fallback:'iteration'}).globalScope
    for (const r of g.through){ const id=r.identifier; if(!dom.has(id.name)) continue
      if(par.get(id)?.operator==='typeof'){typed.add(id.name);continue}
      let guarded=false; for(let x=id;x;x=par.get(x)){ const p=par.get(x); if(!p)break
        const test=p.type==='LogicalExpression'&&p.right===x?p.left:(p.type==='ConditionalExpression'||p.type==='IfStatement')&&p.test!==x?p.test:null
        if(test&&/typeof/.test(t.slice(...test.range))){guarded=true;break}}
      if(!guarded) refs.push(id.name) }
    server='yes'
  } catch(e){ server='no: '+(e.errors?.[0]?.text??e.message).slice(0,60) }
  const c={}; refs.forEach(r=>c[r]=(c[r]??0)+1)
  console.log(n.padEnd(25),'page',page.slice(0,40).padEnd(12),'| server',server.slice(0,50).padEnd(5),'| bare',refs.length, JSON.stringify(Object.entries(c).sort((a,b)=>b[1]-a[1]).slice(0,5)),'| typeof',[...typed].slice(0,4).join())
}
