// bun pages.mjs <chrome> <rounds>: ten pages of other companies, opened until they are at rest, then one press of Tab, which must end too.
import { chrome, visitor } from './rest.mjs'
const [bin,R,only='']=process.argv.slice(2),x=await chrome(bin,import.meta.dir)
const sites=['https://www.bbc.com/news','https://github.com/microsoft/playwright','https://en.wikipedia.org/wiki/Web_browser','https://stripe.com/','https://www.apple.com/iphone/','https://news.ycombinator.com/','https://vercel.com/','https://www.nytimes.com/','https://tailwindcss.com/','https://www.allbirds.com/']
for(const url of sites.filter(u=>u.includes(only))){const out=[];for(let i=0;i<+R;i++){const p=await visitor(x.b,1782000000);const a=performance.now();const why=await Promise.race([p.go(url),Bun.sleep(35000).then(()=>'cut at 35 s')]);const t=((performance.now()-a)/1000).toFixed(1),m=(p.moved/1000).toFixed(1);const chars=await Promise.race([p.ev('document.body.innerText.length'),Bun.sleep(3000)])
 const c=performance.now(),mm=p.moved;await x.b.send('Input.dispatchKeyEvent',{type:'keyDown',key:'Tab',code:'Tab',windowsVirtualKeyCode:9},p.s);const w2=await Promise.race([p.rest(),Bun.sleep(8000).then(()=>'cut')]);out.push(`${t}s real ${m}s page ${chars} chars ${why} | 2nd ${((performance.now()-c)/1000).toFixed(2)}s real ${((p.moved-mm)/1000).toFixed(1)}s page ${w2}`);p.end()}
 console.log(url+'\n   '+out.join('\n   '))}
await x.end();process.exit(0)
