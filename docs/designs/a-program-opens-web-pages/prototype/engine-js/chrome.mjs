// bun chrome.mjs <chrome> record <dir> <url>: keeps every response of a page in <dir>
// bun chrome.mjs <chrome> run <dir> <n>: the page in Chrome from <dir>: its elements and text,
// and the processor time of all of Chrome for a new page
import { spawn } from 'bun'
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, existsSync, rmSync, readdirSync } from 'fs'
const [bin, mode, dir, last] = process.argv.slice(2), d = mkdtempSync('/tmp/th_rjm4ggls7i62/js/p-')
const c = spawn([bin, '--headless', '--no-sandbox', '--disable-gpu', '--remote-debugging-port=0',
  '--window-size=1280,720', '--user-data-dir=' + d], { stdout: 'ignore', stderr: 'ignore' })
const f = d + '/DevToolsActivePort'
while (!existsSync(f) || readFileSync(f, 'utf8').split('\n').length < 2) await Bun.sleep(3)
const [port, path] = readFileSync(f, 'utf8').split('\n'), ws = new WebSocket(`ws://127.0.0.1:${port}${path}`)
await new Promise(a => ws.onopen = a)
let id = 0; const wait = new Map(), on = []
ws.onmessage = m => { const r = JSON.parse(m.data); if (r.id) wait.get(r.id)(r.result ?? r.error); else on.forEach(h => h(r)) }
const send = (method, params = {}, sessionId) => new Promise(a => {
  wait.set(++id, a); ws.send(JSON.stringify({ id, method, params, sessionId })) })
const open = async () => {
  const { targetId } = await send('Target.createTarget', { url: 'about:blank' })
  const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true })
  await send('Page.enable', {}, sessionId); await send('Network.enable', {}, sessionId)
  return { targetId, s: sessionId }
}
const evaluate = async (s, expression) =>
  (await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, s))?.result?.value
const quiet = s => new Promise(done => {
  let open = new Set(), timer, loaded = false
  const check = () => { clearTimeout(timer); if (loaded && !open.size) timer = setTimeout(done, 100) }
  on.push(r => { if (r.sessionId !== s) return
    if (r.method === 'Network.requestWillBeSent') open.add(r.params.requestId)
    if (r.method === 'Network.loadingFinished' || r.method === 'Network.loadingFailed') open.delete(r.params.requestId)
    if (r.method === 'Page.loadEventFired') loaded = true
    check() })
})
const DUMP = `(()=>{const out=[],walk=(n,depth)=>{for(const c of n.childNodes){
if(c.nodeType===1){const t=c.localName;if(['script','style','link','meta','noscript','template','next-route-announcer'].includes(t))continue;out.push(depth+' <'+t+'>');walk(c,depth+1)}
else if(c.nodeType===3){const x=c.nodeValue.replace(/\\s+/g,' ').trim();if(x)out.push(depth+' '+x)}}};walk(document.body,0);return out.join('\\n')})()`
let srv
if (mode === 'record') {
  mkdirSync(dir, { recursive: true })
  const { s } = await open(), seen = new Map(), manifest = {}
  const bodies = []
  on.push(r => {
    if (r.method === 'Network.responseReceived') seen.set(r.params.requestId, r.params.response)
    if (r.method === 'Network.loadingFinished' && seen.has(r.params.requestId)) {
      const res = seen.get(r.params.requestId); if (!res.url.startsWith('http')) return
      bodies.push(send('Network.getResponseBody', { requestId: r.params.requestId }, s).then(b => {
        if (b?.body === undefined) return
        const name = String(Object.keys(manifest).length)
        writeFileSync(`${dir}/${name}`, Buffer.from(b.body, b.base64Encoded ? 'base64' : 'utf8'))
        manifest[res.url] = { file: name, type: res.mimeType, status: res.status } }))
    }
  })
  const q = quiet(s); await send('Page.navigate', { url: last }, s)
  await Promise.race([q, Bun.sleep(20000)]); await Bun.sleep(3000); await Promise.all(bodies)
  writeFileSync(`${dir}/manifest.json`, JSON.stringify({ url: last, files: manifest }))
  writeFileSync(`${dir}/chrome.live.txt`, await evaluate(s, DUMP))
  console.log('kept', Object.keys(manifest).length, 'responses')
} else {
  const { url, files } = JSON.parse(readFileSync(`${dir}/manifest.json`, 'utf8')), missing = new Set()
  // Served by a local server, as react-chrome.mjs serves its page, so no body passes through the protocol
  const origin = new URL(url).origin
  srv = Bun.serve({ port: 0, fetch: q => {
    const u = new URL(q.url), at = files[origin + u.pathname + u.search]
    if (!at) { missing.add(u.pathname); return new Response('', { status: 404 }) }
    return new Response(Bun.file(`${dir}/${at.file}`), { status: at.status, headers: { 'content-type': at.type } }) } })
  const local = url.replace(origin, `http://127.0.0.1:${srv.port}`)
  const go = async probe => {
    const { targetId, s } = await open()
    const q = quiet(s); await send('Page.navigate', { url: local }, s); await Promise.race([q, Bun.sleep(15000)])
    await evaluate(s, 'new Promise(a=>requestAnimationFrame(()=>{document.body.offsetHeight;a()}))')
    const dump = await evaluate(s, probe ?? DUMP)
    await send('Target.closeTarget', { targetId }); on.length = 0
    return dump
  }
  const cpu = () => { let t = 0; for (const p of readdirSync('/proc')) if (/^\d+$/.test(p)) try {
    if (!readFileSync(`/proc/${p}/cmdline`, 'utf8').includes(d)) continue
    const x = readFileSync(`/proc/${p}/stat`, 'utf8'), v = x.slice(x.lastIndexOf(')') + 2).split(' ')
    t += (+v[11] + +v[12]) * 10 } catch {} return t }
  const dump = await go(); writeFileSync(`${dir}/chrome.txt`, dump)
  if (process.env.PROBE) console.log('probe', await go(process.env.PROBE))
  const n = +last, a = cpu(); for (let k = 0; k < n; k++) await go()
  console.log('chrome', dump.split('\n').length, 'lines, processor', ((cpu() - a) / n).toFixed(1), 'ms a page')
  if (missing.size) console.log('not recorded:', [...missing].slice(0, 5))
}
c.kill(9); await c.exited; if (mode === 'run') srv.stop(true); rmSync(d, { recursive: true, force: true }); process.exit(0)
