// bun x.mjs <chrome-headless-shell>: what a program that owns the page's clock and luck can do
import { spawn } from 'bun'; import { mkdtempSync, readFileSync, existsSync, rmSync } from 'fs'
const [bin]=process.argv.slice(2), dir=import.meta.dir
// a page with every kind of wait: a debounced search, a slow toast, a spinner, a clock, random ids
const page=`<!doctype html><style>@keyframes s{to{transform:rotate(360deg)}}.sp{width:20px;height:20px;border:3px solid;border-top-color:red;animation:s 1s linear infinite}</style>
<h1>Shop</h1><div class=sp></div><p id=clock></p><p id=rid></p><input id=q><ul id=l></ul><button id=add>Add</button><button id=rm>Remove</button><button id=coupon>Coupon</button><button id=pay>Pay</button><p id=total>0</p><p id=toast></p>
<script>const $=i=>document.getElementById(i);let n=0,c=false,paid=false;clock.textContent=new Date().toISOString();rid.textContent=crypto.randomUUID()+Math.random();
const draw=()=>{$('total').textContent=n*12-(c?5:0)};let t;q.oninput=()=>{clearTimeout(t);t=setTimeout(async()=>{const r=await fetch('/find?q='+q.value);l.innerHTML=await r.text()},300)}
add.onclick=()=>{n++;draw();toast.textContent='Added';setTimeout(()=>toast.textContent='',5000)};rm.onclick=()=>{if(n)n--;draw()};coupon.onclick=()=>{if(n>0)c=true;draw()};pay.onclick=()=>{paid=true}</script>`
const srv=Bun.serve({port:0,fetch(r){const u=new URL(r.url);return u.pathname=='/find'?new Response('<li>'+u.searchParams.get('q')):new Response(page,{headers:{'content-type':'text/html'}})}})
class Conn{constructor(ws){this.ws=ws;this.i=0;this.w=new Map();this.ev=[];ws.onmessage=m=>{const d=JSON.parse(m.data);if(d.id){const[a,b]=this.w.get(d.id);this.w.delete(d.id);d.error?b(new Error(JSON.stringify(d.error))):a(d.result)}else for(const e of[...this.ev])if(e[0]==d.method&&e[1]==d.sessionId){this.ev.splice(this.ev.indexOf(e),1);e[2](d.params)}}}
 send(method,params={},sessionId){return new Promise((a,b)=>{const id=++this.i;this.w.set(id,[a,b]);this.ws.send(JSON.stringify({id,method,params,sessionId}))})}
 once(m,s){return new Promise(a=>this.ev.push([m,s,a]))}}
const d=mkdtempSync(dir+'/p-');const c=spawn([bin,'--headless','--no-sandbox','--disable-gpu','--remote-debugging-port=0','--user-data-dir='+d],{stdout:'ignore',stderr:'ignore'})
const f=d+'/DevToolsActivePort';while(!existsSync(f)||readFileSync(f,'utf8').split('\n').length<2)await Bun.sleep(3)
const[port,path]=readFileSync(f,'utf8').split('\n');const ws=new WebSocket(`ws://127.0.0.1:${port}${path}`);await new Promise(a=>ws.onopen=a);const b=new Conn(ws)
const seed=`(()=>{let s=7;const r=()=>(s=(s*48271)%2147483647)/2147483647;Math.random=r;crypto.randomUUID=()=>'id-'+Math.floor(r()*1e9);})()`
async function open(virtual){const{browserContextId}=await b.send('Target.createBrowserContext');const{targetId}=await b.send('Target.createTarget',{url:'about:blank',browserContextId});const{sessionId:s}=await b.send('Target.attachToTarget',{targetId,flatten:true});await b.send('Page.enable',{},s)
 if(virtual){await b.send('Page.addScriptToEvaluateOnNewDocument',{source:seed},s);await b.send('Emulation.setVirtualTimePolicy',{policy:'pause',initialVirtualTime:1766000000},s)}
 const run=async ms=>{const e=b.once('Emulation.virtualTimeBudgetExpired',s);await b.send('Emulation.setVirtualTimePolicy',{policy:'pauseIfNetworkFetchesPending',budget:ms,maxVirtualTimeTaskStarvationCount:1000},s);await e}
 const ev=async e=>(await b.send('Runtime.evaluate',{expression:e,returnByValue:true},s)).result.value
 return{s,run,ev,go:async()=>{const l=b.once('Page.loadEventFired',s);await b.send('Page.navigate',{url:srv.url.href},s);if(virtual)await run(50);await l},close:()=>b.send('Target.disposeBrowserContext',{browserContextId})}}
const med=a=>a.sort((x,y)=>x-y)[a.length>>1].toFixed(1)
// 1. a search that waits 300 ms, then a message that leaves after 5 s
for(const v of[false,true]){const T=[];for(let i=0;i<(v?30:3);i++){const p=await open(v);await p.go();const a=performance.now()
 await p.ev(`q.value='lamp';q.oninput()`);if(v)await p.run(400);while(await p.ev('l.textContent')!='lamp'){if(v)await p.run(50);else await Bun.sleep(5)}
 await p.ev('add.click()');if(v)await p.run(5100);while(await p.ev('toast.textContent')!=''){if(v)await p.run(100);else await Bun.sleep(5)}
 T.push(performance.now()-a);await p.close()}console.log(v?'page clock owned':'real clock',med(T),'ms for a 300 ms and a 5 s wait')}
// 2. the same page, opened 100 times: how many different texts
for(const v of[false,true]){const H=new Set();for(let i=0;i<100;i++){const p=await open(v);await p.go();if(v)await p.run(1000);H.add(await p.ev('document.body.innerText'));await p.close()}console.log(v?'owned':'real','different pages in 100:',H.size)}
// 3. random visits against one rule: a total is never below 0
{const p=await open(true);await p.go();const rnd=(()=>{let s=11;return n=>(s=(s*48271)%2147483647)%n})();const names=['add','rm','coupon','pay'];let acts=0,visits=0,found=null;const a=performance.now();let first=0
 while(performance.now()-a<4000){visits++;await p.ev('n=0;c=false;paid=false;draw();0');const path=[];for(let i=0;i<20;i++){const x=names[rnd(4)];path.push(x);acts++;const t=await p.ev(x+'.click();+total.textContent');if(t<0){if(!found||path.length<found.length)found=[...path];first||=performance.now()-a;break}}}
 console.log(`explored ${acts} clicks, ${visits} visits in 4 s = ${(acts/4).toFixed(0)}/s, first break after ${first.toFixed(0)} ms, shortest: ${found}`)
 // the same inside the page, one call for each visit
 const inside=await p.ev(`(()=>{let s=11;const r=n=>(s=(s*48271)%2147483647)%n;const N=['add','rm','coupon','pay'].map($);const a=performance.now();let k=0;for(let v=0;v<5000;v++){n=0;c=false;draw();for(let i=0;i<20;i++){N[r(4)].click();k++;if(+$('total').textContent<0)break}}return k})()`);const z=performance.now();await p.ev(`(()=>{let s=11;const r=n=>(s=(s*48271)%2147483647)%n;const N=['add','rm','coupon','pay'].map($);for(let i=0;i<100000;i++)N[r(4)].click();return 1})()`);console.log('100,000 clicks inside the page:',(performance.now()-z).toFixed(0),'ms')}
c.kill(9);await c.exited;rmSync(d,{recursive:true,force:true});srv.stop(true);process.exit(0)
