// bun e2e.mjs <chrome> <tests> <at once> <chromes> [extra flags]: a visitor of its own opens a page, types, clicks and reads the answer
// SPARE=2 has two visitors ready in each Chrome before they are asked for, each used once. KEEP=1 gives a closed tab to the next visitor
import { spawn } from 'bun'; import { mkdtempSync, readFileSync, existsSync, rmSync } from 'fs'
const [bin, N, C, P, ...flags] = process.argv.slice(2); const n=+N, conc=+C, procs=+P
const page = `<!doctype html><style>body{font:16px sans-serif}form{display:grid;gap:8px;width:300px}</style><h1>Cart</h1><form><input id=q name=q><button id=b type=button>Add</button></form><ul id=l></ul>${'<div class=card><b>Lamp</b> <span>12 EUR</span></div>'.repeat(100)}<script>b.onclick=async()=>{const r=await fetch('/add',{method:'POST',body:q.value});const li=document.createElement('li');li.textContent=await r.text();l.append(li)}</script>`
const srv = Bun.serve({ port: 0, async fetch(r){ return new URL(r.url).pathname=='/add' ? new Response('added '+await r.text()) : new Response(page,{headers:{'content-type':'text/html'}}) } })
class Conn {
  constructor(ws){ this.ws=ws; this.i=0; this.w=new Map(); this.ev=[]
    ws.onmessage=m=>{ const d=JSON.parse(m.data); if(d.id){ const [a,b]=this.w.get(d.id); this.w.delete(d.id); d.error?b(new Error(JSON.stringify(d.error))):a(d.result) } else for(const e of [...this.ev]) if(e[0]==d.method&&e[1]==d.sessionId){ this.ev.splice(this.ev.indexOf(e),1); e[2](d.params) } } }
  send(method,params={},sessionId){ return new Promise((a,b)=>{ const id=++this.i; this.w.set(id,[a,b]); this.ws.send(JSON.stringify({id,method,params,sessionId})) }) }
  once(m,s){ return new Promise(a=>this.ev.push([m,s,a])) }
}
const t0=performance.now(), ch=[], dir=import.meta.dir
for(let k=0;k<procs;k++){ const d=mkdtempSync(dir+'/p-'); ch.push({ d, c: spawn([bin,'--headless','--no-sandbox','--disable-gpu','--remote-debugging-port=0','--user-data-dir='+d,...flags],{stdout:'ignore',stderr:'ignore'}) }) }
for(const x of ch){ const f=x.d+'/DevToolsActivePort'; while(!existsSync(f)||readFileSync(f,'utf8').split('\n').length<2) await Bun.sleep(3); const [port,path]=readFileSync(f,'utf8').split('\n'); const ws=new WebSocket(`ws://127.0.0.1:${port}${path}`); await new Promise(a=>ws.onopen=a); x.b=new Conn(ws) }
const started=performance.now()-t0, T=[], S={visitor:0,load:0,act:0,end:0}
async function test(b){
  const a=performance.now()
  const open=async()=>{ const {browserContextId}=await b.send('Target.createBrowserContext'); const {targetId}=await b.send('Target.createTarget',{url:'about:blank',browserContextId}); const {sessionId:s}=await b.send('Target.attachToTarget',{targetId,flatten:true}); await b.send('Page.enable',{},s); return {browserContextId,s} }
  const keep=process.env.KEEP, spare=+(process.env.SPARE??0); b.free??=[]; b.next??=[]
  if(spare) while(b.next.length<=spare) b.next.push(open())
  const tab=spare?await b.next.shift():keep&&b.free.pop()||await open(), {browserContextId,s}=tab
  if(keep){ b.send('Storage.clearCookies',{browserContextId}); b.send('Storage.clearDataForOrigin',{origin:srv.url.origin,storageTypes:'all'},s) }
  const q=performance.now(); S.visitor+=q-a
  const loaded=b.once('Page.loadEventFired',s); await b.send('Page.navigate',{url:srv.url.href},s); await loaded
  const l=performance.now(); S.load+=l-q
  const ev=async e=>(await b.send('Runtime.evaluate',{expression:e,returnByValue:true,awaitPromise:true},s)).result.value
  const click=async id=>{ const [x,y]=JSON.parse(await ev(`(()=>{const r=${id}.getBoundingClientRect();return JSON.stringify([r.x+r.width/2,r.y+r.height/2])})()`)); const o={x,y,button:'left',clickCount:1}; b.send('Input.dispatchMouseEvent',{type:'mousePressed',...o},s); await b.send('Input.dispatchMouseEvent',{type:'mouseReleased',...o},s) }
  await click('q'); await b.send('Input.insertText',{text:'lamp'},s); await click('b')
  const got=await ev(`new Promise(a=>{const f=()=>l.firstChild?a(l.textContent):setTimeout(f,0);f()})`); if(got!='added lamp') throw new Error(got)
  const c=performance.now(); S.act+=c-l
  if(keep) b.free.push(tab); else await b.send('Target.disposeBrowserContext',{browserContextId}); const z=performance.now(); S.end+=z-c; T.push(z-a)
}
await Promise.all(ch.map(x=>test(x.b))); T.length=0; for(const k in S) S[k]=0
const w0=performance.now(); let i=0
await Promise.all(Array.from({length:conc},async(_,k)=>{ while(i++<n) await test(ch[k%procs].b) }))
const wall=performance.now()-w0; T.sort((a,b)=>a-b)
console.log(`tests ${T.length} at once ${conc} chromes ${procs} | start ${started.toFixed(0)} ms | wall ${wall.toFixed(0)} ms = ${(T.length/wall*1000).toFixed(0)}/s | one: median ${T[T.length>>1].toFixed(1)} ms | ${Object.entries(S).map(([k,v])=>k+' '+(v/T.length).toFixed(1)).join(', ')}`)
for(const x of ch){ x.c.kill(9); await x.c.exited; rmSync(x.d,{recursive:true,force:true}) }
srv.stop(true); process.exit(0)
