// bun parity.mjs <folder/page>...: boxes and presses by Servo, beside Chrome's saved ones
import { spawn } from 'bun'; import { readFileSync, existsSync } from 'fs'
const root = '/tmp/th_rjm4ggls7i62', port = 7000 + process.pid % 900, c = spawn([root + '/servo/servo/servoshell', '--headless', '--webdriver=' + port, '--window-size=1280x900', 'about:blank'], { stdout: 'ignore', stderr: 'ignore' })
const call = async (p, b, m = 'POST') => { const r = await fetch(`http://127.0.0.1:${port}${p}`, { method: m, body: JSON.stringify(b ?? {}), signal: AbortSignal.timeout(20000) }), j = await r.json(); if (j.value?.error) throw new Error(JSON.stringify(j.value).slice(0, 200)); return j.value }
let s; const end = Date.now() + 15000; while (!s) try { s = '/session/' + (await call('/session', { capabilities: {} })).sessionId } catch (e) { if (Date.now() > end) throw e }
const js = script => call(s + '/execute/sync', { script, args: [] }), srv = Bun.serve({ port: 0, fetch: q => { const f = root + new URL(q.url).pathname; return new Response(existsSync(f) ? readFileSync(f) : '', { headers: { 'content-type': 'text/html;charset=utf-8' } }) } })
for (const p of process.argv.slice(2)) { const out = []; for (const x of [375, 768, 1280]) try {
  await call(s + '/window/rect', { width: x, height: 900 }); await call(s + '/url', { url: `http://127.0.0.1:${srv.port}/${p}.html` })
  const w = await js('return innerWidth'), got = (await js(`return [...document.body.querySelectorAll('*')].map(e=>{const b=e.getBoundingClientRect();return[e.localName,b.x,b.y,b.width,b.height].join(' ')}).join('\\n')`)).split('\n'), want = readFileSync(`${root}/${p}.${x}.chrome`, 'utf8').trim().split('\n')
  let one = 0, four = 0; const bad = []; got.forEach((l, i) => { const a = l.split(' '), b = (want[i] ?? '').split(' '), d = Math.max(...[1, 2, 3, 4].map(k => Math.abs(a[k] - b[k]))); if (d <= 1) one++; else if (bad.length < 4) bad.push(l + ' | ' + want[i]); if (d <= 4) four++ })
  const reach = (await js(`return [...document.body.querySelectorAll('*')].map((e,i)=>{if(!e.matches('a,button,input,select,textarea,label,summary'))return'';e.scrollIntoView({block:'center',behavior:'instant'});const b=e.getBoundingClientRect();if(!b.width||!b.height)return i+' 0';const h=document.elementFromPoint(b.x+b.width/2,b.y+b.height/2);return i+' '+(h&&(e.contains(h))?1:0)}).filter(Boolean).join('\\n')`)).split('\n'), rw = readFileSync(`${root}/${p}.${x}.reach`, 'utf8').trim().split('\n'), same = reach.filter((l, i) => l == rw[i]).length
  out.push(`${w}: ${one} within 1px, ${four} within 4 of ${want.length}, presses ${same}/${rw.length}`); if (process.env.BAD) out.push(...bad)
} catch (e) { out.push(x + ' ' + String(e).slice(0, 120)) } console.log(p + '\n  ' + out.join('\n  ')) }
c.kill(9); process.exit(0)
