// What `sharp` runs for an app's npm packages, on the machine that builds it.
//   bun npm.ts declare <app>                     installs them, and writes what the app uses of them in vendor/npm
//   bun npm.ts pack <app> <page.js's folder>     packs them, with the page's script, into public/_sharp
import fs from "node:fs";
import path from "node:path";
import { Declarer } from "./declare.ts";
import { pack } from "./pack.ts";
import { Mistake, Project, tags } from "./project.ts";

const [command, app, runtime] = process.argv.slice(2);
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

try {
  const project = new Project(folder);
  project.install();
  const sources = project.sources();
  const shown = sources.flatMap(tags);
  const calls = path.join(project.npm, "called.json");
  if (command === "declare") {
    const declarer = await Declarer.of(project, sources, shown);
    const out = path.join(folder, "vendor/npm");
    fs.mkdirSync(out, { recursive: true });
    put(out, declarer.write().set("composer.json", '{"name": "npm/packages", "autoload": {"psr-4": {"": ""}}}\n'));
    fs.writeFileSync(calls, JSON.stringify([...declarer.called].map(([from, names]) => [from, [...names]])));
  } else {
    const called = new Map((JSON.parse(fs.readFileSync(calls, "utf8")) as [string, string[]][]).map(([from, names]) => [from, new Set(names)]));
    await pack(project, shown, called, path.resolve(runtime), path.join(folder, "public/_sharp"));
  }
} catch (error) {
  if (!(error instanceof Mistake)) throw error;
  console.error(error.message);
  process.exit(1);
}
