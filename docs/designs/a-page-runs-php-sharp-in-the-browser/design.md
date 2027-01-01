# PHP#'s frontend framework: server pages and SPA pages in one SvelteKit model, compiled to WebAssembly

## Request
> I want to write full stack apps on php# end to end, natively
(2025-12-24)
> We want ONE congruent & coherent design that has FULL capabilities. server both a blazor-style server side rendered work AND svelte-style SPA stuff. Make sure we're not duplicating everything, and that all attributes make sense
(2025-12-25)
> what do we make implicit & what do we make explicit?
(2025-12-25)
> I want this to be ABSURDLY fast too btw. No compromises.
(2025-12-25)
> formal screen verification sounds fantastic for our own UI framework; see how it matches & how we can do that in your proposal
(2025-12-25)
> Split the server work in a different task. Review it vs its SYSTEM precedent (& if it's good) and make sure it's clean. Keep this proposal focused on the frontend (it can depend on the other one)
(2025-12-25)

- Server routing, typed handlers, REST, gRPC, GraphQL, OpenAPI, MCP, and streams are split out into the already-approved server design. This design covers the frontend alone and calls those mapped server handlers.
- Browser WebAssembly compilation (`wasm32-unknown-unknown`, `lldWasm`, zero-OS runtime) stands in `docs/designs/compile-php-sharp-to-webassembly/design.md`.

## Related requests
- "reimplementing shadcn sounds like a pain" (2025-12-24): `prototype/components.md` lists all 59 shadcn/ui components copied into `app/Components/` via `sharp add component`.

## Problem
A PHP# view renders finished HTML on the server, and `@onclick` or `@bind` is a compile error. Developers write untyped JavaScript beside PHP# for interactive UI, losing compile-time checks between client state and server handlers, SPA navigation, and automated responsive-layout verification.

## Why
One compiler checks both sides, compiles interactive pages to WebAssembly (`app.wasm` + per-page `<page>.wasm`), keeps non-interactive pages zero-JS HTML, beats Svelte on download size and DOM update speed, and proves responsive layouts fit every screen width in `sharp test`.

## Goal
"PHP# compiles to WebAssembly and supports React packages"

## Current state
A PHP# route renders static HTML on the server; every link and form performs a full page reload, and there is no client reactivity, Tailwind integration, shadcn component command, or browser layout verification.

## Root cause
Views compile only to server-side HTML strings with no browser WebAssembly compilation target, no reactive DOM compiler, and no browser test harness.

## Solution
Copy SvelteKit + Svelte's fine-grained reactive model compiled to WebAssembly (with Blazor's view syntax and explicit `@rendermode InteractiveWebAssembly` opt-in), calling typed server methods mapped by the approved server design:

1. **Explicit browser opt-in (`docs/decisions/110-a-page-says-it-runs-in-the-browser.md`):**
   - Plain pages render HTML on the server and ship zero JavaScript.
   - A page with `@rendermode InteractiveWebAssembly` on line 1 renders initial HTML on the server, then hydrates in the browser (`app.wasm` shared runtime + `<page>.wasm` per-page module + generated `page.js`).
   - Using `@on...`, `@bind`, `@attach`, or a streaming `@await` without `@rendermode InteractiveWebAssembly` stops the build with the exact line to add; adding the directive without any interactive feature stops the build telling the developer to remove it.
2. **Effect-checked client/server boundary & payload pruning:**
   - Only `Clock`, `Random`, and `Console` effects run in the browser; calling a server-only effect (`Database`, `Files`, secrets) inside a browser page stops the build unless it calls a server method mapped in `Routes` (which compiles to a typed RPC request).
   - Initial page payloads include only the fields the view actually reads.
3. **Fine-grained Svelte reactivity & SPA navigation:**
   - `@onclick`, `@bind`, `@attach` (for JS/npm widgets), `@key`, and `@attributes`.
   - The compiler tracks which expressions read each field and updates only affected DOM nodes when a handler finishes or awaits.
   - Client-side link navigation keeps layout frames and open inputs intact; live reload preserves typed state; optimistic updates roll back cleanly if a server call fails.
4. **Styling & components (`prototype/components.md`):**
   - `app/Web.css` compiles via pinned Tailwind (`sharp.lock`).
   - `sharp add component <name>` copies shadcn/ui components into `app/Components/`; `sharp add icon <name>` copies Lucide icons into `app/Components/Icons/`.
5. **Browser testing & formal layout verification (`prototype/layout.md`):**
   - `TestBrowser` clicks, types, and navigates in pinned headless Chrome.
   - `page.fits()` proves a page fits every width, failing with the exact pixel range and screenshot when an element overflows.

## Ways
| Requirement | CURRENT | SvelteKit + Wasm + explicit `@rendermode` (Picked) | Implicit JS auto-bundling | Server-only HTML + HTMX |
| --- | --- | --- | --- | --- |
| Zero JS on static pages + explicit browser opt-in | yes | yes | no | yes |
| Full SPA interactivity & fine-grained reactivity in PHP# | no | yes | yes | no |
| Effect-checked client/server boundary at compile time | no | yes | no | no |
| Beats Svelte on download (<=30 KB) and updates (<=1.1 ms) | no | yes | no | no |
| Formal layout verification (`page.fits()`) | no | yes | yes | no |

