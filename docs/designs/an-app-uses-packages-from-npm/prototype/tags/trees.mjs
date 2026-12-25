// A run of nested tags of one framework becomes one component, written as the framework's own compiler reads it.
import { writeFileSync } from "node:fs";
import { build } from "vite";
const part = (name) => ({ part: name });
const trees = {
  react: [["@stripe/react-stripe-js", ["Elements", "CardElement"]], ["@radix-ui/react-tooltip", ["Provider", "Root", "Trigger", "Content"]], ["./src/Rows.tsx", ["Rows"]]],
  vue: [["reka-ui", ["CollapsibleRoot", "CollapsibleTrigger", "CollapsibleContent"]]],
  svelte: [["bits-ui", ["Collapsible"]]],
  "solid-js": [["./src/solid/Panel.tsx", ["Panel", "PanelButton"]]],
};
const views = {
  react: { Card: ["Elements", ["CardElement"]], Tip: ["Provider", ["Root", ["Trigger", part("trigger")], ["Content", part("content")]]], List: ["Rows", { draws: "cell" }] },
  vue: { Fold: ["CollapsibleRoot", ["CollapsibleTrigger", part("trigger")], ["CollapsibleContent", part("content")]] },
  svelte: { Fold: ["Collapsible.Root", ["Collapsible.Trigger", part("trigger")], ["Collapsible.Content", part("content")]] },
  "solid-js": { Pay: ["Panel", ["PanelButton"], part("content")] },
};
// The markup is the same text for every one of them: nested tags, a spread of the attributes, and an element PHP# fills.
const markup = (tree, at = { next: 0 }) => {
  if (tree.part) return `<sharp-part name="${tree.part}"></sharp-part>`;
  const [name, ...rest] = tree;
  const drawn = rest.filter((one) => one.draws).map((one) => ` ${one.draws}={(...given) => <sharp-part name={p.draw("${one.draws}", given)}></sharp-part>}`).join("");
  const inside = rest.filter((one) => !one.draws);
  const own = `t${at.next++}`;
  return `<${name} {...p.${own}}${drawn}>${inside.map((one) => markup(one, at)).join("")}</${name}>`;
};
const astro = { name: "a", resolveId: (id) => (id.startsWith("virtual:astro:") ? `\0${id}` : null), load: (id) => (id.startsWith("\0virtual:astro:") ? "export default null;" : null) };
await Promise.all(Object.keys(trees).map(async (need) => {
  let renderer; let plugins = [];
  await (await import(`@astrojs/${need}`)).default().hooks["astro:config:setup"]({ command: "build", addRenderer: (one) => (renderer = one.clientEntrypoint), updateConfig: (config) => (plugins = config.vite.plugins ?? []), injectScript: () => {} });
  const imports = trees[need].map(([from, names]) => `import { ${names.join(", ")} } from "${from}";`).join("\n");
  const names = Object.keys(views[need]);
  const template = need === "svelte";
  for (const name of names) {
    const body = markup(views[need][name]);
    writeFileSync(template ? `tree-${need}-${name}.svelte` : `tree-${need}-${name}.tsx`, template ? `<script>\n${imports}\nconst p = $props();\n</script>\n${body}\n` : `${imports}\nexport default (p) => ${body};\n`);
  }
  const entry = `trees-${need}.js`;
  writeFileSync(entry, `import draw from "${renderer}";\n${names.map((name) => `import ${name} from "./tree-${need}-${name}.${template ? "svelte" : "tsx"}";`).join("\n")}\nexport { draw };\nexport const tags = { ${names.join(", ")} };\n`);
  let jsx = {};
  try { import.meta.resolve(`${need}/jsx-runtime`); jsx = { oxc: { jsx: { runtime: "automatic", importSource: need } } }; } catch {}
  await build({ configFile: false, logLevel: "error", plugins: [plugins, astro], ...jsx, build: { target: "esnext", emptyOutDir: false, outDir: "out", lib: { entry, formats: ["es"], fileName: `trees-${need}` } }, define: { "process.env.NODE_ENV": '"production"' } });
  console.log(need, "packed", Object.keys(jsx).length ? "with its jsx-runtime" : "by its own plugin");
}));
