# First-party allowlist SVG sanitizer in Sharp.Media.Svg

## Request

> 1 is fine. Do that on boxy & then run a review of everything vs spec
> (Architect, 01-01)

Add first-party `Sharp.Media.Svg` implementing a strict XML-tree allowlist SVG sanitizer (`Svg.sanitize`) backed by `roxmltree` in the native runtime (DOMPurify / Rust `ammonia` precedent, never regex stripping).

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.

## Problem

PHP# has no SVG sanitizer, forcing apps accepting user-uploaded icons or logos to depend on PHP's `enshrined/svg-sanitize` or risk XSS and XXE attacks.

## Why

Apps sanitize untrusted SVG uploads natively with a strict XML-tree allowlist that blocks `<script>`, `<foreignObject>`, `on*` event handlers, `javascript:`/`data:` URIs, XXE/DTD entity expansion, and unsafe CSS expressions.

## Goal

Provide one safe, pure, allowlist-based SVG sanitizer in `Sharp.Media.Svg`.

## Current state

No `Sharp.Media.Svg` module exists in stdlib.

## Root cause

SVG sanitization was previously delegated to Composer packages (`enshrined/svg-sanitize`).

## Solution

Add `Sharp.Media.Svg` (copying DOMPurify / Rust `ammonia` strict allowlist model) backed by `roxmltree` in `sharp/runtime`:
- `Svg.sanitize(string input, SvgSanitizeOptions? options) -> Result<string, SvgError>` (`uses none`).
- Parses the document strictly as XML with `roxmltree` (rejecting DTD/entity expansion and malformed XML with `SvgError.InvalidXml` / `SvgError.DisallowedDtd`), traverses the tree, and serializes only allowlisted SVG elements and attributes.
- Unconditionally strips `<script>`, `<foreignObject>`, `<iframe>`, `<object>`, `<embed>`, `<use>` external `href`s (allowing only same-document `#id` fragments), all `on*` event attributes, unsafe URI schemes (`javascript:`, `vbscript:`, non-image `data:`), and CSS `url(...)`/`expression(...)` in `style` attributes.

## Ways

| Requirement / Capability | CURRENT | Native `roxmltree` allowlist `Sharp.Media.Svg` (picked) | Regex stripping | Composer `svg-sanitize` |
|---|---|---|---|---|
| Native speed, zero PHP engine | no | yes | yes | no |
| Immune to parser-differential / nested-tag XSS & XXE | no | yes | no | partial |
| Zero external binaries or PHP DOMDocument | no | yes | yes | no |

## User's perspective

Developers call `Svg.sanitize(uploadedSvg)` and receive clean, safe SVG markup or a typed `SvgError`.

## UX

```sharp
const safe = Svg.sanitize(rawUpload);
```

No `UX.md` changes.

## Architecture

```text
Sharp.Media.Svg -> native intrinsic in sharp/runtime -> roxmltree XML parser -> strict element/attribute/URI allowlist serializer
```

### Architect's five questions

1. **One Precedent:** Yes. DOMPurify / Rust `ammonia` strict allowlist serializer (parse tree, emit allowlist only).
2. **Module Precedent holds:** Yes. Fits `Sharp.Media` beside `Sharp.Media.Image`.
3. **First principles:** Sanitization is a pure XML tree-to-tree allowlist filter (`uses none`) that rejects DTDs/XXE before walking nodes.
4. **Architecture support:** Yes. `roxmltree` is a tiny, zero-unsafe pure-Rust XML parser linking directly into `sharp/runtime`.
5. **Simple, consistent API:** One pure static method (`Svg.sanitize`) returning `Result<string, SvgError>`.

### Breadboard

none

## Sharp.Media.Svg, `sharp/composer/library/Sharp/Media/Svg`

### Capabilities

```diff
+ # Capabilities
+ - A PHP# developer can sanitize untrusted SVG markup through a strict XML-tree allowlist (`Svg.sanitize`) blocking XSS, event handlers, unsafe URIs, and XXE.
```

### Precedent

- DOMPurify / Rust `ammonia` strict allowlist model.

### API

```diff
+ - `Svg.sanitize(input, options?) -> Result<string, SvgError>` (`uses none`)
+ - `SvgSanitizeOptions`, `SvgError` (`InvalidXml`, `DisallowedDtd`, `NotSvgRoot`)
```

### Depends on

`sharp/runtime` (`roxmltree`).

## Related work

- Decisions: none.
- Designs: none.
- Other projects: none.

## Overlaps

none.

## Verification

1. OWASP / DOMPurify SVG XSS test vectors (`<script>`, `<foreignObject>`, `onload`/`onerror`, `xlink:href="javascript:..."`, `animate attributeName="href"`, CSS `url()`, DTD/XXE entity bombs, nested malformed tags) are all stripped or rejected.
2. Valid multi-path SVG icons with `<defs>`, `<linearGradient>`, `<clipPath>`, and local `#id` `<use>` references sanitize cleanly and remain visually identical.

## Done when

OWASP/DOMPurify XSS vectors, XXE tests, and valid-SVG preservation tests pass natively in `sharp test`.

## Revisions

- 1: Initial design for Workstream 1 native stdlib build.
