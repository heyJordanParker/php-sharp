# PHP#'s frontend framework: SvelteKit-inspired `@client` islands and explicit Wasm signals

## Request
> I want to write full stack apps on php# end to end, natively
(2025-12-24)
> I want this to be ABSURDLY fast too btw. No compromises. (sveltekit is excellent as precedent here, I like it)
(2025-12-25)
> Split the server work in a different task. Keep this proposal focused on the frontend (it can depend on the other one)
(2025-12-25)
> shape the architecture & design it based on all discussions & then present it to me & /show-me the details so I can approve. For any specimen changes, include examples & how our SYSTEM precedent does it and how C#, rust, and typescript do it. /shift-left before everything & make sure the fundamental shapes are correct.
(2027-01-01)

Full `/shift-left` fit check: `docs/designs/a-page-runs-php-sharp-in-the-browser/shaping.md`.
5-language specimen comparison: `docs/designs/a-page-runs-php-sharp-in-the-browser/examples.md`.
WebAssembly compiler target: `docs/designs/compile-php-sharp-to-webassembly/design.md`.

## Related requests
- "reimplementing shadcn sounds like a pain" (2025-12-24): ~12 thin native primitives + real npm/React/Svelte/shadcn packages instead of hand-porting 59 ARIA widgets.
- Formal UI verification is tracked in its own thread (never reduced to a width sweep like `page.fits()`, which was explicitly rejected on 12-26).

## Problem
`.sharphtml` views render static HTML only (`@onclick` is a compile error). Rev 13 stitched Blazor syntax with Svelte implicit reactivity, which breaks in compiled Wasm (no JS `Proxy` for nested/shared mutations), hydrates static layouts via page-only `@rendermode`, and proposed hand-porting 59 shadcn widgets.

## Why
Explicit `@client` islands + explicit `State<T>`/`Computed<T>` Wasm signals give one clean SvelteKit-inspired model with 0 B JS on static pages, zero VDOM diffing, zero JS-Proxy gaps, effect-checked RPC safety, and real npm/shadcn interop.

## Goal
"PHP# compiles to WebAssembly and supports React packages"

## Current state
`.sharphtml` views (`docs/spec.md` Section 33) compile to `Sharp.Text.Component` (`Html render()`) for static server HTML only.

## Root cause
Views have no browser Wasm target, no explicit signal primitive for compiled Wasm, no island hydration boundary, and no browser test harness.

## Solution
Adopt SvelteKit + Svelte 5's fine-grained reactive model compiled to WebAssembly via explicit `@client` islands and `State<T>`/`Computed<T>` signals:

1. **Explicit `@client` on any interactive component OR page:** plain views stay 0 B JS/Wasm HTML; `@client` on a component hydrates only that island (`app.wasm` + `<unit>.wasm` + `page.js`); `@client` on a page/layout gives full SPA interactivity with a ~1.5 KB client router. Missing or unused `@client` is a compile error.
2. **Explicit `State<T>` / `Computed<T>` signals:** integer signal handles in Wasm linear memory (`State.of(v)`, `.value`, `.update(fn)`). Reading `.value` subscribes the exact DOM node; mutating patches only subscribed DOM slots (zero VDOM, zero JS `Proxy`, works across value-type `List<T>`, helpers, and shared `scoped` services).
3. **Minimal `.sharphtml` syntax (in `examples.md`):** `@client`, `@on*`, `@bind`, `@key`, `@attributes`, `@attach` (DOM mount + cleanup for npm widgets), and `@await (let x = ...)` with required `loading { }` / `catch { }` and optimistic rollback.
4. **Effect-checked boundary & payload pruning:** browser code allows only `Clock`, `Random`, `Console`; `Database`/`Files`/secrets fail at compile time unless calling a mapped route from the approved server design. Initial SSR payloads prune unread fields.
5. **Tailwind + ~12 native primitives + real npm/shadcn:** pinned Tailwind (`app/Web.css`), ~12 thin `.sharphtml` primitives (`Button`, `Input`, `Label`, `Badge`, `Card`, `Table`, `Field`, `Skeleton`, native `<dialog>`/`popover`), and real React/Svelte/shadcn packages via `@attach` and the npm-package thread.
6. **Testing:** `TestBrowser` in pinned headless Chrome for real click/form/navigation tests. (Formal UI verification stays in its own dedicated thread, not reduced to a width sweep.)

