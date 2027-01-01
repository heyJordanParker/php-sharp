// Packs what an app uses of its npm packages for the browser, with the script that runs the page's program.
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { Mistake } from "./project.ts";
import type { Project, Tag } from "./project.ts";

type Plugin = { name: string; [key: string]: unknown };

/** The functions, objects and classes the app calls, by the address each is imported from. */
export type Called = Map<string, Set<string>>;

const name = (at: number) => `c${at}`;
const exported = (held: string, local: string) => (held === "default" ? `default as ${local}` : `${held} as ${local}`);

/** What a framework's integration gives Vite, and the file that draws its components. */
async function integration(project: Project, framework: string) {
  const from = (address: string) => pathToFileURL(Bun.resolveSync(address, project.npm)).href;
  const plugins: Plugin[] = [];
  let client = "";
  const { default: make } = await import(from(`@astrojs/${framework}`));
  await make().hooks["astro:config:setup"]({
    command: "build",
    config: { root: pathToFileURL(`${project.npm}/`), vite: {} },
    addRenderer: (renderer: { clientEntrypoint: string | URL }) => (client = `${renderer.clientEntrypoint}`),
    updateConfig: ({ vite }: { vite?: { plugins?: Plugin[] } }) => plugins.push(...(vite?.plugins ?? [])),
    injectScript() {},
    addWatchFile() {},
    logger: console,
  });
  return { plugins, client };
}

export async function pack(project: Project, tags: Tag[], called: Called, runtime: string, out: string) {
  const held: Record<string, string> = {};
  const kits = Map.groupBy(tags, (tag) => project.framework(tag.import.package, tag.import.from));
  const plugins: unknown[] = [];
  for (const [framework, shown] of kits) {
    const { client, plugins: own } = await integration(project, framework);
    plugins.push(own);
    const parts = [...new Map(shown.map((tag) => [tag.import.full, tag.import])).values()];
    const lines = parts.map((one, at) => `import { ${exported(one.exported ?? "default", name(at))} } from ${JSON.stringify(one.from)};`);
    const runs = framework === "react" || framework === "preact";
    held[`kit-${framework}`] = [
      `import draw from ${JSON.stringify(client)};`,
      runs ? `import { jsx } from "${framework}/jsx-runtime";` : "const jsx = undefined;",
      ...lines,
      `export default { name: "${framework}", draw, jsx, tags: { ${parts.map((one, at) => `"${one.full}": ${name(at)}`).join(", ")} } };`,
    ].join("\n");
  }
  const addresses = [...called];
  const functions = addresses.map(([from, used], at) => {
    const names = [...used].map((one, place) => exported(one, `${name(at)}_${place}`));
    return `import { ${names.join(", ")} } from ${JSON.stringify(from)};`;
  });
  const modules = addresses.map(
    ([from, used], at) => `${JSON.stringify(from)}: { ${[...used].map((one, place) => `"${one}": ${name(at)}_${place}`).join(", ")} }`,
  );
  const uses = kits.size + addresses.length > 0;
  held.app = [
    `import { start } from ${JSON.stringify(path.join(runtime, "page.js"))};`,
    ...(uses ? [`import { bridge } from ${JSON.stringify(path.join(runtime, "bridge.js"))};`] : []),
    ...functions,
    `const program = fetch("/_sharp/app.wasm");`,
    uses
      ? `start(program, document, bridge({ ${modules.join(", ")} }, { ${[...kits.keys()].map((one) => `"${one}": async () => (await import("sharp:kit-${one}")).default`).join(", ")} }));`
      : "start(program);",
  ].join("\n");

  // The app's stylesheet stands beside its packages, which it imports from, and Tailwind reads the classes of every view.
  const styles = project.styles();
  const sheet = path.join(project.npm, "styles.css");
  if (styles !== undefined) {
    const folders = [path.join(project.folder, "app"), ...project.packages.filter((one) => one.own).map((one) => one.folder)];
    const sources = styles.includes("tailwindcss") ? folders.map((one) => `@source ${JSON.stringify(one)};\n`) : [];
    const moved = styles.replaceAll(/(["'(])(\.\.?\/[^"')]+)/g, (_, open, file) => open + path.resolve(project.folder, "app", file));
    fs.writeFileSync(sheet, moved + sources.join(""));
  }
  if (styles?.includes("tailwindcss")) {
    const { default: tailwind } = await import(pathToFileURL(Bun.resolveSync("@tailwindcss/vite", project.npm)).href);
    plugins.push(tailwind());
  }
  const virtual = {
    name: "sharp",
    enforce: "pre",
    resolveId: (id: string, from?: string) => {
      if (id.startsWith("sharp:")) return `\0${id}`;
      if (id.startsWith("virtual:astro:")) return `\0${id}`;
      // What this writes imports from the app's packages, as the app's stylesheet does.
      if (from?.startsWith("\0sharp:") && !path.isAbsolute(id) && !id.startsWith("\0")) return Bun.resolveSync(id, project.npm);
      return null;
    },
    load: (id: string) => {
      if (id.startsWith("\0sharp:")) return held[id.slice(7)];
      return id.startsWith("\0virtual:astro:") ? "export default null;" : null;
    },
  };
  const { build } = await import(pathToFileURL(Bun.resolveSync("vite", project.npm)).href);
  const own = project.packages.filter((one) => one.own);
  // A file is named by what it holds, so the last build's are of no use but for the program.
  for (const old of fs.existsSync(out) ? fs.readdirSync(out) : []) {
    if (!/^app\.wasm(\.br)?$/.test(old)) fs.rmSync(path.join(out, old));
  }
  const built = build({
    configFile: false,
    root: project.npm,
    base: "/_sharp/",
    logLevel: "warn",
    publicDir: false,
    plugins: [virtual, plugins],
    define: { "process.env.NODE_ENV": '"production"' },
    resolve: {
      dedupe: [...kits.keys()].flatMap((one) => (one === "react" ? ["react", "react-dom"] : [one])),
      // `@/components/ui/button` is how shadcn's files name each other.
      alias: own.map((one) => ({ find: /^@\//, replacement: `${one.folder}/` })),
    },
    css: { postcss: {} },
    build: {
      target: "esnext",
      outDir: out,
      emptyOutDir: false,
      chunkSizeWarningLimit: 4096,
      rolldownOptions: {
        input: { app: "sharp:app", ...(styles === undefined ? {} : { styles: sheet }) },
        output: {
          hashCharacters: "base36",
          entryFileNames: "[name].js",
          chunkFileNames: ({ name }: { name: string }) => `${name.replace(/^_sharp_kit-/, "")}-[hash].js`,
          assetFileNames: (asset: { names: string[] }) => (asset.names.some((one) => /^styles\b.*\.css$/.test(one)) ? "app.css" : "[name]-[hash][extname]"),
        },
      },
    },
  });
  await built.catch((error: Error) => {
    throw new Mistake(`The packages from npm can't be packed for the browser.\n${error.message}`);
  });
  fs.rmSync(path.join(out, "styles.js"), { force: true });
}
