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
class Conn{constructor(ws){this.ws=ws;this.i=0;this.w=new Map();this.ev=[];ws.onmessage=m=>{const d=JSON.parse(m.data);if(d.id){const[a,b]=this.w.get(d.id);this.w.delete(d.id);d.error?b(new Error(JSON.stringify(d.error))):a(d.result)}else for(const e of[...this.ev])if(e[0]==d.method&&e[1]==d.sessionId){this.ev.splice(this.ev.indexOf(e),1);e[2](d.params)};if(!d.id&&this.net)this.net(d)}}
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

const REST=+(process.argv[3]??500),FLOOR=+(process.argv[4]??0)
const sites=['https://www.bbc.com/news','https://github.com/microsoft/playwright','https://en.wikipedia.org/wiki/Web_browser','https://stripe.com/','https://www.apple.com/iphone/','https://news.ycombinator.com/','https://vercel.com/','https://www.nytimes.com/','https://tailwindcss.com/','https://www.allbirds.com/']
// finish(): page time moves in steps of 250 ms until nothing on the page changed for 1 s of its time and no request is
// open. A request that takes more than 3 real seconds no longer holds the clock. At most 30 s of page time.
const look=`(()=>{const r=[];const w=n=>{for(const e of n.querySelectorAll('*')){const b=e.getBoundingClientRect();if(b.width*b.height>0&&b.top<20000)r.push(b.x|0,b.y|0,b.width|0,b.height|0);if(e.shadowRoot)w(e.shadowRoot)}};w(document);let h=0;const t=(document.body?.innerText??'')+r.join();for(let i=0;i<t.length;i++)h=(h*31+t.charCodeAt(i))|0;const m=document.getAnimations().filter(a=>a.playState=='running'&&a.effect.getComputedTiming().endTime!=Infinity).length;return h+':'+m+':'+(document.body?.innerText.length??0)})()`
const step=async(p,ms)=>{const e=b.once('Emulation.virtualTimeBudgetExpired',p.s);await b.send('Emulation.setVirtualTimePolicy',{policy:'pauseIfNetworkFetchesPending',budget:ms,maxVirtualTimeTaskStarvationCount:200},p.s);const held=await Promise.race([e.then(()=>false),Bun.sleep(3000).then(()=>true)]);if(held){const e2=b.once('Emulation.virtualTimeBudgetExpired',p.s);await b.send('Emulation.setVirtualTimePolicy',{policy:'advance',budget:ms,maxVirtualTimeTaskStarvationCount:200},p.s);await Promise.race([e2,Bun.sleep(3000)])}return held}
for(const url of sites){const seen=[];for(let round=0;round<2;round++){const p=await open(false);await b.send('Network.enable',{},p.s);await b.send('Emulation.setDeviceMetricsOverride',{width:1280,height:900,deviceScaleFactor:1,mobile:false},p.s)
 const a=performance.now();await b.send('Emulation.setVirtualTimePolicy',{policy:'pause'},p.s);const came=b.once('Page.frameNavigated',p.s);b.send('Page.navigate',{url},p.s);await came
 let n=0,same=0,was='',held=0,why='still';while(true){n+=250;if(await step(p,250))held++;const now=await Promise.race([p.ev(look),Bun.sleep(4000).then(()=>'busy')]);const h=now.split(':');if(now==was&&h[1]==='0')same+=250;else same=0;was=now
  if(same>=REST&&n>=FLOOR)break;if(n>=30000){why='30 s of page time';break}if(performance.now()-a>40000){why='cut at 40 s';break}if(held>=2){why='still but for requests that never end';if(same>=500)break}}
 seen.push(`${((performance.now()-a)/1000).toFixed(1)}s real, ${(n/1000).toFixed(1)}s of page time, ${was.split(':')[2]} chars, held ${held}, ${why}`);await p.close()}
 console.log(url.padEnd(44),seen.join('  |  '))}
c.kill(9);await c.exited;rmSync(d,{recursive:true,force:true});srv.stop(true);process.exit(0)