## Ways
| Requirement | CURRENT | Rev 13 Hybrid | Blazor 10 | SvelteKit + Signals + `@client` |
| --- | --- | --- | --- | --- |
| Clean SvelteKit/Svelte 5 precedent | no | no | no | yes |
| Zero-JS static + component-level islands | no | no | yes | yes |
| Proxy-free fine-grained Wasm reactivity | no | no | no | yes |
| Effect-checked client/server boundary | no | yes | yes | yes |
| Avoids hand-porting 59 ARIA widgets | yes | no | yes | yes |

## User's perspective
Static and interactive SPA pages share one `.sharphtml` model, `@client` marks interactive islands/pages, `State<T>` drives direct DOM updates without VDOM or JS Proxies, Tailwind styles pages, complex widgets come from real npm/shadcn packages, and `sharp test` verifies clicks and widths.

## UX
See `examples.md` for side-by-side PHP#, Svelte 5/SvelteKit, C# Blazor 10, Rust Leptos, and TypeScript React code.

## Architecture
Before: `.sharphtml -> sharp -> Server SSR HTML -> Browser`
After: `.sharphtml -> sharp (effect-checked @client, payload pruning) -> Server SSR + Typed Routes` AND `app.wasm + <unit>.wasm + page.js (~1.5 KB SPA router, DOM/RPC bridge, @attach) + Web.css`.

Five questions:
1. Precedent: SvelteKit + Svelte 5 reactivity whole (compiled to Wasm with explicit signal handles instead of JS Proxies).
2. Module precedents hold (`sharp/mago`, `sharp/runtime`).
3. First principles: static HTML default, explicit `@client` island boundary, explicit `State<T>` handles, effect-checked RPCs, zero VDOM.
4. Supported directly on top of `docs/designs/compile-php-sharp-to-webassembly/design.md` and the approved server design.
5. One directive (`@client`), one reactive primitive (`State<T>`/`Computed<T>`), one DOM hook (`@attach`), one browser test runner (`TestBrowser`).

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
+- Browser `wasm32-unknown-unknown` signal runtime (`State`/`Computed`) and DOM/RPC bridge (`sharp_dom_*`, `sharp_rpc_*`) built on `docs/designs/compile-php-sharp-to-webassembly/design.md`.
```

### Depends on
- `docs/designs/compile-php-sharp-to-webassembly/design.md`, approved server design (`Routes`), npm-package bridge, pinned Tailwind, headless Chrome.

## Related work
Decisions: `056-modules.md`, `106-the-browser-runs-webassembly.md`.
Designs: `shaping.md`, `examples.md`, `docs/designs/compile-php-sharp-to-webassembly/design.md`, approved server design.
Other projects: none.

## Overlaps
none

## Verification
- Interactive examples pass identically in headless Chrome, Firefox, and Safari (including shared `scoped` `State<T>` updates and island-only hydration).
- Browser benchmark beats Svelte (<= 30 KB download, <= 1.1 ms dialog, <= 6 ms search over 100k orders, <= 1.18 public benchmark, <= 1 KB extra in a 200-page app).
- Missing/unused `@client` and server-only effects in `@client` units fail at compile time; `TestBrowser` clicks, submits forms, and navigates in headless Chrome.

## Done when
- Order Desk builds and passes `sharp test` (static sign-in ships 0 B JS/Wasm; `@client` components/pages hydrate, update via `State<T>`, roll back optimistic errors, and navigate without reload).
- Browser benchmark beats Svelte; Tailwind, ~12 native primitives, `@attach` npm bridge, and `TestBrowser` pass.

## Revisions
- rev 16: Drop `page.fits()` (explicitly rejected on 12-26 as a reduction of formal UI verification) and keep SvelteKit + Svelte 5 as the single precedent (no Astro islands terminology).
- rev 15: Ground-up `/shift-left` + `/shaping` redesign: `@client`, Proxy-free `State<T>`/`Computed<T>` Wasm signals, ~12 thin primitives + real npm/shadcn packages, and 5-language `examples.md`.
- rev 14: Split server work out to the approved server design.
- rev 13: Combined frontend and server proposal.
