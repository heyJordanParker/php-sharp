# The PHP# grammar

`sharp.tmLanguage.json` is PHP#'s TextMate grammar. Its scope is `source.sharp`, its name `sharp` and its file type `sharp`. Each release carries it, and the newest one is at `https://github.com/heyJordanParker/php-sharp/releases/latest/download/sharp.tmLanguage.json`.

## Shiki

```js
import { createHighlighter } from 'shiki';
import grammar from './sharp.tmLanguage.json' with { type: 'json' };

const highlighter = await createHighlighter({ langs: [grammar], themes: ['github-dark'] });
highlighter.codeToHtml(code, { lang: 'sharp', theme: 'github-dark' });
```

## VS Code

A folder with `sharp.tmLanguage.json` and this `package.json` is an extension:

```json
{ "name": "sharp", "version": "1.0.0", "engines": { "vscode": "^1.80.0" },
  "contributes": {
    "languages": [{ "id": "sharp", "extensions": [".sharp"] }],
    "grammars": [{ "language": "sharp", "scopeName": "source.sharp", "path": "./sharp.tmLanguage.json" }] } }
```

`code --extensionDevelopmentPath=<the folder>` starts VS Code with it.

## Any other highlighter

`sharp debug cst app/Money.sharp --tokens --json` gives each word of a file with what the parser reads it as:

```json
[{ "type": "keyword", "text": "law", "start": 121, "end": 124 }]
```

## Checking it

`node sharp/grammar/check.mjs <sharp>`, after `npm ci` in `sharp/grammar`, colors every example of `docs/spec.md` and compares each word with what `<sharp>` reads it as.
