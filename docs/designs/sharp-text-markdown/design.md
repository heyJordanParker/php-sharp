# First-party CommonMark and GFM Markdown in Sharp.Text.Markdown

## Request

> 1 is fine. Do that on boxy & then run a review of everything vs spec
> (Architect, 01-01)

Add first-party `Sharp.Text.Markdown` backed by `pulldown-cmark` in the native runtime for fast, safe CommonMark + GFM HTML and plain-text rendering (`allowRawHtml: false` by default).

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.

## Problem

`Sharp.Text.Html` exists for escaping, but PHP# has no Markdown parser or renderer, forcing apps to depend on PHP's `league/commonmark`.

## Why

Apps render user-authored Markdown (docs, comments, emails, changelogs) at native Rust speed with safe defaults (stripping raw HTML and `javascript:` links unless explicitly allowed) and full CommonMark + GFM conformance.

## Goal

Provide one fast, spec-compliant, safe-by-default Markdown module in `Sharp.Text.Markdown`.

## Current state

No `Sharp.Text.Markdown` module exists in stdlib.

## Root cause

Markdown rendering was previously delegated to Composer packages (`league/commonmark`).

## Solution

Add `Sharp.Text.Markdown` (copying Rust `pulldown-cmark`) backed by `pulldown-cmark` in `sharp/runtime`:
- `Markdown.toHtml(string markdown, MarkdownOptions? options) -> string` (CommonMark + GFM tables, strikethrough, task lists, autolinks).
- `Markdown.toPlainText(string markdown) -> string` (strips formatting cleanly for search indexing, previews, and plain-text emails).
- Safe-by-default `MarkdownOptions`: `allowRawHtml: false` (strips raw HTML tags), `allowUnsafeLinks: false` (blocks `javascript:`, `vbscript:`, `data:` URIs), `tables: true`, `strikethrough: true`, `taskLists: true`, `autolinks: true`.

## Ways

| Requirement / Capability | CURRENT | Native `Sharp.Text.Markdown` (`pulldown-cmark`, picked) | Composer `league/commonmark` |
|---|---|---|---|
| Native speed, zero PHP engine | no | yes | no |
| CommonMark + GFM tables, task lists, strikethrough, autolinks | no | yes | yes |
| Safe by default (`allowRawHtml: false`, blocks `javascript:` URIs) | no | yes | requires manual config |

## User's perspective

Developers call `Markdown.toHtml(input)` or `Markdown.toPlainText(input)` with safe XSS defaults out of the box.

## UX

```sharp
const html = Markdown.toHtml(post.body);
const summary = Markdown.toPlainText(post.body);
```

No `UX.md` changes.

## Architecture

```text
Sharp.Text.Markdown -> native intrinsic in sharp/runtime -> pulldown-cmark (CommonMark + GFM + URL/HTML filter)
```

### Architect's five questions

1. **One Precedent:** Yes. Rust `pulldown-cmark` (CommonMark + GFM event stream + HTML rendering).
2. **Module Precedent holds:** Yes. Fits `Sharp.Text` beside `Sharp.Text.Html`.
3. **First principles:** Markdown rendering is a pure function of `(source, options) -> html | plainText` with zero side effects (`uses none`).
4. **Architecture support:** Yes. `pulldown-cmark` is a zero-unsafe pure-Rust crate linking directly into `sharp/runtime`.
5. **Simple, consistent API:** Two pure static methods (`Markdown.toHtml`, `Markdown.toPlainText`) and one options struct (`MarkdownOptions`).

### Breadboard

none

## Sharp.Text.Markdown, `sharp/composer/library/Sharp/Text/Markdown`

### Capabilities

```diff
+ # Capabilities
+ - A PHP# developer can render CommonMark + GFM Markdown (tables, strikethrough, task lists, autolinks) to safe HTML or plain text natively.
```

### Precedent

- Rust `pulldown-cmark`.

### API

```diff
+ - `Markdown.toHtml(text, options?) -> string` (`uses none`)
+ - `Markdown.toPlainText(text) -> string` (`uses none`)
+ - `MarkdownOptions` (`allowRawHtml`, `allowUnsafeLinks`, `tables`, `strikethrough`, `taskLists`, `autolinks`)
```

### Depends on

`sharp/runtime` (`pulldown-cmark`).

## Related work

- Decisions: none.
- Designs: none.
- Other projects: none.

## Overlaps

none.

## Verification

1. CommonMark + GFM conformance tests (headings, lists, fenced code blocks, tables, strikethrough, task lists, autolinks) pass natively.
2. Security tests verify `<script>alert(1)</script>`, `<img onerror=...>`, and `[click](javascript:alert(1))` are stripped/neutralized with default options.
3. `Markdown.toPlainText` strips syntax cleanly without leaving raw HTML entities or broken whitespace.

## Done when

CommonMark/GFM conformance tests, XSS safety tests, and plain-text tests pass natively in `sharp test`.

## Revisions

- 1: Initial design for Workstream 1 native stdlib build.
