# A developer can highlight PHP# anywhere, from the grammar PHP# publishes

The thread is #th_vl4kk4334t6s.

## Problem

PHP# publishes nothing that says what its words are. An editor or a web app shows its code as plain text, or as C# with PHP#'s own words, such as `law`, `when` and `emit`, unmarked. The language owner asked in #th_3ldhhsuwrfz6-31bdpj for PHP# colors in the Board's web app, and for consumers to be able to write highlighters.

The command that shows a file's tokens is broken for PHP#. Run on 0.24.114, `sharp debug cst --tokens` reads a `.sharp` file as PHP, and answers one token that holds the whole file. Its JSON gives a token's text as a list of byte numbers.

## Modules

- `sharp/mago`: Module.md gains the grammar as an entry point.
  - Capabilities: "A PHP# developer can see a file's syntax tree" works for its tokens again. One line is new, below.
  - Depends on: no change.

Overlaps: none. The web app draws the colors. PHP# owns the grammar.

## Capability changes

In `sharp/mago/Capabilities.md`, under Inspect:

```diff
+ - A developer can highlight PHP# code in any editor or web app that reads a TextMate grammar.
+ - A developer can write a highlighter of their own from a file's tokens.
```

## UX changes

A web app that uses Shiki colors PHP# with the published file:

```js
import grammar from './sharp.tmLanguage.json' with { type: 'json' };
const highlighter = await createHighlighter({ langs: [grammar], themes: ['github-dark'] });
highlighter.codeToHtml(code, { lang: 'sharp', theme: 'github-dark' });
```

VS Code, Sublime Text, JetBrains editors and GitHub read the same format. For any other kind of highlighter, the tokens:

```text
$ sharp debug cst --tokens --json app/Cents.sharp
[{ "kind": "Namespace", "value": "namespace", "start": 0, "end": 9 }, …]
```

In `sharp/mago/UX.md`, beside the syntax tree:

```diff
+ Sees: `sharp debug cst --tokens app/Commands.sharp` prints each token with its place, and exits 0.
```

## Precedent

C#'s `dotnet/csharp-tmLanguage`: one TextMate grammar the language's owner publishes with each release, which its editors and web highlighters read. One deviation: the grammar lives in PHP#'s own repository and is tested against its parser, so a new word and its color land together.

## Architecture

```text
sharp/grammar/
├── sharp.tmLanguage.json   new: the grammar, scope `source.sharp`, name `sharp`, file type `sharp`
├── README.md               new: use it in Shiki and in VS Code, its scopes, and writing your own
└── check.mjs               new: runs it over every spec example beside the syntax tree
sharp/mago/src/commands/cst.rs          edit: `--tokens` reads a `.sharp` file as PHP#
.github/workflows/sharp.yml             edit: runs check.mjs
.github/workflows/release.yml           edit: attaches the grammar to each release
```

**The grammar names each scope as C#'s does,** `keyword.control`, `storage.modifier`, `entity.name.type`, `string.template`, so every theme already has a color for it.

**The parser stays the one judge of what a word is.** `law`, `when`, `with`, `get` and `init` are keywords in one place and names in another, so a list of words can't be compared. `check.mjs` reads each spec example's syntax tree from `sharp debug cst --json`, and the grammar's scopes from `vscode-textmate`, the engine VS Code and Shiki use. For each keyword, name, string, comment and number in the tree, the grammar's scope is of the same kind. A new keyword with no color fails the check by its name and example.

**Left out:** a VS Code extension. Nobody asked for one, and the grammar is the part it would hold.

Rejected:

- **A grammar generated from the lexer's list.** The list holds the 54 reserved words, and none of the words that are keywords only in their place.
- **A tree-sitter grammar.** It is a second parser of the whole language, and Shiki and VS Code don't read it.

## Verification

- `node sharp/grammar/check.mjs <sharp>`: every example of docs/spec.md, with the count of words compared of each kind. Taking `law` out of the grammar fails it.
- `cargo test -p mago cst`: `--tokens --json` of a `.sharp` file with a comment, a template and a number gives each token's kind, text and place. It fails today.

## Done when

On the published release:

1. Shiki, given the release's `sharp.tmLanguage.json`, colors a file with a law, a template string and a comment. The page is attached as a screenshot.
2. VS Code, given the same file, colors the same words.
3. `check.mjs` passes on every spec example.
4. `sharp debug cst --tokens` prints the tokens of a `.sharp` file, and `--json` gives each one's text.
5. The grammar is one of the release's files, and the Board's web app can read it from its release URL.
6. A `feat:` commit with its changelog.
