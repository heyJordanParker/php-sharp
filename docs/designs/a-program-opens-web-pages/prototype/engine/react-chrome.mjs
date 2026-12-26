// bun react-chrome.mjs <chrome> <page.html> <n>: the React page in Chrome, a new page each time: the script's own time, and the processor time of all of Chrome
import { spawn } from 'bun'; import { mkdtempSync, readFileSync, existsSync, rmSync, readdirSync } from 'fs'
const [bin, page, n] = process.argv.slice(2), d = mkdtempSync('/tmp/th_rjm4ggls7i62/p-'), c = spawn([bin, '--headless', '--no-sandbox', '--disable-gpu', '--remote-debugging-port=0', '--user-data-dir=' + d], { stdout: 'ignore', stderr: 'ignore' })
const f = d + '/DevToolsActivePort'; while (!existsSync(f) || readFileSync(f, 'utf8').split('\n').length < 2) await Bun.sleep(3)
const [port, path] = readFileSync(f, 'utf8').split('\n'), ws = new WebSocket(`ws://127.0.0.1:${port}${path}`); await new Promise(a => ws.onopen = a); let i = 0; const w = new Map(); ws.onmessage = m => { const r = JSON.parse(m.data); if (r.id) w.get(r.id)(r.result ?? r.error) }
const send = (method, params = {}, sessionId) => new Promise(a => { w.set(++i, a); ws.send(JSON.stringify({ id: i, method, params, sessionId })) })
const cpu = () => { let t = 0; for (const p of readdirSync('/proc')) if (/^\d+$/.test(p)) try { if (!readFileSync(`/proc/${p}/cmdline`, 'utf8').includes(d)) continue; const s = readFileSync(`/proc/${p}/stat`, 'utf8'); const v = s.slice(s.lastIndexOf(')') + 2).split(' '); t += (+v[11] + +v[12]) * 10 } catch {} return t }
const html = readFileSync(page, 'utf8').replace('<script>', '<script>const t0=performance.now();').replace(/<\/script><\/body>$/, ';const t1=performance.now();setTimeout(()=>{document.body.offsetHeight;window.out=[t1-t0,performance.now()-t0]},0)</script></body>')
const srv = Bun.serve({ port: 0, fetch: () => new Response(html, { headers: { 'content-type': 'text/html' } }) })
const go = async k => { const { targetId } = await send('Target.createTarget', { url: `http://127.0.0.1:${srv.port}/${k}` }), { sessionId: s } = await send('Target.attachToTarget', { targetId, flatten: true })
  let r; do r = await send('Runtime.evaluate', { expression: `new Promise(a=>{const g=()=>window.out?a(JSON.stringify(window.out)):setTimeout(g,1);g()})`, awaitPromise: true, returnByValue: true }, s); while (!r?.result?.value); await send('Target.closeTarget', { targetId }); return JSON.parse(r.result.value) }
await go(0); const a = cpu(), t = performance.now(), out = []; for (let k = 1; k <= +n; k++) out.push(await go(k))
const med = v => v.sort((x, y) => x - y)[v.length >> 1]
console.log('script', med(out.map(o => o[0])).toFixed(1), 'ms, until laid out', med(out.map(o => o[1])).toFixed(1), 'ms, processor', ((cpu() - a) / n).toFixed(1), 'ms a page, real', ((performance.now() - t) / n).toFixed(1))
c.kill(9); await c.exited; srv.stop(true); rmSync(d, { recursive: true, force: true }); process.exit(0)
