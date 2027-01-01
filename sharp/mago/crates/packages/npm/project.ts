// The npm packages an app lists in sharp.toml, where each is installed, and what the app's code uses of them.
import fs from "node:fs";
import path from "node:path";

/** A package, or a folder of the app's own components, by the name that PHP# imports it by. */
export type Package = { name: string; imported: string; folder: string; own: boolean; peers: string[] };
/** An `import` of the app's code: a whole package, or one thing it exports. */
export type Import = { full: string; short: string; from: string; exported?: string; package: Package };
/** A component of a package where a view shows it. */
export type Tag = { file: string; line: number; import: Import; given: Map<string, Given> };
/** An attribute of a tag: its text where that is fixed, and the values a function there takes, as its code names them. */
export type Given = { text?: string; takes?: string[]; line: number };
export type Source = { file: string; text: string; imports: Import[] };

export class Mistake extends Error {}

/** The frameworks whose components a page shows, each by its package, which Astro has an integration for. */
export const DRAWN = ["react", "svelte", "vue", "solid-js", "preact"];

const pascal = (name: string) =>
  name.replace(/(?:^|[^A-Za-z0-9]+)([A-Za-z0-9])/g, (_, first: string) => first.toUpperCase());

/** The name PHP# imports the package by: `@stripe/react-stripe-js` is `Stripe.ReactStripeJs`. */
const importedAs = (name: string) => name.replace(/^@/, "").split("/").map(pascal).join(".");

const json = (file: string) => JSON.parse(fs.readFileSync(file, "utf8"));

export class Project {
  readonly npm: string;
  readonly packages: Package[] = [];
  /** Every name the app's code reads of something, so only what it uses of a package is declared. */
  readonly words = new Set<string>();
  private readonly wanted: Record<string, string> = {};

  constructor(readonly folder: string) {
    this.npm = path.join(folder, ".sharp/npm");
    const { dependencies = {} } = Bun.TOML.parse(fs.readFileSync(path.join(folder, "sharp.toml"), "utf8")) as {
      dependencies?: Record<string, { npm?: string; path?: string }>;
    };
    for (const [name, wanted] of Object.entries(dependencies)) {
      if (wanted?.npm) {
        this.wanted[name] = wanted.npm;
        const held = path.join(this.npm, "node_modules", name);
        this.packages.push({ name, imported: importedAs(name), folder: held, own: false, peers: [] });
      } else if (wanted?.path && fs.existsSync(path.join(folder, wanted.path, "package.json"))) {
        const own = path.resolve(folder, wanted.path);
        this.packages.push({ name, imported: importedAs(name), folder: own, own: true, peers: [] });
      }
    }
  }

  /** Installs what sharp.toml lists, at the versions of bun.lock. No package runs a script of its own. */
  install() {
    fs.mkdirSync(this.npm, { recursive: true });
    const own = this.packages.filter((one) => one.own);
    const typed = ["react", "react-dom"].filter((name) =>
      [...Object.keys(this.wanted), ...own.flatMap((one) => Object.keys(json(path.join(one.folder, "package.json")).dependencies ?? {}))].some(
        (held) => held === name || held === "@astrojs/react",
      ),
    );
    const manifest = {
      private: true,
      type: "module",
      dependencies: this.wanted,
      devDependencies: {
        typescript: "^5",
        vite: "^8",
        ...Object.fromEntries(typed.map((name) => [`@types/${name}`, "*"])),
        ...(this.styles()?.includes("tailwindcss") ? { tailwindcss: "^4", "@tailwindcss/vite": "^4" } : {}),
      },
    };
    const text = `${JSON.stringify(manifest, null, 2)}\n`;
    const [held, lock, kept] = ["package.json", "bun.lock", "../../bun.lock"].map((name) => path.join(this.npm, name));
    const same = (left: string, right: string) =>
      fs.existsSync(left) && fs.existsSync(right) && fs.readFileSync(left, "utf8") === fs.readFileSync(right, "utf8");
    if (!fs.existsSync(held) || fs.readFileSync(held, "utf8") !== text || !same(lock, kept)) {
      fs.writeFileSync(held, text);
      if (fs.existsSync(kept)) fs.copyFileSync(kept, lock);
      run(["bun", "install", "--ignore-scripts"], this.npm);
      fs.copyFileSync(lock, kept);
    }
    for (const { folder } of own) {
      if (!fs.existsSync(path.join(folder, "node_modules"))) run(["bun", "install", "--ignore-scripts"], folder);
    }
    for (const one of this.packages) {
      const { peerDependencies = {}, dependencies = {} } = json(path.join(one.folder, "package.json"));
      one.peers = Object.keys(one.own ? { ...dependencies, ...peerDependencies } : peerDependencies);
    }
  }

