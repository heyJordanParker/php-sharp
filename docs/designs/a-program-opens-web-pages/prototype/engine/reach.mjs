// bun boxes.mjs <chrome> <page>...: the box of each element, by Chrome
import { spawn } from 'bun'; import { mkdtempSync, readFileSync, existsSync, rmSync, writeFileSync } from 'fs'
const [bin,...rest]=process.argv.slice(2), d=mkdtempSync('/tmp/th_rjm4ggls7i62/p-'),c=spawn([bin,'--headless','--no-sandbox','--disable-gpu','--hide-scrollbars','--remote-debugging-port=0','--user-data-dir='+d],{stdout:'ignore',stderr:'ignore'})
const f=d+'/DevToolsActivePort';while(!existsSync(f)||readFileSync(f,'utf8').split('\n').length<2)await Bun.sleep(3)
const[port,path]=readFileSync(f,'utf8').split('\n'),ws=new WebSocket(`ws://127.0.0.1:${port}${path}`);await new Promise(a=>ws.onopen=a);let i=0;const w=new Map();ws.onmessage=m=>{const r=JSON.parse(m.data);if(r.id)w.get(r.id)(r.result??r.error)}
const send=(method,params={},sessionId)=>new Promise(a=>{w.set(++i,a);ws.send(JSON.stringify({id:i,method,params,sessionId}))})
const{targetId}=await send('Target.createTarget',{url:'about:blank'}),{sessionId:s}=await send('Target.attachToTarget',{targetId,flatten:true})
for(const p of rest)for(const x of[375,768,1280]){await send('Emulation.setDeviceMetricsOverride',{width:x,height:900,deviceScaleFactor:1,mobile:false},s)
 const{frameTree}=await send('Page.getFrameTree',{},s);await send('Page.setDocumentContent',{frameId:frameTree.frame.id,html:readFileSync(p,'utf8')},s)
 const r=await send('Runtime.evaluate',{expression:`document.fonts.ready.then(()=>[...document.body.querySelectorAll('*')].map((e,i)=>{if(!e.matches('a,button,input,select,textarea,label,summary'))return'';e.scrollIntoView({block:'center',behavior:'instant'});const b=e.getBoundingClientRect();if(!b.width||!b.height)return i+' 0';const h=document.elementFromPoint(b.x+b.width/2,b.y+b.height/2);return i+' '+(h&&(e.contains(h))?1:0)}).filter(Boolean).join('\\n'))`,awaitPromise:true,returnByValue:true},s)
 writeFileSync(p.replace('.html','')+'.'+x+'.reach',r.result.value+'\n')}
c.kill(9);await c.exited;rmSync(d,{recursive:true,force:true});process.exit(0)
