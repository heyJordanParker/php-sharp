// Writes what an app uses of its npm packages as PHP# declares it, from their TypeScript types.
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import type typescript from "typescript";
import type { Called } from "./pack.ts";
import { balanced, Mistake, split, takes as counted } from "./project.ts";
import type { Import, Project, Source, Tag } from "./project.ts";

type Type = typescript.Type;
type Symbol = typescript.Symbol;

/** A type as PHP# writes it, and what stands for a value of it on the other side. */
type Written = {
  text: string;
  nullable: boolean;
  /** An object of the package, which only its number crosses for. */
  object?: boolean;
  /** What the component draws, which is a text where an attribute gives it, and markup where the tag holds it. */
  html?: boolean;
  call?: { takes: Written[]; gives?: Written };
};

const nullable = ({ text, nullable }: Written) =>
  !nullable || text === "Any?" ? text : /^[^<(]*\|/.test(text) ? `(${text})?` : `${text}?`;
const ANY: Written = { text: "Any?", nullable: true };
const plain = (text: string): Written => ({ text, nullable: false });
const upper = (name: string) => name[0].toUpperCase() + name.slice(1);
const KEYWORDS = new Set(["as", "async", "await", "break", "case", "catch", "class", "const", "continue", "default", "do", "else", "enum", "extern", "final", "finally", "for", "if", "import", "in", "interface", "internal", "is", "let", "match", "namespace", "new", "null", "private", "protected", "public", "return", "static", "struct", "switch", "this", "throw", "true", "false", "try", "uses", "void", "when", "while", "with", "yield"]);

/** What one file of a declared class holds, and the classes it imports. */
class Page {
  readonly imports = new Set<string>();
  readonly members: string[] = [];
  constructor(readonly space: string, readonly name: string) {}
  get folder() {
    return this.space.replaceAll(".", "/");
  }
  named(full: string) {
    if (full !== `${this.space}.${this.name}`) this.imports.add(full);
    return full.split(".").at(-1) as string;
  }
  /** The imports that `text` names. */
  lines(text: string) {
    const names = new Set(text.match(/\w+/g));
    return [...this.imports].filter((one) => names.has(one.split(".").at(-1) as string)).sort().map((one) => `import ${one};`);
  }
}

export class Declarer {
  private readonly checker: typescript.TypeChecker;
  private readonly program: typescript.Program;
  private readonly asks: typescript.SourceFile[];
  private readonly declared = new Map<string, Symbol | Type>();
  private readonly files = new Map<string, string>();
  /** What a date that the package gives is, a day or a moment, where nothing at the place says it. */
  private dated: string;
  readonly called: Called = new Map();

  private constructor(
    private readonly ts: typeof typescript,
    private readonly project: Project,
    private readonly sources: Source[],
    private readonly tags: Tag[],
    asked: string[],
  ) {
    const options: typescript.CompilerOptions = {
      target: ts.ScriptTarget.ESNext,
      module: ts.ModuleKind.ESNext,
      moduleResolution: ts.ModuleResolutionKind.Bundler,
      jsx: ts.JsxEmit.ReactJSX,
      strict: true,
      noEmit: true,
      allowJs: true,
      skipLibCheck: true,
      allowImportingTsExtensions: true,
      lib: ["lib.esnext.d.ts", "lib.dom.d.ts", "lib.dom.iterable.d.ts"],
      types: [],
      baseUrl: project.npm,
      paths: {
        // The app's own folder has no types of React beside it, and its packages ask for them.
        ...Object.fromEntries(
          ["react", "react-dom"].flatMap((name) => {
            const types = path.join(project.npm, "node_modules/@types", name);
            return fs.existsSync(types) ? [[name, [types]], [`${name}/*`, [`${types}/*`]]] : [];
          }),
        ),
        ...Object.fromEntries(project.packages.filter((one) => one.own).map((one) => ["@/*", [`${one.folder}/*`]])),
      },
    };
    this.program = ts.createProgram(asked, options);
    this.checker = this.program.getTypeChecker();
    this.dated = sources.some(({ text }) => /import Sharp\.Time\.Date;/.test(text)) ? "Date" : "Instant";
    this.asks = asked.map((file) => this.program.getSourceFile(file) as typescript.SourceFile);
  }

  static async of(project: Project, sources: Source[], tags: Tag[]) {
    const ts = (await import(pathToFileURL(Bun.resolveSync("typescript", project.npm)).href)).default as typeof typescript;
    const asked: string[] = [];
    for (const [at, tag] of tags.entries()) {
      const { from, exported = "default", package: one } = tag.import;
      const framework = project.framework(one, from);
      let address = from;
      if (/\.(svelte|vue)$/.test(from)) {
        const { toTSX } = await import(pathToFileURL(Bun.resolveSync(`@astrojs/${framework}/editor`, project.npm)).href);
        address = path.join(project.npm, `own-${at}.tsx`);
        fs.writeFileSync(address, toTSX(fs.readFileSync(from, "utf8"), "Component").replaceAll(/from (["'])\.\//g, `from $1${path.dirname(from)}/`));
      }
      const pull = `import { ${exported === "default" ? "default as Tag" : `${exported} as Tag`} } from ${JSON.stringify(address)};\n`;
      const fixed = [...tag.given].filter(([name, given]) => given.text !== undefined && /^[A-Za-z]\w*$/.test(name));
      const jsx = framework === "react" || framework === "preact";
      const file = path.join(project.npm, `asks-${at}.tsx`);
      fs.writeFileSync(
        file,
        jsx
          ? `/** @jsxImportSource ${framework} */\n${pull}export const asked = <Tag ${fixed.map(([name, given]) => `${name}=${JSON.stringify(given.text)}`).join(" ")} />;\n`
          : `${pull}import type { ComponentProps } from "${framework}";\nexport type Asked = ComponentProps<typeof Tag>;\n`,
      );
      asked.push(file);
    }
    const shown = new Set(tags.map((tag) => tag.import.full));
    const whole = new Map(sources.flatMap((source) => source.imports).filter((one) => !shown.has(one.full)).map((one) => [one.from, one]));
    const file = path.join(project.npm, "asks.ts");
    fs.writeFileSync(file, [...whole.keys()].map((from, at) => `export * as m${at} from ${JSON.stringify(from)};`).join("\n"));
    asked.push(file);

    return new Declarer(ts, project, sources, tags, asked);
  }

  /** Every file to write, by its path in vendor/npm. */
  write(): Map<string, string> {
    for (const [full, tags] of Map.groupBy(this.tags, (tag) => tag.import.full)) this.component(full, tags);
    const imports = new Map(this.sources.flatMap((source) => source.imports).map((one) => [one.full, one]));
    for (const one of imports.values()) {
      if (this.tags.some((tag) => tag.import.full === one.full)) continue;
      const entry = this.module(one.from);
      if (!entry) throw new Mistake(`\`${one.package.name}\` has no types, so PHP# knows nothing of \`${one.full}\`. Add its types to sharp.toml, as \`sharp add npm:@types/${one.package.name}\`.`);
      if (!one.exported) this.functions(one, entry);
      else this.type(one, entry);
    }

    return this.files;
  }

  private module(from: string): Symbol | undefined {
    const source = this.asks.at(-1) as typescript.SourceFile;
    for (const statement of source.statements) {
      if (this.ts.isExportDeclaration(statement) && statement.moduleSpecifier && (statement.moduleSpecifier as typescript.StringLiteral).text === from) {
        return this.checker.getSymbolAtLocation(statement.moduleSpecifier);
      }
    }
    return undefined;
  }

  private target(symbol: Symbol): Symbol {
    return symbol.flags & this.ts.SymbolFlags.Alias ? this.checker.getAliasedSymbol(symbol) : symbol;
  }

  private exports(entry: Symbol, name: string): { symbol: Symbol; exported: string } | undefined {
    const all = this.checker.getExportsOfModule(entry);
    const named = all.find((one) => one.name === name);
    if (named) return { symbol: this.target(named), exported: name };
    const other = all.find((one) => one.name === "default" || one.name === "export=");
    if (!other) return undefined;
    const symbol = this.target(other);
    const member = this.checker.getTypeOfSymbol(symbol).getProperty(name);
    if (symbol.name === name || symbol.name.toLowerCase() === name.toLowerCase()) return { symbol, exported: "default" };
    return member ? { symbol: member, exported: `default.${name}` } : undefined;
  }

  private use(from: string, exported: string) {
    const used = this.called.get(from) ?? new Set();
    used.add(exported.split(".")[0]);
    this.called.set(from, used);
  }

  /** The functions and the objects the app reads of a whole package, as the members of one static class. */
  private functions(one: Import, entry: Symbol) {
    const page = new Page(one.full.split(".").slice(0, -1).join("."), one.short);
    const read = new Map<string, string[]>();
    for (const { text, file, imports } of this.sources) {
      if (!imports.some((other) => other.full === one.full)) continue;
      for (const match of text.matchAll(new RegExp(`(?<![\\w.])${one.short}\\.(\\w+)`, "g"))) {
        const line = text.slice(0, match.index).split("\n").length;
        const place = `${file}:${line}`;
        read.set(match[1], [...(read.get(match[1]) ?? []), place]);
      }
    }
    for (const [name, places] of read) {
      const found = this.exports(entry, name);
      if (!found || !(found.symbol.flags & this.ts.SymbolFlags.Value || found.symbol.flags & this.ts.SymbolFlags.Module)) {
        const names = this.checker.getExportsOfModule(entry).map((held) => held.name);
        throw new Mistake(`${places[0]}: \`${one.package.name}\` has no \`${name}\`.${nearest(name, names)}`);
      }
      this.use(one.from, found.exported);
      const type = this.checker.getTypeOfSymbol(found.symbol);
      page.members.push(this.member(page, name, type, `${one.from}#${found.exported}`, true, places[0]));
    }
    this.files.set(`${path.join(page.folder, page.name)}.sharp`, code(page, `public static class ${page.name}`));
  }

  /** A type the app names: what an object of the package is, or its data. */
  private type(one: Import, entry: Symbol) {
    const found = this.exports(entry, one.exported as string);
    if (!found) {
      const names = this.checker.getExportsOfModule(entry).map((held) => held.name);
      throw new Mistake(`\`${one.package.name}\` has no \`${one.exported}\`.${nearest(one.exported as string, names)}`);
    }
    const { symbol } = found;
    if (!(symbol.flags & this.ts.SymbolFlags.Type)) {
      throw new Mistake(`\`${one.full}\` is a value of \`${one.package.name}\`, which \`${one.full.split(".").slice(0, -1).join(".")}\` holds. Import that.`);
    }
    const made = symbol.flags & this.ts.SymbolFlags.Class ? { from: one.from, exported: found.exported, symbol } : undefined;
    this.declare(one.full, this.checker.getDeclaredTypeOfSymbol(symbol), made);
  }

  /** The methods and the properties of a type, and whether it holds only data. */
  private isData(type: Type): boolean {
    return this.checker.getPropertiesOfType(type).every((one) => !this.checker.getTypeOfSymbol(one).getCallSignatures().length);
  }

  private declare(full: string, type: Type, made?: { from: string; exported: string; symbol: Symbol }) {
    if (this.declared.has(full)) return;
    this.declared.set(full, type);
    const page = new Page(full.split(".").slice(0, -1).join("."), full.split(".").at(-1) as string);
    const file = `${path.join(page.folder, page.name)}.sharp`;
    this.files.set(file, "");
    const members = this.checker.getPropertiesOfType(type).filter((one) => /^[A-Za-z]\w*$/.test(one.name) && this.project.words.has(one.name));
    if (this.isData(type) && !made) {
      const all = this.checker.getPropertiesOfType(type).filter((one) => /^[A-Za-z]\w*$/.test(one.name));
      const fields = all.filter((one) => members.includes(one) || !(one.flags & this.ts.SymbolFlags.Optional) || all.length <= 8);
      fields.sort((a, b) => (a.flags & this.ts.SymbolFlags.Optional) - (b.flags & this.ts.SymbolFlags.Optional));
      const written = fields.map((one) => {
        const held = this.written(page, this.checker.getTypeOfSymbol(one), false);
        const optional = held.nullable || one.flags & this.ts.SymbolFlags.Optional;
        return `        public ${nullable({ ...held, nullable: !!optional })} ${one.name} { get; }${optional ? " = null" : ""},`;
      });
      page.members.push(`    public ${page.name}(\n${written.join("\n")}\n    ) {}`);
      this.files.set(file, code(page, `public struct ${page.name}`));
      return;
    }
    page.members.push(`    public ${page.name}(public int jsObject { get; }) {}`);
    if (made) {
      const signature = this.checker.getTypeOfSymbol(made.symbol).getConstructSignatures()[0];
      if (signature) {
        this.use(made.from, made.exported);
        const { takes, given } = this.parameters(page, signature, `new ${page.name}`, "create");
        page.named("Sharp.Browser.Js");
        page.members.push(`    public static ${page.name} create(${takes}) =>\n        new ${page.name}(Js.object(Js.call("n ${made.from}#${made.exported}", [${given}])));`);
      }
    }
    for (const one of members) {
      page.members.push(this.member(page, one.name, this.checker.getTypeOfSymbol(one), "${this.jsObject}." + one.name, false, full));
    }
    this.files.set(file, code(page, `public final class ${page.name}`));
  }

  private member(page: Page, name: string, type: Type, target: string, fixed: boolean, place: string): string {
    page.named("Sharp.Browser.Js");
    const own = fixed ? "public static" : "public";
    const quote = target.includes("${") ? "`" : '"';
    const at = (kind: string) => `${quote}${kind} ${target}${quote}`;
    const signatures = type.getCallSignatures();
    if (!signatures.length) {
      const held = this.written(page, type, false, upper(name));
      if (held.object) return `    ${own} ${nullable(held)} ${name} => ${this.object(held, `Js.call(${at("g").replace("g ", "go ")}, [])`)};`;
      return `    ${own} ${nullable(held)} ${name} => Js.read<${nullable(held)}>(Js.call(${at("g")}, []));`;
    }
    const counts = this.counts(name);
    const fits = (signature: typescript.Signature, count: number) => {
      const all = signature.getParameters();
      const rest = all.some((one) => (one.valueDeclaration as typescript.ParameterDeclaration | undefined)?.dotDotDotToken);
      const least = all.filter((one) => !this.optional(one)).length;
      return count >= least - (rest ? 1 : 0) && (rest || count <= all.length);
    };
    const signature = signatures.find((one) => counts.length > 0 && counts.every((count) => fits(one, count))) ?? signatures[0];
    const { takes, given, dates } = this.parameters(page, signature, place, name);
    let returned = signature.getReturnType();
    const promised = returned.symbol?.name === "Promise";
    if (promised) returned = this.checker.getTypeArguments(returned as typescript.TypeReference)[0];
    const awaits = promised ? "await Js.wait" : "Js.call";
    const before = `${own}${promised ? " async" : ""}`;
    const result = this.written(page, returned, false, `${upper(name)}Result`);
    const list = `[${given}]`;
    if (returned.flags & (this.ts.TypeFlags.Void | this.ts.TypeFlags.Undefined)) {
      return `    ${before} void ${name}(${takes})\n    {\n        ${awaits}(${at("v")}, ${list});\n    }`;
    }
    if (result.object) return `    ${before} ${nullable(result)} ${name}(${takes}) => ${this.object(result, `${awaits}(${at("o")}, ${list})`)};`;
    // A day gives a day and a moment gives a moment, and only the call can name a type that TypeScript doesn't.
    const open = result.text === "Any?" || (dates && /\b(Date|Instant)\b/.test(result.text));
    if (!open) return `    ${before} ${nullable(result)} ${name}(${takes}) => Js.read<${nullable(result)}>(${awaits}(${at("d")}, ${list}));`;
    page.named("Sharp.Internal.ParsesTypeArgument");
    const inferred = result.text === "Any?" ? takes : takes.replaceAll("(Date|Instant)", "TResult").replaceAll("Date|Instant", "TResult");
    const gives = result.text === "Any?" ? "TResult" : nullable(result).replaceAll(/\b(Date|Instant)\b/g, "TResult");
    return `    [ParsesTypeArgument]\n    ${before} ${gives} ${name}<TResult>(${inferred}) => Js.read<${gives}>(${awaits}(${at("d")}, ${list}));`;
  }

  private object(held: Written, call: string) {
    return held.nullable
      ? `Js.objectOrNull(${call}) is int number ? new ${held.text}(number) : null`
      : `new ${held.text}(Js.object(${call}))`;
  }

  private optional(one: Symbol): boolean {
    const declared = one.valueDeclaration as typescript.ParameterDeclaration | undefined;
    return !!(declared?.questionToken || declared?.initializer || declared?.dotDotDotToken || one.flags & this.ts.SymbolFlags.Optional);
  }

  /** How many arguments the app's code gives each call of the name. */
  private counts(name: string): number[] {
    return this.calls(name).map((given) => given.length);
  }

  private calls(name: string): string[][] {
    return this.sources.flatMap(({ text }) =>
      [...text.matchAll(new RegExp(`\\.${name}(?:<[^()]*>)?\\(`, "g"))].map((match) => {
        const open = match.index + match[0].length - 1;
        return split(text.slice(open + 1, balanced(text, open)));
      }),
    );
  }

  private parameters(page: Page, signature: typescript.Signature, place: string, name: string) {
    const takes: string[] = [];
    const given: string[] = [];
    let dates = false;
    const most = Math.max(0, ...this.counts(name));
    for (const [at, one] of signature.getParameters().entries()) {
      const declared = one.valueDeclaration as typescript.ParameterDeclaration | undefined;
      const optional = this.optional(one);
      // An argument no call gives needs no type.
      if (at >= most && optional) break;
      let type = this.checker.getTypeOfSymbol(one);
      const rest = !!declared?.dotDotDotToken;
      if (rest) type = this.checker.getTypeArguments(type as typescript.TypeReference)[0] ?? type;
      const written = this.calls(name).map((call) => this.sources.map(({ text }) => counted(call[at] ?? "", text)).find((count) => count !== undefined));
      const held = this.written(page, type, true, upper(one.name), written.find((count) => count !== undefined));
      dates ||= held.text.includes("Instant");
      const label = /^[A-Za-z]\w*$/.test(one.name) && !KEYWORDS.has(one.name) ? one.name : `value${at}`;
      if (rest) {
        takes.push(`${nullable(held)} ...${label}`);
        given.push(`...${label}`);
        continue;
      }
      const maybe = optional || held.nullable;
      takes.push(`${nullable({ ...held, nullable: maybe })} ${label}${optional ? " = null" : ""}`);
      if (!held.call) given.push(label);
      else if (!maybe) given.push(this.callback(held.call, label));
      else given.push(`${label} is ${held.text} run${at} ? ${this.callback(held.call, `run${at}`)} : null`);
    }
    return { takes: takes.join(", "), given: given.join(", "), dates, place };
  }

  /** What the package calls for a function of the app. */
  private callback(call: NonNullable<Written["call"]>, run: string) {
    return `Js.run(${this.calling(call, run)})`;
  }

  private calling({ takes, gives }: NonNullable<Written["call"]>, run: string) {
    const kinds = takes.map((one) => (one.object ? "o" : "d")).join("");
    const values = takes.map((one, at) => `Js.read<${nullable(one)}>(Js.given(${at}))`).join(", ");
    const body = gives ? `Js.give(${run}(${values}))` : `${run}(${values})`;
    return `"${kinds}", ${!!gives}, () => ${body}`;
  }

  private written(page: Page, type: Type, given: boolean, label = "Value", takes?: string[], depth = 0): Written {
    const { ts, checker } = this;
    const { TypeFlags } = ts;
    const inner = (one: Type, name = label) => this.written(page, one, given, name, takes, depth + 1);
    if (depth > 8) return ANY;
    if (type.flags & (TypeFlags.Any | TypeFlags.Unknown | TypeFlags.NonPrimitive | TypeFlags.Never)) return ANY;
    if (type.flags & (TypeFlags.Void | TypeFlags.Undefined | TypeFlags.Null)) return { text: "", nullable: true };
    if (type.flags & (TypeFlags.StringLike | TypeFlags.BigIntLike)) return plain("string");
    if (type.flags & TypeFlags.NumberLike) return plain(given ? "int|float" : "float");
    if (type.flags & TypeFlags.BooleanLike) return plain("bool");
    if (type.flags & TypeFlags.TypeParameter) {
      const bound = checker.getBaseConstraintOfType(type);
      return bound && bound !== type ? inner(bound) : ANY;
    }
    if (isDrawn(type)) {
      return { text: "string", nullable: true, html: true };
    }
    if (type.isUnion()) {
      const held = type.types.map((one) => inner(one));
      if (held.some((one) => one.html)) return { text: "string", nullable: true, html: true };
      const some = held.filter((one) => one.text);
      // An attribute that takes a value or a function is what the app gives it.
      const calls = some.filter((one) => one.call);
      if (calls.length && takes) return { ...calls[0], nullable: true };
      if (given && some.some((one) => one.text === "Date|Instant")) return { text: "Date|Instant", nullable: held.some((one) => one.nullable) };
      if (some.some((one) => one.text === "Any?")) return ANY;
      const texts = [...new Set(some.flatMap((one) => one.text))].flatMap((one) => (/[<(]/.test(one) ? [one] : one.split("|")));
      if (calls.length && given) return { ...calls[0], nullable: true };
      return {
        text: [...new Set(texts)].join("|") || "Any?",
        nullable: held.some((one) => one.nullable),
        object: some.length > 0 && some.every((one) => one.object),
      };
    }
    const symbol = type.aliasSymbol ?? type.symbol;
    if (checker.isArrayType(type) || checker.isTupleType(type)) {
      const members = checker.getTypeArguments(type as typescript.TypeReference).map((one) => inner(one));
      const texts = [...new Set(members.map(nullable))];
      return plain(`List<${texts.length === 1 ? texts[0] : "Any?"}>`);
    }
    if (type.symbol && fromLibrary(type.symbol)) {
      const arguments_ = () => checker.getTypeArguments(type as typescript.TypeReference).map((one) => nullable(inner(one)));
      switch (type.symbol.name) {
        case "Date":
          if (!given) {
            page.named(`Sharp.Time.${this.dated}`);
            return plain(this.dated);
          }
          page.named("Sharp.Time.Instant");
          page.named("Sharp.Time.Date");
          return plain("Date|Instant");
        case "Promise":
        case "PromiseLike":
          return inner(checker.getTypeArguments(type as typescript.TypeReference)[0]);
        case "Map":
        case "ReadonlyMap":
        case "Record":
          return plain(`Map<${arguments_().slice(0, 2).join(", ")}>`);
        case "Set":
        case "ReadonlySet":
        case "Iterable":
        case "ArrayLike":
          return plain(`List<${arguments_()[0]}>`);
      }
      if (type.getProperty("nodeType") && type.getProperty("addEventListener")) {
        page.named("Sharp.Browser.Element");
        return { text: "Element", nullable: false, object: true };
      }
    }
    const calls = type.getCallSignatures();
    if (calls.length) {
      const all = calls[0].getParameters();
      const values = all.slice(0, takes?.length ?? all.length).map((one, at) => {
        const dated = this.dated;
        this.dated = /\b(Date|Instant)\b/.exec(takes?.[at] ?? "")?.[1] ?? dated;
        const held = this.written(page, checker.getTypeOfSymbol(one), !given, upper(one.name), undefined, depth + 1);
        this.dated = dated;
        return { ...held, text: held.text || "Any?", nullable: held.nullable || this.optional(one) };
      });
      const returned = calls[0].getReturnType();
      const gives = returned.flags & (TypeFlags.Void | TypeFlags.Undefined | TypeFlags.Any | TypeFlags.Unknown)
        ? undefined
        : this.written(page, returned, given, label, undefined, depth + 1);
      const none = !gives || !gives.text;
      const signature = `Function<${none ? "void" : nullable(gives)}(${values.map(nullable).join(", ")})>`;
      return { text: signature, nullable: false, call: { takes: values, gives: none ? undefined : gives } };
    }
    const index = type.getStringIndexType();
    const properties = checker.getPropertiesOfType(type);
    if (index && !properties.length) return plain(`Map<string, ${nullable(inner(index))}>`);
    if (!properties.length) return ANY;

    const name = symbol && /^[A-Za-z]\w*$/.test(symbol.name) && symbol.name !== "Record" ? symbol.name : label;
    const full = `${this.owner(symbol) ?? page.space}.${name}`;
    const named = this.sources.some((source) => source.imports.some((one) => one.full === full));
    if (given) {
      // What the app gives may be any object of its own with the same fields, except where it names the package's type.
      if (!named) return ANY;
      this.declare(full, type);
      return { text: page.named(full), nullable: false, object: !this.isData(type) };
    }
    this.declare(full, type);
    return { text: page.named(full), nullable: false, object: !this.isData(type) };
  }

  /** The namespace of the package that declares the symbol. */
  private owner(symbol?: Symbol): string | undefined {
    const file = symbol?.declarations?.[0]?.getSourceFile().fileName ?? "";
    return this.project.packages
      .filter((one) => file.startsWith(`${fs.realpathSync(one.folder)}/`) || file.startsWith(`${one.folder}/`))
      .map((one) => one.imported)[0];
  }

  /** What the component takes in this tag, where its fixed attributes may choose one of several forms. */
  private props(tag: Tag): Type | undefined {
    const source = this.asks[this.tags.indexOf(tag)];
    let found: Type | undefined;
    const visit = (node: typescript.Node) => {
      if (this.ts.isJsxAttributes(node)) found = this.checker.getContextualType(node);
      if (this.ts.isTypeAliasDeclaration(node)) found = this.checker.getTypeAtLocation(node);
      this.ts.forEachChild(node, visit);
    };
    visit(source);
    return found && !(found.flags & this.ts.TypeFlags.Any) ? found : undefined;
  }

  /** A component, as a view whose parameters are the attributes that the app's views give it. */
  private component(full: string, tags: Tag[]) {
    const { import: one } = tags[0];
    const page = new Page(full.split(".").slice(0, -1).join("."), one.short);
    const given = new Map<string, Written>();
    let holds = false;
    for (const tag of tags) {
      const type = this.props(tag);
      const forms = type?.isUnion() ? type.types : type ? [type] : [];
      const names = [...new Set(forms.flatMap((form) => this.checker.getPropertiesOfType(form).map((held) => held.name)))];
      holds ||= !type || names.includes("children");
      const at = (line: number) => `${tag.file}:${line}`;
      for (const [name, { text, takes, line }] of tag.given) {
        if (/^@|^slot$/.test(name)) continue;
        const symbols = forms.flatMap((form) => this.checker.getPropertyOfType(form, name) ?? []);
        if (type && !symbols.length && !/^(data|aria)-/.test(name)) {
          throw new Mistake(`${at(line)}: \`${one.short}\` has no \`${name}\`.${nearest(name, names)}`);
        }
        const types = symbols.map((held) => this.checker.getTypeOfSymbol(held));
        const fixed = types.flatMap((held) => (held.isUnion() ? held.types : [held])).filter((held) => !(held.flags & this.ts.TypeFlags.Undefined));
        if (text !== undefined && fixed.length && fixed.every((held) => held.isStringLiteral()) && !fixed.some((held) => held.isStringLiteral() && held.value === text)) {
          const values = [...new Set(fixed.map((held) => JSON.stringify((held as typescript.StringLiteralType).value)))];
          const last = values.pop();
          throw new Mistake(`${at(line)}: \`${name}\` of \`${one.short}\` takes ${values.length ? `${values.join(", ")} or ` : ""}${last}.`);
        }
        const written = types.map((held) => this.written(page, held, true, upper(name), takes));
        const typed = this.joined(written.length ? written : [ANY]);
        const held = typed === ANY && takes ? unknown(takes) : typed;
        const before = given.get(name);
        given.set(name, before && before.text !== held.text ? this.joined([before, held]) : held);
      }
      const needed = forms.length === 1 ? this.checker.getPropertiesOfType(forms[0]) : [];
      for (const need of needed) {
        const optional = need.flags & this.ts.SymbolFlags.Optional || this.written(page, this.checker.getTypeOfSymbol(need), true).nullable;
        if (!optional && !tag.given.has(need.name) && need.name !== "children") {
          throw new Mistake(`${at(tag.line)}: \`${one.short}\` needs \`${need.name}\`.`);
        }
      }
    }
    // What a view puts between the tags for an attribute that the component draws.
    for (const name of this.slots(tags)) given.set(name, { text: "Html", nullable: true, html: true });
    this.files.set(`${path.join(page.folder, page.name)}.sharphtml`, this.view(page, full, given, holds, this.project.framework(one.package, one.from)));
  }

  private joined(all: Written[]): Written {
    const some = all.filter((one) => one.text);
    const drawn = some.find((one) => one.html);
    if (drawn) return drawn;
    if (!some.length || some.some((one) => one.text === "Any?")) return ANY;
    const call = some.find((one) => one.call);
    if (call) return { ...call, nullable: true };
    return { text: [...new Set(some.flatMap((one) => (/[<(]/.test(one.text) ? [one.text] : one.text.split("|"))))].join("|"), nullable: true };
  }

  private slots(tags: Tag[]): string[] {
    const files = new Set(tags.map((tag) => tag.file));
    const { short } = tags[0].import;
    return this.sources
      .filter((source) => files.has(source.file))
      .flatMap(({ text }) => [...text.matchAll(new RegExp(`<${short}\\b[\\s\\S]*?</${short}>`, "g"))])
      .flatMap(([held]) => [...held.matchAll(/\sslot="(\w+)"/g)].map(([, name]) => name));
  }

  private view(page: Page, full: string, given: Map<string, Written>, holds: boolean, kit: string) {
    page.named("Sharp.Browser.Props");
    page.named("Sharp.Text.Html");
    const parts = holds ? [`  <sharp-part name="default">@if (this.content is Html content) { @content }</sharp-part>`] : [];
    const fields: string[] = [];
    const lines: string[] = [];
    for (const [name, held] of given) {
      const field = name.replaceAll(/[-:](\w)/g, (_, first: string) => first.toUpperCase());
      fields.push(`    [Parameter] public ${nullable({ ...held, nullable: true })} ${field} { get; init; } = null;`);
      if (held.text === "Html") {
        parts.push(`  <sharp-part name="${name}">@if (this.${field} is Html ${field}) { @${field} }</sharp-part>`);
      } else if (held.call) {
        page.named("Sharp.Browser.Js");
        lines.push(`        if (this.${field} is ${held.text} ${field}) {\n            this.props.run("${name}", ${this.calling(held.call, field)});\n        }`);
      } else lines.push(`        this.props.set("${name}", this.${field});`);
    }
    if (holds) fields.push("    [Parameter] public Html? content { get; init; } = null;");
    const text = [
      `<sharp-island kit="${kit}" name="${full}" @props=@this.given()${given.has("attributes") ? "" : " @attributes"}>`,
      ...parts,
      "</sharp-island>",
      "",
      "@code {",
      "    private Props props = new Props();",
      "",
      ...fields,
      "",
      "    private string given()",
      "    {",
      ...lines,
      "",
      "        return this.props.take();",
      "    }",
      "}",
      "",
    ].join("\n");
    // A view has `Html` with no import.
    const imports = page.lines(text).filter((line) => line !== "import Sharp.Text.Html;");
    return [...imports.map((line) => `@${line}`), "", text].join("\n");
  }
}

function code(page: Page, head: string): string {
  const space = page.space ? [`namespace ${page.space};`, ""] : [];
  const text = [head, "{", page.members.join("\n\n"), "}", ""].join("\n");
  const imports = page.lines(text);
  return [...space, ...imports, ...(imports.length ? [""] : []), text].join("\n");
}

/** A function whose type TypeScript doesn't know, as the app's own code says what it takes. */
function unknown(takes: string[]): Written {
  const values = takes.map((one): Written => {
    const [, text, maybe] = /^(string|int|float|bool)(\?)?\s/.exec(one) ?? [];
    return text ? { text, nullable: !!maybe } : ANY;
  });
  return { text: `Function<void(${values.map(nullable).join(", ")})>`, nullable: true, call: { takes: values } };
}

function fromLibrary(symbol: Symbol): boolean {
  return (symbol.declarations ?? []).some((one) => path.basename(one.getSourceFile().fileName).startsWith("lib."));
}

/** Whether a component draws the value: a node of React or Preact, or a snippet of Svelte. */
function isDrawn(type: Type): boolean {
  const names = [type.aliasSymbol?.name, type.symbol?.name];
  return names.some((name) => name && /^(ReactNode|ReactElement|ReactPortal|ComponentChildren|VNode|Snippet)$/.test(name)) || (names[1] === "Element" && type.symbol?.declarations?.[0]?.getSourceFile().fileName.includes("/react/") === true);
}

function nearest(name: string, names: string[]): string {
  const distance = (left: string, right: string) => {
    let row = Array.from({ length: right.length + 1 }, (_, at) => at);
    for (let i = 1; i <= left.length; i++) {
      const next = [i];
      for (let j = 1; j <= right.length; j++) {
        next[j] = Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + (left[i - 1] === right[j - 1] ? 0 : 1));
      }
      row = next;
    }
    return row[right.length];
  };
  const [best] = names.map((one) => ({ one, far: distance(name.toLowerCase(), one.toLowerCase()) })).sort((a, b) => a.far - b.far);
  return best && best.far <= Math.max(2, name.length / 3) ? ` Did you mean \`${best.one}\`?` : "";
}
