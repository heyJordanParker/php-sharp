// A component of the developer's own folder, packed as any component is. PHP#'s content goes in as Astro's slot.
import { writeFileSync } from "node:fs";
import { build } from "vite";
const [need, file] = process.argv.slice(2);
let renderer; let plugins = [];
await (await import(`@astrojs/${need}`)).default().hooks["astro:config:setup"]({ command: "build", addRenderer: (one) => (renderer = one.clientEntrypoint), updateConfig: (config) => (plugins = config.vite.plugins ?? []), injectScript() {} });
const astro = { name: "a", resolveId: (id) => (id.startsWith("virtual:astro:") ? `\0${id}` : null), load: (id) => (id.startsWith("\0virtual:astro:") ? "export default null;" : null) };
writeFileSync("own.js", `import draw from "${renderer}";\nimport Own from "${file}";\nexport { draw, Own };\n`);
await build({ configFile: false, logLevel: "error", plugins: [plugins, astro], build: { target: "esnext", emptyOutDir: false, outDir: "out", lib: { entry: "own.js", formats: ["es"], fileName: "own" } }, define: { "process.env.NODE_ENV": '"production"' } });
