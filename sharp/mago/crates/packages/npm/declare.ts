// Reads the TypeScript types of npm packages and writes each function they export as PHP# declares it.
//   bun declare.ts <folder holding node_modules> <package>...            every signature
//   bun declare.ts --count <folder holding node_modules> <package>...    how many need no type named, and why not

import path from "node:path";
import ts from "typescript";

class Unwritten extends Error {}

type Scope = { checker: ts.TypeChecker; names: Set<string>; result: boolean; depth: number };

const primitives: [ts.TypeFlags, string][] = [
  [ts.TypeFlags.StringLike, "string"],
  [ts.TypeFlags.NumberLike, "float"],
  [ts.TypeFlags.BooleanLike, "bool"],
];

function fromLibrary(symbol: ts.Symbol): boolean {
  return (symbol.declarations ?? []).some((one) =>
    path.basename(one.getSourceFile().fileName).startsWith("lib."),
  );
}

function isElement(type: ts.Type, checker: ts.TypeChecker): boolean {
  if (type.symbol?.name === "Element" || type.symbol?.name === "Node") return true;
  const bases = type.isClassOrInterface() ? checker.getBaseTypes(type) : [];
  return bases.some((base) => isElement(base, checker));
}

function typeArguments(type: ts.Type, scope: Scope): string[] {
  const given = scope.checker.getTypeArguments(type as ts.TypeReference);
  return given.map((one) => written(one, scope));
}

function written(type: ts.Type, scope: Scope): string {
  const inner = { ...scope, depth: scope.depth + 1 };
  const { checker } = scope;
  if (inner.depth > 6) throw new Unwritten("a type that holds itself");
  if (type.flags & (ts.TypeFlags.Any | ts.TypeFlags.Unknown)) {
    if (scope.result) throw new Unwritten("a result typed any or unknown");
    return "Any?";
  }
  if (type.flags & (ts.TypeFlags.Void | ts.TypeFlags.Undefined)) return "void";
  if (type.flags & ts.TypeFlags.Null) return "null";
  for (const [flag, name] of primitives) if (type.flags & flag) return name;
  if (type.flags & ts.TypeFlags.BigIntLike) throw new Unwritten("a bigint");
  if (type.flags & ts.TypeFlags.ESSymbolLike) throw new Unwritten("a symbol");
  if (type.flags & ts.TypeFlags.Never) throw new Unwritten("a type that is never");

  if (type.flags & ts.TypeFlags.TypeParameter) {
    const name = type.symbol.name;
    if (scope.names.has(name)) return name;
    const bound = type.getConstraint() ?? type.getDefault();
    if (bound) return written(bound, inner);
    throw new Unwritten("a type parameter nothing gives");
  }

  if (type.isUnion()) {
    // A parameter offers each member PHP# can write. A result must hold them all.
    const held: string[] = [];
    let left: Unwritten | undefined;
    for (const member of type.types) {
      try {
        held.push(written(member, inner));
      } catch (error) {
        if (scope.result || !(error instanceof Unwritten)) throw error;
        left = error;
      }
    }
    if (left && held.every((one) => one === "null" || one === "void")) throw left;
    const nullable = held.some((one) => one === "null" || one === "void");
    const named = [...new Set(held.filter((one) => one !== "null" && one !== "void"))];
    const bare = named.map((one) => one.replace(/\?$/, ""));
    const joined = [...new Set(bare)].join("|");
    if (named.includes("Any?")) return "Any?";
    if (!nullable && named.every((one) => !one.endsWith("?"))) return joined;
    return bare.length === 1 ? `${joined}?` : `(${joined})?`;
  }

  const symbol = type.symbol ?? type.aliasSymbol;
  if (checker.isArrayType(type)) return `List<${typeArguments(type, inner)[0]}>`;
  if (checker.isTupleType(type)) throw new Unwritten("a tuple");

  if (symbol && fromLibrary(symbol)) {
    const name = symbol.name;
    if (name === "Date") {
      if (scope.result) throw new Unwritten("a JavaScript Date as a result");
      return "Date|Instant";
    }
    if (name === "Promise" || name === "PromiseLike") return written(type_argument(type, scope), inner);
    if (name === "Map" || name === "ReadonlyMap") return `Map<${typeArguments(type, inner).join(", ")}>`;
    if (name === "Set" || name === "ReadonlySet") return `Set<${typeArguments(type, inner)[0]}>`;
    if (name === "ArrayLike" || name === "Iterable") return `List<${typeArguments(type, inner)[0]}>`;
    if (isElement(type, checker)) return "Element";
    if (name !== "__type" && name !== "__object" && name !== "Function") {
      throw new Unwritten(`the browser's own ${name}`);
    }
  }

  const calls = type.getCallSignatures();
  if (calls.length > 0 && type.getProperties().length === 0) {
    if (calls.length > 1) throw new Unwritten("a function value of several forms");
    const call = calls[0];
    const takes = call.getParameters().map((one) =>
      written(checker.getTypeOfSymbol(one), { ...inner, result: false }),
    );
    const gives = written(call.getReturnType(), inner);
    return `Function<${gives}(${takes.join(", ")})>`;
  }

  const element = type.getStringIndexType();
  if (element && type.getProperties().length === 0) return `Map<string, ${written(element, inner)}>`;

  if (type.flags & ts.TypeFlags.Intersection) throw new Unwritten("an intersection");
  if (type.flags & ts.TypeFlags.Conditional) throw new Unwritten("a conditional type");
  if (type.flags & ts.TypeFlags.IndexedAccess) throw new Unwritten("a type looked up in another");
  const named = type.aliasSymbol ?? type.symbol;
  if (!named || named.name.startsWith("__")) throw new Unwritten("an object type with no name");
  const given = type.aliasSymbol
    ? (type.aliasTypeArguments ?? [])
    : checker.getTypeArguments(type as ts.TypeReference);
  const open = given.filter((one) => !("isThisType" in one && one.isThisType));
  if (open.length === 0) return named.name;
  return `${named.name}<${open.map((one) => written(one, inner)).join(", ")}>`;
}