## User's perspective
Developers write static and interactive SPA pages in one PHP# view model, add Tailwind and shadcn components with one command, test interactions and responsive layout bounds in `sharp test`, and write zero JavaScript. Static pages stay zero-JS HTML.

## UX
Walkthrough from `prototype/app.md`:
1. Adding `@bind=@this.text` without `@rendermode InteractiveWebAssembly` stops the build with the exact line to add.
2. Typing in the search input keeps old rows visible until new results arrive from the mapped server method.
3. Clicking "Mark as paid" updates optimistically and rolls back if the server refuses.
4. Navigating to another page preserves the layout frame with no full reload.
5. `page.fits()` catches overflowing elements with exact pixel range (e.g. 640 to 702 px) and a screenshot.

## Architecture
Before: `Route -> View.render() -> static HTML -> browser`
After:
```
View (.sharp) -> sharp compiler
  |-> Server native binary: initial SSR HTML + typed Routes (from approved server design)
  +-> Browser (only for @rendermode InteractiveWebAssembly pages):
        app.wasm     (shared Wasm runtime + shared components, built via compile-php-sharp-to-webassembly)
        <page>.wasm  (per-page compiled views + fine-grained DOM updates)
        page.js      (generated DOM bridge, SPA router, typed RPC client)
        Web.css      (Tailwind output)
```

Five architecture questions:
1. Precedent: SvelteKit + Svelte fine-grained reactivity whole for pages/compilation, shadcn/ui for components; server protocols live in the separate approved server design.
2. Module precedents hold (`sharp/mago` and `sharp/runtime`).
3. First principles: one view syntax, explicit browser boundary checked by effects, fine-grained DOM updates without a virtual DOM, and zero JS for static pages.
4. Current architecture supports this on top of `docs/designs/compile-php-sharp-to-webassembly/design.md` and the approved server design.
5. One explicit directive (`@rendermode InteractiveWebAssembly`), one component command (`sharp add component`), one layout check (`page.fits()`).

Decision added:
- `docs/decisions/110-a-page-says-it-runs-in-the-browser.md`: A page runs in the browser only when its first line is `@rendermode InteractiveWebAssembly`.

### Breadboard
none

## sharp-runtime, `sharp/runtime`
### Capabilities
```diff
 - None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.
```

### Precedent
- The values and the library linked into each program: Swift's runtime.
- PHP's functions: PHP's own. A function PHP answers from a C library calls that library, and any other is PHP's algorithm in Rust.
- `normalizer_normalize`, which PHP answers from ICU: the `unicode-normalization` crate, since ICU is C++ that no static native program links.
- Deviations: none.

### API
```diff
 - PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `password`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `ini_file`, `memory`, `version`, `scan`, `signal`, `socket`, `syslog`, `iconv`, `idn`, `grapheme` and `array`.
 - PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
 - The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object, and `shared` the value that variables hold together, as PHP's reference.
 - What compiled code and interpreted code find each other by: `names` declares a function, a class and its methods, and calls one by its name.
 - The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
 - What a native test program says to `sharp test`, in `tests`: the tests of its share, then what each one threw.
 - The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `first_process` runs every server's first process, which starts each worker and serves nothing, and `run_replaceable` serves an app from such a worker, so the app's file can be replaced, and a full cache moves the app to a new worker, while it serves.
 - A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.
+- Browser `wasm32-unknown-unknown` DOM bridge imports (`sharp_dom_*`, `sharp_rpc_*`) built on `docs/designs/compile-php-sharp-to-webassembly/design.md`.
```

### Depends on
- `docs/designs/compile-php-sharp-to-webassembly/design.md` (`wasm32-unknown-unknown` compiler target + runtime slice).
- Approved server design (`Routes` typed handlers).
- Pinned Tailwind binary and headless Chrome for `TestBrowser` / `page.fits()`.

## Related work
Decisions: `056-modules.md`, `106-the-browser-runs-webassembly.md`, `110-a-page-says-it-runs-in-the-browser.md`.
Designs: `docs/designs/compile-php-sharp-to-webassembly/design.md` (first buildable step, already in build), approved server design (REST/gRPC/GraphQL/MCP/streams).
Other projects: none.

## Overlaps
none

## Verification
- View examples run identically in headless Chrome, Firefox, and Safari.
- `benchmark/browser.php` beats Svelte: download <= 30 KB, dialog <= 1.1 ms, search key <= 6 ms over 100,000 orders, public benchmark <= 1.18, and <= 1 KB extra download in a 200-page app vs a 1-page app.
- Missing `@rendermode InteractiveWebAssembly` and server-only effect calls inside browser pages fail at build time with exact errors.
- `page.fits()` detects overflowing elements within 5 s for a 1,000-element page.

## Done when
- `prototype/app.md` builds and passes `sharp test` (sign-in page ships zero JS; interactive pages hydrate and navigate without reload).
- `benchmark/browser.php` beats Svelte on all four bars.
- `sharp add component` / `sharp add icon` and `page.fits()` pass end-to-end tests.

## Revisions
- rev 14: Split all server routing/protocol work out (now owned by the approved server design); link `compile-php-sharp-to-webassembly/design.md` as the first buildable step; keep this design 100% focused on the SvelteKit-precedent WebAssembly frontend framework.
- rev 13: Combined frontend and server proposal (split requested on 12-25).
