# A developer can color PHP# code with the grammar PHP# publishes

The thread is #th_vl4kk4334t6s.

## Problem

PHP# publishes nothing that says what its words are. A web app shows its code as plain text, or as C# with PHP#'s own words, such as `law`, `when` and `emit`, unmarked. The language owner asked in #th_3ldhhsuwrfz6-31bdpj for PHP# colors in the Board's web app, and for consumers to be able to write highlighters.

The one command that could help is broken for PHP#. Run on 0.24.114, `sharp debug cst --tokens` reads a `.sharp` file as PHP, and answers one token that holds the whole file. Its JSON gives a token's text as a list of byte numbers.

## sharp/grammar

A new Module, with its four files.

### Capabilities

```diff
+ - A developer can color PHP# code in any highlighter that loads a TextMate grammar.
```

### Precedent

C#'s `dotnet/csharp-tmLanguage`: one TextMate grammar the language's owner writes, tests and publishes, and its editors and web highlighters load. One deviation: it lives in the language's repository, so a new word and its color land together.

### API changes

```diff
+ - sharp.tmLanguage.json, the grammar: scope `source.sharp`, name `sharp`, file type `sharp`. Each release carries it.
```

### Depends on

- `sharp/mago`, whose tokens it is checked against.

## sharp/mago

### Capabilities

Its Inspect group:

```diff
  - A PHP# developer can see a file's syntax tree.
+ - A developer can write a highlighter from what each word of a file is.
  - A PHP# developer can see a file's outline.
```

### Precedent

```diff
+ - What each word is: the semantic token types of the Language Server Protocol.
```

### API changes

`sharp debug cst --tokens --json` gives each token's type, text and place. No other command or file reads its present form.

### Depends on

no change.

## Overlaps

none. The parser alone decides what a word is. The grammar repeats it for tools that can't run the parser, and the check below holds the two together. The Board's web app draws the colors, in #th_cg5xhrbnojoz.

## UX changes

A web app loads the published file. With Shiki:

```js
const highlighter = await createHighlighter({ langs: [grammar], themes: ['github-dark'] });
highlighter.codeToHtml(code, { lang: 'sharp', theme: 'github-dark' });
```

A VS Code extension is that file and this one, which the grammar's README.md shows:

```json
{ "name": "sharp", "version": "1.0.0", "engines": { "vscode": "^1.80.0" },
  "contributes": {
    "languages": [{ "id": "sharp", "extensions": [".sharp"] }],
    "grammars": [{ "language": "sharp", "scopeName": "source.sharp", "path": "./sharp.tmLanguage.json" }] } }
```

A highlighter of any other kind is written from the words themselves:

```diff title="sharp/mago/UX.md, See a syntax tree"
+ Sees: with `--tokens`, each word with what it is, as `keyword law`, `type Cents` and `string "a"`, and exits 0.
```

```json
[{ "type": "keyword", "text": "law", "start": 121, "end": 124 }]
```

## Architecture

```text
sharp/grammar/
├── Module.md, Capabilities.md, Precedent.md, README.md   new
├── sharp.tmLanguage.json                                 new: the grammar
├── check.mjs                                             new: the grammar beside the parser, over the spec
└── package.json, package-lock.json                       new: vscode-textmate 9.4.1, vscode-oniguruma 2.0.1
sharp/mago/src/commands/cst.rs     edit: `--tokens` of a `.sharp` file
.github/workflows/sharp.yml        edit: `npm ci`, then check.mjs
.github/workflows/release.yml      edit: the grammar beside the archives
```

**The tokens come from the syntax tree.** `law`, `when`, `with`, `get` and `init` are keywords in one place and names in another, and the lexer can't tell which. The tree can. On 0.24.114 it holds `law`, `when` and `with` under fields of their own. It holds an accessor's `get`, `set`, `init`, `willSet` and `didSet` as the accessor's name, where the language takes those five words and no other. So a word is a `keyword` when its field holds a keyword, or when it names an accessor, and a property called `get` stays a `property`. Every other word gets the type its place gives it: `keyword`, `type`, `method`, `property`, `variable`, `string`, `number`, `comment` or `operator`.

**The grammar is checked against those tokens.** `check.mjs` colors every example of docs/spec.md with `vscode-textmate`, the engine VS Code runs, and compares each keyword, type, string, number and comment with `--tokens --json`. A new word with no color fails the check, which names the word and the example.

**Scopes are C#'s,** as `keyword.control`, `storage.modifier`, `entity.name.type` and `string.interpolated`, so every theme has a color for them.

Rejected:

- **A grammar generated from the lexer's list.** It holds the 54 reserved words, and none that is a keyword only in its place.
- **A tree-sitter grammar.** It is a second parser of the whole language.

## Verification

- `node sharp/grammar/check.mjs <sharp>`: every spec example, with the count of words compared of each type. With `law` taken out of the grammar it fails.
- `cargo test -p mago cst`: the tokens of a `.sharp` file where `when`, `get` and `init` are each a keyword once and a name once, with a comment, a template and a number. It fails today.

## Done when

Before the push to `master`, on the files its CI run built:

1. Shiki, given the built `sharp.tmLanguage.json`, colors a file with a law, a template string and a comment. The page is posted.
2. VS Code, started with the two-file extension above, colors the same words. The window is posted.
3. `check.mjs` passes on every spec example.
4. `sharp debug cst --tokens` prints each word of a `.sharp` file with what it is, and `--json` gives its text.
5. The release's list of assets names `sharp.tmLanguage.json`.
6. A `feat:` commit with its changelog.
