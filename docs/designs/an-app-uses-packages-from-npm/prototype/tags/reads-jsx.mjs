// Does a framework read JSX? Its own packages answer, and no framework is named here:
// it ships a jsx-runtime, or its integration's Vite plugins leave no JSX in the file.
import { writeFileSync } from "node:fs";
import { build } from "vite";
writeFileSync("asks.tsx", "export default (p) => <b {...p}>x</b>;\n");
const astro = { name: "a", resolveId: (id) => (id.startsWith("virtual:astro:") ? `\0${id}` : null), load: (id) => (id.startsWith("\0virtual:astro:") ? "export default null;" : null) };
for (const need of process.argv.slice(2)) {
  let plugins = [];
  await (await import(`@astrojs/${need}`)).default().hooks["astro:config:setup"]({ command: "build", addRenderer() {}, updateConfig: (config) => (plugins = config.vite.plugins ?? []), injectScript() {} });
  let runtime = false;
  try { import.meta.resolve(`${need}/jsx-runtime`); runtime = true; } catch {}
  let left = "never reached";
  const look = { name: "look", enforce: "post", transform(code, id) {
    if (id.endsWith("asks.tsx")) left = code.includes("<b {...p}>x</b>") ? "JSX" : "JavaScript";
  } };
  let failed = "";
  try {
    await build({ configFile: false, logLevel: "silent", oxc: { jsx: "preserve" }, plugins: [plugins, astro, look], build: { write: false, lib: { entry: "asks.tsx", formats: ["es"] }, rollupOptions: { external: /^[^./\0]/ } } });
  } catch (error) { failed = String(error.message).slice(0, 140); }
  console.log(need, JSON.stringify({ runtime, left, readsJsx: runtime || left === "JavaScript", failed }));
}
