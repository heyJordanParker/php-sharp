// saves public pages as one file each, their styles inline and their scripts out, as a server without JavaScript sends them
import { mkdirSync, writeFileSync } from 'fs'
const urls = { shadlogin:'https://ui.shadcn.com/view/new-york-v4/login-03', shaddash:'https://ui.shadcn.com/view/new-york-v4/dashboard-01', shadsignup:'https://ui.shadcn.com/view/new-york-v4/signup-04',
 bootcheckout:'https://getbootstrap.com/docs/5.3/examples/checkout/', bootpricing:'https://getbootstrap.com/docs/5.3/examples/pricing/', bootsignin:'https://getbootstrap.com/docs/5.3/examples/sign-in/', bootdash:'https://getbootstrap.com/docs/5.3/examples/dashboard/', bootalbum:'https://getbootstrap.com/docs/5.3/examples/album/',
 hn:'https://news.ycombinator.com/', wiki:'https://en.wikipedia.org/wiki/Invoice', gov:'https://www.gov.uk/vat-rates', pico:'https://x4qtf8.csb.app/' }
mkdirSync('real', { recursive: true })
for (const [name, url] of Object.entries(urls)) try {
  const r = await fetch(url, { signal: AbortSignal.timeout(15000), headers: { 'user-agent': 'Mozilla/5.0' } }); let h = await r.text()
  for (const m of [...h.matchAll(/<link\b[^>]*>/g)]) { if (!/rel=["']?stylesheet/.test(m[0])) continue; const href = m[0].match(/href=["']?([^"' >]+)/)?.[1]?.replaceAll('&amp;', '&'); if (!href) continue
    const css = await (await fetch(new URL(href, url), { signal: AbortSignal.timeout(15000) })).text().catch(() => ''); const media = m[0].match(/media=["']([^"']+)/)?.[1]
    h = h.replace(m[0], () => `<style${media ? ` media="${media}"` : ''}>${css.replace(/@import[^;]+;/g, '').replace(/@font-face\s*{[^}]*}/g, '')}</style>`) }
  h = h.replace(/<script\b[\s\S]*?<\/script>/g, '').replace(/<(link|base)\b[^>]*>/g, '').replace(/<(img|source)\b([^>]*?)\ssrc(set)?=("[^"]*"|'[^']*'|[^\s>]+)/g, '<$1$2').replace(/\ssrcset=("[^"]*"|'[^']*')/g, '')
  writeFileSync(`real/${name}.html`, h); console.log(name, r.status, h.length)
} catch (e) { console.log(name, 'failed', String(e).slice(0, 80)) }