  /** What every step here rests on: the packages with their versions, and the files of the app's own folders. */
  state(): string[] {
    const files = ["sharp.toml", "bun.lock"].map((name) => path.join(this.folder, name));
    return [
      ...files.map((file) => (fs.existsSync(file) ? fs.readFileSync(file, "utf8") : "")),
      ...this.packages.filter((one) => one.own).flatMap((one) => stamps(one.folder)),
    ];
  }

  /** The app's own stylesheet. */
  styles(): string | undefined {
    const file = path.join(this.folder, "app/Web.css");
    return fs.existsSync(file) ? fs.readFileSync(file, "utf8") : undefined;
  }

  /** The integration that draws the package's components, by the framework both name as a peer. */
  framework(one: Package, file = ""): string {
    const listed = this.packages.filter((other) => other.name.startsWith("@astrojs/")).map((other) => other.name.slice(9));
    const written = { ".svelte": "svelte", ".vue": "vue" }[path.extname(file)];
    const peers = one.peers.includes("solid-js") ? [...one.peers, "solid-js"] : one.peers;
    const found = written ?? listed.find((framework) => peers.includes(framework));
    if (found && listed.includes(found)) return found;
    const needs = written ?? DRAWN.find((framework) => peers.includes(framework)) ?? "react";
    throw new Mistake(
      `No package in sharp.toml draws the components of \`${one.name}\`. Run \`sharp add npm:@astrojs/${needs}\`.`,
    );
  }

  /** Every PHP# file of the app that imports a package. */
  sources(): Source[] {
    const found: Source[] = [];
    const walk = (folder: string) => {
      for (const entry of fs.readdirSync(folder, { withFileTypes: true })) {
        const file = path.join(folder, entry.name);
        if (entry.isDirectory()) walk(file);
        else if (/\.sharp(html)?$/.test(entry.name)) {
          const text = fs.readFileSync(file, "utf8");
          for (const [, word] of text.matchAll(/\.(\w+)/g)) this.words.add(word);
          const imports = [...text.matchAll(/^\s*@?import\s+([\w.]+);/gm)].flatMap(([, full]) => this.imported(full) ?? []);
          if (imports.length) found.push({ file: path.relative(this.folder, file), text, imports });
        }
      }
    };
    if (fs.existsSync(path.join(this.folder, "app"))) walk(path.join(this.folder, "app"));
    return found;
  }

  private imported(full: string): Import | undefined {
    const names = (one: Package) => full === one.imported || full.startsWith(`${one.imported}.`);
    const one = this.packages.filter(names).sort((a, b) => b.imported.length - a.imported.length)[0];
    if (!one) return undefined;
    const rest = full.slice(one.imported.length).split(".").filter(Boolean);
    const short = full.split(".").at(-1) as string;
    if (one.own) return this.own(one, full, short, rest);
    // A part of a package that has an address of its own, as `date-fns/locale`.
    const exported = Object.keys(json(path.join(one.folder, "package.json")).exports ?? {});
    for (let length = rest.length; length > 0; length--) {
      const part = rest.slice(0, length).join(".");
      const at = exported.find((key) => key !== "." && importedAs(key.slice(2)) === part);
      if (at) return { full, short, from: `${one.name}/${at.slice(2)}`, exported: rest[length], package: one };
    }
    return { full, short, from: one.name, exported: rest[0], package: one };
  }

  /** A component of a file in the app's own folder: `Frontend.Components.Ui.Button` is in components/ui/button.tsx. */
  private own(one: Package, full: string, short: string, rest: string[]): Import {
    let folder = one.folder;
    const kinds = /\.(tsx|jsx|ts|js|svelte|vue)$/;
    for (const [at, part] of rest.entries()) {
      const entries = fs.readdirSync(folder, { withFileTypes: true }).filter((entry) => entry.name !== "node_modules");
      const file = entries.find((entry) => entry.isFile() && kinds.test(entry.name) && pascal(entry.name.replace(kinds, "")) === part);
      if (file) {
        const from = path.join(folder, file.name);
        const single = /\.(svelte|vue)$/.test(file.name);
        return { full, short, from, exported: single ? "default" : (rest[at + 1] ?? short), package: one };
      }
      const inner = entries.find((entry) => entry.isDirectory() && pascal(entry.name) === part);
      if (!inner) break;
      folder = path.join(folder, inner.name);
    }
    const index = fs.readdirSync(one.folder).find((name) => /^index\.(tsx|jsx|ts|js)$/.test(name));
    if (!index) throw new Mistake(`\`${full}\` is in no file of ${path.relative(this.folder, one.folder)}/.`);
    return { full, short, from: path.join(one.folder, index), exported: rest[0], package: one };
  }
}

