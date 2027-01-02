// Records what Chrome says for pages of tests/pages: CHROME=<chrome-headless-shell 160> node record.mjs <page>...
// Run it in a folder where playwright-core is installed.
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";

const { chromium } = createRequire(`${process.cwd()}/`)("playwright-core");
const pages = path.join(import.meta.dirname, "pages");
const browser = await chromium.launch({ executablePath: process.env.CHROME });
const kinds = { html: "text/html; charset=utf-8", js: "text/javascript", css: "text/css", json: "application/json" };
for (const name of process.argv.slice(2)) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 720 }, timezoneId: "UTC", locale: "en-US" });
  await context.route("**", async (route) => {
    const request = route.request(), url = new URL(request.url());
    if (url.pathname === "/echo") return route.fulfill({ contentType: "application/json", body: JSON.stringify({ method: request.method(), url: url.pathname + url.search, type: request.headers()["content-type"] ?? "", test: request.headers()["x-test"] ?? "", body: request.postData() ?? "" }) });
    const file = path.join(pages, url.pathname);
    if (!fs.existsSync(file)) return route.fulfill({ status: 404, contentType: "text/plain", body: "nothing" });
    return route.fulfill({ contentType: kinds[file.split(".").pop()] ?? "text/plain", body: fs.readFileSync(file) });
  });
  const page = await context.newPage(), errors = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  await page.goto(`http://localhost/${name}.html`);
  await page.waitForTimeout(150);
  const html = fs.readFileSync(`${pages}/${name}.html`, "utf8"), steps = JSON.parse(/application\/steps">([\s\S]*?)<\/script>/.exec(html)?.[1] ?? "[]");
  for (const [what, selector, text] of steps) {
    const at = () => { const parts = selector.split(" >> "); let where = page; for (const one of parts.slice(0, -1)) where = where.locator(one).contentFrame(); return where.locator(parts.at(-1)); };
    if (what === "log") { for (let left = 20; ; left -= 1) { try { await page.evaluate(`log(${selector})`); break; } catch (error) { if (!left || !String(error).includes("context was destroyed")) throw error; await page.waitForTimeout(50); } } }
    else if (what === "press") await page.keyboard.press(selector);
    else if (what === "type") await at().pressSequentially(text);
    else if (what === "fill") await at().fill(text);
    else if (what === "select") await at().selectOption(text);
    else await at()[what]();
    await page.waitForTimeout(60);
  }
  await page.evaluate("window.done");
  const out = await page.evaluate("out.join('\\n')");
  fs.writeFileSync(`${pages}/${name}.txt`, [out, ...errors].join("\n") + "\n");
  await context.close();
}
await browser.close();
