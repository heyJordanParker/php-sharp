import { chromium } from 'playwright-core'; import http from 'http'
const [bin,N,C]=process.argv.slice(2)
const page=`<!doctype html><style>body{font:16px sans-serif}form{display:grid;gap:8px;width:300px}</style><h1>Cart</h1><form><input id=q name=q><button id=b type=button>Add</button></form><ul id=l></ul>${'<div class=card><b>Lamp</b> <span>12 EUR</span></div>'.repeat(100)}<script>b.onclick=async()=>{const r=await fetch('/add',{method:'POST',body:q.value});const li=document.createElement('li');li.textContent=await r.text();l.append(li)}</script>`
const srv=http.createServer((q,r)=>{let b='';q.on('data',d=>b+=d).on('end',()=>{if(q.url=='/add')r.end('added '+b);else{r.setHeader('content-type','text/html');r.end(page)}})}).listen(0); const url=`http://127.0.0.1:${srv.address().port}/`
const br=await chromium.launch({executablePath:bin}); const T=[]
async function test(){const a=performance.now();const c=await br.newContext();const p=await c.newPage();await p.goto(url);await p.locator('#q').fill('lamp');await p.locator('#b').click();await p.locator('#l li',{hasText:'added lamp'}).waitFor();await c.close();T.push(performance.now()-a)}
await test();T.length=0;const w=performance.now();let i=0;await Promise.all(Array.from({length:+C},async()=>{while(i++<+N)await test()}));const wall=performance.now()-w;T.sort((a,b)=>a-b)
console.log(`playwright tests ${T.length} at once ${C} | ${(T.length/wall*1000).toFixed(0)}/s | median ${T[T.length>>1].toFixed(1)} ms`);await br.close();process.exit(0)
