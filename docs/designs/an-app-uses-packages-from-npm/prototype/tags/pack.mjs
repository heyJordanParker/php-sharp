// What `sharp build` would do. It names no framework: it reads each package's own package.json, asks the installed
// integrations what they need, and matches the two.
import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { build } from "vite";
import ts from "typescript";

const require = createRequire(import.meta.url);
const read = (name) => JSON.parse(readFileSync(`node_modules/${name}/package.json`, "utf8"));
const started = performance.now();

// 1. The tags the app's views use: a package or a file of the developer's folder, and the name it exports.
const tags = [
  { from: "react-day-picker", name: "DayPicker", needs: Object.keys(read("react-day-picker").peerDependencies) },
  { from: "./src/Counter.tsx", name: "Counter", needs: ["react"] },
  { from: "./src/Rating.svelte", name: "default", needs: ["svelte"] },
  { from: "./src/Badge.vue", name: "default", needs: ["vue"] },
  { from: "./src/solid/Meter.tsx", name: "Meter", needs: ["solid-js"] },
];

// 2. One integration for each package a tag needs, found by Astro's own naming.
const integrations = new Map();
const plugins = new Map();
for (const need of new Set(tags.flatMap((tag) => tag.needs))) {
  let make;
  try { make = (await import(`@astrojs/${need}`)).default; } catch { continue; }
  await make().hooks["astro:config:setup"]({
    command: "build",
    addRenderer: (renderer) => integrations.set(need, renderer.clientEntrypoint),
    updateConfig: (config) => plugins.set(need, config.vite.plugins ?? []),
    injectScript: () => {},
  });
}
console.log(Object.fromEntries(integrations));

// 3. The entry file, and the bundle.
const known = tags.map((tag) => ({ ...tag, need: tag.needs.find((need) => integrations.has(need)) }));
const astro = {
  name: "sharp:astro-virtual",
  resolveId: (id) => (id.startsWith("virtual:astro:") ? `\0${id}` : null),
  load: (id) => (id.startsWith("\0virtual:astro:") ? "export default null;" : null),
};
// Each framework is packed by itself, with only its own plugins, so two that both use .tsx don't meet.
await Promise.all([...integrations].map(async ([need, renderer]) => {
  const own = known.filter((tag) => tag.need === need);
  const lines = own.map((tag, at) => `import { ${tag.name} as C${at} } from "${tag.from}";`);
  const entry = `generated-${need}.js`;
  writeFileSync(entry, `import draw from "${renderer}";\n${lines.join("\n")}\nexport { draw };\nexport const tags = { ${own.map((tag, at) => `"${tag.from}": C${at}`).join(", ")} };\n`);
  await build({ configFile: false, logLevel: "warn", plugins: [plugins.get(need), astro], build: { target: "esnext", emptyOutDir: false, outDir: "out", lib: { entry, formats: ["es"], fileName: need } }, define: { "process.env.NODE_ENV": '"production"' } });
}));
console.log("bundled in", Math.round(performance.now() - started), "ms");

// 4. What each tag takes. TypeScript answers through its own rule for tags, the framework's JSX types, or the
// framework's own ComponentProps where it has no JSX.
for (const tag of known) {
  const manifest = read(tag.need);
  const jsx = Object.keys(manifest.exports ?? {}).includes("./jsx-runtime");
  let from = tag.from;
  const files = {};
  if (/\.(svelte|vue)$/.test(from)) {
    const { toTSX } = require(`@astrojs/${tag.need}/editor`);
    files["component.tsx"] = toTSX(readFileSync(from, "utf8"), "Component");
    from = "./component";
  }
  const pull = `import { ${tag.name} as Tag } from "${from}";\n`;
  files["ask.tsx"] = jsx ? `${pull}export const asked = <Tag />;` : `${pull}import type { ComponentProps } from "${tag.need}";\nexport type Asked = ComponentProps<typeof Tag>;`;
  const options = { jsx: ts.JsxEmit.Preserve, jsxImportSource: jsx ? tag.need : undefined, strict: true, noEmit: true, allowJs: true, skipLibCheck: true, module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.Bundler, target: ts.ScriptTarget.ESNext, types: [] };
  if (jsx) options.jsx = ts.JsxEmit.ReactJSX;
  const host = ts.createCompilerHost(options);
  const here = process.cwd();
  for (const which of ["getSourceFile", "readFile", "fileExists"]) {
    const plain = host[which].bind(host);
    host[which] = (path, ...rest) => {
      const text = files[path.replace(`${here}/`, "")];
      if (text === undefined) return plain(path, ...rest);
      return which === "fileExists" ? true : which === "readFile" ? text : ts.createSourceFile(path, text, ts.ScriptTarget.ESNext, true, ts.ScriptKind.TSX);
    };
  }
  const program = ts.createProgram([`${here}/ask.tsx`], options, host);
  const checker = program.getTypeChecker();
  const source = program.getSourceFile(`${here}/ask.tsx`);
  let type;
  const visit = (node) => {
    if (ts.isJsxAttributes(node)) type = checker.getContextualType(node);
    if (ts.isTypeAliasDeclaration(node)) type = checker.getTypeAtLocation(node);
    ts.forEachChild(node, visit);
  };
  visit(source);
  const union = type?.isUnion() ? type.types : [type];
  const names = [...new Set(union.flatMap((one) => (one ? checker.getPropertiesOfType(one).map((property) => property.name) : [])))];
  const show = (name) => {
    const property = union.map((one) => checker.getPropertyOfType(one, name)).find(Boolean);
    return property ? checker.typeToString(checker.getTypeOfSymbolAtLocation(property, source)) : "MISSING";
  };
  console.log(tag.from, `by ${jsx ? "JSX types" : "ComponentProps"}:`, names.length, "attributes;", ["mode", "defaultMonth", "label", "count", "onPick"].filter((name) => names.includes(name)).map((name) => `${name}: ${show(name)}`).join(" | "));
}
console.log("all in", Math.round(performance.now() - started), "ms");