function type_argument(type: ts.Type, scope: Scope): ts.Type {
  return scope.checker.getTypeArguments(type as ts.TypeReference)[0];
}

// One form of a function, as `sharp show` prints it.
function form(name: string, signature: ts.Signature, checker: ts.TypeChecker, held: string[]) {
  const names = new Set(held);
  const generics: string[] = [];
  const same = new Map<string, string>();
  for (const parameter of signature.getTypeParameters() ?? []) {
    const fallback = parameter.getDefault();
    if (fallback && fallback.flags & ts.TypeFlags.TypeParameter) {
      same.set(parameter.symbol.name, fallback.symbol.name);
      continue;
    }
    names.add(parameter.symbol.name);
    generics.push(parameter.symbol.name);
  }
  const scope: Scope = { checker, names, result: false, depth: 0 };
  const takes: string[] = [];
  for (const one of signature.getParameters()) {
    const declared = one.valueDeclaration as ts.ParameterDeclaration | undefined;
    let type = written(checker.getTypeOfSymbol(one), scope);
    // What only `undefined` fits is never passed, and nor is what stands after it.
    if (type === "void") break;
    if (declared?.dotDotDotToken) {
      takes.push(`${type.replace(/^List<(.*)>$/, "$1")} ...${one.name}`);
      continue;
    }
    const optional = declared && (declared.questionToken || declared.initializer);
    if (optional && type !== "Any?" && !type.endsWith("?")) {
      type = type.includes("|") ? `(${type})?` : `${type}?`;
    }
    takes.push(`${type} ${one.name}${optional ? " = null" : ""}`);
  }
  const returned = signature.getReturnType();
  const promised = returned.symbol?.name === "Promise" ? "async " : "";
  let result = written(returned, { ...scope, result: true });
  result = same.get(result) ?? result;
  const mentions = (text: string, name: string) => new RegExp(`\\b${name}\\b`).test(text);
  const given = (name: string) => takes.some((one) => mentions(one, name));
  if (generics.some((one) => mentions(result, one) && !given(one))) {
    throw new Unwritten("a result type that only the app can name");
  }
  const used = generics.filter((one) => given(one));
  const open = used.length > 0 ? `<${used.join(", ")}>` : "";
  return `public static ${promised}${result} ${name}${open}(${takes.join(", ")})`;
}