/** Each file under the folder with its size and when it was written. */
export function stamps(folder: string): string[] {
  return fs.readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const file = path.join(folder, entry.name);
    if (entry.isDirectory()) return entry.name === "node_modules" ? [] : stamps(file);
    const { size, mtimeMs } = fs.statSync(file);
    return [`${file} ${size} ${mtimeMs}`];
  });
}

/** The text of a file that `open` at `at` starts, with the matching end, which strings don't hide. */
export function balanced(text: string, at: number): number {
  const ends: Record<string, string> = { "(": ")", "{": "}", "[": "]" };
  const open: string[] = [];
  for (let place = at; place < text.length; place++) {
    const sign = text[place];
    if (sign === '"' || sign === "`") {
      for (place++; place < text.length && text[place] !== sign; place++) if (text[place] === "\\") place++;
    } else if (ends[sign]) open.push(ends[sign]);
    else if (sign === open.at(-1)) {
      open.pop();
      if (!open.length) return place;
    }
  }
  return text.length;
}

/** The parts of `text` between its commas, which brackets and strings hold together. */
export function split(text: string): string[] {
  const parts: string[] = [];
  let from = 0;
  for (let at = 0; at <= text.length; at++) {
    const sign = text[at];
    if (at === text.length || sign === ",") {
      if (text.slice(from, at).trim()) parts.push(text.slice(from, at).trim());
      from = at + 1;
    } else if ('"`([{'.includes(sign)) {
      if (sign === '"' || sign === "`") {
        for (at++; at < text.length && text[at] !== sign; at++) if (text[at] === "\\") at++;
      } else at = balanced(text, at);
    } else if (sign === "<" && /[A-Za-z]$/.test(text.slice(0, at))) {
      const end = text.indexOf(">", at);
      if (end > 0) at = end;
    }
  }
  return parts;
}

/** The values the function that `code` gives takes, as `Date? day`, when the file says so. */
export function takes(code: string, source: string): string[] | undefined {
  let bare = code.trim();
  while (bare.startsWith("(") && balanced(bare, 0) === bare.length - 1) bare = bare.slice(1, -1).trim();
  if (bare.startsWith("(")) {
    const end = balanced(bare, 0);
    return /^\s*=>/.test(bare.slice(end + 1)) ? split(bare.slice(1, end)) : undefined;
  }
  if (/^\w+\s*=>/.test(bare)) return [bare];
  const named = /^this\.(\w+)$/.exec(bare)?.[1] ?? /^(\w+)$/.exec(bare)?.[1];
  if (!named) return undefined;
  const method = new RegExp(`[\\w>?\\]]\\s+${named}\\s*\\(`).exec(source);
  if (method) {
    const open = method.index + method[0].length - 1;
    return split(source.slice(open + 1, balanced(source, open)));
  }
  const held = new RegExp(`Function<[^;{]*?\\(([^()]*)\\)>\\??\\s+${named}\\b`).exec(source);
  return held ? split(held[1]) : undefined;
}

/** The components of packages that the file shows. */
export function tags(source: Source): Tag[] {
  const { file, text, imports } = source;
  const found: Tag[] = [];
  const line = (at: number) => text.slice(0, at).split("\n").length;
  for (const match of text.matchAll(/<([A-Z]\w*)(?=[\s/>])/g)) {
    const held = imports.find((one) => one.short === match[1]);
    if (!held) continue;
    const given = new Map<string, Given>();
    let at = match.index + match[0].length;
    for (;;) {
      const space = /^(\s|@\*[\s\S]*?\*@)*/.exec(text.slice(at)) as RegExpExecArray;
      at += space[0].length;
      const name = /^[\w:@.-]+/.exec(text.slice(at))?.[0];
      if (!name) break;
      const place = line(at);
      at += name.length;
      if (text[at] !== "=") {
        given.set(name, { line: place });
        continue;
      }
      at += 1;
      if (text[at] === '"') {
        const end = text.indexOf('"', at + 1);
        const value = text.slice(at + 1, end);
        given.set(name, { text: value.includes("@") ? undefined : value, line: place });
        at = end + 1;
        continue;
      }
      if (text[at] === "@") at += 1;
      const start = at;
      while (at < text.length && !/[\s>]/.test(text[at]) && !text.startsWith("/>", at)) {
        at = "([{".includes(text[at]) ? balanced(text, at) + 1 : at + 1;
      }
      given.set(name, { takes: takes(text.slice(start, at), text), line: place });
    }
    found.push({ file, line: line(match.index), import: held, given });
  }
  return found;
}

/** What the command prints. */
export function run(command: string[], folder: string): string {
  const ran = Bun.spawnSync(command, { cwd: folder, stdout: "pipe", stderr: "pipe", env: { ...process.env, NO_COLOR: "1" } });
  if (ran.exitCode !== 0) throw new Mistake(`${command.slice(0, 2).join(" ")} failed:\n${ran.stdout}${ran.stderr}`);
  return `${ran.stdout}`;
}
