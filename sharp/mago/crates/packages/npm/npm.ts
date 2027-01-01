// What `sharp` runs for an app's npm packages, on the machine that builds it.
//   bun npm.ts declare <app>                     installs them, and writes what the app uses of them in vendor/npm
//   bun npm.ts find <app> <package>...          prints the newest version of each, and of what draws its components
//   bun npm.ts icon <app> <name>                  prints the view of an icon of Lucide
//   bun npm.ts pack <app> <page.js's folder>     packs them, with the page's script, into public/_sharp
import fs from "node:fs";
import path from "node:path";
import { Declarer } from "./declare.ts";
import { pack } from "./pack.ts";
import { DRAWN, Mistake, Project, run, stamps, tags } from "./project.ts";

const [command, app, runtime, ...more] = process.argv.slice(2);
const folder = path.resolve(app);

/** Writes only what changed, so a build that changes nothing reads nothing again. */
function put(out: string, files: Map<string, string>) {
  for (const old of new Bun.Glob("**/*.{sharp,sharphtml}").scanSync(out)) {
    if (!files.has(old)) fs.rmSync(path.join(out, old));
  }
  for (const [name, text] of files) {
    const file = path.join(out, name);
    if (fs.existsSync(file) && fs.readFileSync(file, "utf8") === text) continue;
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, text);
  }
}

/** Runs the step unless it last ran on the same `inputs`, which `.sharp/npm/` keeps the hash of. */
async function once(project: Project, step: string, inputs: string[], run: () => Promise<void>) {
  const hasher = new Bun.CryptoHasher("sha256");
  for (const one of inputs) hasher.update(`${one.length}:${one}`);
  const hash = hasher.digest("hex");
  const record = path.join(project.npm, `${step}.hash`);
  if (fs.existsSync(record) && fs.readFileSync(record, "utf8") === hash) return;
  fs.rmSync(record, { force: true });
  await run();
  fs.writeFileSync(record, hash);
}

/** What the registry says of the package, as `zod` or `zod@^3`, at the newest version it names. */
function found(named: string, project: Project): { name: string; version: string; peerDependencies?: Record<string, string> } {
  fs.mkdirSync(project.npm, { recursive: true });
  try {
    return JSON.parse(run(["bun", "info", named, "--json"], project.npm));
  } catch (error) {
    if (error instanceof Mistake && error.message.includes("404")) throw new Mistake(`npm has no package "${named}".`);
    throw error;
  }
}

/** Prints the name and the version of each package, and of what draws its components, where the app lists none yet. */
function find(named: string[], project: Project) {
  const listed = new Set(project.packages.map(({ name }) => name));
  for (const one of named) {
    const { name, version, peerDependencies = {} } = found(one, project);
    console.log(`${name} ${version}`);
    listed.add(name);
    const draws = DRAWN.filter((framework) => framework in peerDependencies).map((framework) => `@astrojs/${framework}`);
    if (name.startsWith("@astrojs/") || !draws.length || draws.some((other) => listed.has(other))) continue;
    console.log(`${draws[0]} ${found(draws[0], project).version}`);
    listed.add(draws[0]);
  }
}

/** The icon as a view, whose element takes what the tag is given. */
async function icon(name: string): Promise<string> {
  const answer = await fetch(`https://unpkg.com/lucide-static@latest/icons/${encodeURIComponent(name)}.svg`);
  if (!answer.ok) throw new Mistake(`Lucide has no icon \`${name}\`. See https://lucide.dev/icons.`);
  const svg = (await answer.text()).replace(/<!--[\s\S]*?-->\s*/g, "").trim();
  const parts = [...svg.matchAll(/<(path|circle|rect|line|polyline|polygon|ellipse)([^>]*?)\s*\/>/g)];
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" @attributes>
${parts.map(([, tag, given]) => `  <${tag}${given}></${tag}>`).join("\n")}
</svg>
`;
}

try {
  if (command === "icon") {
    process.stdout.write(await icon(runtime));
    process.exit(0);
  }
  const project = new Project(folder);
  if (command === "find") {
    find([runtime, ...more], project);
    process.exit(0);
  }
  project.install();
  const sources = project.sources();
  const shown = sources.flatMap(tags);
  const calls = path.join(project.npm, "called.json");
  // This program's own files, the versions of the packages, and the app's folders of components.
  const shared = [...project.state(), ...stamps(import.meta.dirname)];
  if (command === "declare") {
    const out = path.join(folder, "vendor/npm");
    const texts = [...sources.flatMap(({ file, text }) => [file, text]), ...[...project.words].sort()];
    await once(project, "declared", [...texts, ...shared, `${fs.existsSync(out)}`], async () => {
    const declarer = await Declarer.of(project, sources, shown);
    fs.mkdirSync(out, { recursive: true });
    put(out, declarer.write().set("composer.json", '{"name": "npm/packages", "autoload": {"psr-4": {"": ""}}}\n'));
    fs.writeFileSync(calls, JSON.stringify([...declarer.called].map(([from, names]) => [from, [...names]])));
    });
  } else {
    // An app with a stylesheet alone calls no package.
    const noted = fs.existsSync(calls) ? fs.readFileSync(calls, "utf8") : "[]";
    const called = new Map((JSON.parse(noted) as [string, string[]][]).map(([from, names]) => [from, new Set(names)]));
    const out = path.join(folder, "public/_sharp");
    const read = project.styles()?.includes("tailwindcss") ? stamps(path.join(folder, "app")) : [];
    const tags = shown.map((tag) => tag.import.full);
    const inputs = [...tags, noted, project.styles() ?? "", ...read, ...shared, ...stamps(path.resolve(runtime))];
    await once(project, "packed", [...inputs, `${fs.existsSync(path.join(out, "app.js"))}`], () =>
      pack(project, shown, called, path.resolve(runtime), out),
    );
  }
} catch (error) {
  if (!(error instanceof Mistake)) throw error;
  console.error(error.message);
  process.exit(1);
}