type Function = { name: string; signatures: readonly ts.Signature[]; held: string[] };

function functions(entry: ts.Symbol, checker: ts.TypeChecker): Function[] {
  const found: Function[] = [];
  const seen = new Set<ts.Symbol>();
  for (const exported of checker.getExportsOfModule(entry)) {
    const symbol =
      exported.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(exported) : exported;
    if (seen.has(symbol)) continue;
    seen.add(symbol);
    if (symbol.flags & ts.SymbolFlags.Class) {
      const instance = checker.getDeclaredTypeOfSymbol(symbol) as ts.InterfaceType;
      const held = (instance.typeParameters ?? []).map((one) => one.symbol.name);
      for (const side of [instance, checker.getTypeOfSymbol(symbol)]) {
        for (const member of side.getProperties()) {
          const hidden = (member.declarations ?? []).some(
            (one) => ts.getCombinedModifierFlags(one) & ts.ModifierFlags.NonPublicAccessibilityModifier,
          );
          const signatures = checker.getTypeOfSymbol(member).getCallSignatures();
          if (hidden || member.name.startsWith("#") || fromLibrary(member)) continue;
          if (member.flags & ts.SymbolFlags.Method && signatures.length > 0) {
            found.push({ name: `${exported.name}.${member.name}`, signatures, held });
          }
        }
      }
    } else if (symbol.flags & ts.SymbolFlags.Value) {
      const signatures = checker.getTypeOfSymbol(symbol).getCallSignatures();
      if (signatures.length > 0) found.push({ name: exported.name, signatures, held: [] });
    }
  }
  return found;
}

const count = process.argv[2] === "--count";
const [folder, ...packages] = process.argv.slice(count ? 3 : 2);
const from = path.resolve(folder, "entry.ts");
const options: ts.CompilerOptions = {
  target: ts.ScriptTarget.ESNext,
  module: ts.ModuleKind.ESNext,
  moduleResolution: ts.ModuleResolutionKind.Bundler,
  strict: true,
  lib: ["lib.esnext.d.ts", "lib.dom.d.ts"],
  types: [],
};
const entries = packages.map((name) => {
  const resolved = ts.resolveModuleName(name, from, options, ts.sys).resolvedModule;
  return { name, file: resolved?.extension === ".js" ? undefined : resolved?.resolvedFileName };
});
const program = ts.createProgram(entries.flatMap((one) => one.file ?? []), options);
const checker = program.getTypeChecker();
const reasons = new Map<string, number>();
let total = 0;
let counted = 0;

for (const { name, file } of entries) {
  const source = file ? program.getSourceFile(file) : undefined;
  const entry = source && checker.getSymbolAtLocation(source);
  const found = entry ? functions(entry, checker) : [];
  let whole = 0;
  for (const one of found) {
    total += 1;
    try {
      const forms = one.signatures.map((signature) =>
        form(one.name, signature, checker, one.held),
      );
      whole += 1;
      if (!count) console.log([...new Set(forms)].join("\n"));
    } catch (error) {
      if (!(error instanceof Unwritten)) throw error;
      reasons.set(error.message, (reasons.get(error.message) ?? 0) + 1);
      if (!count) console.log(`// ${one.name}: ${error.message}`);
    }
  }
  counted += whole;
  if (count) console.log(`${name}: ${whole} of ${found.length}${file ? "" : " (no types)"}`);
}

if (count) {
  console.log(`\n${counted} of ${total} functions need no type named.`);
  const ordered = [...reasons].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  for (const [reason, many] of ordered) console.log(`${many} ${reason}`);
}
