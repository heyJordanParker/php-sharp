// What `sharp` runs for an app's npm packages, on the machine that builds it.
//   bun npm.ts declare <app>                     installs them, and writes what the app uses of them in vendor/npm
//   bun npm.ts pack <app> <page.js's folder>     packs them, with the page's script, into public/_sharp
import fs from "node:fs";
import path from "node:path";
import { Declarer } from "./declare.ts";
import { pack } from "./pack.ts";
import { Mistake, Project, stamps, tags } from "./project.ts";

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

try {
  const project = new Project(folder);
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
    const called = new Map((JSON.parse(fs.readFileSync(calls, "utf8")) as [string, string[]][]).map(([from, names]) => [from, new Set(names)]));
    const out = path.join(folder, "public/_sharp");
    const read = project.styles()?.includes("tailwindcss") ? stamps(path.join(folder, "app")) : [];
    const tags = shown.map((tag) => tag.import.full);
    const inputs = [...tags, fs.readFileSync(calls, "utf8"), project.styles() ?? "", ...read, ...shared, ...stamps(path.resolve(runtime))];
    await once(project, "packed", [...inputs, `${fs.existsSync(path.join(out, "app.js"))}`], () =>
      pack(project, shown, called, path.resolve(runtime), out),
    );
  }
} catch (error) {
  if (!(error instanceof Mistake)) throw error;
  console.error(error.message);
  process.exit(1);
}
